//! Reading the code a signed-in device shows ([`crate::commands::device_link`]): the text of its
//! QR code, a link another app opened, or the eight letters typed by hand. Only this app's own
//! format is accepted. Everything read here is a secret: never log an input, and no error holds
//! one.

use crate::links::{ServerScheme, canonical_server_url, split_server_input};
use crate::pkce::Secret;

/// The typed code's letters: no vowels, so it spells nothing (the server's `USER_CODE_ALPHABET`).
const ALPHABET: &str = "BCDFGHJKLMNPQRSTVWXZ";
const LETTERS: usize = 8;
/// The longest text read as a link.
const MAX_LINK_BYTES: usize = 2048;
/// The version of the link this app reads.
const VERSION: u32 = 1;
/// The link the sign-in page opens the Android app with: `?server=<address>&v=1&s=<secret>`.
const APP_LINK: &str = "app.semaphorechat.android://link?";

/// A server and the one-time secret its code holds.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct LinkCode {
    /// Canonical: scheme, host and port.
    pub server_url: String,
    pub secret: Secret,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum LinkCodeError {
    NotOurs,
    /// Ours, with a higher version than this app reads.
    NeedsNewerApp,
}

/// The text of a QR code: `https://<server>/#/link?v=1&s=<43 characters>`. Unknown parameters are
/// ignored.
pub(crate) fn read_web_link(text: &str) -> Result<LinkCode, LinkCodeError> {
    let text = bounded(text)?;
    let (address, fragment) = text.split_once('#').ok_or(LinkCodeError::NotOurs)?;
    let query = fragment
        .strip_prefix("/link?")
        .ok_or(LinkCodeError::NotOurs)?;
    let server_url = server(address)?;
    read_query(server_url, query)
}

/// A link another app (the browser) opened this one with: [`APP_LINK`], or the web address of the
/// code itself.
pub(crate) fn read_opened_link(text: &str) -> Result<LinkCode, LinkCodeError> {
    let text = bounded(text)?;
    let Some(head) = text.get(..APP_LINK.len()) else {
        return read_web_link(text);
    };
    if !head.eq_ignore_ascii_case(APP_LINK) {
        return read_web_link(text);
    }
    let url = url::Url::parse(text).map_err(|_| LinkCodeError::NotOurs)?;
    if url.fragment().is_some() {
        return Err(LinkCodeError::NotOurs);
    }
    let mut address = None;
    for (name, value) in url.query_pairs() {
        if name == "server" && address.replace(value.into_owned()).is_some() {
            return Err(LinkCodeError::NotOurs);
        }
    }
    let server_url = server(&address.ok_or(LinkCodeError::NotOurs)?)?;
    read_query(server_url, url.query().unwrap_or_default())
}

fn bounded(text: &str) -> Result<&str, LinkCodeError> {
    let text = text.trim();
    if text.len() > MAX_LINK_BYTES || text.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err(LinkCodeError::NotOurs);
    }
    Ok(text)
}

/// The server's address: `http` or `https` with a host and maybe a port, and nothing else.
fn server(address: &str) -> Result<String, LinkCodeError> {
    let lower = address.to_ascii_lowercase();
    if !(lower.starts_with("https://") || lower.starts_with("http://")) {
        return Err(LinkCodeError::NotOurs);
    }
    // A backslash reads as a slash to a URL parser: a different host than it looks like.
    if address.contains('\\') {
        return Err(LinkCodeError::NotOurs);
    }
    canonical_server_url(&split_server_input(address, ServerScheme::Https))
        .map_err(|_| LinkCodeError::NotOurs)
}

/// `v` and `s` of a link's query, each once.
fn read_query(server_url: String, query: &str) -> Result<LinkCode, LinkCodeError> {
    let mut version = None;
    let mut secret = None;
    let mut twice = false;
    for pair in query.split('&') {
        let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
        match name {
            "v" => twice |= version.replace(value).is_some(),
            "s" => twice |= secret.replace(value).is_some(),
            _ => {}
        }
    }
    if twice {
        return Err(LinkCodeError::NotOurs);
    }
    let version: u32 = version
        .and_then(|version| version.parse().ok())
        .ok_or(LinkCodeError::NotOurs)?;
    // Before the secret: a later version may write it another way.
    if version > VERSION {
        return Err(LinkCodeError::NeedsNewerApp);
    }
    match secret {
        Some(secret) if version == VERSION && secret_shaped(secret) => Ok(LinkCode {
            server_url,
            secret: Secret::from(secret.to_owned()),
        }),
        _ => Err(LinkCodeError::NotOurs),
    }
}

fn secret_shaped(secret: &str) -> bool {
    secret.len() == 43
        && secret
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
}

/// Spaces and dashes of any kind, which a keyboard may put in by itself.
fn separator(c: char) -> bool {
    c.is_whitespace() || matches!(c, '-' | '\u{2010}'..='\u{2015}' | '\u{2212}')
}

/// The typed letters as the server takes them (upper case, no dash), or `None` when they are not
/// a code. ASCII only: a letter that merely looks like one of ours is not one.
pub(crate) fn read_typed_code(typed: &str) -> Option<Secret> {
    let mut letters = String::with_capacity(LETTERS);
    for c in typed.chars().filter(|c| !separator(*c)) {
        let c = c.to_ascii_uppercase();
        if letters.len() == LETTERS || !ALPHABET.contains(c) {
            return None;
        }
        letters.push(c);
    }
    (letters.len() == LETTERS).then(|| Secret::from(letters))
}

/// What the typing field shows for `input`: the code's letters only, upper case, with the dash
/// after the fourth once there is a fifth. A code with other text around it (a paste) is taken out
/// of it; a longer text with no code, or more than one, shows nothing rather than letters picked
/// from its words.
pub fn format_typed_code(input: &str) -> String {
    let letters = match codes_in(input).as_slice() {
        [code] => code.clone(),
        // One more than a code is typing on past a full field.
        _ if input.chars().filter(|c| !separator(*c)).count() > LETTERS + 1 => String::new(),
        _ => input
            .chars()
            .map(|c| c.to_ascii_uppercase())
            .filter(|c| ALPHABET.contains(*c))
            .take(LETTERS)
            .collect(),
    };
    let mut out = String::with_capacity(LETTERS + 1);
    for (index, letter) in letters.chars().enumerate() {
        if index == LETTERS / 2 {
            out.push('-');
        }
        out.push(letter);
    }
    out
}

/// The codes standing on their own in `text`: four letters and four more, with or without spaces
/// and dashes between the halves, and no letter or digit on either side.
fn codes_in(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let code_at = |start: usize| {
        if start > 0 && chars[start - 1].is_alphanumeric() {
            return None;
        }
        let mut code = String::with_capacity(LETTERS);
        let mut at = start;
        while code.len() < LETTERS {
            let c = *chars.get(at)?;
            if code.len() == LETTERS / 2 && separator(c) {
                at += 1;
                continue;
            }
            let c = c.to_ascii_uppercase();
            if !ALPHABET.contains(c) {
                return None;
            }
            code.push(c);
            at += 1;
        }
        (!chars.get(at).is_some_and(|c| c.is_alphanumeric())).then_some(code)
    };
    (0..chars.len()).filter_map(code_at).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECRET: &str = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJ012-_89";

    fn link(address: &str) -> String {
        format!("{address}/#/link?v=1&s={SECRET}")
    }

    fn read(text: &str) -> Result<String, LinkCodeError> {
        read_web_link(text).map(|code| {
            assert_eq!(code.secret.expose(), SECRET);
            code.server_url
        })
    }

    #[test]
    fn a_link_names_its_server() {
        for (address, server) in [
            ("https://chat.example.com", "https://chat.example.com"),
            (
                "HTTPS://Chat.Example.com:8443",
                "https://chat.example.com:8443",
            ),
            ("http://192.168.1.5:5173", "http://192.168.1.5:5173"),
            ("https://[::1]:8443", "https://[::1]:8443"),
        ] {
            assert_eq!(read(&link(address)).as_deref(), Ok(server), "{address}");
        }
        assert_eq!(
            read(&format!("  {}\n", link("https://c.example"))).as_deref(),
            Ok("https://c.example")
        );
    }

    #[test]
    fn unknown_parameters_are_ignored_in_any_order() {
        let text = format!("https://c.example/#/link?k=xyz&s={SECRET}&v=1&extra");
        assert_eq!(read(&text).as_deref(), Ok("https://c.example"));
    }

    #[test]
    fn a_higher_version_asks_for_a_newer_app_whatever_else_it_holds() {
        for query in ["v=2&s=short", "v=2", "v=19&x=1"] {
            let text = format!("https://c.example/#/link?{query}");
            assert_eq!(read(&text), Err(LinkCodeError::NeedsNewerApp), "{query}");
        }
    }

    #[test]
    fn anything_else_is_not_ours() {
        let long = format!("{}&pad={}", link("https://c.example"), "a".repeat(2048));
        let cases = [
            String::new(),
            "hello".into(),
            "WIFI:S:home;P:secret;;".into(),
            format!("c.example/#/link?v=1&s={SECRET}"),
            link("ftp://c.example"),
            link("semaphore://c.example"),
            link("javascript://c.example"),
            link("https://user:pw@c.example"),
            link("https://user@c.example"),
            link("https://c.example/path"),
            link("https://c.example?x=1"),
            link("https://c.example\\@evil.example"),
            link("https://c .example"),
            link("https://"),
            format!("https://c.example/link?v=1&s={SECRET}"),
            format!("https://c.example/#/links?v=1&s={SECRET}"),
            format!("https://c.example/#/invite?v=1&s={SECRET}"),
            format!("https://c.example/#/link?s={SECRET}"),
            format!("https://c.example/#/link?v=0&s={SECRET}"),
            format!("https://c.example/#/link?v=one&s={SECRET}"),
            format!("https://c.example/#/link?v=1&v=1&s={SECRET}"),
            format!("https://c.example/#/link?v=1&s={SECRET}&s={SECRET}"),
            "https://c.example/#/link?v=1".into(),
            "https://c.example/#/link?v=1&s=".into(),
            format!("https://c.example/#/link?v=1&s={}", &SECRET[1..]),
            format!("https://c.example/#/link?v=1&s={SECRET}a"),
            format!("https://c.example/#/link?v=1&s={}%3D", &SECRET[3..]),
            format!("https://c.example/#/link?v=1&s={}.", &SECRET[1..]),
            long,
        ];
        for text in cases {
            assert_eq!(read(&text), Err(LinkCodeError::NotOurs), "{text}");
        }
    }

    #[test]
    fn an_opened_link_is_the_app_link_or_the_web_address() {
        let app = format!(
            "app.semaphorechat.android://link?server=https%3A%2F%2Fc.example%3A8443&v=1&s={SECRET}"
        );
        for text in [app.as_str(), &link("https://c.example:8443")] {
            let code = read_opened_link(text).unwrap();
            assert_eq!(code.server_url, "https://c.example:8443");
            assert_eq!(code.secret.expose(), SECRET);
        }
        for text in [
            format!("app.semaphorechat.android://link?v=1&s={SECRET}"),
            format!("app.semaphorechat.android://link?server=c.example&v=1&s={SECRET}"),
            format!(
                "app.semaphorechat.android://link?server=https://a.example&server=https://b.example&v=1&s={SECRET}"
            ),
            format!("app.semaphorechat.android://sign-in?server=https://c.example&v=1&s={SECRET}"),
        ] {
            assert_eq!(
                read_opened_link(&text),
                Err(LinkCodeError::NotOurs),
                "{text}"
            );
        }
        // Never read from a scan.
        assert_eq!(read_web_link(&app), Err(LinkCodeError::NotOurs));
    }

    #[test]
    fn typed_letters_ignore_case_spaces_and_dashes() {
        for typed in [
            "KXRTWMPB",
            "kxrt-wmpb",
            " Kx rt – wm pb ",
            "KXRT\u{2014}WMPB",
            "K-X-R-T-W-M-P-B",
            "KXRT\u{a0}WMPB",
        ] {
            assert_eq!(
                read_typed_code(typed).map(|code| code.expose().to_owned()),
                Some("KXRTWMPB".into()),
                "{typed}"
            );
        }
    }

    #[test]
    fn typed_letters_that_are_not_a_code_are_refused() {
        for typed in [
            "",
            "KXRT",
            "KXRTWMP",
            "KXRTWMPBB",
            // Vowels, Y and digits are not in the alphabet.
            "KXRTWMPA",
            "KXRTWMPY",
            "KXRTWMP0",
            "KXRTWMP1",
            "KXRT_WMPB",
            "KXRT.WMPB",
            // Look-alikes: Cyrillic Ka, the Kelvin sign, full-width K, long s.
            "\u{41a}XRTWMPB",
            "\u{212a}XRTWMPB",
            "\u{ff2b}XRTWMPB",
            "KXRTWMP\u{17f}",
        ] {
            assert_eq!(read_typed_code(typed), None, "{typed:?}");
        }
    }

    #[test]
    fn the_field_formats_itself() {
        for (input, shown) in [
            ("", ""),
            ("kx", "KX"),
            ("kxrt", "KXRT"),
            ("kxrtw", "KXRT-W"),
            ("kxrt-", "KXRT"),
            ("KXRT-WMPB", "KXRT-WMPB"),
            ("kxrt wmpb zz", "KXRT-WMPB"),
            ("a1e\u{212a}b", "B"),
        ] {
            assert_eq!(format_typed_code(input), shown, "{input:?}");
        }
    }

    #[test]
    fn a_code_is_taken_out_of_the_text_around_it() {
        for (input, shown) in [
            ("chat.example.com KXRT-WMPB", "KXRT-WMPB"),
            ("Code: kxrt wmpb.", "KXRT-WMPB"),
            ("Your code is KXRTWMPB, use it", "KXRT-WMPB"),
            // None, and two: nothing is guessed from the other letters.
            ("chat.example.com", ""),
            ("Sign in at chat.example.com", ""),
            ("KXRT-WMPB or BCDF-GHJK", ""),
            // Typing on past a full field is not a paste.
            ("KXRTWMPBZ", "KXRT-WMPB"),
        ] {
            assert_eq!(format_typed_code(input), shown, "{input:?}");
        }
    }

    #[test]
    fn debug_hides_the_secret() {
        let code = read_web_link(&link("https://c.example")).unwrap();
        assert!(!format!("{code:?}").contains(SECRET));
    }
}
