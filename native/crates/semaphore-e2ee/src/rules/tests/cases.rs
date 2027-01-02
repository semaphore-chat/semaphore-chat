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

pub(super) fn gate(gate: &Gate) -> Value {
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
pub(super) fn step(state: &mut State, step: &Value) -> Value {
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
        "chat_ids" => json!(state.chat_ids()),
        "drafts" => json!(state.drafts()),
        "turning" => json!(
            state
                .turning(&text("chat"))
                .map(|on| if on { "on" } else { "off" })
        ),
        "finishing" => json!(state.finishing(&text("chat"))),
        "finishing_unknown" => json!(state.finishing_unknown()),
        "devices_offer" => json!(state.devices_offer(&text("user"))),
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
        "note_owed" => json!(state.note_owed()),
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

/// Every row of the tables of 2.4 to 2.8, by table. A case names the one it is for in `row`.
const ROWS: [(&str, &str); 7] = [
    (
        "2.4",
        "BadList | a | b | c | d | e | f | g | gen | h | h fork | step 1 | step 3 grows | \
         step 3 ignored | step 3 wanted | step 4 contradicted | step 4 known | step 4 \
         stays | step 5 dropped | step 5 entries | step 5 list | step 5 proof | step 6 | \
         step 7 | take as newest | step 4 kept | step 4 same head again | step 4 seventeenth | step 4 sixteen | step 4 claims over | \
         step 4 remembered",
    ),
    (
        "2.5",
        "note after | note awaited | note chats | note neither | note no list | note on \
         it | step 1 device | step 1 number | step 2 after | step 2 claim stays | step 2 \
         fork | step 2 fork mine | step 2 older | step 3 | step 4 | step 4 held | step 4 \
         named | step 4 other hash | step 5 mine | step 5 theirs | writing | writing lists | note unknown chat | step 2 record | step 5 friend | step 5 later generation",
    ),
    (
        "2.6",
        "TapCancelTurn | TapTurn listed | TapTurn off | TapTurn on | TapWriteReadable | \
         TapWriteReadable stale | fork | fork rest | longer | longer off | shorter | \
         shorter rest | step 1 numbers | step 3 | turn exact | turn instead shorter | \
         turn off another | turn off another asked | turn off mine | turn off mine rest | \
         turn off mine then on | turn off other | turn off shorter | turn on after my off \
         | turn on done | turn on other again | turn on other done | turn on shorter | TapTurn on stopped | turn on done on another chain",
    ),
    (
        "2.7",
        "BadSeal | BadSeal tries | Did | Failed AddEntry | Failed HandBackRecords | \
         Failed SignRecord off | Failed SignRecord on | Keys | KeysReadable | Recovery \
         listed | Recovery replaced | Recovery waiting | TapMakeRecovery | \
         TapMakeRecovery native | TapMakeRecovery replace | TapNo | TapRemove | TapRemove \
         doubt | TapRemove self | TapSendHistory | TapSignOut last | TapSignOut listed | \
         TapSignOut waiting | TapSignOutDelete | TapSignOutKeep | TapStartOver | \
         TapStartOver none | TapStartOver proof | TapThatWasMe | TapYes | TapYes consent \
         | TapYes doubt | TapYes full | TapYes named | TapYes pick | ask_about | Keys bad | TapNo after yes | TapRemove waiting | \
         TapStartOver forgets | CancelStartOver | CancelStartOver yes | \
         CancelStartOver reload | CancelStartOver twice | CancelStartOver none | \
         CancelStartOver late | CancelStartOver again | CancelStartOver keys | \
         CancelStartOver doubt",
    ),
    (
        "2.8",
        "Done | Refused encrypted | Refused stale | TapRetry | TapSend | \
         TapUseServerDevices claim | TapUseServerDevices me | TapUseServerDevices offered \
         | TapUseServerDevices others | TapUseServerDevices stale | Write | Write known | \
         gate 1 | gate 10 | gate 11 list | gate 11 record | gate 12 | gate 13 | gate 14 | \
         gate 2 | gate 3 | gate 3 rounds | gate 3 waiting | gate 4 | gate 5 removed | \
         gate 5 stopped | gate 5 waiting | gate 6 | gate 7 | gate 7 rest | gate 8 | gate \
         9 | is_app_device | is_app_device_at | key age | key clock | key heads | key old \
         | key record | key used up | key uses | may_hand_over | may_hand_over removing | \
         may_hand_over vouches | may_repair | may_repair later | nobody_can_read | \
         opening | seen | written encrypted | TapUseServerDevices old screen | TapUseServerDevices claims over | \
         TapUseServerDevices forgets",
    ),
    (
        "stand",
        "1 | 2 | any | listed add by me | listed add other | listed add recovery | listed \
         drop | listed note again | listed over | listed remove entry | listed removed | \
         removed | stopped | unstarted active | unstarted none | unstarted removed | \
         unstarted starting lower | unstarted starting reached | unstarted waiting | \
         waiting active | waiting active recovery | waiting again | waiting removed | removed by removing | start goes | listed after a contradiction | contradiction \
         gone | unstarted keys to delete",
    ),
    ("stop", "turn on"),
];

#[test]
fn every_row_of_the_tables_has_a_case() {
    let file: Value =
        serde_json::from_str(include_str!("../../../tests/vectors/rules.json")).unwrap();
    let has: std::collections::BTreeSet<&str> = file["cases"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|case| case["row"].as_str())
        .collect();
    let missing: Vec<String> = ROWS
        .iter()
        .flat_map(|(table, rows)| {
            rows.split('|')
                .map(move |r| format!("{table} {}", r.trim()))
        })
        .filter(|row| !has.contains(row.as_str()))
        .collect();
    assert!(missing.is_empty(), "no case for: {missing:?}");
}

/// The written lives of `tests/vectors/runs/` (`E2EE_WRITE_RUNS`, see `runs`), which the other
/// implementations replay: each answer and the state after each save.
#[test]
fn every_written_run() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/vectors/runs");
    let mut count = 0;
    for file in std::fs::read_dir(dir).unwrap() {
        let path = file.unwrap().path();
        let life: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let text = |key: &str| life["start"][key].as_str().unwrap().to_owned();
        let mut state = State::new(text("user"), text("device"), text("seal"));
        for (i, one) in life["steps"].as_array().unwrap().iter().enumerate() {
            let answer = step(&mut state, one);
            state.saves += 1;
            let at = format!("{} step {i}", path.display());
            assert_eq!(answer, one["answer"], "{at}");
            assert_eq!(super::runs::hash_of(&saved(&state)), one["sha"], "{at}");
            if let Some(whole) = one.get("state") {
                assert_eq!(saved(&state), *whole, "{at}");
            }
        }
        assert_eq!(saved(&state), life["end"], "{}", path.display());
        count += 1;
    }
    assert!(count >= 40, "{count}");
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
