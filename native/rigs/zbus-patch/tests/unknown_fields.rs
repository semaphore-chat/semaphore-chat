//! Two fixes, each tested for both majors in the lock: zbus 5 and zvariant 5 as released, zbus 4 and
//! zvariant 4 as patched in `third_party/vendor`. The `v4` tests fail without the patches.
//!
//! - RUSTSEC-2026-0724: a header field with a code zbus didn't know cut the connection off. The peer
//!   is our own end of a socket pair, never a bus.
//! - RUSTSEC-2026-0741: a structure with too few fields for its tuple panicked.
#![cfg(target_os = "linux")]

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::sync::mpsc;
use std::time::Duration;

use futures_util::StreamExt;
use zbus::zvariant::{self, ObjectPath, Signature, Value};

const METHOD_RETURN: u8 = 2;
const ERROR: u8 = 3;
const SIGNAL: u8 = 4;

/// A little-endian message as it goes over the wire.
fn message(kind: u8, serial: u32, fields: &[(u8, Value<'_>)], body: Option<&str>) -> Vec<u8> {
    let body = body.map_or_else(Vec::new, |text| {
        let mut body = u32::try_from(text.len()).unwrap().to_le_bytes().to_vec();
        body.extend(text.as_bytes());
        body.push(0);
        body
    });
    let ctxt = zvariant::serialized::Context::new_dbus(zvariant::LE, 0);
    let length = u32::try_from(body.len()).unwrap();
    let header = (b'l', kind, 0u8, 1u8, length, serial, fields);
    let mut bytes = zvariant::to_bytes(ctxt, &header).unwrap().bytes().to_vec();
    bytes.resize(bytes.len().next_multiple_of(8), 0);
    bytes.extend(body);
    bytes
}

/// A signal with `extra` among its fields.
fn signal(serial: u32, extra: Vec<(u8, Value<'static>)>) -> Vec<u8> {
    let mut fields = vec![(1, Value::from(ObjectPath::try_from("/a/b").unwrap()))];
    fields.extend(extra);
    fields.extend([
        (2, Value::from("a.b.Iface")),
        (3, Value::from("Changed")),
        (7, Value::from(":1.7")),
        (8, Value::from(Signature::try_from("s").unwrap())),
    ]);
    message(SIGNAL, serial, &fields, Some("hello"))
}

/// Fields with codes D-Bus doesn't define, of types that no known field has.
fn unknown_fields() -> Vec<(u8, Value<'static>)> {
    let structure = (vec![7i64], Vec::<i64>::new(), 7u8, "x", 7i16);
    vec![
        (10, Value::from(structure)),
        (0x80, Value::Value(Box::new(Value::from(7u32)))),
        (
            0xff,
            Value::from(std::collections::HashMap::from([("Answer", 42u32)])),
        ),
        (10, Value::from(vec![1u8, 2, 3])),
    ]
}

fn replies() -> [Vec<u8>; 2] {
    let reply = [
        (5, Value::from(3u32)),
        (6, Value::from(":1.2")),
        (7, Value::from(":1.7")),
        (8, Value::from(Signature::try_from("s").unwrap())),
    ];
    let mut error = vec![(4, Value::from("a.b.Error.No"))];
    error.extend(reply.iter().map(|(c, v)| (*c, v.try_clone().unwrap())));
    [
        message(METHOD_RETURN, 3, &reply, Some("done")),
        message(ERROR, 4, &error, Some("no")),
    ]
}

/// The server's side: the SASL handshake, then `messages` once the client is listening. The socket
/// stays open until the sender of `listening` is dropped.
fn serve(socket: UnixStream, listening: mpsc::Receiver<()>, messages: Vec<Vec<u8>>) {
    std::thread::spawn(move || {
        let mut writer = socket.try_clone().unwrap();
        let mut reader = BufReader::new(socket);
        loop {
            let mut line = Vec::new();
            reader.read_until(b'\n', &mut line).unwrap();
            let line = String::from_utf8_lossy(&line);
            let line = line.trim_start_matches('\0').trim_end();
            if line.starts_with("AUTH") {
                writer
                    .write_all(b"OK 0123456789abcdef0123456789abcdef\r\n")
                    .unwrap();
            } else if line == "NEGOTIATE_UNIX_FD" {
                writer.write_all(b"AGREE_UNIX_FD\r\n").unwrap();
            } else if line == "BEGIN" {
                break;
            } else {
                panic!("unexpected handshake line {line:?}");
            }
        }
        listening.recv().unwrap();
        for message in messages {
            writer.write_all(&message).unwrap();
        }
        let _ = listening.recv();
    });
}

/// Runs `test` with a limit, so that a connection that never delivers fails rather than hangs.
fn within_limit(test: impl FnOnce() + Send + 'static) {
    let (done, finished) = mpsc::channel();
    let thread = std::thread::spawn(move || {
        test();
        done.send(()).unwrap();
    });
    if finished.recv_timeout(Duration::from_secs(20)) == Err(mpsc::RecvTimeoutError::Timeout) {
        panic!("no answer within 20 s");
    }
    if let Err(panic) = thread.join() {
        std::panic::resume_unwind(panic);
    }
}

/// The same tests for each zbus major.
macro_rules! suite {
    ($name:ident, $zbus:ident, $builder:expr, $block_on:expr) => {
        mod $name {
            use super::*;
            use $zbus::{MessageStream, message::Message};

            /// What the connection delivers of `messages`, up to `count`, or its first error.
            fn receive(messages: Vec<Vec<u8>>, count: usize) -> Vec<$zbus::Result<Message>> {
                let (client, server) = UnixStream::pair().unwrap();
                let (listening, wait) = mpsc::channel();
                serve(server, wait, messages);
                $block_on(async move {
                    let connection = $builder(client).p2p().build().await.unwrap();
                    let mut stream = MessageStream::from(&connection);
                    listening.send(()).unwrap();
                    let mut received = Vec::new();
                    while received.len() < count {
                        let Some(next) = stream.next().await else {
                            break;
                        };
                        let failed = next.is_err();
                        received.push(next);
                        if failed {
                            break;
                        }
                    }
                    received
                })
            }

            fn check_signal(message: &Message) {
                let header = message.header();
                assert_eq!(header.path().unwrap().as_str(), "/a/b");
                assert_eq!(header.interface().unwrap().as_str(), "a.b.Iface");
                assert_eq!(header.member().unwrap().as_str(), "Changed");
                assert_eq!(header.sender().unwrap().as_str(), ":1.7");
                assert_eq!(message.body().deserialize::<&str>().unwrap(), "hello");
            }

            #[test]
            fn an_unknown_field_is_skipped_and_the_next_message_arrives() {
                within_limit(|| {
                    let received =
                        receive(vec![signal(1, unknown_fields()), signal(2, Vec::new())], 2);
                    let messages: Vec<_> = received.into_iter().map(Result::unwrap).collect();
                    assert_eq!(messages.len(), 2);
                    messages.iter().for_each(check_signal);
                    assert_eq!(messages[1].primary_header().serial_num().get(), 2);
                });
            }

            #[test]
            fn known_fields_are_read_as_before() {
                within_limit(|| {
                    let received = receive(replies().to_vec(), 2);
                    let messages: Vec<_> = received.into_iter().map(Result::unwrap).collect();
                    assert_eq!(messages.len(), 2);
                    for message in &messages {
                        let header = message.header();
                        assert_eq!(header.reply_serial().unwrap().get(), 3);
                        assert_eq!(header.destination().unwrap().as_str(), ":1.2");
                        assert_eq!(header.sender().unwrap().as_str(), ":1.7");
                        assert!(header.path().is_none() && header.member().is_none());
                    }
                    assert_eq!(messages[0].body().deserialize::<&str>().unwrap(), "done");
                    let error = messages[1].header();
                    assert_eq!(error.error_name().unwrap().as_str(), "a.b.Error.No");
                });
            }

            /// RUSTSEC-2026-0741: a peer decides how many fields a structure has, and converting
            /// one with too few to a tuple panicked.
            #[test]
            fn a_structure_with_too_few_fields_is_an_error() {
                use $zbus::zvariant::{Error, OwnedValue, Structure, Value};
                let one = || Structure::from((7u32,));
                let short = <(u32, u32)>::try_from(one());
                assert_eq!(short, Err(Error::IncorrectType));
                let short = <(u32, u32)>::try_from(Value::from(one()));
                assert_eq!(short, Err(Error::IncorrectType));
                let owned = OwnedValue::try_from(Value::from(one())).unwrap();
                assert_eq!(<(u32, u32)>::try_from(owned), Err(Error::IncorrectType));
                assert_eq!(<(u32,)>::try_from(one()), Ok((7,)));
            }

            #[test]
            fn field_code_0_is_still_an_error() {
                within_limit(|| {
                    let zero = signal(1, vec![(0, Value::from(7u32))]);
                    let received = receive(vec![zero], 1);
                    assert!(matches!(received.first(), Some(Err(_))), "{received:?}");
                });
            }
        }
    };
}

suite!(
    v5,
    zbus,
    zbus::connection::Builder::async_io_unix_stream,
    zbus::block_on
);
suite!(
    v4,
    zbus4,
    |socket: UnixStream| {
        socket.set_nonblocking(true).unwrap();
        zbus4::connection::Builder::unix_stream(tokio::net::UnixStream::from_std(socket).unwrap())
    },
    |future| {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(future)
    }
);
