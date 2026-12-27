//! Golden vectors: fixed keys, lists, errors and comparisons. `vectors.py` makes the same file
//! without the crate, using only the Python standard library. A change here changes what is
//! stored on servers.

use semaphore_e2ee::{
    CompareError, Comparison, KeyError, List, ListError, Outcome, Role, SealKey, SendingKey,
    SignKey, SigningKey, Subject, UserId, compare, device_id,
};
use serde_json::Value;
use sha2::{Digest, Sha256};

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

fn unhex_n<const N: usize>(value: &Value) -> [u8; N] {
    unhex(value).try_into().unwrap()
}

fn stored() -> Value {
    serde_json::from_str(include_str!("vectors.json")).unwrap()
}

#[test]
fn fixed_key_examples() {
    let stored = stored();
    let sign_key: [u8; 32] = unhex_n(&stored["device_id"]["sign_key"]);
    let sign = SignKey::new(sign_key).unwrap();
    assert_eq!(
        hex(device_id(&sign).as_bytes()),
        stored["device_id"]["device_id"].as_str().unwrap()
    );
    let sending_key: [u8; 32] = unhex_n(&stored["key_id"]["sending_key"]);
    let sending = SendingKey::for_tests(&sending_key);
    assert_eq!(
        hex(sending.key_id().as_bytes()),
        stored["key_id"]["key_id"].as_str().unwrap()
    );
}

#[test]
fn key_rule_vectors() {
    let stored = stored();
    let sign_checks = stored["sign_key_checks"].as_array().unwrap();
    assert!(sign_checks.len() >= 12);
    for check in sign_checks {
        let key: [u8; 32] = unhex_n(&check["key"]);
        let result = match semaphore_e2ee::check_sign_key(&key) {
            Ok(()) => "ok".to_owned(),
            Err(KeyError::SignKeyRange) => "range".to_owned(),
            Err(KeyError::SignKeyRefused) => "refused".to_owned(),
            Err(other) => panic!("unexpected sign key error {other:?}"),
        };
        assert_eq!(
            result,
            check["result"].as_str().unwrap(),
            "{}",
            check["key"]
        );
    }
    let seal_checks = stored["seal_key_checks"].as_array().unwrap();
    assert!(seal_checks.len() >= 7);
    for check in seal_checks {
        let key: [u8; 32] = unhex_n(&check["key"]);
        let result = match semaphore_e2ee::check_seal_key(&key) {
            Ok(()) => "ok".to_owned(),
            Err(KeyError::SealKeyRange) => "range".to_owned(),
            Err(KeyError::SealKeyTopBit) => "top bit".to_owned(),
            Err(KeyError::SealKeyRefused) => "refused".to_owned(),
            Err(other) => panic!("unexpected seal key error {other:?}"),
        };
        assert_eq!(
            result,
            check["result"].as_str().unwrap(),
            "{}",
            check["key"]
        );
    }
}

fn role(value: &Value) -> Role {
    match value.as_u64().unwrap() {
        1 => Role::App,
        2 => Role::Recovery,
        other => panic!("unknown role {other}"),
    }
}

fn build_steps(input: &Value, limit: Option<usize>) -> List {
    let user = UserId::new(unhex_n(&input["user"]));
    let generation = input["generation"].as_u64().unwrap() as u32;
    let devices: Vec<SigningKey> = input["devices"]
        .as_array()
        .unwrap()
        .iter()
        .map(|device| SigningKey::from_seed(&unhex_n(&device["seed"])))
        .collect();
    let mut active: Vec<(usize, Subject)> = Vec::new();
    let mut list: Option<List> = None;
    let steps = input["steps"].as_array().unwrap();
    let steps = &steps[..limit.unwrap_or(steps.len())];
    for step in steps {
        let extension = step.get("extension").map(unhex).unwrap_or_default();
        let index = |key: &str| step[key].as_u64().unwrap() as usize;
        match step["op"].as_str().unwrap() {
            "first" => {
                let seal = SealKey::new(unhex_n(&step["seal"])).unwrap();
                let device = index("device");
                list = Some(
                    List::start(user, generation, &devices[device], &seal, &extension).unwrap(),
                );
                active.push((
                    device,
                    Subject {
                        sign: devices[device].public(),
                        seal,
                        role: Role::App,
                    },
                ));
            }
            "add" => {
                let list = list.as_mut().unwrap();
                let signer = index("signer");
                let subject = index("subject");
                let seal = SealKey::new(unhex_n(&step["seal"])).unwrap();
                let subject_role = role(&step["role"]);
                let subject_key = devices[subject].public();
                let consent = devices[subject].consent(user, list.identity(), subject_role, &seal);
                list.append_add(
                    &devices[signer],
                    Subject {
                        sign: subject_key,
                        seal,
                        role: subject_role,
                    },
                    consent,
                    &extension,
                )
                .unwrap();
                active.push((
                    subject,
                    Subject {
                        sign: subject_key,
                        seal,
                        role: subject_role,
                    },
                ));
            }
            "remove" => {
                let list = list.as_mut().unwrap();
                let signer = index("signer");
                let subject = index("subject");
                let position = active
                    .iter()
                    .position(|(device, _)| *device == subject)
                    .unwrap();
                let subject_entry = active.swap_remove(position).1;
                list.append_remove(&devices[signer], subject_entry, &extension)
                    .unwrap();
            }
            "new_seal" => {
                let list = list.as_mut().unwrap();
                let signer = index("signer");
                let seal = SealKey::new(unhex_n(&step["seal"])).unwrap();
                list.append_new_seal_key(&devices[signer], seal, &extension)
                    .unwrap();
                let entry = active
                    .iter_mut()
                    .find(|(device, _)| *device == signer)
                    .unwrap();
                entry.1.seal = seal;
            }
            other => panic!("unknown op {other}"),
        }
    }
    list.unwrap()
}

fn build_from_in(input: &Value) -> List {
    build_steps(input, None)
}

fn check_out(list: &List, out: &Value, name: &str) {
    assert_eq!(
        hex(list.identity().as_bytes()),
        out["identity"].as_str().unwrap(),
        "{name}"
    );
    assert_eq!(
        hex(&list.head().to_bytes()),
        out["head"].as_str().unwrap(),
        "{name}"
    );
    if let Some(number) = out.get("number") {
        assert_eq!(list.number() as u64, number.as_u64().unwrap(), "{name}");
    }
    if let Some(length) = out.get("length") {
        assert_eq!(
            list.bytes().len() as u64,
            length.as_u64().unwrap(),
            "{name}"
        );
    }
    if let Some(sha) = out.get("sha256") {
        assert_eq!(
            hex(&Sha256::digest(list.bytes())),
            sha.as_str().unwrap(),
            "{name}"
        );
    }
}

#[test]
fn list_vectors() {
    let stored = stored();
    for case in stored["lists"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let input = if let Some(input) = case.get("in") {
            Some(input)
        } else {
            case.get("recipe")
                .map(|recipe| &stored["recipes"][recipe.as_str().unwrap()])
        };
        let list = if let Some(input) = input {
            let list = build_from_in(input);
            if let Some(bytes) = case.get("bytes") {
                assert_eq!(hex(list.bytes()), bytes.as_str().unwrap(), "{name}");
            }
            list
        } else {
            let user = UserId::new(unhex_n(&case["user"]));
            let bytes = unhex(&case["bytes"]);
            List::read(user, &bytes).unwrap()
        };
        check_out(&list, &case["out"], name);
        let read = List::read(list.user(), list.bytes()).unwrap();
        assert_eq!(read, list, "{name}");
    }
}

fn outcome_name(outcome: Outcome) -> &'static str {
    match outcome {
        Outcome::TooNew => "too new",
        Outcome::Damaged => "damaged",
        Outcome::Waiting => "waiting",
    }
}

#[test]
fn reader_error_vectors() {
    let stored = stored();
    let cases = stored["list_errors"].as_array().unwrap();
    assert!(cases.len() >= 40);
    for case in cases {
        let name = case["name"].as_str().unwrap();
        let user = UserId::new(unhex_n(&case["context"]["user"]));
        let bytes = if let Some(recipe_name) = case.get("base_recipe") {
            let recipe = &stored["recipes"][recipe_name.as_str().unwrap()];
            let steps = recipe["steps"].as_array().unwrap().len();
            let limit = case
                .get("base_steps")
                .map(|value| value.as_u64().unwrap() as usize)
                .unwrap_or(steps);
            let base = build_steps(recipe, Some(limit));
            let mut bytes = base.bytes().to_vec();
            bytes.extend(unhex(&case["bytes"]));
            bytes
        } else {
            unhex(&case["bytes"])
        };
        let error: ListError = List::read(user, &bytes).unwrap_err();
        assert_eq!(
            error.step() as u64,
            case["step"].as_u64().unwrap(),
            "{name}"
        );
        assert_eq!(
            outcome_name(error.outcome()),
            case["error"].as_str().unwrap(),
            "{name}"
        );
    }
}

#[test]
fn compare_vectors() {
    let stored = stored();
    let cases = stored["compare"].as_array().unwrap();
    assert!(cases.len() >= 12);
    for case in cases {
        let name = case["name"].as_str().unwrap();
        let known_user = UserId::new(unhex_n(&case["user"]));
        let server_user = UserId::new(unhex_n(&case["server_user"]));
        let known = List::read(known_user, &unhex(&case["known"])).unwrap();
        let server = List::read(server_user, &unhex(&case["server"])).unwrap();
        let (result, missing) = match compare(&known, &server) {
            Err(CompareError::DifferentUsers) => ("DifferentUsers".to_owned(), Vec::new()),
            Ok(Comparison::Same) => ("Same".to_owned(), Vec::new()),
            Ok(Comparison::Longer) => ("Longer".to_owned(), Vec::new()),
            Ok(Comparison::Shorter { missing }) => {
                let entries: Vec<String> = missing.iter().map(|entry| hex(entry)).collect();
                ("Shorter".to_owned(), entries)
            }
            Ok(Comparison::Fork) => ("Fork".to_owned(), Vec::new()),
            Ok(Comparison::StartedOver) => ("StartedOver".to_owned(), Vec::new()),
            Ok(Comparison::Old) => ("Old".to_owned(), Vec::new()),
        };
        assert_eq!(result, case["result"].as_str().unwrap(), "{name}");
        let want: Vec<String> = case["missing"]
            .as_array()
            .unwrap()
            .iter()
            .map(|value| value.as_str().unwrap().to_owned())
            .collect();
        assert_eq!(missing, want, "{name}");
    }
}
