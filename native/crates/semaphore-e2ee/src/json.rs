//! The JSON of a message or a note, judged the same way by every reader.
//!
//! The body is an object. A number counts by its value: `1.0` and `1e0` are 1, `-0` is 0. A lone
//! surrogate, a number that is not finite, a byte order mark and more than [`MAX_DEPTH`] arrays
//! and objects inside one another are refused, anywhere in the text: also in a field nobody knows,
//! and in one that a later field of the same name replaces. Of a field given twice the last counts.

use serde_json::{Number, Value};

const MAX_DEPTH: usize = 32;
/// The largest whole number every JSON reader holds exactly.
pub(crate) const MAX_WHOLE: u64 = (1 << 53) - 1;

/// The object a body holds, or `None` if it is damaged. The parser itself refuses a lone
/// surrogate, a number that is not finite and a byte order mark.
pub(crate) fn object(text: &[u8]) -> Option<Value> {
    if too_deep(text) {
        return None;
    }
    let mut value: Value = serde_json::from_slice(text).ok()?;
    if !value.is_object() {
        return None;
    }
    by_value(&mut value);
    Some(value)
}

fn too_deep(text: &[u8]) -> bool {
    let (mut level, mut inside, mut escaped) = (0usize, false, false);
    for &byte in text {
        if inside {
            match byte {
                _ if escaped => escaped = false,
                b'\\' => escaped = true,
                b'"' => inside = false,
                _ => {}
            }
            continue;
        }
        match byte {
            b'"' => inside = true,
            b'[' | b'{' => {
                level += 1;
                if level > MAX_DEPTH {
                    return true;
                }
            }
            b']' | b'}' => level = level.saturating_sub(1),
            _ => {}
        }
    }
    false
}

/// Write every whole number as one, however the text wrote it.
fn by_value(value: &mut Value) {
    match value {
        Value::Number(number) if number.is_f64() => {
            if let Some(real) = number.as_f64()
                && real.fract() == 0.0
                && real.abs() <= MAX_WHOLE as f64
            {
                *number = Number::from(real as i64);
            }
        }
        Value::Array(all) => all.iter_mut().for_each(by_value),
        Value::Object(all) => all.values_mut().for_each(by_value),
        _ => {}
    }
}
