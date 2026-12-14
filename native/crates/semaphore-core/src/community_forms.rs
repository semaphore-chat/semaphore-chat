//! The "Add a community" forms both native clients share: a new community's field rules (the web's
//! `useCommunityForm` and the server's `CreateCommunityDto` limits), and what a pasted invite link
//! or code comes to.

use crate::auth_forms::{Origin, name_both, percent_decode};

/// "Community name must be at least 2 characters".
pub const COMMUNITY_NAME_MIN: usize = 2;
/// `@MaxLength(100)`.
pub const COMMUNITY_NAME_MAX: usize = 100;
/// `@MaxLength(500)`.
pub const COMMUNITY_DESCRIPTION_MAX: usize = 500;
/// The longest invite code a link can carry: `semaphore-ui`'s deep-link rule.
pub const INVITE_CODE_MAX: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CommunityField {
    Name,
    Description,
}

/// What's wrong with each field, in the web's words where it has them. Empty when it can be sent.
pub fn validate_community(name: &str, description: &str) -> Vec<(CommunityField, String)> {
    let mut errors = Vec::new();
    let name = name.trim();
    if name.is_empty() {
        errors.push((
            CommunityField::Name,
            "Community name is required".to_owned(),
        ));
    } else if name.chars().count() < COMMUNITY_NAME_MIN {
        errors.push((
            CommunityField::Name,
            format!("Community name must be at least {COMMUNITY_NAME_MIN} characters"),
        ));
    } else if name.chars().count() > COMMUNITY_NAME_MAX {
        errors.push((
            CommunityField::Name,
            format!("Community name must be {COMMUNITY_NAME_MAX} characters or less"),
        ));
    }
    if description.trim().chars().count() > COMMUNITY_DESCRIPTION_MAX {
        errors.push((
            CommunityField::Description,
            format!("Description must be {COMMUNITY_DESCRIPTION_MAX} characters or less"),
        ));
    }
    errors
}

/// A pasted invite link or code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PastedInvite {
    /// A code to preview and accept on this app's server.
    Code(String),
    /// A web link from another server, named as [`invite_wrong_server_message`] names them.
    WrongServer { link: String, server: String },
    /// A web link, but there is no server to compare it with.
    NoServer,
    /// Not an invite link or code.
    NotALink,
}

/// A code as an invite link carries it: 1 to 64 of `A-Z a-z 0-9 _ -`.
pub fn is_invite_code(value: &str) -> bool {
    (1..=INVITE_CODE_MAX).contains(&value.len())
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// The code after the last `/join/` of a link's path or hash route, without a query, a fragment
/// or trailing slashes. `None` when there is no `/join/`.
fn code_after_join(rest: &str) -> Option<&str> {
    let at = rest.rfind("/join/")?;
    let code = &rest[at + "/join/".len()..];
    let code = code.split(['?', '#']).next().unwrap_or("");
    Some(code.trim_end_matches('/'))
}

/// A pasted invite, checked against `server_url` (the server this app uses):
///
/// - a web link, `https://host/#/join/CODE` (as "Copy invite link" makes it) or
///   `https://host[/path]/join/CODE`: its origin must be the server's, or the code would be tried
///   on a server it doesn't belong to;
/// - `semaphore://join/CODE`, and a bare code: they name no server.
pub fn invite_from_input(input: &str, server_url: Option<&str>) -> PastedInvite {
    let input = input.trim();
    if input.is_empty() {
        return PastedInvite::NotALink;
    }
    let raw = if let Some((scheme, rest)) = input.split_once("://") {
        if scheme.eq_ignore_ascii_case("semaphore") {
            let Some(code) = rest
                .split_once('/')
                .filter(|(host, _)| host.eq_ignore_ascii_case("join"))
                .map(|(_, code)| code.split(['?', '#']).next().unwrap_or(""))
            else {
                return PastedInvite::NotALink;
            };
            code.trim_end_matches('/')
        } else {
            let Some(origin) = Origin::parse(input) else {
                return PastedInvite::NotALink;
            };
            let Some(code) = code_after_join(rest) else {
                return PastedInvite::NotALink;
            };
            let Some(server) = server_url.and_then(Origin::parse) else {
                return PastedInvite::NoServer;
            };
            if origin != server {
                let (link, server) = name_both(&origin, &server);
                return PastedInvite::WrongServer { link, server };
            }
            code
        }
    } else if input.contains('/') {
        let Some(code) = code_after_join(input) else {
            return PastedInvite::NotALink;
        };
        // A path only (`/#/join/CODE`): it names no server.
        if input.starts_with('/') {
            code
        } else {
            // A link without its scheme (`host/#/join/CODE`): its host is checked like a web
            // link's, read with the server's own scheme (so its default port is the server's).
            let Some(server) = server_url.and_then(Origin::parse) else {
                return PastedInvite::NoServer;
            };
            let Some(origin) = Origin::parse(&format!("{}://{input}", server.scheme())) else {
                return PastedInvite::NotALink;
            };
            if origin != server {
                let (link, server) = name_both(&origin, &server);
                return PastedInvite::WrongServer { link, server };
            }
            code
        }
    } else {
        input
    };
    percent_decode(raw)
        .filter(|code| is_invite_code(code))
        .map_or(PastedInvite::NotALink, PastedInvite::Code)
}

/// The link to share for an invite: the web's `getInviteUrl`, the server then its hash route
/// (`https://host/#/join/CODE`). It opens on the web, and [`invite_from_input`] reads it back.
pub fn invite_link(server_url: &str, code: &str) -> String {
    format!("{}/#/join/{code}", server_url.trim().trim_end_matches('/'))
}

/// Why an invite link from another server is refused, naming both.
pub fn invite_wrong_server_message(link: &str, server: &str) -> String {
    format!(
        "This invite is for {link}, but this app is using {server}. Sign in to {link} to use it."
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const SERVER: Option<&str> = Some("https://chat.example.com");

    #[test]
    fn an_invite_link_reads_back_as_its_code() {
        for (server, want) in [
            (
                "https://chat.example.com",
                "https://chat.example.com/#/join/aB3",
            ),
            (
                "https://chat.example.com/",
                "https://chat.example.com/#/join/aB3",
            ),
            (
                " https://chat.example.com// ",
                "https://chat.example.com/#/join/aB3",
            ),
            (
                "https://example.com/chat",
                "https://example.com/chat/#/join/aB3",
            ),
        ] {
            let link = invite_link(server, "aB3");
            assert_eq!(link, want, "{server:?}");
            assert_eq!(
                invite_from_input(&link, Some(server.trim())),
                PastedInvite::Code("aB3".into()),
                "{server:?}"
            );
        }
    }

    fn code(value: &str) -> PastedInvite {
        PastedInvite::Code(value.to_owned())
    }

    #[test]
    fn a_name_is_required_and_bounded() {
        assert!(validate_community("Synth Club", "").is_empty());
        assert_eq!(
            validate_community("  ", ""),
            vec![(
                CommunityField::Name,
                "Community name is required".to_owned()
            )]
        );
        assert_eq!(validate_community("a", "")[0].0, CommunityField::Name);
        assert!(validate_community("ab", "").is_empty());
        assert!(validate_community(&"é".repeat(100), "").is_empty());
        assert_eq!(
            validate_community(&"é".repeat(101), ""),
            vec![(
                CommunityField::Name,
                "Community name must be 100 characters or less".to_owned()
            )]
        );
    }

    #[test]
    fn a_description_is_optional_and_bounded() {
        assert!(validate_community("Club", &"x".repeat(500)).is_empty());
        assert!(validate_community("Club", &format!("  {}  ", "x".repeat(500))).is_empty());
        assert_eq!(
            validate_community("", &"x".repeat(501)),
            vec![
                (
                    CommunityField::Name,
                    "Community name is required".to_owned()
                ),
                (
                    CommunityField::Description,
                    "Description must be 500 characters or less".to_owned()
                ),
            ]
        );
    }

    #[test]
    fn a_bare_code_is_a_code() {
        assert_eq!(
            invite_from_input("  abc_DEF-123 ", None),
            code("abc_DEF-123")
        );
        assert_eq!(
            invite_from_input(&"a".repeat(64), None),
            code(&"a".repeat(64))
        );
        assert_eq!(
            invite_from_input(&"a".repeat(65), None),
            PastedInvite::NotALink
        );
        assert_eq!(invite_from_input("", SERVER), PastedInvite::NotALink);
        assert_eq!(invite_from_input("   ", SERVER), PastedInvite::NotALink);
        assert_eq!(
            invite_from_input("not a code", SERVER),
            PastedInvite::NotALink
        );
        assert_eq!(invite_from_input("abc!", SERVER), PastedInvite::NotALink);
    }

    #[test]
    fn a_semaphore_link_names_no_server() {
        assert_eq!(
            invite_from_input("semaphore://join/inv-1", None),
            code("inv-1")
        );
        assert_eq!(
            invite_from_input("SEMAPHORE://JOIN/inv-1/", SERVER),
            code("inv-1")
        );
        assert_eq!(
            invite_from_input("semaphore://join/inv-1?x=1#y", SERVER),
            code("inv-1")
        );
        assert_eq!(
            invite_from_input("semaphore://join/", SERVER),
            PastedInvite::NotALink
        );
        assert_eq!(
            invite_from_input("semaphore://join/a/b", SERVER),
            PastedInvite::NotALink
        );
        assert_eq!(
            invite_from_input("semaphore://community/abc", SERVER),
            PastedInvite::NotALink
        );
    }

    #[test]
    fn a_web_link_on_this_server_gives_its_code() {
        for link in [
            "https://chat.example.com/#/join/inv-1",
            "https://chat.example.com/join/inv-1",
            "https://CHAT.example.com:443/#/join/inv-1/",
            "https://chat.example.com/chat/#/join/inv-1?utm=x",
            "https://chat.example.com/#/join/inv%2D1",
        ] {
            assert_eq!(invite_from_input(link, SERVER), code("inv-1"), "{link}");
        }
        assert_eq!(
            invite_from_input("https://chat.example.com/#/channels/x", SERVER),
            PastedInvite::NotALink
        );
        assert_eq!(
            invite_from_input("https://chat.example.com/#/join/", SERVER),
            PastedInvite::NotALink
        );
        assert_eq!(
            invite_from_input("https://chat.example.com/#/join/%zz", SERVER),
            PastedInvite::NotALink
        );
    }

    #[test]
    fn a_web_link_from_another_server_is_refused() {
        assert_eq!(
            invite_from_input("https://other.example.org/#/join/inv-1", SERVER),
            PastedInvite::WrongServer {
                link: "other.example.org".to_owned(),
                server: "chat.example.com".to_owned(),
            }
        );
        assert_eq!(
            invite_from_input("http://chat.example.com/#/join/inv-1", SERVER),
            PastedInvite::WrongServer {
                link: "http://chat.example.com".to_owned(),
                server: "https://chat.example.com".to_owned(),
            }
        );
        assert_eq!(
            invite_from_input("https://chat.example.com/#/join/inv-1", None),
            PastedInvite::NoServer
        );
        assert_eq!(
            invite_from_input("ftp://chat.example.com/join/inv-1", SERVER),
            PastedInvite::NotALink
        );
    }

    #[test]
    fn a_link_without_its_scheme_gives_its_code() {
        assert_eq!(
            invite_from_input("chat.example.com/#/join/inv-1", SERVER),
            code("inv-1")
        );
        assert_eq!(
            invite_from_input("chat.example.com/x", SERVER),
            PastedInvite::NotALink
        );
        assert_eq!(invite_from_input("/#/join/inv-1", SERVER), code("inv-1"));
        assert_eq!(
            invite_from_input("chat.example.com:443/#/join/inv-1", SERVER),
            code("inv-1")
        );
    }

    #[test]
    fn a_link_without_its_scheme_from_another_server_is_refused() {
        assert_eq!(
            invite_from_input("other.example.org/#/join/inv-1", SERVER),
            PastedInvite::WrongServer {
                link: "other.example.org".to_owned(),
                server: "chat.example.com".to_owned(),
            }
        );
        assert_eq!(
            invite_from_input("chat.example.com:8443/#/join/inv-1", SERVER),
            PastedInvite::WrongServer {
                link: "chat.example.com:8443".to_owned(),
                server: "chat.example.com".to_owned(),
            }
        );
        assert_eq!(
            invite_from_input("evil@chat.example.com/#/join/inv-1", SERVER),
            PastedInvite::NotALink
        );
        assert_eq!(
            invite_from_input("other.example.org/#/join/inv-1", None),
            PastedInvite::NoServer
        );
    }

    #[test]
    fn the_wrong_server_message_names_both() {
        assert_eq!(
            invite_wrong_server_message("a.org", "b.org"),
            "This invite is for a.org, but this app is using b.org. Sign in to a.org to use it."
        );
    }
}
