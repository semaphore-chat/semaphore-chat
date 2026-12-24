//! Words and formats both native apps show, so that they can't differ.

/// An invite that reached its maximum number of uses.
pub const USED_UP: &str = "Used up";

/// For a failure whose own words may not be shown, where the screen has no line of its own.
pub const SERVER_ERROR: &str = "The server answered with an error. Try again in a moment.";

/// The speeds the players offer, as recorded first being 1.0.
pub const PLAYBACK_SPEEDS: [f32; 5] = [0.5, 1., 1.25, 1.5, 2.];

/// "1x", "1.25x".
pub fn speed_label(speed: f32) -> String {
    format!("{speed}x")
}

/// The warning that this account was signed in to on another device (a browser approval, by a
/// desktop or Android app), from `ip_address` if the server knows it.
pub fn new_sign_in(ip_address: Option<&str>) -> String {
    let from = ip_address
        .map(|ip| format!(" from {ip}"))
        .unwrap_or_default();
    format!(
        "Your account was signed in to on another device{from}. If this wasn't you, change your password."
    )
}

/// Who removed a message and why, from the removing user's shown name and the reason: only
/// moderators are sent those. `None` when neither is known.
pub fn removed_line(by: Option<&str>, reason: Option<&str>) -> Option<String> {
    match (by, reason.filter(|reason| !reason.is_empty())) {
        (None, None) => None,
        (Some(by), None) => Some(format!("Removed by {by}")),
        (None, Some(reason)) => Some(format!("Removed: {reason}")),
        (Some(by), Some(reason)) => Some(format!("Removed by {by}: {reason}")),
    }
}

/// The line for a failed call that never reached the server, by its client code.
pub fn connection_problem(code: &str) -> Option<&'static str> {
    use crate::auth_forms::{SignInProblem, sign_in_problem_text};
    use crate::backend::client_codes::{CLIENT_TLS, CLIENT_UNREACHABLE};
    let problem = match code {
        CLIENT_UNREACHABLE => SignInProblem::Unreachable,
        CLIENT_TLS => SignInProblem::Tls,
        _ => return None,
    };
    Some(sign_in_problem_text(problem))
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
    fn a_new_sign_in_names_the_address_only_when_known() {
        assert_eq!(
            new_sign_in(Some("203.0.113.7")),
            "Your account was signed in to on another device from 203.0.113.7. If this wasn't you, change your password."
        );
        assert_eq!(
            new_sign_in(None),
            "Your account was signed in to on another device. If this wasn't you, change your password."
        );
    }

    #[test]
    fn a_removed_message_says_what_is_known() {
        assert_eq!(removed_line(None, None), None);
        assert_eq!(removed_line(None, Some("")), None);
        assert_eq!(
            removed_line(Some("Ada"), Some("")).as_deref(),
            Some("Removed by Ada")
        );
        assert_eq!(
            removed_line(None, Some("spam")).as_deref(),
            Some("Removed: spam")
        );
        assert_eq!(
            removed_line(Some("Ada"), Some("spam")).as_deref(),
            Some("Removed by Ada: spam")
        );
    }

    #[test]
    fn speeds_are_labelled_without_trailing_zeros() {
        assert_eq!(
            PLAYBACK_SPEEDS.map(speed_label),
            ["0.5x", "1x", "1.25x", "1.5x", "2x"]
        );
    }

    #[test]
    fn counts_go_compact_from_a_million() {
        assert_eq!(count_label(999_999), "999,999");
        assert_eq!(count_label(1_000_000), "1M");
        assert_eq!(count_label(1_250_000), "1.3M");
        assert_eq!(count_label(999_950_000), "1B");
    }
}
