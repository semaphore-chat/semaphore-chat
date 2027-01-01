//! The formats after the lists (2.3 on), held to the files in `vectors/`, which
//! `vectors/formats.py` makes without the crate. Every good case that says what went in must come
//! out as the same bytes; every refused one at the same reader step with the same outcome.

use proptest::prelude::*;
use semaphore_e2ee::{
    Body, CHUNK_LEN, Change, ChatId, Content, DeviceId, DeviceNote, Expected, FileDecryptor,
    FileEncryptor, FileKey, Handover, Hash, Head, Header, HeaderContext, List, Member, MessageId,
    NoteContext, Outcome, Random, ReadError, Record, RecordContext, RecordKind, RecoveryKey, Role,
    SealKey, SealSecret, SealedKind, SendingKey, SessionId, SignKey, SigningKey, Subject, Switch,
    UserId, WriteError, check_session, decrypt_file, encrypt_file, file_len, key_ref, open_outer,
    open_seal, read_message, read_note, seal_key, seal_message, seal_outer, session_body,
    write_note, write_record,
};
use serde_json::Value;
use sha2::{Digest, Sha256};

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Hex, or `{"head": hex, "zeros": n}`.
fn bytes(value: &Value) -> Vec<u8> {
    if let Some(head) = value.get("head") {
        let mut out = bytes(head);
        out.resize(out.len() + value["zeros"].as_u64().unwrap() as usize, 0);
        return out;
    }
    let text = value.as_str().unwrap();
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap())
        .collect()
}

fn array<const N: usize>(value: &Value) -> [u8; N] {
    bytes(value).try_into().unwrap()
}

fn cases<'a>(file: &'a Value, which: &str) -> impl Iterator<Item = (&'a str, &'a Value)> {
    file[which]
        .as_array()
        .unwrap()
        .iter()
        .map(|case| (case["name"].as_str().unwrap(), case))
}

/// A random source that gives out exactly these bytes, once.
fn once(mut given: Vec<u8>) -> impl FnMut(&mut [u8]) {
    move |out: &mut [u8]| {
        assert!(given.len() >= out.len(), "more random bytes than expected");
        out.copy_from_slice(&given[..out.len()]);
        given.drain(..out.len());
    }
}

/// A source that never repeats.
fn counting() -> impl FnMut(&mut [u8]) {
    let mut n = 0u64;
    move |out: &mut [u8]| {
        for chunk in out.chunks_mut(32) {
            n += 1;
            let block = Sha256::digest(n.to_be_bytes());
            chunk.copy_from_slice(&block[..chunk.len()]);
        }
    }
}

fn refused(error: ReadError) -> (u64, &'static str) {
    let outcome = match error.outcome() {
        Outcome::TooNew => "too new",
        Outcome::Damaged => "damaged",
        Outcome::Waiting => "waiting",
    };
    (error.step.into(), outcome)
}

fn expected_refusal(case: &Value) -> (u64, &str) {
    (
        case["step"].as_u64().unwrap(),
        case["error"].as_str().unwrap(),
    )
}

fn list(file: &Value, name: &str) -> List {
    let stored = &file["lists"][name];
    List::read(UserId(array(&stored["user"])), &bytes(&stored["bytes"])).unwrap()
}

fn read_header(file: &Value, stored: &Value) -> Result<Header, ReadError> {
    let context = &stored["context"];
    let lists: Vec<List> = context["lists"]
        .as_array()
        .unwrap()
        .iter()
        .map(|name| list(file, name.as_str().unwrap()))
        .collect();
    let lists: Vec<&List> = lists.iter().collect();
    Header::read(
        &bytes(&stored["bytes"]),
        &HeaderContext {
            key_ref: Hash(array(&context["key_ref"])),
            chat: ChatId(array(&context["chat"])),
            people: [
                UserId(array(&context["people"][0])),
                UserId(array(&context["people"][1])),
            ],
            me: UserId(array(&context["me"])),
            lists: &lists,
        },
    )
}

fn header(file: &Value, name: &str) -> Header {
    read_header(file, &file["headers"][name]).unwrap()
}

fn header_file() -> Value {
    serde_json::from_str(include_str!("vectors/header.json")).unwrap()
}

fn seal_file() -> Value {
    serde_json::from_str(include_str!("vectors/seal.json")).unwrap()
}

fn message_file() -> Value {
    serde_json::from_str(include_str!("vectors/message.json")).unwrap()
}

#[test]
fn header_vectors() {
    let file = header_file();
    for (name, case) in cases(&file, "good") {
        let input = &case["in"];
        let members = [0, 1].map(|i| Member {
            user: UserId(array(&input["members"][i]["user"])),
            head: Head::from_bytes(&array(&input["members"][i]["head"])),
        });
        let (key, made) = Header::create(
            &mut once(bytes(&input["sending_key"])),
            &SigningKey::from_seed(&array(&input["writer"])),
            UserId(array(&input["user"])),
            ChatId(array(&input["chat"])),
            (
                input["record"]["number"].as_u64().unwrap() as u32,
                Hash(array(&input["record"]["hash"])),
            ),
            members,
            &bytes(&input["extension"]),
        )
        .unwrap();
        assert_eq!(hex(&made), case["bytes"].as_str().unwrap(), "{name}");
        assert_eq!(
            hex(&key_ref(&made).0),
            case["out"]["key_ref"].as_str().unwrap()
        );
        assert_eq!(
            hex(&key.key_id().0),
            case["out"]["key_id"].as_str().unwrap()
        );
        let read = read_header(&file, case).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(read.key_id(), key.key_id(), "{name}");
    }
    for (name, case) in cases(&file, "bad") {
        let error = read_header(&file, case).expect_err(name);
        assert_eq!(refused(error), expected_refusal(case), "{name}: {error}");
    }
}

fn header_bytes(file: &Value, name: &str) -> Vec<u8> {
    bytes(&file["headers"][name]["bytes"])
}

#[test]
fn the_outer_reader_names_what_the_full_reader_names() {
    for file in [header_file(), seal_file(), message_file()] {
        let stored: Vec<&Value> = match file["headers"].as_object() {
            Some(headers) => headers.values().collect(),
            None => cases(&file, "good").map(|(_, case)| case).collect(),
        };
        assert!(!stored.is_empty());
        for stored in stored {
            let full = read_header(&file, stored).unwrap();
            let outer = Header::read_outer(&bytes(&stored["bytes"])).unwrap();
            assert_eq!(&outer, full.outer());
            assert_eq!(outer.key_ref(), full.key_ref());
            assert_eq!(outer.chat(), full.chat());
            assert_eq!(outer.user(), full.user());
            assert_eq!(outer.device(), full.device());
            assert_eq!(outer.key_id(), full.key_id());
            assert_eq!(outer.record(), full.record());
            assert_eq!(outer.members(), full.members());
        }
    }
}

#[test]
fn the_outer_reader_refuses_a_bad_shape_as_the_full_reader_does() {
    let file = header_file();
    for (name, case) in cases(&file, "bad") {
        let data = bytes(&case["bytes"]);
        match Header::read_outer(&data) {
            // What the full reader refuses for the shape, the outer one refuses the same way.
            Err(error) => assert_eq!(refused(error), expected_refusal(case), "{name}: {error}"),
            // The rest is what only a reader with a context and lists can see.
            Ok(_) => assert!(case["step"].as_u64().unwrap() > 1, "{name}"),
        }
    }
}

#[test]
fn cut_or_damaged_headers_never_panic_in_the_outer_reader() {
    let file = header_file();
    for (name, case) in cases(&file, "good") {
        let good = bytes(&case["bytes"]);
        let named = Header::read_outer(&good).unwrap();
        for cut in 0..good.len() {
            Header::read_outer(&good[..cut]).expect_err(name);
        }
        Header::read_outer(&[good.as_slice(), &[0]].concat()).expect_err(name);
        for at in 0..good.len() {
            let mut data = good.clone();
            data[at] ^= 0xff;
            // A changed byte is refused, or the header has another name.
            if let Ok(other) = Header::read_outer(&data) {
                assert_ne!(other.key_ref(), named.key_ref(), "{name}, byte {at}");
            }
        }
    }
}

proptest! {
    #[test]
    fn arbitrary_bytes_never_panic_in_the_outer_reader(
        mut data in proptest::collection::vec(any::<u8>(), 0..600),
        dm in any::<bool>(),
    ) {
        // Also past the first two checks, where the lengths are read.
        if dm && data.len() >= 2 {
            data[0] = 1;
            data[1] = 1;
        }
        let _ = Header::read_outer(&data);
    }
}

#[test]
fn an_opened_key_seals_again_through_the_outer_reader() {
    let file = seal_file();
    for (name, case) in cases(&file, "good") {
        let (input, context) = (&case["in"], &case["context"]);
        let stored = header_bytes(&file, input["header"].as_str().unwrap());
        let outer = Header::read_outer(&stored).unwrap();
        let key = SendingKey::for_tests(&array(&input["sending_key"]));
        let sealed = seal_outer(
            &mut once(bytes(&input["ikm"])),
            &outer,
            &key,
            &list(&file, input["list"].as_str().unwrap()),
            DeviceId(array(&input["device"])),
        )
        .unwrap();
        assert_eq!(hex(&sealed), case["bytes"].as_str().unwrap(), "{name}");
        let opened = open_outer(
            &sealed,
            &outer,
            DeviceId(array(&context["device"])),
            &SealSecret::from_bytes(&array(&context["secret"])),
        )
        .unwrap();
        assert_eq!(opened.key_id(), key.key_id(), "{name}");
    }
    for (name, case) in cases(&file, "bad") {
        let context = &case["context"];
        let stored = header_bytes(&file, context["header"].as_str().unwrap());
        let error = open_outer(
            &bytes(&case["bytes"]),
            &Header::read_outer(&stored).unwrap(),
            DeviceId(array(&context["device"])),
            &SealSecret::from_bytes(&array(&context["secret"])),
        )
        .expect_err(name);
        assert_eq!(refused(error), expected_refusal(case), "{name}: {error}");
    }
}

#[test]
fn seal_vectors() {
    let file = seal_file();
    let opened = |case: &Value| {
        let context = &case["context"];
        open_seal(
            &bytes(&case["bytes"]),
            &header(&file, context["header"].as_str().unwrap()),
            DeviceId(array(&context["device"])),
            &SealSecret::from_bytes(&array(&context["secret"])),
        )
    };
    for (name, case) in cases(&file, "good") {
        let input = &case["in"];
        let header = header(&file, input["header"].as_str().unwrap());
        let key = SendingKey::for_tests(&array(&input["sending_key"]));
        let to = list(&file, input["list"].as_str().unwrap());
        let sealed = seal_key(
            &mut once(bytes(&input["ikm"])),
            &header,
            &key,
            &to,
            DeviceId(array(&input["device"])),
        )
        .unwrap();
        assert_eq!(hex(&sealed), case["bytes"].as_str().unwrap(), "{name}");
        assert_eq!(opened(case).unwrap().key_id(), key.key_id(), "{name}");
    }
    for (name, case) in cases(&file, "bad") {
        let error = opened(case).expect_err(name);
        assert_eq!(refused(error), expected_refusal(case), "{name}: {error}");
    }
}

fn kind(value: &Value) -> SealedKind {
    match value.as_u64().unwrap() {
        1 => SealedKind::Message,
        2 => SealedKind::Reactions,
        other => panic!("unknown kind {other}"),
    }
}

fn open(file: &Value, case: &Value, data: &[u8]) -> Result<Content, ReadError> {
    let context = &case["context"];
    let expected = &context["expected"];
    let author = |name: &str| (!expected[name].is_null()).then(|| UserId(array(&expected[name])));
    let unopened = read_message(
        data,
        &Expected {
            kind: kind(&expected["kind"]),
            chat: ChatId(array(&expected["chat"])),
            message: MessageId(array(&expected["message"])),
            revision: expected["revision"].as_u64().unwrap() as u32,
            row_author: author("row_author"),
            shown_author: author("shown_author"),
        },
    )?;
    let header = header(file, context["header"].as_str().unwrap());
    let key = SendingKey::for_tests(&array(&context["key"]));
    Ok(unopened.open(&header, &key)?.content)
}

fn content(input: &Value) -> Content {
    let text = input["body"].as_str().unwrap().replace(
        "@PAD@",
        &"a".repeat(input["repeat"].as_u64().unwrap() as usize),
    );
    let json: Value = serde_json::from_str(&text).unwrap();
    match kind(&input["kind"]) {
        SealedKind::Message => Content::Message(serde_json::from_value::<Body>(json).unwrap()),
        SealedKind::Reactions => {
            Content::Reactions(serde_json::from_value(json["emoji"].clone()).unwrap())
        }
    }
}

/// What came out, as the vectors write it.
fn as_json(content: &Content) -> Value {
    match content {
        Content::Message(body) => serde_json::to_value(body).unwrap(),
        Content::Reactions(emoji) => serde_json::json!({ "emoji": emoji }),
    }
}

#[test]
fn message_vectors() {
    let file = message_file();
    for (name, case) in cases(&file, "good") {
        let Some(input) = case.get("in") else {
            let read =
                open(&file, case, &bytes(&case["bytes"])).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert_eq!(as_json(&read), case["out"]["content"], "{name}");
            continue;
        };
        let written = content(input);
        let data = seal_message(
            &mut once(bytes(&input["nonce"])),
            &SigningKey::from_seed(&array(&input["writer"])),
            &header(&file, input["header"].as_str().unwrap()),
            &SendingKey::for_tests(&array(&input["sending_key"])),
            MessageId(array(&input["message"])),
            input["revision"].as_u64().unwrap() as u32,
            &written,
        )
        .unwrap_or_else(|e| panic!("{name}: {e}"));
        match case.get("sha256") {
            Some(sha) => assert_eq!(hex(&Sha256::digest(&data)), sha.as_str().unwrap(), "{name}"),
            None => assert_eq!(hex(&data), case["bytes"].as_str().unwrap(), "{name}"),
        }
        let read = open(&file, case, &data).unwrap_or_else(|e| panic!("{name}: {e}"));
        if let Some(expected) = case["out"].get("content") {
            assert_eq!(as_json(&read), *expected, "{name}");
        }
        assert_eq!(read, written, "{name}");
    }
    for (name, case) in cases(&file, "bad") {
        let error = open(&file, case, &bytes(&case["bytes"])).expect_err(name);
        assert_eq!(refused(error), expected_refusal(case), "{name}: {error}");
    }
}

/// The content of a file case: the bytes 0 to 250 over and over.
fn content_of(size: usize) -> Vec<u8> {
    (0..size).map(|i| (i % 251) as u8).collect()
}

fn file_key(hex_key: &Value) -> FileKey {
    let bytes: [u8; 32] = array(hex_key);
    serde_json::from_value(Value::from(base64url(&bytes))).unwrap()
}

fn base64url(bytes: &[u8]) -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::new();
    let (mut value, mut bits) = (0u32, 0);
    for byte in bytes {
        value = (value << 8 | u32::from(*byte)) & 0x3fff;
        bits += 8;
        while bits >= 6 {
            bits -= 6;
            out.push(ALPHABET[(value >> bits) as usize & 63] as char);
        }
    }
    if bits > 0 {
        out.push(ALPHABET[(value << (6 - bits)) as usize & 63] as char);
    }
    out
}

fn context_hash(case: &Value) -> &str {
    case["context"]["hash"].as_str().unwrap()
}

#[test]
fn file_vectors() {
    let file: Value = serde_json::from_str(include_str!("vectors/file.json")).unwrap();
    // The stored bytes of each good case, by its size, made as the vector says.
    let mut stored = std::collections::HashMap::new();
    for (name, case) in cases(&file, "good") {
        let input = &case["in"];
        let size = input["size"].as_u64().unwrap();
        // An encryption run draws the salt and then the file key.
        let mut given = bytes(&input["salt"]);
        given.extend(bytes(&input["key"]));
        let (key, made, hash) = encrypt_file(&mut once(given), &content_of(size as usize));
        assert_eq!(hex(&hash.0), context_hash(case), "{name}");
        assert_eq!(key, file_key(&input["key"]), "{name}");
        assert_eq!(
            hex(&Sha256::digest(&made)),
            case["out"]["sha256"].as_str().unwrap(),
            "{name}"
        );
        assert_eq!(file_len(size), Some(made.len() as u64), "{name}");
        assert_eq!(
            decrypt_file(&key, &hash, size, &made),
            Ok(content_of(size as usize)),
            "{name}"
        );
        stored.insert(size, made);
    }
    assert_eq!(stored.len(), 6);
    for (name, case) in cases(&file, "bad") {
        let context = &case["context"];
        // Bytes of its own, or a good file changed.
        let mut data = match case.get("bytes") {
            Some(given) => bytes(given),
            None => stored[&context["of"].as_u64().unwrap()].clone(),
        };
        for op in context["ops"].as_array().unwrap() {
            let at = || op[1].as_u64().unwrap() as usize;
            match op[0].as_str().unwrap() {
                "cut" => data.truncate(at()),
                "zeros" => data.resize(data.len() + at(), 0),
                "flip" => data[at()] ^= 1,
                "swap" => {
                    let chunk = CHUNK_LEN + 16;
                    let (one, two) = data[16..16 + 2 * chunk].split_at_mut(chunk);
                    one.swap_with_slice(two);
                }
                other => panic!("unknown op {other}"),
            }
        }
        let error = decrypt_file(
            &file_key(&context["key"]),
            &Hash(array(&context["hash"])),
            context["size"].as_u64().unwrap(),
            &data,
        )
        .expect_err(name);
        assert_eq!(refused(error), expected_refusal(case), "{name}: {error}");
    }
}

fn read_record(file: &Value, case: &Value) -> Result<Record, ReadError> {
    let context = &case["context"];
    let previous = context["previous"].as_str().map(|name| {
        let (_, before) = cases(file, "good")
            .find(|(other, _)| *other == name)
            .unwrap();
        read_record(file, before).unwrap()
    });
    let lists: Vec<List> = context["lists"]
        .as_array()
        .unwrap()
        .iter()
        .map(|name| list(file, name.as_str().unwrap()))
        .collect();
    let lists: Vec<&List> = lists.iter().collect();
    Record::read(
        &bytes(&case["bytes"]),
        &RecordContext {
            chat: ChatId(array(&context["chat"])),
            people: [
                UserId(array(&context["people"][0])),
                UserId(array(&context["people"][1])),
            ],
            previous: previous.as_ref(),
            lists: &lists,
        },
    )
}

#[test]
fn record_vectors() {
    let file: Value = serde_json::from_str(include_str!("vectors/record.json")).unwrap();
    for (name, case) in cases(&file, "good") {
        let input = &case["in"];
        let record = read_record(&file, case).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(hex(&record.hash().0), case["out"]["hash"].as_str().unwrap());
        let switch = record.switch(&list(&file, case["out"]["newest"].as_str().unwrap()));
        let switch = switch.map(|s| match s {
            Switch::On => "on",
            Switch::Off => "off",
        });
        assert_eq!(switch, case["out"]["switch"].as_str(), "{name}");

        let change = match record.kind() {
            RecordKind::On => Change::On([0, 1].map(|i| UserId(array(&input["people"][i])))),
            RecordKind::Off => Change::Off,
            // This build writes no other kind.
            RecordKind::Other(_) => continue,
        };
        let previous = case["context"]["previous"].as_str().map(|name| {
            let (_, before) = cases(&file, "good")
                .find(|(other, _)| *other == name)
                .unwrap();
            read_record(&file, before).unwrap()
        });
        let made = write_record(
            &SigningKey::from_seed(&array(&input["writer"])),
            UserId(array(&input["user"])),
            ChatId(array(&input["chat"])),
            previous.as_ref(),
            change,
            &bytes(&input["extension"]),
        )
        .unwrap();
        assert_eq!(made, record.bytes(), "{name}");
    }
    for (name, case) in cases(&file, "bad") {
        let error = read_record(&file, case).expect_err(name);
        assert_eq!(refused(error), expected_refusal(case), "{name}: {error}");
    }
}

/// Chat `i` of a note that is made by rule.
fn note_chat(i: u32) -> semaphore_e2ee::NoteChat {
    let mut chat = [0; 16];
    for part in chat.chunks_mut(4) {
        part.copy_from_slice(&i.to_be_bytes());
    }
    semaphore_e2ee::NoteChat {
        chat: ChatId(chat),
        number: i + 1,
        hash: Hash(Sha256::digest(i.to_be_bytes()).into()),
    }
}

fn handover(input: &Value) -> Handover {
    let hash = |value: &Value| serde_json::from_value::<Hash>(value.clone()).unwrap();
    let mut chats: Vec<_> = input["chats"]
        .as_array()
        .unwrap()
        .iter()
        .map(|chat| semaphore_e2ee::NoteChat {
            chat: serde_json::from_value(chat["chat"].clone()).unwrap(),
            number: chat["number"].as_u64().unwrap() as u32,
            hash: hash(&chat["hash"]),
        })
        .collect();
    chats.extend((0..input["repeat"].as_u64().unwrap() as u32).map(note_chat));
    Handover {
        chats,
        people: serde_json::from_value(input["people"].clone()).unwrap(),
        left_out: input["left_out"].as_u64().unwrap_or(0) as u32,
    }
}

#[test]
fn note_vectors() {
    let file: Value = serde_json::from_str(include_str!("vectors/note.json")).unwrap();
    let read = |case: &Value, data: &[u8]| {
        let context = &case["context"];
        read_note(
            data,
            &NoteContext {
                list: &list(&file, context["lists"][0].as_str().unwrap()),
                user: UserId(array(&context["user"])),
                own: SignKey::new(array(&context["own"])).unwrap(),
                secret: &SealSecret::from_bytes(&array(&context["secret"])),
            },
        )
    };
    for (name, case) in cases(&file, "good") {
        let out = &case["out"];
        let data = match case.get("in") {
            None => bytes(&case["bytes"]),
            Some(input) => {
                let data = write_note(
                    &mut once(bytes(&input["ikm"])),
                    &SigningKey::from_seed(&array(&input["writer"])),
                    &list(&file, input["list"].as_str().unwrap()),
                    DeviceId(array(&input["receiver"])),
                    &handover(input),
                )
                .unwrap();
                match case.get("sha256") {
                    Some(sha) => {
                        assert_eq!(hex(&Sha256::digest(&data)), sha.as_str().unwrap(), "{name}")
                    }
                    None => assert_eq!(hex(&data), case["bytes"].as_str().unwrap(), "{name}"),
                }
                data
            }
        };
        let note = read(case, &data).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(note.chats.len() as u64, out["chats"].as_u64().unwrap());
        assert_eq!(note.people.len() as u64, out["people"].as_u64().unwrap());
        if let Some(expected) = out.get("note") {
            let mut expected = expected.clone();
            expected["repeat"] = 0.into();
            let expected = handover(&expected);
            assert_eq!(note, expected, "{name}");
        }
        if let Some(input) = case.get("in") {
            // What was kept is the start of what was given, in order.
            let given = handover(input);
            assert_eq!(note.chats, given.chats[..note.chats.len()], "{name}");
            assert_eq!(note.people, given.people[..note.people.len()], "{name}");
            let cut = (given.chats.len() - note.chats.len()) as u32;
            assert_eq!(note.left_out, given.left_out.saturating_add(cut), "{name}");
        }
    }
    for (name, case) in cases(&file, "bad") {
        let error = read(case, &bytes(&case["bytes"])).expect_err(name);
        assert_eq!(refused(error), expected_refusal(case), "{name}: {error}");
    }
}

#[test]
fn scan_vectors() {
    let file: Value = serde_json::from_str(include_str!("vectors/scan.json")).unwrap();
    for (name, case) in cases(&file, "good") {
        let note = DeviceNote {
            sign: SignKey::new(array(&case["in"]["sign"])).unwrap(),
            seal: SealKey::new(array(&case["in"]["seal"])).unwrap(),
        };
        let text = case["out"]["text"].as_str().unwrap();
        assert_eq!(hex(&note.to_bytes()), case["bytes"].as_str().unwrap());
        assert_eq!(note.to_text(), text, "{name}");
        assert_eq!(text.len(), 88);
        assert_eq!(DeviceNote::from_text(text), Ok(note), "{name}");
    }
    for (name, case) in cases(&file, "bad") {
        let error = match case.get("text") {
            Some(text) => DeviceNote::from_text(text.as_str().unwrap()),
            None => DeviceNote::read(&bytes(&case["bytes"])),
        }
        .expect_err(name);
        assert_eq!(refused(error), expected_refusal(case), "{name}: {error}");
    }
}

#[test]
fn recovery_vectors() {
    let file: Value = serde_json::from_str(include_str!("vectors/recovery.json")).unwrap();
    for (name, case) in cases(&file, "good") {
        let text = case["text"].as_str().unwrap();
        let key = RecoveryKey::read(text).unwrap_or_else(|e| panic!("{name}: {e}"));
        let out = &case["out"];
        let Some(input) = case.get("in") else {
            let made = RecoveryKey::new(&mut once(bytes(&out["r"])));
            assert_eq!(key.shown(), made.shown(), "{name}");
            continue;
        };
        let made = RecoveryKey::new(&mut once(bytes(&input["r"])));
        assert_eq!(made.shown().as_str(), text, "{name}");
        assert_eq!(key.shown().as_str(), text, "{name}");
        let user = UserId(array(&input["user"]));
        let sign = key.signing_key(user);
        assert_eq!(
            hex(sign.seed().as_slice()),
            out["sign_seed"].as_str().unwrap()
        );
        assert_eq!(hex(sign.public().as_bytes()), out["sign"].as_str().unwrap());
        assert_eq!(hex(&sign.id().0), out["device"].as_str().unwrap());
        let secret = key.seal_secret(user);
        assert_eq!(
            hex(secret.secret().as_slice()),
            out["seal_secret"].as_str().unwrap()
        );
        assert_eq!(
            hex(secret.public().as_bytes()),
            out["seal"].as_str().unwrap()
        );
    }
    for (name, case) in cases(&file, "bad") {
        let error = RecoveryKey::read(case["text"].as_str().unwrap()).expect_err(name);
        assert_eq!(refused(error), expected_refusal(case), "{name}: {error}");
    }
}

#[test]
fn session_vectors() {
    let file: Value = serde_json::from_str(include_str!("vectors/session.json")).unwrap();
    let check = |case: &Value| {
        let context = &case["context"];
        check_session(
            UserId(array(&context["user"])),
            SessionId(array(&context["session"])),
            role(&context["role"]),
            &SignKey::new(array(&context["sign"])).unwrap(),
            &SealKey::new(array(&context["seal"])).unwrap(),
            &bytes(&case["bytes"]),
        )
    };
    for (name, case) in cases(&file, "good") {
        let input = &case["in"];
        let writer = SigningKey::from_seed(&array(&input["writer"]));
        let user = UserId(array(&input["user"]));
        let session: SessionId = serde_json::from_value(input["session"].clone()).unwrap();
        let seal = SealKey::new(array(&input["seal"])).unwrap();
        let role = role(&input["role"]);
        let body = session_body(user, session, role, &writer.public(), &seal);
        assert_eq!(hex(&body), case["out"]["body"].as_str().unwrap(), "{name}");
        let proof = writer.sign_session(user, session, role, &seal);
        assert_eq!(hex(&proof), case["bytes"].as_str().unwrap(), "{name}");
        assert_eq!(check(case), Ok(()), "{name}");
    }
    for (name, case) in cases(&file, "bad") {
        let error = check(case).expect_err(name);
        assert_eq!(refused(error), expected_refusal(case), "{name}: {error}");
    }
}

fn role(value: &Value) -> Role {
    match value.as_u64().unwrap() {
        1 => Role::App,
        2 => Role::Recovery,
        other => panic!("unknown role {other}"),
    }
}

mod rules {
    use super::*;
    use semaphore_e2ee::{FileId, FileRef, Span};

    const ANNA: UserId = UserId([1; 16]);
    const BOB: UserId = UserId([2; 16]);
    const CHAT: ChatId = ChatId([3; 16]);
    const MESSAGE: MessageId = MessageId([0x44; 16]);

    struct Chat {
        anna: SigningKey,
        bob: SigningKey,
        lists: [List; 2],
    }

    impl Chat {
        fn new() -> Self {
            let anna = SigningKey::from_seed(&[11; 32]);
            let bob = SigningKey::from_seed(&[12; 32]);
            let seal = |n| SealSecret::from_bytes(&[n; 32]).public();
            let lists = [
                List::start(ANNA, 1, &anna, &seal(21), &[]).unwrap(),
                List::start(BOB, 1, &bob, &seal(22), &[]).unwrap(),
            ];
            Self { anna, bob, lists }
        }

        fn members(&self) -> [Member; 2] {
            [(ANNA, 0), (BOB, 1)].map(|(user, i)| Member {
                user,
                head: self.lists[i].head(),
            })
        }

        fn key(&self, random: &mut dyn Random, chat: ChatId) -> (SendingKey, Vec<u8>, Header) {
            let (key, made) = Header::create(
                random,
                &self.anna,
                ANNA,
                chat,
                (1, Hash([5; 32])),
                self.members(),
                &[],
            )
            .unwrap();
            let lists = [&self.lists[0], &self.lists[1]];
            let header = Header::read(
                &made,
                &HeaderContext {
                    key_ref: key_ref(&made),
                    chat,
                    people: [ANNA, BOB],
                    me: BOB,
                    lists: &lists,
                },
            )
            .unwrap();
            (key, made, header)
        }

        fn write(
            &self,
            random: &mut dyn Random,
            header: &Header,
            key: &SendingKey,
            content: &Content,
        ) -> Result<Vec<u8>, WriteError> {
            seal_message(random, &self.anna, header, key, MESSAGE, 0, content)
        }
    }

    fn random_id() -> MessageId {
        let mut id = MESSAGE;
        id.0[6] = 0x44;
        id.0[8] = 0x84;
        id
    }

    fn text(text: &str) -> Content {
        Content::Reactions(vec![text.to_owned()])
    }

    fn expected(message: MessageId, kind: SealedKind) -> Expected {
        Expected {
            kind,
            chat: CHAT,
            message,
            revision: 0,
            row_author: Some(ANNA),
            shown_author: None,
        }
    }

    #[test]
    fn every_write_draws_anew() {
        let chat = Chat::new();
        let mut random = counting();
        let (first, _, header) = chat.key(&mut random, CHAT);
        let (second, _, _) = chat.key(&mut random, CHAT);
        assert_ne!(first.key_id(), second.key_id());

        let content = text("x");
        let a = chat.write(&mut random, &header, &first, &content).unwrap();
        let b = chat.write(&mut random, &header, &first, &content).unwrap();
        assert_ne!(a[103..115], b[103..115]);

        let (to, device) = (&chat.lists[1], chat.bob.id());
        let a = seal_key(&mut random, &header, &first, to, device).unwrap();
        let b = seal_key(&mut random, &header, &first, to, device).unwrap();
        assert_ne!(a[1..33], b[1..33]);
    }

    #[test]
    fn a_key_is_sealed_only_to_an_active_device_of_a_member() {
        let chat = Chat::new();
        let mut random = counting();
        let (key, _, header) = chat.key(&mut random, CHAT);
        let mut seal = |list: &List, device: DeviceId| {
            seal_key(&mut random, &header, &key, list, device).map(|_| ())
        };
        assert_eq!(seal(&chat.lists[1], chat.bob.id()), Ok(()));
        // A device that is not on the list it is named with.
        assert_eq!(
            seal(&chat.lists[0], chat.bob.id()),
            Err(WriteError::NotActive)
        );

        let stranger = SigningKey::from_seed(&[14; 32]);
        let public = SealSecret::from_bytes(&[24; 32]).public();
        let theirs = List::start(UserId([9; 16]), 1, &stranger, &public, &[]).unwrap();
        assert_eq!(seal(&theirs, stranger.id()), Err(WriteError::NotAMember));

        let second = SigningKey::from_seed(&[13; 32]);
        let mut list = chat.lists[0].clone();
        let consent = second.consent(ANNA, list.identity(), Role::App, &public);
        let subject = Subject {
            sign: second.public(),
            seal: public,
            role: Role::App,
        };
        list.append_add(&chat.anna, subject, consent, &[]).unwrap();
        assert_eq!(seal(&list, second.id()), Ok(()));
        list.append_remove(&chat.anna, subject, &[]).unwrap();
        assert_eq!(seal(&list, second.id()), Err(WriteError::NotActive));
    }

    #[test]
    fn two_headers_for_one_key() {
        let chat = Chat::new();
        // The same random bytes twice: one key under two headers, as a faulty source would make.
        let (key, _, here) = chat.key(&mut once(vec![9; 32]), CHAT);
        let (_, _, there) = chat.key(&mut once(vec![9; 32]), ChatId([4; 16]));
        assert_eq!(here.key_id(), there.key_id());
        assert_ne!(here.key_ref(), there.key_ref());

        let mut random = counting();
        let device = chat.bob.id();
        let secret = SealSecret::from_bytes(&[22; 32]);
        let sealed = seal_key(&mut random, &here, &key, &chat.lists[1], device).unwrap();
        assert!(open_seal(&sealed, &here, device, &secret).is_ok());
        assert_eq!(
            refused(open_seal(&sealed, &there, device, &secret).unwrap_err()),
            (3, "damaged")
        );

        let data = chat.write(&mut random, &here, &key, &text("x")).unwrap();
        let unopened = read_message(&data, &expected(MESSAGE, SealedKind::Reactions)).unwrap();
        assert!(unopened.open(&here, &key).is_ok());
        assert_eq!(unopened.open(&there, &key).unwrap_err().step, 3);
    }

    fn file_message(mime: usize) -> Content {
        Content::Message(Body {
            spans: Vec::new(),
            reply_to: None,
            files: vec![FileRef {
                id: FileId([7; 16]),
                key: serde_json::from_value::<FileKey>(Value::from("A".repeat(43))).unwrap(),
                hash: Hash([6; 32]),
                name: "n".to_owned(),
                mime: "m".repeat(mime),
                size: 1,
                width: None,
                height: None,
                thumb: None,
            }],
        })
    }

    #[test]
    fn a_message_of_48_892_bytes_and_one_more() {
        let chat = Chat::new();
        let mut random = counting();
        let (key, _, header) = chat.key(&mut random, CHAT);
        let mut write = |mime| {
            seal_message(
                &mut random,
                &chat.anna,
                &header,
                &key,
                random_id(),
                0,
                &file_message(mime),
            )
        };
        // With an empty mime the JSON is this long.
        let empty = serde_json::to_string(&match file_message(0) {
            Content::Message(body) => body,
            Content::Reactions(_) => unreachable!(),
        })
        .unwrap()
        .len()
            + r#""v":1,"#.len();
        let longest = write(48_892 - empty).unwrap();
        assert_eq!(longest.len(), 49_091);
        assert_eq!(write(48_893 - empty), Err(WriteError::TooLong));
    }

    #[test]
    fn what_a_writer_refuses() {
        let chat = Chat::new();
        let mut random = counting();
        let (key, _, header) = chat.key(&mut random, CHAT);
        let (other, _, _) = chat.key(&mut random, CHAT);

        let content = text("x");
        assert_eq!(
            seal_message(&mut random, &chat.bob, &header, &key, MESSAGE, 0, &content),
            Err(WriteError::NotTheWriter)
        );
        assert_eq!(
            chat.write(&mut random, &header, &other, &content),
            Err(WriteError::WrongKey)
        );
        assert_eq!(
            seal_key(&mut random, &header, &other, &chat.lists[1], chat.bob.id()),
            Err(WriteError::WrongKey)
        );
        assert_eq!(
            chat.write(&mut random, &header, &key, &file_message(1)),
            Err(WriteError::MessageId)
        );
        let long = Content::Message(Body {
            spans: vec![Span {
                kind: "PLAINTEXT".to_owned(),
                text: Some("x".repeat(4001)),
                ..Span::default()
            }],
            ..Body::default()
        });
        assert_eq!(
            seal_message(
                &mut random,
                &chat.anna,
                &header,
                &key,
                random_id(),
                0,
                &long
            ),
            Err(WriteError::Limits)
        );

        let mut create = |user, record, members, extension: &[u8]| {
            Header::create(
                &mut random,
                &chat.anna,
                user,
                CHAT,
                (record, Hash([0; 32])),
                members,
                extension,
            )
            .map(|_| ())
        };
        let members = chat.members();
        assert_eq!(create(ANNA, 1, members, &[]), Ok(()));
        assert_eq!(
            create(UserId([9; 16]), 1, members, &[]),
            Err(WriteError::Members)
        );
        assert_eq!(
            create(ANNA, 1, [members[0]; 2], &[]),
            Err(WriteError::Members)
        );
        assert_eq!(create(ANNA, 0, members, &[]), Err(WriteError::RecordNumber));
        assert_eq!(
            create(ANNA, 1, members, &[0; 2049]),
            Err(WriteError::Extension)
        );
    }

    #[test]
    fn a_file_encrypted_twice_differs() {
        let mut random = counting();
        let (one_key, one, one_hash) = encrypt_file(&mut random, b"same");
        let (two_key, two, two_hash) = encrypt_file(&mut random, b"same");
        assert_ne!(one_hash, two_hash);
        assert_ne!(one_key, two_key);
        assert_ne!(one[..16], two[..16]);
        assert_ne!(one[16..], two[16..]);
        // Neither opens as the other.
        assert!(decrypt_file(&one_key, &two_hash, 4, &two).is_err());
    }

    #[test]
    fn a_file_read_chunk_by_chunk() {
        let mut random = counting();
        let (key, salt, mut writer) = FileEncryptor::new(&mut random);
        let full = vec![7; CHUNK_LEN];
        assert_eq!(writer.chunk(&full[1..]), Err(WriteError::Chunk));
        let first = writer.chunk(&full).unwrap();
        let (last, hash) = writer.last(b"end").unwrap();
        let size = CHUNK_LEN as u64 + 3;
        let stored = file_len(size).unwrap();

        let mut reader = FileDecryptor::new(&key, &hash, &salt, size, stored).unwrap();
        assert_eq!(reader.next_len(), Some(CHUNK_LEN + 16));
        assert_eq!(reader.open(&last).unwrap_err().step, 3);
        assert_eq!(reader.open(&first), Ok(full.clone()));
        // Stopping here leaves the file unfinished.
        assert_eq!(reader.next_len(), Some(3 + 16));
        let mut stopped = FileDecryptor::new(&key, &hash, &salt, size, stored).unwrap();
        stopped.open(&first).unwrap();
        assert_eq!(refused(stopped.finish().unwrap_err()), (3, "damaged"));
        // A refused chunk changes nothing.
        let mut wrong = last.clone();
        wrong[0] ^= 1;
        assert_eq!(reader.open(&wrong).unwrap_err().step, 2);
        assert_eq!(reader.open(&last), Ok(b"end".to_vec()));
        assert_eq!(reader.open(&last).unwrap_err().step, 3);
        assert_eq!(reader.finish(), Ok(()));

        // Every chunk opens, but the message names other bytes.
        let other = Hash([0; 32]);
        let mut reader = FileDecryptor::new(&key, &other, &salt, size, stored).unwrap();
        reader.open(&first).unwrap();
        reader.open(&last).unwrap();
        assert_eq!(refused(reader.finish().unwrap_err()), (4, "damaged"));
    }

    #[test]
    fn a_last_chunk_is_empty_only_in_an_empty_file() {
        let mut random = counting();
        let (_, _, mut writer) = FileEncryptor::new(&mut random);
        writer.chunk(&vec![0; CHUNK_LEN]).unwrap();
        assert_eq!(writer.last(&[]), Err(WriteError::Chunk));
        let (_, _, writer) = FileEncryptor::new(&mut random);
        assert_eq!(writer.last(&vec![0; CHUNK_LEN + 1]), Err(WriteError::Chunk));
        assert_eq!(file_len(u64::MAX), None);
    }

    #[test]
    fn an_unknown_record_kind_keeps_the_state() {
        let chat = Chat::new();
        let lists = [&chat.lists[0], &chat.lists[1]];
        let read = |bytes: &[u8], previous: Option<&Record>| {
            Record::read(
                bytes,
                &RecordContext {
                    chat: CHAT,
                    people: [ANNA, BOB],
                    previous,
                    lists: &lists,
                },
            )
        };
        let on = write_record(&chat.anna, ANNA, CHAT, None, Change::On([ANNA, BOB]), &[]).unwrap();
        let on = read(&on, None).unwrap();
        assert_eq!(on.switch(&chat.lists[0]), Some(Switch::On));
        // Kind 4, signed as a later version would.
        let file: Value = serde_json::from_str(include_str!("vectors/record.json")).unwrap();
        let (_, case) = cases(&file, "good")
            .find(|(name, _)| *name == "a timer, not built yet")
            .unwrap();
        let timer = read_record(&file, case).unwrap();
        assert_eq!(timer.kind(), RecordKind::Other(4));
        assert_eq!(timer.switch(&list(&file, "anna")), None);
    }

    #[test]
    fn what_a_record_writer_refuses() {
        let chat = Chat::new();
        let stranger = UserId([9; 16]);
        let on = Change::On([ANNA, BOB]);
        assert_eq!(
            write_record(&chat.anna, stranger, CHAT, None, on, &[]),
            Err(WriteError::Members)
        );
        assert_eq!(
            write_record(&chat.anna, ANNA, CHAT, None, Change::On([ANNA, ANNA]), &[]),
            Err(WriteError::Members)
        );
        assert_eq!(
            write_record(&chat.anna, ANNA, CHAT, None, on, &[0; 2049]),
            Err(WriteError::Extension)
        );
        let first = write_record(&chat.anna, ANNA, CHAT, None, on, &[]).unwrap();
        let first = Record::read(
            &first,
            &RecordContext {
                chat: CHAT,
                people: [ANNA, BOB],
                previous: None,
                lists: &[&chat.lists[0]],
            },
        )
        .unwrap();
        assert_eq!(
            write_record(&chat.anna, ANNA, ChatId([8; 16]), Some(&first), on, &[]),
            Err(WriteError::Chat)
        );
    }

    #[test]
    fn a_note_only_for_a_device_the_writer_added() {
        let chat = Chat::new();
        let mut random = counting();
        // The first device of a list was added by nobody.
        assert_eq!(
            write_note(
                &mut random,
                &chat.anna,
                &chat.lists[0],
                chat.anna.id(),
                &Handover::default()
            ),
            Err(WriteError::NotAdded)
        );

        let second = SigningKey::from_seed(&[13; 32]);
        let seal = SealSecret::from_bytes(&[23; 32]).public();
        let mut list = chat.lists[0].clone();
        let consent = second.consent(ANNA, list.identity(), Role::App, &seal);
        let subject = Subject {
            sign: second.public(),
            seal,
            role: Role::App,
        };
        list.append_add(&chat.anna, subject, consent, &[]).unwrap();
        let mut write = |signer| {
            write_note(
                &mut random,
                signer,
                &list,
                second.id(),
                &Handover::default(),
            )
            .map(|_| ())
        };
        assert_eq!(write(&chat.anna), Ok(()));
        // A device that did not add this one would write a note the receiver refuses.
        assert_eq!(write(&second), Err(WriteError::NotAdded));
    }

    #[test]
    fn nothing_secret_or_written_by_a_person_is_printed() {
        let secret = [0xAB; 32];
        assert_eq!(
            format!("{:?}", SigningKey::from_seed(&secret)),
            "SigningKey(..)"
        );
        assert_eq!(
            format!("{:?}", SendingKey::for_tests(&secret)),
            "SendingKey(..)"
        );
        assert_eq!(
            format!("{:?}", SealSecret::from_bytes(&secret)),
            "SealSecret(..)"
        );
        let mut random = counting();
        assert_eq!(
            format!("{:?}", RecoveryKey::new(&mut random)),
            "RecoveryKey(..)"
        );
        let (_, _, writer) = FileEncryptor::new(&mut random);
        assert_eq!(format!("{writer:?}"), "FileEncryptor(..)");
        let content = Content::Message(Body {
            spans: vec![Span {
                kind: "PLAINTEXT".to_owned(),
                text: Some("swordfish".to_owned()),
                ..Span::default()
            }],
            ..Body::default()
        });
        let Content::Message(body) = &content else {
            unreachable!()
        };
        let Content::Message(files) = file_message(1) else {
            unreachable!()
        };
        let printed = format!(
            "{content:?} {body:?} {:?} {:?} {:?}",
            body.spans, files.files, files.files[0].key
        );
        assert_eq!(
            printed,
            "Message(..) Body(..) [Span(..)] [FileRef(..)] FileKey(..)"
        );
    }
}
