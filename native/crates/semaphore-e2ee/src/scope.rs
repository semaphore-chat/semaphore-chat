//! Whose log it is: one person on one server.
//!
//! # The normal form
//!
//! The bytes are the server's origin, one zero byte, and the user id.
//!
//! - The origin is `scheme://host[:port]`, as the WHATWG URL standard writes it: `http` or
//!   `https`, the host in lower case (an international name in punycode, an IP address in its
//!   shortest form), the port only if it is not the scheme's default, no slash at the end. A dot
//!   at the end of the host is dropped. An address with a path, query, fragment or user name is
//!   refused.
//! - The user id is exactly what the server gives: printable ASCII without spaces, not empty.
//!
//! The web app must build the same bytes: `const u = new URL(address)`, refuse the same things,
//! then `${u.protocol}//${u.hostname.replace(/\.+$/, '')}` with `:${u.port}` if `u.port` is not
//! empty. `semaphore-core`'s `canonical_server_url`, the form a saved server has, keeps a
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
        let url = url::Url::parse(server).map_err(|_| ScopeError::Server)?;
        if !matches!(url.scheme(), "http" | "https")
            || !url.username().is_empty()
            || url.password().is_some()
            || url.path() != "/"
            || url.query().is_some()
            || url.fragment().is_some()
        {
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
