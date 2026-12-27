//! Message links in the web's path forms, recognised only under the server this client uses.
//!
//! - `/community/C/channel/X?highlight=M`
//! - `/direct-messages/G?highlight=M`
//! - `/direct-messages?group=G&highlight=M`
//!
//! The web app uses a `HashRouter`, so the links it shows and copies carry that route in the
//! fragment, after the server's own path: `https://host/#/community/C/channel/X?highlight=M`
//! (`frontend/src/utils/voiceChannelLink.ts`, `utils/swPush.ts`). Both forms are read.
//!
//! The server is compared by scheme, host and port, parsed, never by string prefix: a link to
//! `https://good.example.evil.com` is not one to `https://good.example`. A link with user info
//! (`https://good.example@evil.com`) is refused outright, and ids are plain tokens, so nothing
//! percent-encoded or dotted gets through to a request path.

use crate::model::{Conversation, MessageLink};

/// Scheme, host and port, with defaults filled in, plus the path the server lives under.
#[derive(Debug, PartialEq, Eq)]
struct Origin {
    scheme: String,
    host: String,
    port: u16,
}

struct Parsed<'a> {
    origin: Origin,
    path: &'a str,
    query: &'a str,
    /// After the `#`, if there is one.
    fragment: Option<&'a str>,
}

fn parse_url(url: &str) -> Option<Parsed<'_>> {
    let url = url.trim();
    let (scheme, rest) = url.split_once("://")?;
    let scheme = scheme.to_ascii_lowercase();
    let default_port = match scheme.as_str() {
        "http" => 80,
        "https" => 443,
        _ => return None,
    };
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (authority, rest) = rest.split_at(authority_end);
    if authority.contains('@') || authority.is_empty() {
        return None;
    }
    let (host, port) = if let Some(v6) = authority.strip_prefix('[') {
        let (host, after) = v6.split_once(']')?;
        let port = match after {
            "" => None,
            after => Some(after.strip_prefix(':')?),
        };
        (format!("[{}]", host.to_ascii_lowercase()), port)
    } else {
        match authority.rsplit_once(':') {
            Some((host, port)) => (host.to_ascii_lowercase(), Some(port)),
            None => (authority.to_ascii_lowercase(), None),
        }
    };
    let host = host.trim_end_matches('.').to_owned();
    let host_ok = !host.is_empty()
        && (host.starts_with('[')
            || host
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'.' || byte == b'-'));
    if !host_ok {
        return None;
    }
    let port = match port {
        None | Some("") => default_port,
        Some(port) if port.bytes().all(|byte| byte.is_ascii_digit()) => port.parse().ok()?,
        Some(_) => return None,
    };
    let (rest, fragment) = match rest.split_once('#') {
        Some((rest, fragment)) => (rest, Some(fragment)),
        None => (rest, None),
    };
    let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
    Some(Parsed {
        origin: Origin { scheme, host, port },
        path,
        query,
        fragment,
    })
}

/// How specific `server_url` is as a base for `link`: its path length when `link` is under it
/// (the same scheme, host and port, and the server's path is a prefix of the link's), else
/// `None`. The server's path matches on a segment boundary, so `/chat` is not a prefix of
/// `/chatroom`. A longer path means a more specific server.
pub(crate) fn server_match_len(server_url: &str, link: &str) -> Option<usize> {
    let server = parse_url(server_url)?;
    let link = parse_url(link)?;
    if server.origin != link.origin {
        return None;
    }
    let base = server.path.trim_end_matches('/');
    let rest = link.path.strip_prefix(base)?;
    if !base.is_empty() && !rest.is_empty() && !rest.starts_with('/') {
        return None;
    }
    Some(base.len())
}

/// Whether `link` is a well-formed http or https link with a host. A link with credentials is
/// still one: it matches no server and goes to the browser.
pub(crate) fn is_web_link(link: &str) -> bool {
    let link = link.trim();
    let Some((scheme, _)) = link.split_once("://") else {
        return false;
    };
    if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
        return false;
    }
    url::Url::parse(link).is_ok_and(|url| url.has_host())
}

/// An id as the server makes them: no separators, escapes or dots.
pub(crate) fn id(value: &str) -> Option<String> {
    let ok = !value.is_empty()
        && value.len() <= 128
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_');
    ok.then(|| value.to_owned())
}

fn query_value<'a>(query: &'a str, name: &str) -> Option<&'a str> {
    query
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .find(|(key, _)| *key == name)
        .map(|(_, value)| value)
}

/// The conversation, and the message if it names one, that `link` points to on the server at
/// `server_url`. `None` for anything else: another server, another kind of page, or garbage.
/// Whether `url` is clearly an http or https link with a host: the only kind a server-supplied
/// link (a preview card, a message link) may be handed to the OS's opener as. Strict on purpose,
/// so that what is checked is what the OS reads: the URL standard (and the OS handlers that follow
/// it) strips leading control characters and spaces, drops tabs and newlines anywhere, reads `\`
/// as `/` and `http:host` as `http://host`, so any of those is refused rather than normalised.
/// A link with user info (`https://bank.example@evil.example/`) is refused too: what a reader
/// takes for the host is not where it goes.
pub fn is_web_url(url: &str) -> bool {
    if url
        .chars()
        .any(|c| c.is_control() || c.is_whitespace() || c == '\\' || c == '\u{FEFF}')
    {
        return false;
    }
    let rest = ["https://", "http://"].iter().find_map(|scheme| {
        url.get(..scheme.len())
            .filter(|head| head.eq_ignore_ascii_case(scheme))
            .map(|_| &url[scheme.len()..])
    });
    let Some(rest) = rest else {
        return false;
    };
    // The authority ends at the path, query or fragment; the host follows any user info and
    // comes before any port.
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    // User info (`https://bank.example@evil.example/`) reads as one host and goes to another:
    // refused, as the web kit's `checkLink` refuses it.
    if authority.contains('@') {
        return false;
    }
    let host = authority;
    let host = if host.starts_with('[') {
        host.split_inclusive(']').next().unwrap_or_default()
    } else {
        host.split(':').next().unwrap_or_default()
    };
    !host.is_empty() && host != "[]"
}

pub fn parse_message_link(server_url: &str, link: &str) -> Option<MessageLink> {
    parse_message_link_with_thread(server_url, link).map(|(link, _)| link)
}

/// [`parse_message_link`], plus the thread the link opens: the web's `thread=` (the thread's first
/// message), checked as an id like the others. A malformed `thread=` is ignored, not the link:
/// the link opens as it did before threads were read (desktop's taps included).
pub(crate) fn parse_message_link_with_thread(
    server_url: &str,
    link: &str,
) -> Option<(MessageLink, Option<String>)> {
    let server = parse_url(server_url)?;
    let link = parse_url(link)?;
    if server.origin != link.origin {
        return None;
    }
    // A server under a path keeps its links under it too.
    let base = server.path.trim_end_matches('/');
    let route = link.path.strip_prefix(base)?;
    // The web's HashRouter form: the server's own page, then the route and its query after `#`.
    let (route, query) = match link.fragment {
        Some(fragment) if fragment.starts_with('/') && matches!(route, "" | "/") => {
            fragment.split_once('?').unwrap_or((fragment, ""))
        }
        _ => (route, link.query),
    };
    if !route.starts_with('/') {
        return None;
    }
    let segments: Vec<&str> = route
        .trim_start_matches('/')
        .trim_end_matches('/')
        .split('/')
        .collect();
    let message_id = match query_value(query, "highlight") {
        Some(value) => Some(id(value)?),
        None => None,
    };
    let (community_id, conversation) = match segments.as_slice() {
        ["community", community, "channel", channel] => (
            Some(id(community)?),
            Conversation::Channel { id: id(channel)? },
        ),
        ["direct-messages", group] => (None, Conversation::DirectMessage { id: id(group)? }),
        ["direct-messages"] => (
            None,
            Conversation::DirectMessage {
                id: id(query_value(query, "group")?)?,
            },
        ),
        _ => return None,
    };
    let thread_parent_id = query_value(query, "thread").and_then(id);
    Some((
        MessageLink {
            community_id,
            conversation,
            message_id,
        },
        thread_parent_id,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SERVER: &str = "https://chat.example";

    fn channel(community: &str, channel: &str, message: Option<&str>) -> Option<MessageLink> {
        Some(MessageLink {
            community_id: Some(community.into()),
            conversation: Conversation::Channel { id: channel.into() },
            message_id: message.map(Into::into),
        })
    }

    fn dm(group: &str, message: Option<&str>) -> Option<MessageLink> {
        Some(MessageLink {
            community_id: None,
            conversation: Conversation::DirectMessage { id: group.into() },
            message_id: message.map(Into::into),
        })
    }

    #[test]
    fn the_web_path_and_hash_forms_are_read() {
        for link in [
            "https://chat.example/community/c1/channel/x1?highlight=m1",
            "https://chat.example/#/community/c1/channel/x1?highlight=m1",
            "HTTPS://CHAT.EXAMPLE:443/community/c1/channel/x1/?highlight=m1",
            "https://chat.example./community/c1/channel/x1?other=1&highlight=m1",
            "  https://chat.example/community/c1/channel/x1?highlight=m1  ",
        ] {
            assert_eq!(
                parse_message_link(SERVER, link),
                channel("c1", "x1", Some("m1")),
                "{link}"
            );
        }
        assert_eq!(
            parse_message_link(SERVER, "https://chat.example/direct-messages/g1"),
            dm("g1", None)
        );
        assert_eq!(
            parse_message_link(
                SERVER,
                "https://chat.example/#/direct-messages?group=g1&highlight=m2"
            ),
            dm("g1", Some("m2"))
        );
    }

    #[test]
    fn another_server_or_a_lookalike_is_not_this_one() {
        for link in [
            "https://chat.example.evil.com/community/c1/channel/x1",
            "https://evil.com/chat.example/community/c1/channel/x1",
            "https://chat.example@evil.com/community/c1/channel/x1",
            "https://evil.com@chat.example/community/c1/channel/x1",
            "http://chat.example/community/c1/channel/x1",
            "https://chat.example:8443/community/c1/channel/x1",
            "https://chat.example:99999/community/c1/channel/x1",
            "https://chat.example:44a/community/c1/channel/x1",
            "javascript://chat.example/community/c1/channel/x1",
            "https:///community/c1/channel/x1",
            "https://chat_example/community/c1/channel/x1",
            "https://ch\u{e2}t.example/community/c1/channel/x1",
            "chat.example/community/c1/channel/x1",
            "",
        ] {
            assert_eq!(parse_message_link(SERVER, link), None, "{link}");
        }
    }

    #[test]
    fn ids_must_be_plain_tokens() {
        for link in [
            "https://chat.example/community/c1/channel/..",
            "https://chat.example/community/c%2F1/channel/x1",
            "https://chat.example/community/c1/channel/x.1",
            "https://chat.example/community/c1/channel/x1?highlight=m%201",
            "https://chat.example/community/c1/channel/x1?highlight=",
            "https://chat.example/direct-messages?group=",
            "https://chat.example/direct-messages?group=../x",
        ] {
            assert_eq!(parse_message_link(SERVER, link), None, "{link}");
        }
        let long = "a".repeat(129);
        assert_eq!(
            parse_message_link(
                SERVER,
                &format!("https://chat.example/direct-messages/{long}")
            ),
            None
        );
        let longest = "a".repeat(128);
        assert!(
            parse_message_link(
                SERVER,
                &format!("https://chat.example/direct-messages/{longest}")
            )
            .is_some()
        );
    }

    #[test]
    fn only_the_known_routes_are_links() {
        for link in [
            "https://chat.example/",
            "https://chat.example/community/c1",
            "https://chat.example/community/c1/channel",
            "https://chat.example/community/c1/channel/x1/extra",
            "https://chat.example/settings",
            "https://chat.example/#/settings",
            "https://chat.example/#community/c1/channel/x1",
        ] {
            assert_eq!(parse_message_link(SERVER, link), None, "{link}");
        }
    }

    #[test]
    fn a_server_under_a_path_keeps_its_links_under_it() {
        let server = "https://host.example/chat/";
        assert_eq!(
            parse_message_link(server, "https://host.example/chat/direct-messages/g1"),
            dm("g1", None)
        );
        assert_eq!(
            parse_message_link(server, "https://host.example/chat/#/direct-messages/g1"),
            dm("g1", None)
        );
        for link in [
            "https://host.example/direct-messages/g1",
            "https://host.example/chatroom/direct-messages/g1",
        ] {
            assert_eq!(parse_message_link(server, link), None, "{link}");
        }
    }

    #[test]
    fn ipv6_servers_compare_by_address_and_port() {
        let server = "http://[::1]:3000";
        assert_eq!(
            parse_message_link(server, "http://[::1]:3000/direct-messages/g1"),
            dm("g1", None)
        );
        assert_eq!(
            parse_message_link(server, "http://[::1]/direct-messages/g1"),
            None
        );
        assert_eq!(
            parse_message_link(server, "http://[::1]x/direct-messages/g1"),
            None
        );
        assert_eq!(parse_message_link("not a url", "http://[::1]:3000/"), None);
    }
}

/// The scheme a server is reached with: the choice in the connect screen's dropdown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServerScheme {
    Https,
    Http,
}

impl ServerScheme {
    /// The scheme as it is written before `://`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Https => "https",
            Self::Http => "http",
        }
    }

    fn from_text(scheme: &str) -> Option<Self> {
        if scheme.eq_ignore_ascii_case("https") {
            Some(Self::Https)
        } else if scheme.eq_ignore_ascii_case("http") {
            Some(Self::Http)
        } else {
            None
        }
    }
}

/// A server as the connect screen holds it: the scheme chosen in the dropdown and the host,
/// which may end in `:port`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerInput {
    pub scheme: ServerScheme,
    pub host: String,
}

/// Why a server address cannot be used. `Display` is what the field shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ServerInputError {
    #[error("Enter a server address")]
    Empty,
    #[error("A server address can't contain spaces")]
    ContainsWhitespace,
    #[error("Enter only the server address, without a user name or password")]
    HasCredentials,
    #[error("Enter only the server address, like chat.example.com")]
    HasPath,
    #[error("Use http:// or https://, like chat.example.com")]
    UnsupportedScheme,
    #[error("Enter a valid port, like chat.example.com:8443")]
    InvalidPort,
    #[error("Enter a valid server address, like chat.example.com")]
    InvalidHost,
}

/// Splits pasted or typed text into the scheme and the host. A scheme in the text wins over
/// `selected`; text without one keeps the dropdown's choice. A scheme that isn't http or https is
/// left in the host, where [`canonical_server_url`] refuses it.
pub fn split_server_input(text: &str, selected: ServerScheme) -> ServerInput {
    let text = text.trim();
    if let Some((scheme, rest)) = text.split_once("://")
        && let Some(scheme) = ServerScheme::from_text(scheme)
    {
        // A pasted URL is complete when it arrives, so its trailing slash goes now; typing a
        // path one character at a time keeps each character.
        let rest = rest.trim();
        let host = rest.strip_suffix('/').unwrap_or(rest);
        return ServerInput {
            scheme,
            host: host.to_owned(),
        };
    }
    ServerInput {
        scheme: selected,
        host: text.to_owned(),
    }
}

/// A server's address in the one form what is stored for it is named by: the canonical URL, or
/// the text without its trailing slashes when it has none.
pub fn server_address(url: &str) -> String {
    canonical_server_url(&split_server_input(url, ServerScheme::Https))
        .unwrap_or_else(|_| url.trim_end_matches('/').to_owned())
}

/// Validates and returns the canonical origin, e.g. `https://chat.example.com:8443`: trimmed,
/// lower-case host, punycode for an internationalised one, no trailing slash and no path.
pub fn canonical_server_url(input: &ServerInput) -> Result<String, ServerInputError> {
    let mut scheme = input.scheme;
    let mut host = input.host.trim();
    // A scheme in what canonicalise was handed wins as it does in `split_server_input`.
    if let Some((prefix, rest)) = host.split_once("://") {
        scheme = ServerScheme::from_text(prefix).ok_or(ServerInputError::UnsupportedScheme)?;
        host = rest.trim();
    }
    // The slash a pasted address ends with is not the server's path.
    host = host.trim_end_matches('/');
    if host.is_empty() {
        return Err(ServerInputError::Empty);
    }
    if host.chars().any(char::is_whitespace) {
        return Err(ServerInputError::ContainsWhitespace);
    }
    let authority = host.split(['/', '?', '#']).next().unwrap_or_default();
    if authority.contains('@') {
        return Err(ServerInputError::HasCredentials);
    }
    if authority.len() != host.len() {
        return Err(ServerInputError::HasPath);
    }
    let port = validate_host_port(host)?;
    let parsed = url::Url::parse(&format!("{}://{}", scheme.as_str(), host))
        .map_err(|_| ServerInputError::InvalidHost)?;
    let canonical_host = match parsed.host() {
        Some(url::Host::Domain(domain)) => {
            let domain = domain.trim_end_matches('.');
            if !valid_domain(domain) {
                return Err(ServerInputError::InvalidHost);
            }
            domain.to_owned()
        }
        Some(url::Host::Ipv4(address)) => address.to_string(),
        Some(url::Host::Ipv6(address)) => format!("[{address}]"),
        None => return Err(ServerInputError::InvalidHost),
    };
    let port = port.map(|port| format!(":{port}")).unwrap_or_default();
    Ok(format!("{}://{canonical_host}{port}", scheme.as_str()))
}

/// For editing a saved server: the scheme and the host[:port] the field shows.
pub fn server_input_from_saved(url: &str) -> ServerInput {
    let url = url.trim();
    if let Ok(parsed) = url::Url::parse(url)
        && let Some(scheme) = ServerScheme::from_text(parsed.scheme())
        && let Some(host) = parsed.host()
    {
        let host = match host {
            url::Host::Domain(domain) => domain.trim_end_matches('.').to_owned(),
            url::Host::Ipv4(address) => address.to_string(),
            url::Host::Ipv6(address) => format!("[{address}]"),
        };
        let port = parsed
            .port()
            .map(|port| format!(":{port}"))
            .unwrap_or_default();
        return ServerInput {
            scheme,
            host: format!("{host}{port}"),
        };
    }
    split_server_input(url, ServerScheme::Https)
}

/// The host's port, if it names one. Only a bracketed IPv6 address may hold more than one colon.
fn validate_host_port(host: &str) -> Result<Option<u16>, ServerInputError> {
    if let Some(rest) = host.strip_prefix('[') {
        let (address, after) = rest.split_once(']').ok_or(ServerInputError::InvalidHost)?;
        address
            .parse::<std::net::Ipv6Addr>()
            .map_err(|_| ServerInputError::InvalidHost)?;
        return match after {
            "" => Ok(None),
            after => after
                .strip_prefix(':')
                .ok_or(ServerInputError::InvalidPort)
                .and_then(parse_port)
                .map(Some),
        };
    }
    if host.contains(['[', ']']) {
        return Err(ServerInputError::InvalidHost);
    }
    match host.rsplit_once(':') {
        None => Ok(None),
        Some((name, port)) => {
            if name.is_empty() || name.contains(':') {
                return Err(ServerInputError::InvalidHost);
            }
            parse_port(port).map(Some)
        }
    }
}

fn parse_port(port: &str) -> Result<u16, ServerInputError> {
    if port.is_empty() || !port.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(ServerInputError::InvalidPort);
    }
    port.parse().map_err(|_| ServerInputError::InvalidPort)
}

/// The labels of a domain after `url` has written it as ASCII: letters, digits, hyphens and dots,
/// each label 1 to 63 bytes, not starting or ending with a hyphen. This refuses `_` hosts, which
/// the URL standard accepts but a server name cannot use.
fn valid_domain(domain: &str) -> bool {
    !domain.is_empty()
        && domain.len() <= 253
        && domain.split('.').all(|label| {
            (1..=63).contains(&label.len())
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        })
}

/// A web link a message may show and open: the address to follow and the label to draw.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckedLink {
    /// The parsed address, serialised: punycode host, percent-encoded path, query and fragment.
    pub href: String,
    /// What is drawn: the parsed address as the parser serialises it, never decoded, so a space,
    /// an invisible character or a bidi control stays `%xx`; any bidi control left is removed.
    pub label: String,
}

/// Bidi controls: embeddings, overrides, isolates and marks (`semaphore_design::chat::strip_bidi`,
/// which core does not depend on).
pub(crate) fn strip_bidi(text: &str) -> String {
    text.chars()
        .filter(|c| {
            !matches!(c, '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
        })
        .collect()
}

/// A message link checked, and the label drawn for it: the web kit's `checkLink`
/// (`frontend/src/kit/chat/messageSegments.ts`). `None` for anything not drawn as a link: any
/// scheme but http and https, and any address with a user name or password. The label is built
/// from the parsed address (`protocol//host[:port]` + path + query + fragment), so a lookalike
/// host reads as punycode (`xn--pple-43d.com`) and nothing in it is decoded.
pub fn check_link(href: &str) -> Option<CheckedLink> {
    let url = url::Url::parse(href).ok()?;
    let scheme = url.scheme();
    if scheme != "http" && scheme != "https" {
        return None;
    }
    if !url.username().is_empty() || url.password().is_some() {
        return None;
    }
    let host = url.host_str()?;
    let port = url
        .port()
        .map(|port| format!(":{port}"))
        .unwrap_or_default();
    let query = url
        .query()
        .filter(|q| !q.is_empty())
        .map(|q| format!("?{q}"))
        .unwrap_or_default();
    let fragment = url
        .fragment()
        .filter(|f| !f.is_empty())
        .map(|f| format!("#{f}"))
        .unwrap_or_default();
    let label = format!("{scheme}://{host}{port}{}{query}{fragment}", url.path());
    // The parser keeps a `\` in the query and the fragment; the OS's opener reads it as `/`, so
    // it is written `%5C`, in what is opened and what is shown alike.
    let escape = |text: &str| text.replace('\\', "%5C");
    Some(CheckedLink {
        href: escape(url.as_str()),
        label: escape(&strip_bidi(&label)),
    })
}

#[cfg(test)]
mod check_link_tests {
    use super::{CheckedLink, check_link, is_web_url};

    fn label(href: &str) -> Option<String> {
        check_link(href).map(|link| link.label)
    }

    #[test]
    fn a_plain_link_shows_its_parsed_address() {
        assert_eq!(
            check_link("https://docs.semaphorechat.app"),
            Some(CheckedLink {
                href: "https://docs.semaphorechat.app/".into(),
                label: "https://docs.semaphorechat.app/".into(),
            })
        );
        assert_eq!(
            check_link("https://example.com:8443"),
            Some(CheckedLink {
                href: "https://example.com:8443/".into(),
                label: "https://example.com:8443/".into(),
            })
        );
        // A default port is dropped, as the parser drops it.
        assert_eq!(
            label("https://example.com:443/a").as_deref(),
            Some("https://example.com/a")
        );
        assert_eq!(
            label("HTTP://EXAMPLE.com/A?b=c#d").as_deref(),
            Some("http://example.com/A?b=c#d")
        );
        assert_eq!(
            label("https://[2001:db8::1]/x").as_deref(),
            Some("https://[2001:db8::1]/x")
        );
    }

    #[test]
    fn a_lookalike_host_shows_as_punycode() {
        let link = check_link("https://\u{0430}pple.com/login").unwrap();
        assert_eq!(link.label, "https://xn--pple-43d.com/login");
        assert_eq!(link.href, "https://xn--pple-43d.com/login");
    }

    #[test]
    fn nothing_in_the_address_is_decoded() {
        let spaced = "https://evil.example/%20%20%20%20https://bank.example/login";
        assert_eq!(label(spaced).as_deref(), Some(spaced));
        assert_eq!(
            label("https://example.com/a%E2%80%8Bb").as_deref(),
            Some("https://example.com/a%E2%80%8Bb")
        );
        assert_eq!(
            label("https://example.com/%E2%80%AE?q=%E2%80%AE#%E2%80%AE").as_deref(),
            Some("https://example.com/%E2%80%AE?q=%E2%80%AE#%E2%80%AE")
        );
        assert_eq!(
            label("https://example.com/\u{65E5}").as_deref(),
            Some("https://example.com/%E6%97%A5")
        );
        let rlo = check_link("https://example.com/\u{202E}gnp.exe").unwrap();
        assert_eq!(rlo.label, "https://example.com/%E2%80%AEgnp.exe");
        assert_eq!(rlo.href, "https://example.com/%E2%80%AEgnp.exe");
        // An empty query or fragment is not drawn, as the web's `search` and `hash` are empty.
        assert_eq!(
            label("https://example.com/a?#").as_deref(),
            Some("https://example.com/a")
        );
    }

    #[test]
    fn user_info_or_another_scheme_is_never_a_link() {
        for href in [
            "https://aaaaaaaaaaaa.bank.example@evil.example/login",
            "https://user:pass@evil.example/",
            "https://:pass@evil.example/",
            "https://user@evil.example/",
            "javascript:alert(1)",
            "javascript:\u{202E}alert(1)",
            "data:text/html,x",
            "file:///etc/passwd",
            "ftp://example.com/",
            "mailto:a@example.com",
            "not a url",
            "",
            "https://",
        ] {
            assert_eq!(check_link(href), None, "{href:?} is a link");
        }
    }

    /// Hostile and odd inputs: for every one `check_link` accepts, what it opens is a link the
    /// OS may be handed, and what it shows is that same address.
    const HOSTILE: &[&str] = &[
        "https://docs.semaphorechat.app",
        "https://\u{0430}pple.com/login",
        "https://example.com/\u{202E}gnp.exe",
        "https://example.com/a b",
        "https://exa\tmple.com",
        "https://exa\nmple.com/x",
        "http://example.com:8080/x?y#z",
        "https://example.com/?a=\\b",
        "https://example.com/#a\\b",
        "https://example.com/a\\b",
        "https:\\\\example.com/x",
        "https:example.com/x",
        "http:/example.com",
        " https://example.com",
        "\u{0}https://example.com",
        "https://example.com/\u{0}x",
        "https://user@evil.example/",
        "https://bank.example%40evil.example/",
        "https://bank.example\u{FF20}evil.example/",
        "https://exam\u{AD}ple.com/",
        "https://exam\u{200B}ple.com/",
        "https://example\u{3002}com/",
        "https://0x7f.1/",
        "https://2130706433/",
        "https://[::1]/x",
        "https://example.com/\u{2066}x?\u{202D}#\u{200F}",
        "https://example.com/%5C?%5C#%5C",
        "https://example.com/?q=\"<>`'",
        "https://example.com/#\"<>` x",
        "javascript:alert(1)",
        "data:text/html,x",
        "file:///etc/passwd",
        "ftp://example.com",
        "",
    ];

    #[test]
    fn every_checked_link_is_one_the_os_may_open() {
        let mut accepted = 0;
        for href in HOSTILE {
            let Some(link) = check_link(href) else {
                continue;
            };
            accepted += 1;
            assert!(
                is_web_url(&link.href),
                "{href:?} -> {:?} cannot be opened",
                link.href
            );
            assert!(
                !link.href.contains('\\') && !link.label.contains('\\'),
                "{href:?}: {link:?}"
            );
            assert!(link.label.is_ascii(), "{href:?}: {:?}", link.label);
            // The label is the address opened, but for an empty `?` or `#` it leaves out.
            let shown = link.href.trim_end_matches(['?', '#']);
            assert!(
                shown.starts_with(link.label.trim_end_matches('/')),
                "{href:?}: {link:?}"
            );
        }
        assert!(accepted >= 20, "only {accepted} accepted");
    }

    #[test]
    fn a_backslash_in_the_query_or_fragment_is_written_percent_5c() {
        let query = check_link("https://example.com/?a=\\b").unwrap();
        assert_eq!(query.href, "https://example.com/?a=%5Cb");
        assert_eq!(query.label, "https://example.com/?a=%5Cb");
        let fragment = check_link("https://example.com/#a\\b").unwrap();
        assert_eq!(fragment.href, "https://example.com/#a%5Cb");
        assert_eq!(fragment.label, "https://example.com/#a%5Cb");
    }
}

#[cfg(test)]
mod server_input_tests {
    use super::{
        ServerInput, ServerInputError, ServerScheme, canonical_server_url, server_input_from_saved,
        split_server_input,
    };

    fn split(text: &str) -> ServerInput {
        split_server_input(text, ServerScheme::Https)
    }

    fn canonical(text: &str) -> Result<String, ServerInputError> {
        canonical_server_url(&split(text))
    }

    #[test]
    fn a_host_without_a_scheme_takes_the_selected_one() {
        let input = split("chat.example.com");
        assert_eq!(input.scheme, ServerScheme::Https);
        assert_eq!(input.host, "chat.example.com");
        assert_eq!(
            canonical_server_url(&input).as_deref(),
            Ok("https://chat.example.com")
        );
    }

    #[test]
    fn surrounding_space_case_and_a_trailing_slash_are_normalised() {
        assert_eq!(
            canonical(" Chat.Example.COM/ ").as_deref(),
            Ok("https://chat.example.com")
        );
    }

    #[test]
    fn a_scheme_in_the_text_wins_over_the_selected_one() {
        assert_eq!(split("https://x").scheme, ServerScheme::Https);
        assert_eq!(split("https://x").host, "x");
        assert_eq!(split("http://x").scheme, ServerScheme::Http);
        assert_eq!(split("http://x").host, "x");

        let https = split_server_input("https://x", ServerScheme::Http);
        assert_eq!(https.scheme, ServerScheme::Https);
        assert_eq!(canonical_server_url(&https).as_deref(), Ok("https://x"));
        let http = split_server_input("http://x", ServerScheme::Https);
        assert_eq!(http.scheme, ServerScheme::Http);
        assert_eq!(canonical_server_url(&http).as_deref(), Ok("http://x"));
    }

    #[test]
    fn a_loopback_dev_server_keeps_its_scheme_and_port() {
        let input = split("http://127.0.0.1:3000");
        assert_eq!(input.scheme, ServerScheme::Http);
        assert_eq!(input.host, "127.0.0.1:3000");
        assert_eq!(
            canonical_server_url(&input).as_deref(),
            Ok("http://127.0.0.1:3000")
        );
    }

    #[test]
    fn a_port_is_kept() {
        assert_eq!(canonical("x:8443").as_deref(), Ok("https://x:8443"));
        assert_eq!(canonical("[::1]:3000").as_deref(), Ok("https://[::1]:3000"));
    }

    #[test]
    fn an_internationalised_host_is_stored_as_punycode() {
        assert_eq!(
            canonical("bücher.de").as_deref(),
            Ok("https://xn--bcher-kva.de")
        );
    }

    #[test]
    fn a_path_query_or_fragment_is_not_a_server_address() {
        for text in ["x/a/b", "x/chat", "x?invite=1", "x#frag"] {
            assert_eq!(canonical(text), Err(ServerInputError::HasPath), "{text:?}");
        }
    }

    #[test]
    fn each_bad_address_says_what_is_wrong() {
        assert_eq!(canonical(""), Err(ServerInputError::Empty));
        assert_eq!(canonical("a b"), Err(ServerInputError::ContainsWhitespace));
        assert_eq!(canonical("u:p@x"), Err(ServerInputError::HasCredentials));
        assert_eq!(
            canonical("ftp://x"),
            Err(ServerInputError::UnsupportedScheme)
        );
        assert_eq!(canonical("x:99999"), Err(ServerInputError::InvalidPort));
        assert_eq!(canonical("x:abc"), Err(ServerInputError::InvalidPort));
        assert_eq!(canonical("_x"), Err(ServerInputError::InvalidHost));
        assert_eq!(canonical(":3000"), Err(ServerInputError::InvalidHost));
    }

    #[test]
    fn a_saved_server_round_trips_through_the_field() {
        for url in [
            "https://chat.example.com",
            "https://chat.example.com:8443",
            "http://127.0.0.1:3000",
            "https://xn--bcher-kva.de",
            "https://[::1]:3000",
        ] {
            let input = server_input_from_saved(url);
            assert_eq!(
                canonical_server_url(&input).as_deref(),
                Ok(url),
                "{url:?} -> {input:?}"
            );
        }
    }
}

#[cfg(test)]
mod web_url_tests {
    use super::is_web_url;

    #[test]
    fn plain_http_and_https_links_are_web_links() {
        for url in [
            "https://example.com",
            "http://example.com",
            "HTTPS://EXAMPLE.COM/",
            "hTtP://example.com/a?b=c#d",
            "https://example.com:8443/path",
            "https://[2001:db8::1]/",
            "https://203.0.113.5/x",
            "https://example.com/a%20b",
            "https://例え.jp/",
        ] {
            assert!(is_web_url(url), "{url:?} refused");
        }
    }

    #[test]
    fn anything_not_clearly_http_is_refused() {
        for url in [
            "",
            "https",
            "https:",
            "https:/",
            "https://",
            "http://",
            "http:///etc/passwd",
            "https:///example.com",
            // No `//`: browsers would still read these as http.
            "http:example.com",
            "https:example.com/x",
            "http:/example.com",
            // Other schemes.
            "file:///etc/passwd",
            "file://attacker/share/x.exe",
            "javascript:alert(1)",
            "data:text/html,x",
            "search-ms:query=x",
            "ms-msdt:/id x",
            "smb://host/share",
            "httpx://example.com",
            "https+x://example.com",
            "xhttps://example.com",
            // Windows paths and shares.
            "\\\\attacker\\share\\x.exe",
            "C:\\Windows\\calc.exe",
            "/etc/passwd",
            // Backslashes anywhere: the URL standard reads them as slashes.
            "https:\\\\example.com",
            "http:/\\example.com",
            "https://example.com\\@evil.example",
            "https://example.com/\\x",
            // Leading or trailing whitespace and control characters.
            " https://example.com",
            "\thttps://example.com",
            "\nhttps://example.com",
            "\u{0}https://example.com",
            "\u{1F}https://example.com",
            "\u{7F}https://example.com",
            "https://example.com ",
            "https://example.com\n",
            "\u{FEFF}https://example.com",
            "\u{3000}https://example.com",
            // Tabs and newlines inside the scheme or anywhere else: the URL standard strips them.
            "ht\ttps://example.com",
            "ht\ntp://example.com",
            "jav\tascript:alert(1)",
            "https://exa\tmple.com",
            "https://example.com/a b",
            "https://example.com/\u{85}",
            // User info: it fakes the host (`bank.example` in front, `evil.example` the real one).
            "https://user@example.com/",
            "https://bank.example@evil.example/login",
            "https://user:pass@evil.example/",
            "https://:pass@evil.example/",
            "https://aaaaaaaaaaaa.bank.example@evil.example/login",
            "http://a@b/",
            // No host.
            "https://@",
            "https://user@/x",
            "https://:443/",
            "https://?q",
            "https://#f",
        ] {
            assert!(!is_web_url(url), "{url:?} accepted");
        }
    }
}
