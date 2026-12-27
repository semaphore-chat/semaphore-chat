//! The shared cases of `tests/vectors/rules.json`, which every implementation is held to. Each
//! step's tasks and the whole saved state at the end are compared.

use crate::rules::{Blocked, ConsentFact, Event, Gate, Head, LoadError, Seals, State};
use serde_json::{Value, json};

/// Write out `{"fill": n}` (n devices added and removed again, by d1) and `{"fill_chain": n}`
/// (n "on" records of pat).
fn filled(value: &Value) -> Value {
    match value {
        Value::Array(all) => {
            let mut out = Vec::new();
            for one in all {
                if let Some(n) = one.get("fill").and_then(Value::as_u64) {
                    for i in 0..n {
                        for (kind, hash) in [("add", format!("f{i}")), ("remove", format!("f{i}-"))]
                        {
                            out.push(json!({"hash": hash, "kind": kind, "role": "app",
                                "device": format!("f{i}"), "seal": format!("s-f{i}"),
                                "by": "d1"}));
                        }
                    }
                } else if let Some(n) = one.get("fill_chain").and_then(Value::as_u64) {
                    for n in 1..=n {
                        out.push(json!({"number": n, "hash": format!("r{n}"), "kind": "on",
                            "user": "pat", "device": "p1", "generation": 20,
                            "bytes": format!("r{n}")}));
                    }
                } else {
                    out.push(filled(one));
                }
            }
            Value::Array(out)
        }
        Value::Object(all) => Value::Object(
            all.iter()
                .map(|(key, value)| (key.clone(), filled(value)))
                .collect(),
        ),
        other => other.clone(),
    }
}

fn from<T: serde::de::DeserializeOwned>(value: &Value) -> T {
    serde_json::from_value(value.clone()).unwrap_or_else(|e| panic!("{e}: {value}"))
}

fn saved(state: &State) -> Value {
    serde_json::to_value(state).unwrap()
}

fn gate(gate: &Gate) -> Value {
    match gate {
        Gate::Blocked(blocked) => {
            let mut value = serde_json::to_value::<&Blocked>(blocked).unwrap();
            value["type"] = "blocked".into();
            value
        }
        Gate::Send(plan) if !plan.sealed() => json!({"type": "send", "sealed": false}),
        Gate::Send(plan) => {
            let mut seal_to = plan.seal_to().to_vec();
            seal_to.sort();
            json!({"type": "send", "sealed": true, "use": plan.key(), "record": plan.record(),
                "heads": plan.heads(), "seal_to": seal_to})
        }
    }
}

/// Do one step on the state and give its answer. Saving is not counted, as the file does not.
fn step(state: &mut State, step: &Value) -> Value {
    let step = filled(step);
    let text = |key: &str| step[key].as_str().unwrap().to_owned();
    let number = |key: &str| step[key].as_u64().unwrap();
    let taken = |state: &mut State| {
        std::mem::replace(
            state,
            State::new(String::new(), String::new(), String::new()),
        )
    };
    match step["type"].as_str().unwrap() {
        "outgoing" => {
            let mut answer = Value::Null;
            for _ in 0..step.get("repeat").and_then(Value::as_u64).unwrap_or(1) {
                let unsaved = taken(state).outgoing(&text("message"), number("now"));
                answer = gate(&unsaved.value);
                *state = unsaved.state;
            }
            answer
        }
        "key_made" => {
            let unsaved = taken(state).outgoing(&text("message"), number("now"));
            *state = unsaved.state;
            if let Gate::Send(plan) = unsaved.value {
                *state = taken(state).key_made(&plan, text("key")).state;
            }
            Value::Null
        }
        "mode" => json!(state.mode(&text("chat"))),
        "opening" => json!(state.opening(&text("key"), from::<Seals>(&step["found"]))),
        "may_repair" => json!(state.may_repair(&from::<Head>(&step["head"]), &text("target"))),
        "may_hand_over" => {
            json!(state.may_hand_over(&from::<Head>(&step["head"]), &text("target")))
        }
        "is_app_device" => json!(state.is_app_device(&text("user"), &text("device"))),
        "is_app_device_at" => json!(state.is_app_device_at(
            &text("user"),
            &from::<Head>(&step["head_"]),
            &text("device")
        )),
        "nobody_can_read" => json!(state.nobody_can_read(&text("user"))),
        "seen" => json!(state.seen(&text("chat"), &text("with"))),
        "ask_about" => {
            json!(state.ask_about(&text("device"), &from::<ConsentFact>(&step["consent_for"])))
        }
        "note_to_write" => json!(state.note()),
        _ => {
            let unsaved = taken(state).apply(from::<Event>(&step));
            *state = unsaved.state;
            json!(unsaved.value)
        }
    }
}

fn run(case: &Value) -> Vec<String> {
    let name = format!("{} / {}", case["table"], case["name"]);
    let start = &case["start"];
    let mut failed = Vec::new();
    let mut state = match start.get("state") {
        Some(state) => match State::load(&filled(state).to_string()) {
            Ok(state) => state,
            Err(error) => {
                let got = match error {
                    LoadError::Damaged => "damaged",
                    LoadError::TooNew => "too_new",
                };
                if case["then"] != json!({"error": got}) {
                    failed.push(format!("{name}: load {got}"));
                }
                return failed;
            }
        },
        None => {
            let text = |key: &str, or: &str| start[key].as_str().unwrap_or(or).to_owned();
            let device = text("device", "d1");
            let seal = text("seal", &format!("s-{device}"));
            State::new(text("user", "me"), device, seal)
        }
    };
    for (i, given) in case["given"].as_array().unwrap().iter().enumerate() {
        step(&mut state, given);
        let tasks = json!(state.todo());
        if given["tasks"] != tasks {
            failed.push(format!("{name}: tasks after given step {i}: {tasks}"));
        }
    }
    let answer = match &case["when"] {
        Value::Null => Value::Null,
        when => step(&mut state, when),
    };
    // What is saved loads again as the same state.
    let text = saved(&state).to_string();
    assert_eq!(State::load(&text).as_ref(), Ok(&state), "{name}");
    for (key, got) in [
        ("answer", answer),
        ("tasks", json!(state.todo())),
        ("state", saved(&state)),
    ] {
        if case["then"][key] != got {
            failed.push(format!("{name}: {key} {got}"));
        }
    }
    failed
}

#[test]
fn every_shared_case() {
    let file: Value =
        serde_json::from_str(include_str!("../../../tests/vectors/rules.json")).unwrap();
    let all = file["cases"].as_array().unwrap();
    assert!(all.len() > 250, "{}", all.len());
    let failed: Vec<String> = all.iter().flat_map(run).collect();
    assert!(
        failed.is_empty(),
        "{} differences\n{}",
        failed.len(),
        failed.join("\n")
    );
}
