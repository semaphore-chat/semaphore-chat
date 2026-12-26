//! Golden vectors: fixed keys and random bytes, and the exact bytes they give. A later
//! WebAssembly test reads the same file. A change here changes what is stored on servers.

use semaphore_e2ee::approval::{Approver, Joiner};
use semaphore_e2ee::{DeviceKey, DeviceLog};
use serde_json::{Value, json};

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[test]
fn vectors() {
    let scope = b"chat.example\0user-1";
    let seeds = [[0x11; 32], [0x22; 32], [0x33; 32]];
    let [a, n, other] = seeds.map(|s| DeviceKey::from_seed(&s));
    let (attempt, random_new, random_old) = ([0x44; 16], [0x55; 32], [0x66; 32]);

    let first = DeviceLog::first(scope, &a);
    let (mut joiner, request) = Joiner::start(scope, &n, attempt, random_new);
    let (mut approver, reply) = Approver::start(&a, &first, &request, random_old).unwrap();
    let (reveal, on_new) = joiner.reply(&n, &reply).unwrap();
    let on_old = approver.reveal(&reveal).unwrap();
    assert_eq!(on_new, on_old);
    let added = approver.approve(&a, &first).unwrap();
    let proof = added.prove(&other);
    let log = added
        .add(&n, other.public(), proof)
        .unwrap()
        .remove(&n, a.public())
        .unwrap();
    assert_eq!(DeviceLog::verify(scope, log.bytes()), Ok(log.clone()));

    let devices: Vec<Value> = [&a, &n, &other]
        .iter()
        .map(|k| {
            json!({
                "seed": hex(k.seed().as_slice()),
                "public": hex(&k.public()),
                "id": hex(&k.id()),
            })
        })
        .collect();
    let made: Value = json!({
        "scope": hex(scope),
        "devices": devices,
        "entries": (1..=log.number()).map(|i| hex(log.entry(i).unwrap())).collect::<Vec<_>>(),
        "identity": hex(&log.identity()),
        "identity_code": log.identity_code(),
        "head": hex(&log.head()),
        "approval": {
            "attempt": hex(&attempt),
            "random_new": hex(&random_new),
            "random_old": hex(&random_old),
            "request": hex(&request.to_bytes()),
            "reply": hex(&reply.to_bytes()),
            "reveal": hex(&reveal.to_bytes()),
            "digits": on_new.to_string(),
        },
    });
    let file = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/vectors.json");
    let stored: Value = serde_json::from_str(&std::fs::read_to_string(file).unwrap_or_default())
        .unwrap_or_default();
    assert!(
        made == stored,
        "vectors changed; the file would be:\n{}",
        serde_json::to_string_pretty(&made).unwrap()
    );
}
