//! Words and formats both native apps show, so that they can't differ.

use crate::model::ErrorView;

/// An invite that reached its maximum number of uses.
pub const USED_UP: &str = "Used up";

/// The code, status and message of a failed backend call, as `BackendError` prints it
/// (`FORBIDDEN (403): Missing permission`); `None` for any other text.
fn backend_parts(text: &str) -> Option<(&str, u16, &str)> {
    let (code, rest) = text.split_once(" (")?;
    if code.is_empty() || !code.bytes().all(|b| b.is_ascii_uppercase() || b == b'_') {
        return None;
    }
    let (status, message) = rest.split_once("): ")?;
    Some((code, status.parse().ok()?, message))
}

/// What of a `CoreError::Failed` message may be shown to the user, as the web's
/// `serverErrorMessage`: the server's sentence for a refusal (a 4xx other than 401 and 429), and
/// core's or the engine's own words as they are. `None` (show the caller's own line) for anything
/// else the server or the HTTP client said.
pub fn shown_failure(text: &str) -> Option<&str> {
    let words = match backend_parts(text) {
        Some((_, status, words)) => {
            ((400..500).contains(&status) && !matches!(status, 401 | 429)).then_some(words)?
        }
        None => text,
    };
    (!words.trim().is_empty()).then_some(words)
}

/// A failed read's `ErrorView`, with a flattened backend failure taken apart again: the server's
/// code, and its words without the code and status. A 500's words say nothing, so they're left out
/// for the caller's own line. Anything else is as it was.
pub fn explained(view: ErrorView) -> ErrorView {
    let Some((code, status, words)) = backend_parts(&view.message) else {
        return view;
    };
    ErrorView {
        code: code.into(),
        message: if status == 500 {
            String::new()
        } else {
            words.into()
        },
        ..view
    }
}

/// `n.toLocaleString()` in English: thousands separated by commas.
pub fn grouped(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// A tile's number: grouped below a million, from there compact with at most one decimal ("1M",
/// "1.2M"), as the web's `Intl.NumberFormat(.., { notation: "compact", maximumFractionDigits: 1 })`.
pub fn count_label(n: u64) -> String {
    const UNITS: [(f64, &str); 3] = [(1e6, "M"), (1e9, "B"), (1e12, "T")];
    if n < 1_000_000 {
        return grouped(n);
    }
    let value = n as f64;
    let mut unit = 0;
    while unit + 1 < UNITS.len() && value >= UNITS[unit + 1].0 {
        unit += 1;
    }
    let mut scaled = (value / UNITS[unit].0 * 10.).round() / 10.;
    // 999.95M rounds to 1000M: Intl moves it up a unit.
    if scaled >= 1000. && unit + 1 < UNITS.len() {
        unit += 1;
        scaled = (value / UNITS[unit].0 * 10.).round() / 10.;
    }
    format!("{scaled}{}", UNITS[unit].1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failure_shows_only_words_meant_for_the_user() {
        assert_eq!(
            shown_failure("FORBIDDEN (403): Missing permission"),
            Some("Missing permission")
        );
        assert_eq!(shown_failure("the room refused"), Some("the room refused"));
        assert_eq!(
            shown_failure("Couldn't open (again)"),
            Some("Couldn't open (again)")
        );
        for raw in [
            "INTERNAL_SERVER_ERROR (500): boom",
            "UNAUTHORIZED (401): Unauthorized",
            "TOO_MANY_REQUESTS (429): slow down",
            "CLIENT_UNREACHABLE (0): error sending request",
            "NOT_FOUND (404): ",
            "  ",
        ] {
            assert_eq!(shown_failure(raw), None, "{raw}");
        }
    }

    #[test]
    fn a_failed_reads_view_loses_its_prefix() {
        let view = |message: &str| ErrorView {
            code: "FAILED".into(),
            message: message.into(),
            retryable: true,
            retry_after_ms: None,
        };
        let shown = |message: &str| {
            let out = explained(view(message));
            (out.code, out.message)
        };
        let of = |code: &str, message: &str| (code.to_owned(), message.to_owned());
        assert_eq!(
            shown("INTERNAL_SERVER_ERROR (500): Internal server error"),
            of("INTERNAL_SERVER_ERROR", "")
        );
        assert_eq!(
            shown("SERVICE_UNAVAILABLE (503): GIF search is not configured"),
            of("SERVICE_UNAVAILABLE", "GIF search is not configured")
        );
        assert_eq!(shown("the room refused"), of("FAILED", "the room refused"));
    }

    #[test]
    fn counts_go_compact_from_a_million() {
        assert_eq!(count_label(999_999), "999,999");
        assert_eq!(count_label(1_000_000), "1M");
        assert_eq!(count_label(1_250_000), "1.3M");
        assert_eq!(count_label(999_950_000), "1B");
    }
}
