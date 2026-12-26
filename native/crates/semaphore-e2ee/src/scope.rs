//! Whose log it is: one person on one server.
//!
//! # The normal form
//!
//! The bytes are the server's origin, one zero byte, and the user id.
//!
//! - The origin is `scheme://host[:port]`, as the WHATWG URL standard writes it: `http` or
//!   `https`, the host in lower case (an international name in punycode, an IP address in its
//!   shortest form), the port only if it is not the scheme's default, no slash at the end. A dot
//!   at the end of the host is dropped. An address with a path is refused.
//! - Before it is parsed, an address with a `?`, `#`, `@` or `\`, or with white space or a
//!   control character anywhere, is refused.
//! - The user id is exactly what the server gives: printable ASCII without spaces, not empty.
//!
//! The web app must build the same bytes:
//!
//! 1. Refuse `address` if `/[?#@\\\p{White_Space}\p{Cc}]/u` matches it.
//! 2. `const u = new URL(address)`. Refuse unless `u.protocol` is `http:` or `https:` and
//!    `u.pathname` is `/`.
//! 3. `const host = u.hostname.replace(/\.+$/, '')`. Refuse an empty one.
//! 4. The origin is `${u.protocol}//${host}`, with `:${u.port}` if `u.port` is not empty.
//!
//! The one known difference: the crate also refuses a host with a broken `xn--` label, which
//! some URL parsers take. No native app can reach such a server, so there are never two forms.
//!
//! `tests/vectors.json` has addresses with their origins. `semaphore-core`'s `canonical_server_url`, the form a saved server has, keeps a
//! default port that was typed; [`Scope::new`] drops it, so pass it that address as it is.
//!
//! The address is part of every identity: a server reached at another address is another scope.

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Scope(Vec<u8>);

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ScopeError {
    #[error("not the address of a server")]
    Server,
    #[error("not a user id")]
    UserId,
}

impl Scope {
    /// `server` is the server's address, `user_id` the person's id on it.
    pub fn new(server: &str, user_id: &str) -> Result<Self, ScopeError> {
        // Parsers drop or rewrite these, or read an empty part as none.
        let odd = |c: char| "?#@\\".contains(c) || c.is_whitespace() || c.is_control();
        if server.contains(odd) {
            return Err(ScopeError::Server);
        }
        let url = url::Url::parse(server).map_err(|_| ScopeError::Server)?;
        if !matches!(url.scheme(), "http" | "https") || url.path() != "/" {
            return Err(ScopeError::Server);
        }
        let host = url.host_str().unwrap_or_default().trim_end_matches('.');
        if host.is_empty() {
            return Err(ScopeError::Server);
        }
        if user_id.is_empty() || !user_id.bytes().all(|b| b.is_ascii_graphic()) {
            return Err(ScopeError::UserId);
        }
        let port = url.port().map_or_else(String::new, |p| format!(":{p}"));
        let mut out = format!("{}://{host}{port}", url.scheme()).into_bytes();
        out.push(0);
        out.extend_from_slice(user_id.as_bytes());
        Ok(Self(out))
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_server_has_one_form() {
        let want = b"https://chat.example\0user-1";
        for server in [
            "https://chat.example",
            "https://chat.example/",
            "https://chat.example:443",
            "HTTPS://Chat.EXAMPLE",
            "https://chat.example.",
        ] {
            assert_eq!(Scope::new(server, "user-1").unwrap().as_bytes(), want);
        }
        let form = |server| Scope::new(server, "u").unwrap().0;
        assert_eq!(form("http://chat.example:80"), b"http://chat.example\0u");
        assert_eq!(
            form("https://chat.example:8443"),
            b"https://chat.example:8443\0u"
        );
        assert_eq!(
            form("https://b\u{fc}cher.example"),
            b"https://xn--bcher-kva.example\0u"
        );
        assert_eq!(form("https://[0:0::1]:3000"), b"https://[::1]:3000\0u");
    }

    #[test]
    fn what_is_not_a_server_address_is_refused() {
        for server in [
            "",
            "chat.example",
            "chat.example:443",
            "ftp://chat.example",
            "https://",
            "https://.",
            "https://me@chat.example",
            "https://:secret@chat.example",
            "https://chat.example/chat",
            "https://chat.example?a=1",
            "https://chat.example#a",
            "https://chat.example?",
            "https://chat.example#",
            "https://chat.example/?",
            "https://@chat.example",
            "https://:@chat.example",
            "https://chat.example\\",
            "https:\\\\chat.example",
            " https://chat.example",
            "https://chat.example\n",
            "https://chat.\texample",
            "\u{1}https://chat.example",
            "https://chat.example\u{7f}",
            "https://chat.example\u{a0}",
        ] {
            assert_eq!(Scope::new(server, "u"), Err(ScopeError::Server), "{server}");
        }
        for user in ["", "a b", "a\0b", "\u{e9}"] {
            assert_eq!(
                Scope::new("https://chat.example", user),
                Err(ScopeError::UserId)
            );
        }
    }
}
