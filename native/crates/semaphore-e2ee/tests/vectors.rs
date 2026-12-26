//! Golden vectors: fixed keys and random bytes, and the exact bytes they give. A later
//! WebAssembly test reads the same file, and `vectors.py` makes it without the crate. A change
//! here changes what is stored on servers.

use semaphore_e2ee::approval::{Approver, Joiner};
use semaphore_e2ee::{
    AttemptId, DeviceKey, DeviceLog, Known, Random, Scope, check_entry, check_first, device_id,
};
use serde_json::{Value, json};

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(value: &Value) -> Vec<u8> {
    let text = value.as_str().unwrap();
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap())
        .collect()
}

fn stored() -> Value {
    serde_json::from_str(include_str!("vectors.json")).unwrap()
}

/// A approves `new`; returns the longer log and what went over the wire.
fn approve(log: &DeviceLog, by: &DeviceKey, new: &DeviceKey) -> (DeviceLog, Value) {
    let (attempt, random_new, random_old) = ([0x44; 16], [0x55; 32], [0x66; 32]);
    let (mut joiner, request) =
        Joiner::start(log.scope(), new, AttemptId(attempt), Random(random_new));
    let mut approver = Approver::new();
    let reply = approver
        .start(by, log, &request, Random(random_old))
        .unwrap();
    let reveal = joiner.reply(&reply).unwrap();
    let (opening, on_old) = approver.reveal(&reveal).unwrap();
    let on_new = joiner.opening(&opening).unwrap();
    assert_eq!(on_new.digits(), on_old.digits());
    let (confirmed, expected) = joiner.confirm(new, &on_new).unwrap();
    let proposed = approver.approve(by, log, &on_old, &confirmed).unwrap();
    let wire = json!({
        "attempt": hex(&attempt),
        "random_new": hex(&random_new),
        "random_old": hex(&random_old),
        "request": hex(&request.to_bytes()),
        "reply": hex(&reply.to_bytes()),
        "reveal": hex(&reveal.to_bytes()),
        "opening": hex(&opening.to_bytes()),
        "confirmed": hex(&confirmed.to_bytes()),
        "expected": hex(&expected.to_bytes()),
        "digits": on_new.digits().to_string(),
    });
    let sent = [log.bytes(), proposed.entry()].concat();
    (proposed.taken(&sent, Known::First).unwrap().0, wire)
}

#[test]
fn vectors() {
    let (server, user_id) = ("https://chat.example", "user-1");
    let scope = Scope::new(server, user_id).unwrap();
    let seeds = [[0x11; 32], [0x22; 32], [0x33; 32]];
    let [a, n, other] = seeds.map(|s| DeviceKey::from_seed(&s));

    let proposed = DeviceLog::first(&scope, &a, None).unwrap();
    let first = proposed.taken(proposed.entry(), Known::First).unwrap().0;
    let (added, approval) = approve(&first, &a, &n);
    let (grown, _) = approve(&added, &n, &other);
    let proposed = grown.remove(&n, a.public()).unwrap();
    let log = proposed
        .taken(&[grown.bytes(), proposed.entry()].concat(), Known::First)
        .unwrap()
        .0;
    assert_eq!(
        DeviceLog::open(&scope, log.bytes(), Known::First)
            .unwrap()
            .0,
        log
    );

    let devices: Vec<Value> = [&a, &n, &other]
        .iter()
        .map(|k| {
            json!({
                "seed": hex(k.seed().as_slice()),
                "public": hex(&k.public().0),
                "id": hex(&device_id(&k.public())),
            })
        })
        .collect();
    let made: Value = json!({
        "server": server,
        "user_id": user_id,
        "scope": hex(scope.as_bytes()),
        "devices": devices,
        "entries": (1..=log.number()).map(|i| hex(log.entry(i).unwrap())).collect::<Vec<_>>(),
        "identity": hex(&log.identity().0),
        "identity_code": log.identity_code(),
        "head": hex(&log.head().0),
        "approval": approval,
    });
    let mut stored = stored();
    for other in ["entry_checks", "first_checks", "addresses"] {
        stored.as_object_mut().unwrap().remove(other);
    }
    assert_eq!(made, stored, "vectors changed");
}

#[test]
fn entries_a_server_must_take_or_refuse() {
    let stored = stored();
    let scope = Scope::new(
        stored["server"].as_str().unwrap(),
        stored["user_id"].as_str().unwrap(),
    )
    .unwrap();
    let checks = stored["entry_checks"].as_array().unwrap();
    assert!(checks.len() > 15);
    for check in checks {
        let result = match check_entry(&scope, &unhex(&check["log"]), &unhex(&check["entry"])) {
            Ok(()) => "Ok".to_owned(),
            Err(e) => format!("{e:?}"),
        };
        assert_eq!(
            result,
            check["result"].as_str().unwrap(),
            "{}",
            check["name"]
        );
    }
}

#[test]
fn new_first_entries_a_server_must_take_or_refuse() {
    let stored = stored();
    let scope = Scope::new(
        stored["server"].as_str().unwrap(),
        stored["user_id"].as_str().unwrap(),
    )
    .unwrap();
    let checks = stored["first_checks"].as_array().unwrap();
    assert!(checks.len() > 3);
    for check in checks {
        let result = match check_first(&scope, &unhex(&check["old_log"]), &unhex(&check["entry"])) {
            Ok(()) => "Ok".to_owned(),
            Err(e) => format!("{e:?}"),
        };
        assert_eq!(
            result,
            check["result"].as_str().unwrap(),
            "{}",
            check["name"]
        );
    }
}

/// The web app holds its address rule to the same list.
#[test]
fn addresses_have_one_origin_or_are_refused() {
    let stored = stored();
    let addresses = stored["addresses"].as_array().unwrap();
    assert!(addresses.len() > 30);
    for pair in addresses {
        let address = pair[0].as_str().unwrap();
        let want = pair[1].as_str().map(|origin| format!("{origin}\0u"));
        let got = Scope::new(address, "u")
            .ok()
            .map(|scope| String::from_utf8(scope.as_bytes().to_vec()).unwrap());
        assert_eq!(got, want, "{address:?}");
    }
}
