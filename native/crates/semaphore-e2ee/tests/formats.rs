//! The formats after the lists (2.3 on), held to the files in `vectors/`, which
//! `vectors/formats.py` makes without the crate. Every good case that says what went in must come
//! out as the same bytes; every refused one at the same reader step with the same outcome.

use semaphore_e2ee::{
    Body, ChatId, Content, DeviceId, Expected, Hash, Head, Header, HeaderContext, List, Member,
    MessageId, Outcome, Random, ReadError, Role, SealSecret, SealedKind, SendingKey, SignKey,
    SigningKey, Subject, UserId, key_ref, open_seal, read_message, seal_key, seal_message,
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
        let key = SendingKey::new(&array(&input["sending_key"]));
        let to = Subject {
            sign: SignKey::new(array(&input["sign"])).unwrap(),
            seal: SealSecret::from_bytes(&array(&input["secret"])).public(),
            role: Role::App,
        };
        let sealed = seal_key(&mut once(bytes(&input["ikm"])), &header, &key, &to).unwrap();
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
    let key = SendingKey::new(&array(&context["key"]));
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

#[test]
fn message_vectors() {
    let file = message_file();
    for (name, case) in cases(&file, "good") {
        let Some(input) = case.get("in") else {
            let read = open(&file, case, &bytes(&case["bytes"])).unwrap_or_else(|e| {
                panic!("{name}: {e}");
            });
            let Content::Message(body) = read else {
                panic!("{name}: not a message");
            };
            if let Some(names) = case["out"].get("names") {
                let read: Vec<&str> = body.files.iter().map(|f| f.name.as_str()).collect();
                assert_eq!(serde_json::json!(read), *names, "{name}");
            }
            continue;
        };
        let written = content(input);
        let data = seal_message(
            &mut once(bytes(&input["nonce"])),
            &SigningKey::from_seed(&array(&input["writer"])),
            &header(&file, input["header"].as_str().unwrap()),
            &SendingKey::new(&array(&input["sending_key"])),
            MessageId(array(&input["message"])),
            input["revision"].as_u64().unwrap() as u32,
            &written,
        )
        .unwrap_or_else(|e| panic!("{name}: {e}"));
        match case.get("sha256") {
            Some(sha) => assert_eq!(hex(&Sha256::digest(&data)), sha.as_str().unwrap(), "{name}"),
            None => assert_eq!(hex(&data), case["bytes"].as_str().unwrap(), "{name}"),
        }
        assert_eq!(open(&file, case, &data), Ok(written), "{name}");
    }
    for (name, case) in cases(&file, "bad") {
        let error = open(&file, case, &bytes(&case["bytes"])).expect_err(name);
        assert_eq!(refused(error), expected_refusal(case), "{name}: {error}");
    }
}

mod rules {
    use super::*;
    use semaphore_e2ee::{FileId, FileKey, FileRef, Span, WriteError};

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

        let to = chat.lists[1].active()[0];
        let a = seal_key(&mut random, &header, &first, &to).unwrap();
        let b = seal_key(&mut random, &header, &first, &to).unwrap();
        assert_ne!(a[1..33], b[1..33]);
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
        let sealed = seal_key(&mut random, &here, &key, &chat.lists[1].active()[0]).unwrap();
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
            seal_key(&mut random, &header, &other, &chat.lists[1].active()[0]),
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
    fn nothing_secret_or_written_by_a_person_is_printed() {
        let secret = [0xAB; 32];
        assert_eq!(
            format!("{:?}", SigningKey::from_seed(&secret)),
            "SigningKey(..)"
        );
        assert_eq!(format!("{:?}", SendingKey::new(&secret)), "SendingKey(..)");
        assert_eq!(
            format!("{:?}", SealSecret::from_bytes(&secret)),
            "SealSecret(..)"
        );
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
