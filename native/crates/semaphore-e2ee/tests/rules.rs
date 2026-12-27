//! The shared cases of `vectors/rules.json`: the other half of the rules is held to the same file.
//! The file says what is compared.

use semaphore_e2ee::rules::{Event, Head, Seals, State};
use serde_json::{Value, json};

fn cases() -> Value {
    serde_json::from_str(include_str!("vectors/rules.json")).unwrap()
}

/// Write out the `{"fill": n}` entries.
fn filled(value: &mut Value) {
    match value {
        Value::Array(all) => {
            let mut out = Vec::new();
            for mut one in std::mem::take(all) {
                if let Some(n) = one.get("fill").and_then(Value::as_u64) {
                    for i in 0..n {
                        for (kind, hash) in [("add", format!("f{i}")), ("remove", format!("f{i}-"))]
                        {
                            out.push(json!({"hash": hash, "kind": kind, "role": "app",
                                "device": format!("f{i}"), "seal": format!("s-f{i}")}));
                        }
                    }
                } else {
                    filled(&mut one);
                    out.push(one);
                }
            }
            *all = out;
        }
        Value::Object(all) => all.values_mut().for_each(filled),
        _ => {}
    }
}

fn event(value: &Value) -> Event {
    let mut value = value.clone();
    filled(&mut value);
    serde_json::from_value(value.clone()).unwrap_or_else(|e| panic!("{e}: {value}"))
}

fn matches(want: &Value, got: &Value) -> bool {
    match (want, got) {
        (Value::Object(want), Value::Object(got)) => want
            .iter()
            .all(|(key, want)| matches(want, got.get(key).unwrap_or(&Value::Null))),
        // Maps and lists left empty are not saved.
        (Value::Object(want), Value::Null) => want.is_empty(),
        (Value::Array(want), Value::Array(got)) => {
            want.len() == got.len() && want.iter().zip(got).all(|(w, g)| matches(w, g))
        }
        (Value::Array(want), Value::Null) => want.is_empty(),
        _ => want == got,
    }
}

fn saved(state: &State) -> Value {
    serde_json::from_str(&state.save()).unwrap()
}

fn ask(state: &mut State, question: &Value) -> Option<Value> {
    let text = |key: &str| question[key].as_str().unwrap().to_owned();
    let head = |value: &Value| serde_json::from_value::<Head>(value.clone()).unwrap();
    Some(match question["type"].as_str().unwrap() {
        "gate" => json!(state.outgoing(&text("message"), question["now"].as_u64().unwrap())),
        "opening" => {
            let found: Seals = serde_json::from_value(question["found"].clone()).unwrap();
            json!(state.opening(&text("key"), found))
        }
        "may_repair" => json!(state.may_repair(&head(&question["head"]), &text("target"))),
        "may_hand_over" => {
            let heads = serde_json::from_value::<Vec<(String, Head)>>(question["heads"].clone());
            json!(state.may_hand_over(&heads.unwrap(), &text("target")))
        }
        "nobody_can_read" => json!(state.nobody_can_read(&text("user"))),
        _ => return None,
    })
}

#[test]
fn every_shared_case() {
    let file = cases();
    let mut failed = Vec::new();
    let all = file["cases"].as_array().unwrap();
    assert!(all.len() > 150);
    for case in all {
        let name = format!("{} / {}", case["table"], case["name"]);
        let mut state = State::new("me".into(), "d1".into(), "s-d1".into());
        for given in case["given"].as_array().unwrap() {
            if let Some(times) = given.get("repeat").and_then(Value::as_u64) {
                for _ in 0..times {
                    state.outgoing(
                        given["gate"].as_str().unwrap(),
                        given["now"].as_u64().unwrap(),
                    );
                }
            } else {
                state.apply(event(given));
            }
        }
        // What is saved loads again as the same state.
        assert_eq!(State::load(&state.save()).as_ref(), Ok(&state), "{name}");
        let before = saved(&state);
        let then = &case["then"];
        let mut actions = Value::Null;
        let mut result = ask(&mut state, &case["when"]);
        if result.is_none() {
            actions = json!(state.apply(event(&case["when"])));
            result = Some(Value::Null);
        }
        let after = saved(&state);
        if let Some(want) = then.get("actions")
            && want != &actions
        {
            failed.push(format!("{name}: actions {actions}"));
        }
        if let Some(want) = then.get("result")
            && Some(want) != result.as_ref()
        {
            failed.push(format!("{name}: result {result:?}"));
        }
        if let Some(want) = then.get("state")
            && !matches(want, &after)
        {
            failed.push(format!("{name}: state {after}"));
        }
        if then.get("unchanged").is_some() && before != after {
            failed.push(format!("{name}: changed to {after}"));
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}
