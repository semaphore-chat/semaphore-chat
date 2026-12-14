//! The signed-out forms' rules, shared by the desktop screens (`semaphore-ui`'s `auth`) and the
//! mobile apps over UniFFI: what registering checks before asking the server, what the reset
//! screen checks, and how a pasted reset link or token is read and matched to the app's server.
//! Pure functions, in the web's and the server's words.

use crate::model::RegisterForm;

// ----- registering (`RegisterPage.tsx`, the server's `CreateUserDto`) ----------------------------

pub const USERNAME_MIN: usize = 2;
pub const USERNAME_MAX: usize = 32;
pub const PASSWORD_MIN: usize = 8;
pub const PASSWORD_MAX: usize = 128;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RegisterField {
    Username,
    Email,
    Password,
    InviteCode,
}

/// A plain check: something, one `@`, and a dot in what follows. The server checks properly.
fn looks_like_email(email: &str) -> bool {
    let Some((local, domain)) = email.split_once('@') else {
        return false;
    };
    !local.is_empty()
        && !domain.contains('@')
        && domain
            .split_once('.')
            .is_some_and(|(name, tld)| !name.is_empty() && !tld.is_empty())
        && !email.chars().any(char::is_whitespace)
}

/// What's wrong with each field, in the server's words. An invite-only server needs a code;
/// an open one takes an empty code.
pub fn validate_register(
    form: &RegisterForm,
    invite_required: bool,
) -> Vec<(RegisterField, String)> {
    let mut errors = Vec::new();
    let username = form.username.trim();
    let length = username.chars().count();
    if username.is_empty() {
        errors.push((RegisterField::Username, "Username is required".to_owned()));
    } else if length < USERNAME_MIN {
        errors.push((
            RegisterField::Username,
            format!("Username must be at least {USERNAME_MIN} characters"),
        ));
    } else if length > USERNAME_MAX {
        errors.push((
            RegisterField::Username,
            format!("Username must be at most {USERNAME_MAX} characters"),
        ));
    } else if !username
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        errors.push((
            RegisterField::Username,
            "Username can only contain letters, numbers, underscores, and hyphens".to_owned(),
        ));
    }
    if let Some(email) = form.email.as_deref()
        && !looks_like_email(email.trim())
    {
        errors.push((
            RegisterField::Email,
            "Enter a valid email address".to_owned(),
        ));
    }
    let password = form.password.chars().count();
    if password < PASSWORD_MIN {
        errors.push((
            RegisterField::Password,
            format!("Password must be at least {PASSWORD_MIN} characters"),
        ));
    } else if password > PASSWORD_MAX {
        errors.push((
            RegisterField::Password,
            format!("Password must be at most {PASSWORD_MAX} characters"),
        ));
    }
    if invite_required && form.invite_code.trim().is_empty() {
        errors.push((
            RegisterField::InviteCode,
            "An invite code is required".to_owned(),
        ));
    }
    errors
}

// ----- resetting (`ResetPasswordPage.tsx`) -------------------------------------------------------

/// What the web's helpers say, in its words.
pub const TOO_SHORT: &str = "Must be at least 8 characters";
pub const TOO_LONG: &str = "Must be at most 128 characters";
pub const MISMATCH: &str = "Passwords do not match";
pub const MISSING_TOKEN: &str = "This reset link is invalid.";
pub const DONE: &str = "You can now sign in with your new password.";

/// Which field is wrong, for the helpers under each field.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ResetErrors {
    pub too_short: bool,
    pub too_long: bool,
    pub mismatch: bool,
}

/// The web's field rules: a password being typed may be short until it is long enough, and the
/// confirmation is only compared once something is in it.
pub fn validate_reset(password: &str, confirm: &str) -> ResetErrors {
    let length = password.chars().count();
    ResetErrors {
        too_short: length > 0 && length < PASSWORD_MIN,
        too_long: length > PASSWORD_MAX,
        mismatch: !confirm.is_empty() && password != confirm,
    }
}

/// Whether the button runs: a token to redeem, a password the server will take, the same one
/// twice, and nothing already happening.
pub fn can_submit(
    token: Option<&str>,
    password: &str,
    confirm: &str,
    busy: bool,
    success: bool,
) -> bool {
    let errors = validate_reset(password, confirm);
    let length = password.chars().count();
    token.is_some_and(|token| !token.is_empty())
        && (PASSWORD_MIN..=PASSWORD_MAX).contains(&length)
        && !errors.too_short
        && !errors.too_long
        && !errors.mismatch
        && password == confirm
        && !busy
        && !success
}

/// The line on the card that says where the new password goes: a pasted token and a
/// `semaphore://` link don't name a server, so the card does.
pub fn target_line(host: &str) -> String {
    format!("This will reset your password on {host}.")
}

// ----- a pasted reset link or token ------------------------------------------------------------

/// What a pasted reset link or token comes to, checked against the server this app uses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PastedReset {
    /// A token to redeem on this app's server: a bare token, a `semaphore://reset-password` link
    /// (neither names a server; the reset card says where it posts), or a web link from this
    /// server.
    Token(String),
    /// A web link from another server. Its token is never sent to this one.
    WrongServer { link: String, server: String },
    /// A web link, but this app has no server to compare it with.
    NoServer,
    /// Not a reset link or token.
    NotALink,
}

/// A web origin: scheme, host and port, with the scheme's default port filled in. Compared whole:
/// `https://chat.example.com` and `https://chat.example.com:443/x` are the same origin;
/// `http://` and another port are not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Origin {
    scheme: String,
    host: String,
    port: u16,
}

impl Origin {
    /// The origin of an `http` or `https` URL. `None` for any other scheme, and for an authority
    /// a reset link never has (credentials, a backslash, an escape, a bad port or host).
    pub fn parse(url: &str) -> Option<Self> {
        let (scheme, rest) = url.trim().split_once("://")?;
        let scheme = scheme.to_ascii_lowercase();
        let default = match scheme.as_str() {
            "https" => 443,
            "http" => 80,
            _ => return None,
        };
        let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
        if authority.is_empty() || authority.contains(['@', '\\', '%']) {
            return None;
        }
        let (host, port) = if let Some(bracketed) = authority.strip_prefix('[') {
            let (address, after) = bracketed.split_once(']')?;
            if address.is_empty()
                || !address
                    .chars()
                    .all(|c| c.is_ascii_hexdigit() || matches!(c, ':' | '.'))
            {
                return None;
            }
            let port = match after {
                "" => None,
                after => Some(after.strip_prefix(':')?),
            };
            (format!("[{}]", address.to_ascii_lowercase()), port)
        } else {
            let (host, port) = match authority.split_once(':') {
                Some((host, port)) => (host, Some(port)),
                None => (authority, None),
            };
            let host = host.strip_suffix('.').unwrap_or(host).to_lowercase();
            if host.is_empty()
                || !host
                    .chars()
                    .all(|c| c.is_alphanumeric() || matches!(c, '-' | '.' | '_'))
            {
                return None;
            }
            (host, port)
        };
        let port = match port {
            None | Some("") => default,
            Some(port) if port.bytes().all(|b| b.is_ascii_digit()) && port.len() <= 5 => {
                port.parse().ok()?
            }
            Some(_) => return None,
        };
        Some(Self { scheme, host, port })
    }

    /// `http` or `https`.
    pub(crate) fn scheme(&self) -> &str {
        &self.scheme
    }

    /// The host as a person reads it: with the port only when it isn't the scheme's default.
    pub fn display_host(&self) -> String {
        let default = if self.scheme == "https" { 443 } else { 80 };
        if self.port == default {
            self.host.clone()
        } else {
            format!("{}:{}", self.host, self.port)
        }
    }
}

/// Two different origins as a message names them: their hosts, or, when only the scheme differs,
/// with the scheme, so the message doesn't name one host twice.
pub(crate) fn name_both(link: &Origin, server: &Origin) -> (String, String) {
    let (link_name, server_name) = (link.display_host(), server.display_host());
    if link_name == server_name {
        (
            format!("{}://{link_name}", link.scheme),
            format!("{}://{server_name}", server.scheme),
        )
    } else {
        (link_name, server_name)
    }
}

/// The host to name on the reset card for the app's server URL, or the URL as it is when it
/// won't parse (it was accepted as the server, so it is still what the app talks to).
pub fn server_host(server_url: &str) -> String {
    Origin::parse(server_url).map_or_else(
        || server_url.trim().to_owned(),
        |origin| origin.display_host(),
    )
}

/// A pasted reset link or token, checked against `server_url` (the server this app uses).
///
/// - The mail's web link: `${PUBLIC_APP_URL}/reset-password?token=...`, where the app may be served
///   under a path (`https://host/chat/reset-password?...`) or with a hash route
///   (`https://host/#/reset-password?...`). Its origin must be the server's, or the token never
///   leaves: the server would otherwise receive another server's token and the new password.
/// - `semaphore://reset-password?token=...`, and a bare token: they name no server.
pub fn reset_from_input(input: &str, server_url: Option<&str>) -> PastedReset {
    let input = input.trim();
    if input.is_empty() {
        return PastedReset::NotALink;
    }
    let raw = if let Some((scheme, _)) = input.split_once("://") {
        if scheme.eq_ignore_ascii_case("semaphore") {
            return semaphore_link_token(input)
                .and_then(|token| valid_token(&token))
                .map_or(PastedReset::NotALink, PastedReset::Token);
        }
        let Some(origin) = Origin::parse(input) else {
            return PastedReset::NotALink;
        };
        let Some(raw) = web_link_token(input) else {
            return PastedReset::NotALink;
        };
        let Some(server) = server_url.and_then(Origin::parse) else {
            return PastedReset::NoServer;
        };
        if origin != server {
            let (link, server) = name_both(&origin, &server);
            return PastedReset::WrongServer { link, server };
        }
        raw
    } else {
        input
    };
    percent_decode(raw)
        .and_then(|token| valid_token(&token))
        .map_or(PastedReset::NotALink, PastedReset::Token)
}

/// The token of `semaphore://reset-password?token=...`, as the desktop's deep-link parser reads
/// that one link: the host is exactly `reset-password` (any case) with no path but a `/`, no
/// credentials or port, the fragment ignored, and the query's `token` (or an HTML-escaped
/// `amp;token`) percent-decoded. Anything else is no token.
fn semaphore_link_token(link: &str) -> Option<String> {
    if link.len() > MAX_LINK_LENGTH {
        return None;
    }
    let (_, rest) = link.split_once("://")?;
    let rest = rest.split('#').next().unwrap_or(rest);
    let (rest, query) = rest.split_once('?').unwrap_or((rest, ""));
    let (authority, path) = match rest.find('/') {
        Some(slash) => rest.split_at(slash),
        None => (rest, ""),
    };
    if !authority.eq_ignore_ascii_case("reset-password") || path.chars().any(|c| c != '/') {
        return None;
    }
    let raw = query.split('&').find_map(|pair| {
        pair.strip_prefix("token=")
            .or_else(|| pair.strip_prefix("amp;token="))
    })?;
    percent_decode(raw)
}

/// The longest `semaphore://` link read, as the desktop's deep-link parser.
const MAX_LINK_LENGTH: usize = 2048;

/// The raw `token` of a web reset link: from the query of a path ending `/reset-password`, or of a
/// hash route `#/reset-password?...`.
fn web_link_token(url: &str) -> Option<&str> {
    let (_, rest) = url.split_once("://")?;
    let after_authority = rest.find(['/', '?', '#']).map_or("", |at| &rest[at..]);
    let (before_fragment, fragment) = match after_authority.split_once('#') {
        Some((before, fragment)) => (before, Some(fragment)),
        None => (after_authority, None),
    };
    [Some(before_fragment), fragment]
        .into_iter()
        .flatten()
        .find_map(|part| {
            let (path, query) = part.split_once('?')?;
            let last = path.trim_end_matches('/').rsplit('/').next()?;
            if last != "reset-password" {
                return None;
            }
            query
                .split('&')
                .find_map(|pair| pair.strip_prefix("token="))
        })
}

/// A token as the server issues it: printable ASCII, no URL syntax, 1 to 128 characters.
fn valid_token(token: &str) -> Option<String> {
    let length = token.chars().count();
    (length > 0
        && length <= 128
        && !token.contains(['/', '\\', '?', '#', '&', '='])
        && token.chars().all(|c| c.is_ascii_graphic()))
    .then(|| token.to_owned())
}

pub(crate) fn percent_decode(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let hex = text.get(index + 1..index + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            index += 3;
        } else {
            out.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// Why a link from another server is refused, naming both.
pub fn wrong_server_message(link: &str, server: &str) -> String {
    format!(
        "This reset link is for {link}, but this app is using {server}. Switch the app to {link} first, or open the link in a browser."
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn token(input: &str) -> PastedReset {
        reset_from_input(input, Some("https://chat.example.com"))
    }

    #[test]
    fn a_semaphore_link_reads_as_the_desktop_deep_link_did() {
        let ok = PastedReset::Token("aB3x".into());
        assert_eq!(token("semaphore://reset-password?token=aB3x"), ok);
        assert_eq!(token("SEMAPHORE://Reset-Password/?token=aB3x#x"), ok);
        assert_eq!(token("semaphore://reset-password?x=1&amp;token=aB3x"), ok);
        assert_eq!(token("semaphore://reset-password?token=aB%33x"), ok);
        for bad in [
            "semaphore://reset-password",
            "semaphore://reset-password?token=",
            "semaphore://reset-password/extra?token=aB3x",
            "semaphore://user@reset-password?token=aB3x",
            "semaphore://reset-password:1?token=aB3x",
            "semaphore://invite?token=aB3x",
            "semaphore://reset-password?token=a%2Fb",
            "semaphore://reset-password?token=%zz",
        ] {
            assert_eq!(token(bad), PastedReset::NotALink, "{bad}");
        }
        let long = format!(
            "semaphore://reset-password?token=a&pad={}",
            "x".repeat(2048)
        );
        assert_eq!(token(&long), PastedReset::NotALink);
    }

    #[test]
    fn web_links_and_bare_tokens() {
        let ok = PastedReset::Token("aB3x".into());
        assert_eq!(
            token("https://chat.example.com/reset-password?token=aB3x"),
            ok
        );
        assert_eq!(
            token("https://chat.example.com:443/#/reset-password?token=aB3x"),
            ok
        );
        assert_eq!(
            token("https://chat.example.com/chat/reset-password?a=b&token=aB3x"),
            ok
        );
        assert_eq!(token("aB3x"), ok);
        assert_eq!(
            token("http://chat.example.com/reset-password?token=aB3x"),
            PastedReset::WrongServer {
                link: "http://chat.example.com".into(),
                server: "https://chat.example.com".into(),
            }
        );
        assert_eq!(
            token("https://chat.example.com/login?token=aB3x"),
            PastedReset::NotALink
        );
        assert_eq!(token(""), PastedReset::NotALink);
    }
}
