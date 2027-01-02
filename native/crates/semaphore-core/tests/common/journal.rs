//! One ordered record of the calls that leave core, for `tests/dm_calls.rs`. Nothing is kept
//! unless a test has called [`start`], so the fakes' other users are not touched.
//!
//! Each test runs core on its own thread (`#[tokio::test]`), so the record is the thread's.

use serde_json::{Value, json};
use std::cell::{Cell, RefCell};

thread_local! {
    static LINES: RefCell<Option<Vec<String>>> = const { RefCell::new(None) };
    static QUIET: Cell<bool> = const { Cell::new(false) };
}

pub fn start() {
    LINES.with_borrow_mut(|lines| *lines = Some(Vec::new()));
    QUIET.set(false);
}

/// The record so far, one call per line, and stops recording.
pub fn finish() -> Vec<String> {
    LINES.with_borrow_mut(|lines| lines.take().unwrap_or_default())
}

/// Nothing is recorded while set: for what a test does to get ready.
pub fn set_quiet(quiet: bool) {
    QUIET.set(quiet);
}

fn push(line: impl FnOnce() -> String) {
    if !QUIET.get() {
        LINES.with_borrow_mut(|lines| {
            if let Some(lines) = lines {
                lines.push(line());
            }
        });
    }
}

/// What the test did next, so that a call is seen against what asked for it.
pub fn step(label: &str) {
    push(|| json!({ "step": label }).to_string());
}

/// One call. `body` is the JSON exactly as it serializes, put into the line as it is, so that
/// field order is compared too. An argument that is a JSON object is put in the same way.
pub fn record(call: &str, args: &[&str], body: Option<String>) {
    push(|| {
        let mut line = format!("{{\"call\":{}", Value::from(call));
        if !args.is_empty() {
            let args: Vec<String> = args
                .iter()
                .map(|arg| {
                    let object = arg.starts_with('{') && serde_json::from_str::<Value>(arg).is_ok();
                    if object {
                        (*arg).to_owned()
                    } else {
                        Value::from(*arg).to_string()
                    }
                })
                .collect();
            line.push_str(&format!(",\"args\":[{}]", args.join(",")));
        }
        if let Some(body) = body {
            line.push_str(&format!(",\"body\":{body}"));
        }
        line.push('}');
        line
    });
}

/// [`record`] of a body that is a struct: its fields in the order they serialize.
pub fn body(value: &impl serde::Serialize) -> Option<String> {
    Some(serde_json::to_string(value).expect("a body serializes"))
}

/// [`record`] of a body that is a [`Value`], with its keys sorted. Their order depends on the
/// build (a workspace build turns on `serde_json`'s `preserve_order`, core alone does not) and
/// means nothing to a server.
pub fn sorted(value: &Value) -> Option<String> {
    Some(match value {
        Value::Object(object) => {
            let mut keys: Vec<&String> = object.keys().collect();
            keys.sort();
            let fields: Vec<String> = keys
                .into_iter()
                .map(|key| {
                    let field = sorted(&object[key]).expect("always some");
                    format!("{}:{field}", Value::from(key.as_str()))
                })
                .collect();
            format!("{{{}}}", fields.join(","))
        }
        Value::Array(items) => {
            let items: Vec<String> = items
                .iter()
                .map(|item| sorted(item).expect("always some"))
                .collect();
            format!("[{}]", items.join(","))
        }
        other => other.to_string(),
    })
}
