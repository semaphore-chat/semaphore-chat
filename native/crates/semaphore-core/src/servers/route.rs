//! Which of several servers a link belongs to, and what to do with it. Pure logic: no network,
//! no UI, no FFI.
//!
//! A web link under a listed server opens there. A web invite link opens on its listed server, or
//! offers to add one when it was pasted. A `semaphore://` link names no server, so it opens on the
//! server it came from, the one that loaded the ids, the one on screen, or asks the person to
//! choose.

use std::fmt;

use crate::auth_forms::Origin;
use crate::community_forms::{PastedInvite, invite_from_input};
use crate::deep_links::{AppLink, MAX_URL_LENGTH, parse_app_link, parse_deep_link};
use crate::links::{
    ServerInput, ServerScheme, canonical_server_url, is_web_link, server_match_len,
};

use super::{ServerEntry, ServerId};

/// Where a link came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkSource<'a> {
    /// Tapped inside a message on this server.
    InMessage(&'a ServerId),
    /// Opened from outside the app.
    Outside,
    /// Pasted into a field.
    Pasted,
}

/// What to do with a link.
#[derive(Clone, PartialEq, Eq)]
pub enum LinkRoute {
    /// Open this link on this listed server.
    Open { server: ServerId, link: AppLink },
    /// Let the person choose which of these servers to open the link on.
    Ask {
        servers: Vec<ServerId>,
        link: AppLink,
    },
    /// Offer to add a server we do not have, using this invite.
    AddServer { url: String, invite_code: String },
    /// Hand the link to the browser.
    Browser,
    /// Not a link we can use.
    Ignore,
}

impl fmt::Debug for LinkRoute {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Open { server, link } => f
                .debug_struct("Open")
                .field("server", server)
                .field("link", &link.kind())
                .finish(),
            Self::Ask { servers, link } => f
                .debug_struct("Ask")
                .field("servers", servers)
                .field("link", &link.kind())
                .finish(),
            Self::AddServer { url, .. } => f
                .debug_struct("AddServer")
                .field("url", url)
                .field("invite_code", &"<hidden>")
                .finish(),
            Self::Browser => f.write_str("Browser"),
            Self::Ignore => f.write_str("Ignore"),
        }
    }
}

/// Route `raw` given the installed servers, the server on screen, where the link came from, and
/// whether a server has loaded the ids a link names. Never panics.
pub fn route_link(
    servers: &[ServerEntry],
    on_screen: Option<&ServerId>,
    source: LinkSource<'_>,
    has_loaded: impl Fn(&ServerId, &AppLink) -> bool,
    raw: &str,
) -> LinkRoute {
    if raw.len() > MAX_URL_LENGTH {
        return LinkRoute::Ignore;
    }
    let raw = raw.trim();
    if let Some(deep) = parse_deep_link(raw) {
        return route_deep_link(servers, on_screen, source, has_loaded, deep.into());
    }
    if !is_web_link(raw) {
        return LinkRoute::Ignore;
    }
    route_web_link(servers, source, raw)
}

fn route_web_link(servers: &[ServerEntry], source: LinkSource<'_>, raw: &str) -> LinkRoute {
    let matched = best_listed(servers, raw);
    if let Some(entry) = matched
        && let Some(link) = parse_app_link(Some(&entry.url), raw)
    {
        return LinkRoute::Open {
            server: entry.id.clone(),
            link,
        };
    }
    if let Some(origin) = Origin::parse(raw) {
        let origin_url = format!("{}://{}", origin.scheme(), origin.display_host());
        if let PastedInvite::Code(invite_code) = invite_from_input(raw, Some(&origin_url)) {
            if let Some(entry) = matched {
                return LinkRoute::Open {
                    server: entry.id.clone(),
                    link: AppLink::Invite { invite_code },
                };
            }
            if matches!(source, LinkSource::Pasted) {
                let scheme = if origin.scheme() == "https" {
                    ServerScheme::Https
                } else {
                    ServerScheme::Http
                };
                let input = ServerInput {
                    scheme,
                    host: origin.display_host(),
                };
                if let Ok(url) = canonical_server_url(&input) {
                    return LinkRoute::AddServer { url, invite_code };
                }
            }
            return LinkRoute::Browser;
        }
    }
    LinkRoute::Browser
}

/// The listed server whose address is the longest match for a web link, if any.
fn best_listed<'a>(servers: &'a [ServerEntry], raw: &str) -> Option<&'a ServerEntry> {
    let mut best: Option<(&ServerEntry, usize)> = None;
    for entry in servers {
        let Some(len) = server_match_len(&entry.url, raw) else {
            continue;
        };
        if best.is_none_or(|(_, best_len)| len > best_len) {
            best = Some((entry, len));
        }
    }
    best.map(|(entry, _)| entry)
}

fn route_deep_link(
    servers: &[ServerEntry],
    on_screen: Option<&ServerId>,
    source: LinkSource<'_>,
    has_loaded: impl Fn(&ServerId, &AppLink) -> bool,
    link: AppLink,
) -> LinkRoute {
    match source {
        LinkSource::InMessage(server) => {
            if let Some(entry) = servers.iter().find(|entry| &entry.id == server) {
                LinkRoute::Open {
                    server: entry.id.clone(),
                    link,
                }
            } else {
                LinkRoute::Ignore
            }
        }
        LinkSource::Outside | LinkSource::Pasted => {
            route_deep_from_away(servers, on_screen, has_loaded, link)
        }
    }
}

enum Need {
    Loaded,
    Inbox,
    Ask,
    Ignore,
}

fn route_deep_from_away(
    servers: &[ServerEntry],
    on_screen: Option<&ServerId>,
    has_loaded: impl Fn(&ServerId, &AppLink) -> bool,
    link: AppLink,
) -> LinkRoute {
    if servers.is_empty() {
        return LinkRoute::Ignore;
    }
    if let [entry] = servers {
        return LinkRoute::Open {
            server: entry.id.clone(),
            link,
        };
    }
    let need = match &link {
        AppLink::Community { .. } | AppLink::Channel { .. } | AppLink::Dm { .. } => Need::Loaded,
        AppLink::DmInbox => Need::Inbox,
        AppLink::Invite { .. } | AppLink::ResetPassword { .. } => Need::Ask,
        AppLink::Message { .. } => Need::Ignore,
    };
    match need {
        Need::Loaded => {
            let loaded = {
                let mut matches = servers.iter().filter(|entry| has_loaded(&entry.id, &link));
                match (matches.next(), matches.next()) {
                    (Some(entry), None) => Some(entry),
                    _ => None,
                }
            };
            if let Some(entry) = loaded {
                return LinkRoute::Open {
                    server: entry.id.clone(),
                    link,
                };
            }
            route_on_screen_or_ask(servers, on_screen, link)
        }
        Need::Inbox => route_on_screen_or_ask(servers, on_screen, link),
        Need::Ask => LinkRoute::Ask {
            servers: all_ids(servers),
            link,
        },
        Need::Ignore => LinkRoute::Ignore,
    }
}

fn route_on_screen_or_ask(
    servers: &[ServerEntry],
    on_screen: Option<&ServerId>,
    link: AppLink,
) -> LinkRoute {
    if let Some(entry) = on_screen.and_then(|id| servers.iter().find(|entry| &entry.id == id)) {
        return LinkRoute::Open {
            server: entry.id.clone(),
            link,
        };
    }
    LinkRoute::Ask {
        servers: all_ids(servers),
        link,
    }
}

fn all_ids(servers: &[ServerEntry]) -> Vec<ServerId> {
    servers.iter().map(|entry| entry.id.clone()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Conversation, MessageLink};

    const A_ID: &str = "000000000000000a";
    const B_ID: &str = "000000000000000b";
    const C_ID: &str = "000000000000000c";
    const D_ID: &str = "000000000000000d";
    const E_ID: &str = "000000000000000e";
    const GONE_ID: &str = "00000000000000ff";

    const COMMUNITY: &str = "11111111-1111-4111-8111-111111111111";
    const CHANNEL: &str = "22222222-2222-4222-8222-222222222222";
    const DM_GROUP: &str = "33333333-3333-4333-8333-333333333333";

    fn id(hex: &str) -> ServerId {
        ServerId::try_from(hex.to_owned()).unwrap()
    }

    fn server(hex: &str, url: &str) -> ServerEntry {
        ServerEntry {
            id: id(hex),
            url: url.to_owned(),
            name: None,
            account: None,
            legacy: false,
            notifications: true,
            removing: false,
            communities: Vec::new(),
            extra: serde_json::Map::new(),
        }
    }

    fn open(server: &str, link: AppLink) -> LinkRoute {
        LinkRoute::Open {
            server: id(server),
            link,
        }
    }

    fn ask(servers: &[&str], link: AppLink) -> LinkRoute {
        LinkRoute::Ask {
            servers: servers.iter().map(|hex| id(hex)).collect(),
            link,
        }
    }

    fn message_link() -> AppLink {
        AppLink::Message {
            link: MessageLink {
                community_id: Some("c1".into()),
                conversation: Conversation::Channel { id: "x1".into() },
                message_id: Some("m1".into()),
            },
            thread_parent_id: None,
        }
    }

    fn community_link() -> AppLink {
        AppLink::Community {
            community_id: COMMUNITY.into(),
        }
    }

    fn channel_link() -> AppLink {
        AppLink::Channel {
            community_id: COMMUNITY.into(),
            channel_id: CHANNEL.into(),
        }
    }

    fn dm_link() -> AppLink {
        AppLink::Dm {
            dm_group_id: DM_GROUP.into(),
        }
    }

    fn invite_link(code: &str) -> AppLink {
        AppLink::Invite {
            invite_code: code.into(),
        }
    }

    fn reset_link(token: Option<&str>) -> AppLink {
        AppLink::ResetPassword {
            token: token.map(Into::into),
        }
    }

    #[test]
    fn rule_1_web_link_under_a_listed_server_opens_there() {
        let a_id = id(A_ID);
        let b_id = id(B_ID);
        let servers = vec![
            server(A_ID, "https://chat.example.com"),
            server(B_ID, "https://chat.example.com:8443"),
            server(C_ID, "https://chat.example.com/chat"),
            server(D_ID, "http://chat.example.com"),
            server(E_ID, "https://other.example.com"),
        ];
        let cases: Vec<(String, LinkSource<'_>, Option<&ServerId>, LinkRoute)> = vec![
            (
                "https://chat.example.com/#/community/c1/channel/x1?highlight=m1".into(),
                LinkSource::Outside,
                None,
                open(A_ID, message_link()),
            ),
            (
                "https://chat.example.com:8443/#/community/c1/channel/x1?highlight=m1".into(),
                LinkSource::Outside,
                Some(&b_id),
                open(B_ID, message_link()),
            ),
            (
                "https://chat.example.com/chat/#/community/c1/channel/x1?highlight=m1".into(),
                LinkSource::Outside,
                Some(&a_id),
                open(C_ID, message_link()),
            ),
            (
                "http://chat.example.com/#/community/c1/channel/x1?highlight=m1".into(),
                LinkSource::Pasted,
                Some(&a_id),
                open(D_ID, message_link()),
            ),
            (
                "HTTPS://CHAT.EXAMPLE.COM:443/#/community/c1/channel/x1/?highlight=m1".into(),
                LinkSource::InMessage(&b_id),
                Some(&b_id),
                open(A_ID, message_link()),
            ),
            (
                "https://chat.example.com./#/community/c1/channel/x1?highlight=m1".into(),
                LinkSource::Outside,
                Some(&b_id),
                open(A_ID, message_link()),
            ),
            (
                "https://chat.example.com/community/c1/channel/x1?highlight=m1".into(),
                LinkSource::Outside,
                None,
                open(A_ID, message_link()),
            ),
        ];
        for (raw, source, on_screen, want) in cases {
            assert_eq!(
                route_link(&servers, on_screen, source, |_, _| false, &raw),
                want,
                "{raw}"
            );
        }
        for raw in [
            "https://chat.example.com.evil.com/#/community/c1/channel/x1",
            "https://chat.example.com@evil.com/#/community/c1/channel/x1",
            "https://evil.com@chat.example.com/#/community/c1/channel/x1",
            "https://user:pass@chat.example.com/#/community/c1/channel/x1",
            "https://chat.example.com:9443/#/community/c1/channel/x1",
            "http://chat.example.com.evil.com/community/c1/channel/x1",
            "https://chat.example.com/chatroom/community/c1/channel/x1",
        ] {
            assert_eq!(
                route_link(&servers, None, LinkSource::Outside, |_, _| false, raw),
                LinkRoute::Browser,
                "{raw}"
            );
        }
        assert_eq!(
            route_link(
                &servers,
                None,
                LinkSource::Outside,
                |_, _| false,
                "https://chat.example.com/#/community/c1/channel/x1?highlight=m1"
            ),
            open(A_ID, message_link())
        );
    }

    #[test]
    fn rule_2_web_invite_opens_or_adds_a_server() {
        let a_id = id(A_ID);
        let servers = vec![
            server(A_ID, "https://chat.example.com"),
            server(C_ID, "https://chat.example.com/chat"),
        ];
        let cases: Vec<(&str, LinkSource<'_>, LinkRoute)> = vec![
            (
                "https://chat.example.com/#/join/inv_1",
                LinkSource::Outside,
                open(A_ID, invite_link("inv_1")),
            ),
            (
                "https://chat.example.com/chat/#/join/inv_2",
                LinkSource::Outside,
                open(C_ID, invite_link("inv_2")),
            ),
            (
                "https://Other.Example.com:8443/chat/join/inv-3?x=1#frag",
                LinkSource::Pasted,
                LinkRoute::AddServer {
                    url: "https://other.example.com:8443".into(),
                    invite_code: "inv-3".into(),
                },
            ),
            (
                "HTTPS://Other.Example.com:443/#/join/inv-4",
                LinkSource::Pasted,
                LinkRoute::AddServer {
                    url: "https://other.example.com".into(),
                    invite_code: "inv-4".into(),
                },
            ),
            (
                "http://chat.example.com/#/join/inv-5",
                LinkSource::Pasted,
                LinkRoute::AddServer {
                    url: "http://chat.example.com".into(),
                    invite_code: "inv-5".into(),
                },
            ),
            (
                "https://bücher.example/#/join/inv-6",
                LinkSource::Pasted,
                LinkRoute::AddServer {
                    url: "https://xn--bcher-kva.example".into(),
                    invite_code: "inv-6".into(),
                },
            ),
            (
                "https://other.example.com/#/join/inv-7",
                LinkSource::Outside,
                LinkRoute::Browser,
            ),
            (
                "https://other.example.com/#/join/inv-8",
                LinkSource::InMessage(&a_id),
                LinkRoute::Browser,
            ),
            (
                "https://user:pass@other.example.com/#/join/inv-9",
                LinkSource::Pasted,
                LinkRoute::Browser,
            ),
            (
                "https://-bad.example/#/join/inv-10",
                LinkSource::Pasted,
                LinkRoute::Browser,
            ),
            (
                "https://other.example.com/#/join/bad%zz",
                LinkSource::Pasted,
                LinkRoute::Browser,
            ),
        ];
        for (raw, source, want) in cases {
            assert_eq!(
                route_link(&servers, None, source, |_, _| false, raw),
                want,
                "{raw}"
            );
        }
    }

    #[test]
    fn rule_3_other_web_links_open_in_the_browser() {
        let servers = vec![server(A_ID, "https://chat.example.com")];
        for raw in [
            "https://example.com/",
            "http://example.com/a?b=c#d",
            "https://chat.example.com/settings",
            "https://chat.example.com/",
            "https://chat.example.com/reset-password?token=t0k",
            "https://other.example.com/#/join/",
            "https://chat.example.com.evil.com/community/c1/channel/x1",
        ] {
            for source in [LinkSource::Outside, LinkSource::Pasted] {
                assert_eq!(
                    route_link(&servers, None, source, |_, _| false, raw),
                    LinkRoute::Browser,
                    "{raw}"
                );
            }
        }
    }

    #[test]
    fn rule_4_semaphore_link_in_a_message_uses_that_servers_id() {
        let a_id = id(A_ID);
        let b_id = id(B_ID);
        let gone_id = id(GONE_ID);
        let servers = vec![
            server(A_ID, "https://chat.example.com"),
            server(B_ID, "http://10.0.0.2:3000"),
        ];
        let community = format!("semaphore://community/{COMMUNITY}");
        let channel = format!("semaphore://community/{COMMUNITY}/channel/{CHANNEL}");
        let dm = format!("semaphore://direct-messages/{DM_GROUP}");
        let cases: Vec<(&str, &ServerId, LinkRoute)> = vec![
            (community.as_str(), &a_id, open(A_ID, community_link())),
            (channel.as_str(), &a_id, open(A_ID, channel_link())),
            (dm.as_str(), &a_id, open(A_ID, dm_link())),
            (
                "semaphore://direct-messages",
                &a_id,
                open(A_ID, AppLink::DmInbox),
            ),
            (
                "semaphore://join/inv_1",
                &a_id,
                open(A_ID, invite_link("inv_1")),
            ),
            (
                "semaphore://reset-password?token=t0k",
                &a_id,
                open(A_ID, reset_link(Some("t0k"))),
            ),
            (community.as_str(), &b_id, open(B_ID, community_link())),
            (community.as_str(), &gone_id, LinkRoute::Ignore),
            ("semaphore://join/inv_1", &gone_id, LinkRoute::Ignore),
        ];
        for (raw, from, want) in cases {
            assert_eq!(
                route_link(
                    &servers,
                    Some(&a_id),
                    LinkSource::InMessage(from),
                    |_, _| true,
                    raw
                ),
                want,
                "{raw}"
            );
        }
    }

    #[test]
    fn rule_5_semaphore_links_from_outside_or_pasted_pick_a_server() {
        let a_id = id(A_ID);
        let b_id = id(B_ID);
        let gone_id = id(GONE_ID);
        let servers = vec![
            server(B_ID, "http://10.0.0.2:3000"),
            server(A_ID, "https://chat.example.com"),
        ];
        let community = format!("semaphore://community/{COMMUNITY}");
        let channel = format!("semaphore://community/{COMMUNITY}/channel/{CHANNEL}");
        let dm = format!("semaphore://direct-messages/{DM_GROUP}");
        let inbox = "semaphore://direct-messages";
        let invite = "semaphore://join/inv_1";
        let reset = "semaphore://reset-password?token=t0k";

        let all_links = [
            (community.as_str(), community_link()),
            (channel.as_str(), channel_link()),
            (dm.as_str(), dm_link()),
            (inbox, AppLink::DmInbox),
            (invite, invite_link("inv_1")),
            (reset, reset_link(Some("t0k"))),
        ];

        for source in [LinkSource::Outside, LinkSource::Pasted] {
            for (raw, _) in &all_links {
                assert_eq!(
                    route_link(&[], Some(&a_id), source, |_, _| true, raw),
                    LinkRoute::Ignore,
                    "{raw}"
                );
            }
            let one = vec![server(A_ID, "https://chat.example.com")];
            for (raw, want_link) in &all_links {
                assert_eq!(
                    route_link(&one, None, source, |_, _| true, raw),
                    open(A_ID, want_link.clone()),
                    "{raw}"
                );
            }
        }

        let cases: Vec<(&str, Option<&ServerId>, &'static [&'static str], LinkRoute)> = vec![
            (
                community.as_str(),
                Some(&a_id),
                &[],
                open(A_ID, community_link()),
            ),
            (
                community.as_str(),
                Some(&gone_id),
                &[],
                ask(&[B_ID, A_ID], community_link()),
            ),
            (
                community.as_str(),
                None,
                &[],
                ask(&[B_ID, A_ID], community_link()),
            ),
            (
                community.as_str(),
                Some(&b_id),
                &[A_ID],
                open(A_ID, community_link()),
            ),
            (
                community.as_str(),
                None,
                &[B_ID],
                open(B_ID, community_link()),
            ),
            (
                community.as_str(),
                Some(&a_id),
                &[B_ID, A_ID],
                open(A_ID, community_link()),
            ),
            (
                community.as_str(),
                None,
                &[B_ID, A_ID],
                ask(&[B_ID, A_ID], community_link()),
            ),
            (
                community.as_str(),
                Some(&gone_id),
                &[B_ID, A_ID],
                ask(&[B_ID, A_ID], community_link()),
            ),
            (
                channel.as_str(),
                Some(&a_id),
                &[],
                open(A_ID, channel_link()),
            ),
            (channel.as_str(), None, &[A_ID], open(A_ID, channel_link())),
            (dm.as_str(), Some(&b_id), &[], open(B_ID, dm_link())),
            (
                dm.as_str(),
                None,
                &[B_ID, A_ID],
                ask(&[B_ID, A_ID], dm_link()),
            ),
        ];
        for (raw, on_screen, ids, want) in cases {
            assert_eq!(
                route_link(
                    &servers,
                    on_screen,
                    LinkSource::Outside,
                    |server: &ServerId, _: &AppLink| ids.contains(&server.as_str()),
                    raw
                ),
                want,
                "{raw} on screen {on_screen:?} with loaded {ids:?}"
            );
        }

        let inbox_cases: Vec<(Option<&ServerId>, LinkRoute)> = vec![
            (Some(&b_id), open(B_ID, AppLink::DmInbox)),
            (Some(&a_id), open(A_ID, AppLink::DmInbox)),
            (Some(&gone_id), ask(&[B_ID, A_ID], AppLink::DmInbox)),
            (None, ask(&[B_ID, A_ID], AppLink::DmInbox)),
        ];
        for (on_screen, want) in inbox_cases {
            assert_eq!(
                route_link(&servers, on_screen, LinkSource::Outside, |_, _| true, inbox),
                want,
                "dm inbox on screen {on_screen:?}"
            );
        }

        for source in [LinkSource::Outside, LinkSource::Pasted] {
            assert_eq!(
                route_link(&servers, Some(&a_id), source, |_, _| true, invite),
                ask(&[B_ID, A_ID], invite_link("inv_1"))
            );
            assert_eq!(
                route_link(&servers, Some(&a_id), source, |_, _| true, reset),
                ask(&[B_ID, A_ID], reset_link(Some("t0k")))
            );
        }
    }

    #[test]
    fn rule_6_other_malformed_and_over_long_input_is_ignored() {
        let a_id = id(A_ID);
        let servers = vec![server(A_ID, "https://chat.example.com")];
        let long_web = format!(
            "https://chat.example.com/#/community/c1/channel/x1?highlight={}",
            "a".repeat(2100)
        );
        let long_deep = format!("semaphore://community/{}", "a".repeat(2100));
        let long_invite = format!("https://example.com/#/join/{}", "a".repeat(2100));
        let cases = [
            "",
            "   ",
            "not a link",
            "ftp://chat.example.com/x",
            "mailto:a@b.example",
            "javascript:alert(1)",
            "semaphore://community/not-a-uuid",
            "semaphore://",
            "semaphore://join/",
            "https://",
            "https://?x",
            "https://[::1",
            "https://chat.example.com:notaport/#/community/c1/channel/x1",
            "\0",
            "\u{202e}",
            "🦀",
            long_web.as_str(),
            long_deep.as_str(),
            long_invite.as_str(),
        ];
        for raw in cases {
            for (source, on_screen) in [
                (LinkSource::Outside, None),
                (LinkSource::Pasted, None),
                (LinkSource::InMessage(&a_id), Some(&a_id)),
            ] {
                assert_eq!(
                    route_link(&servers, on_screen, source, |_, _| false, raw),
                    LinkRoute::Ignore,
                    "{raw:?}"
                );
            }
        }
    }

    #[test]
    fn debug_does_not_show_invite_codes_or_reset_tokens() {
        let routes = [
            LinkRoute::Open {
                server: id(A_ID),
                link: invite_link("secret-code"),
            },
            LinkRoute::Ask {
                servers: vec![id(A_ID)],
                link: reset_link(Some("secret-token")),
            },
            LinkRoute::AddServer {
                url: "https://other.example.com".into(),
                invite_code: "secret-code".into(),
            },
        ];
        for route in routes {
            let shown = format!("{route:?}");
            assert!(!shown.contains("secret-code"), "{shown}");
            assert!(!shown.contains("secret-token"), "{shown}");
        }
    }

    #[test]
    fn spaces_around_a_pasted_link_are_ignored() {
        let servers = vec![
            server(A_ID, "https://chat.example.com"),
            server(B_ID, "https://b.example.com"),
        ];
        for (raw, expected) in [
            (
                " https://b.example.com/#/join/inv_1\n",
                open(
                    B_ID,
                    AppLink::Invite {
                        invite_code: "inv_1".into(),
                    },
                ),
            ),
            (
                "\tsemaphore://direct-messages ",
                open(A_ID, AppLink::DmInbox),
            ),
            ("  ", LinkRoute::Ignore),
        ] {
            let on_screen = id(A_ID);
            let got = route_link(
                &servers,
                Some(&on_screen),
                LinkSource::Pasted,
                |_, _| false,
                raw,
            );
            assert_eq!(got, expected, "{raw:?}");
        }
    }
}
