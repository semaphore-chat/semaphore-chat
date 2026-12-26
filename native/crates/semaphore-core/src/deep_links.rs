//! Links into the app: `semaphore://` deep links, this server's web links, and the links the app
//! copies for a message or a channel.
//!
//! The `semaphore://` parser is a port of `frontend/electron/deep-link-parser.ts`, and for the same
//! reason it is strict: once the scheme is registered, any program on the machine (any app on a
//! phone) can hand us a string. A deep link names no server: it opens on the one signed in to.
//!
//! [`parse_app_link`] reads either kind, so a client has one entry point for links opened from
//! outside and links tapped in a message. A web link counts only when it is under the server this
//! client uses (scheme, host and port, parsed: `crate::links::parse_message_link`).

use crate::links::{id, parse_message_link_with_thread};
use crate::model::{Conversation, MessageLink};

/// `DeepLinkRoute` in `deep-link-parser.ts`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeepLink {
    Community {
        community_id: String,
    },
    Channel {
        community_id: String,
        channel_id: String,
    },
    DmInbox,
    Dm {
        dm_group_id: String,
    },
    Invite {
        invite_code: String,
    },
    /// `semaphore://reset-password?token=...`: the reset screen, signed out.
    ResetPassword {
        token: Option<String>,
    },
}

impl DeepLink {
    /// What kind of link it is, for a log line: never its ids, invite code or token.
    pub fn kind(&self) -> &'static str {
        match self {
            DeepLink::Community { .. } => "community",
            DeepLink::Channel { .. } => "channel",
            DeepLink::DmInbox => "dm-inbox",
            DeepLink::Dm { .. } => "dm",
            DeepLink::Invite { .. } => "invite",
            DeepLink::ResetPassword { .. } => "reset-password",
        }
    }
}

/// Where a link into the app goes: a `semaphore://` link's place, or a message (or conversation)
/// on this server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppLink {
    Community {
        community_id: String,
    },
    Channel {
        community_id: String,
        channel_id: String,
    },
    DmInbox,
    Dm {
        dm_group_id: String,
    },
    Invite {
        invite_code: String,
    },
    ResetPassword {
        token: Option<String>,
    },
    /// One of this server's web links: a channel or DM, at a message when it names one, and in
    /// a thread when it carries the web's `thread=` (the thread's first message).
    Message {
        link: MessageLink,
        thread_parent_id: Option<String>,
    },
}

impl AppLink {
    /// What kind of link it is, for a log line: never its ids, invite code or token.
    pub fn kind(&self) -> &'static str {
        match self {
            AppLink::Community { .. } => "community",
            AppLink::Channel { .. } => "channel",
            AppLink::DmInbox => "dm-inbox",
            AppLink::Dm { .. } => "dm",
            AppLink::Invite { .. } => "invite",
            AppLink::ResetPassword { .. } => "reset-password",
            AppLink::Message { .. } => "message",
        }
    }
}

impl From<DeepLink> for AppLink {
    fn from(link: DeepLink) -> Self {
        match link {
            DeepLink::Community { community_id } => AppLink::Community { community_id },
            DeepLink::Channel {
                community_id,
                channel_id,
            } => AppLink::Channel {
                community_id,
                channel_id,
            },
            DeepLink::DmInbox => AppLink::DmInbox,
            DeepLink::Dm { dm_group_id } => AppLink::Dm { dm_group_id },
            DeepLink::Invite { invite_code } => AppLink::Invite { invite_code },
            DeepLink::ResetPassword { token } => AppLink::ResetPassword { token },
        }
    }
}

pub(crate) const MAX_URL_LENGTH: usize = 2048;
const MAX_SEGMENT_LENGTH: usize = 200;

/// What `URL#hostname` calls the authority's name, lowercased. This parser has no `URL` to lean on,
/// so a link with credentials or a port fails closed rather than being normalised. (A deep link's
/// "host" is its route name: a port on one is never meaningful.)
fn deep_link_host(authority: &str) -> Option<String> {
    if authority.is_empty() || authority.contains(['@', ':', '[', ']', '%', '\\']) {
        return None;
    }
    Some(authority.to_ascii_lowercase())
}

/// `%xx` escapes decoded, or `None` for a broken escape or bytes that are not UTF-8.
pub fn percent_decode(segment: &str) -> Option<String> {
    let bytes = segment.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let hex = segment.get(index + 1..index + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            index += 3;
        } else {
            out.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(out).ok()
}

fn is_safe_segment(segment: &str) -> bool {
    !segment.is_empty()
        && segment.len() <= MAX_SEGMENT_LENGTH
        && !segment.contains(['/', '\\'])
        && segment != "."
        && segment != ".."
        && !segment
            .chars()
            .any(|c| (c as u32) <= 0x1f || c as u32 == 0x7f)
}

/// A UUID in its 8-4-4-4-12 hex form.
pub fn is_uuid(value: &str) -> bool {
    const GROUPS: [usize; 5] = [8, 4, 4, 4, 12];
    let parts: Vec<&str> = value.split('-').collect();
    parts.len() == GROUPS.len()
        && parts.iter().zip(GROUPS).all(|(part, length)| {
            part.len() == length && part.chars().all(|c| c.is_ascii_hexdigit())
        })
}

/// `?token=` from a query string: percent-decoded, and only when it looks like a reset token (a
/// graphic, slash-free string of at most 128 characters). Anything else reads as no token, which
/// the screen reports as a missing or invalid link.
pub fn reset_query_token(query: &str) -> Option<String> {
    let raw = query.split('&').find_map(|pair| {
        pair.strip_prefix("token=")
            .or_else(|| pair.strip_prefix("amp;token="))
    })?;
    let token = percent_decode(raw)?;
    let length = token.chars().count();
    (length > 0
        && length <= 128
        && !token.contains(['/', '\\'])
        && token.chars().all(|c| c.is_ascii_graphic()))
    .then_some(token)
}

/// A typed route for an exact, well-formed `semaphore://` link, and `None` for anything else. Drop
/// `None` with a log and do nothing further. Never panics.
pub fn parse_deep_link(raw: &str) -> Option<DeepLink> {
    if raw.is_empty() || raw.len() > MAX_URL_LENGTH {
        return None;
    }
    let (scheme, rest) = raw.split_once("://")?;
    if !scheme.eq_ignore_ascii_case("semaphore") {
        return None;
    }
    let without_fragment = rest.split('#').next().unwrap_or(rest);
    let (rest, query) = without_fragment
        .split_once('?')
        .unwrap_or((without_fragment, ""));
    let (authority, path) = match rest.find('/') {
        Some(slash) => rest.split_at(slash),
        None => (rest, ""),
    };
    let host = deep_link_host(authority)?;
    let parts = path
        .split('/')
        .filter(|part| !part.is_empty())
        .map(percent_decode)
        .collect::<Option<Vec<String>>>()?;
    if !parts.iter().all(|part| is_safe_segment(part)) {
        return None;
    }
    let parts: Vec<&str> = parts.iter().map(String::as_str).collect();
    match (host.as_str(), parts.as_slice()) {
        ("community", [community]) if is_uuid(community) => Some(DeepLink::Community {
            community_id: (*community).to_owned(),
        }),
        ("community", [community, "channel", channel])
            if is_uuid(community) && is_uuid(channel) =>
        {
            Some(DeepLink::Channel {
                community_id: (*community).to_owned(),
                channel_id: (*channel).to_owned(),
            })
        }
        ("direct-messages", []) => Some(DeepLink::DmInbox),
        ("direct-messages", [group]) if is_uuid(group) => Some(DeepLink::Dm {
            dm_group_id: (*group).to_owned(),
        }),
        ("join", [code]) if crate::community_forms::is_invite_code(code) => {
            Some(DeepLink::Invite {
                invite_code: (*code).to_owned(),
            })
        }
        ("reset-password", []) => Some(DeepLink::ResetPassword {
            token: reset_query_token(query),
        }),
        _ => None,
    }
}

/// Where `raw` goes in the app: a `semaphore://` link (on whatever server is signed in), or one of
/// the web's links to a channel, DM or message under `server_url`. `None` for anything else,
/// including another server's link: that one is a plain web link, for the browser.
pub fn parse_app_link(server_url: Option<&str>, raw: &str) -> Option<AppLink> {
    if raw.len() > MAX_URL_LENGTH {
        return None;
    }
    if let Some(link) = parse_deep_link(raw) {
        return Some(link.into());
    }
    let (link, thread_parent_id) = parse_message_link_with_thread(server_url?, raw)?;
    Some(AppLink::Message {
        link,
        thread_parent_id,
    })
}

/// The server's address with no trailing slash: what the web's links start with.
fn base(server_url: &str) -> Option<&str> {
    let base = server_url.trim().trim_end_matches('/');
    let rest = ["https://", "http://"].iter().find_map(|scheme| {
        base.get(..scheme.len())
            .filter(|head| head.eq_ignore_ascii_case(scheme))
            .map(|_| &base[scheme.len()..])
    })?;
    (!rest.is_empty() && !rest.contains(['?', '#', '@'])).then_some(base)
}

/// The web's link to a message, as a browser opens it (its `HashRouter` form):
/// `https://host/#/community/C/channel/X?highlight=M`, or `/direct-messages?group=G&highlight=M`.
/// A reply in a thread links to the thread, at its first message (`highlight=P&thread=P`), as the
/// web's own notification links do. `None` for an id the server would not have made, a thread as
/// the conversation (give the channel or DM it is in), or a channel with no community.
pub fn message_link_url(
    server_url: &str,
    community_id: Option<&str>,
    conversation: &Conversation,
    message_id: &str,
    thread_parent_id: Option<&str>,
) -> Option<String> {
    let base = base(server_url)?;
    let target = match thread_parent_id {
        Some(parent) => {
            let parent = id(parent)?;
            format!("highlight={parent}&thread={parent}")
        }
        None => format!("highlight={}", id(message_id)?),
    };
    match conversation {
        Conversation::Channel { id: channel } => Some(format!(
            "{base}/#/community/{}/channel/{}?{target}",
            id(community_id?)?,
            id(channel)?
        )),
        Conversation::DirectMessage { id: group } => Some(format!(
            "{base}/#/direct-messages?group={}&{target}",
            id(group)?
        )),
        Conversation::Thread { .. } => None,
    }
}

/// The web's link to a channel: `https://host/#/community/C/channel/X`, as the web's voice
/// channel link is (`frontend/src/utils/voiceChannelLink.ts`).
pub fn channel_link_url(server_url: &str, community_id: &str, channel_id: &str) -> Option<String> {
    Some(format!(
        "{}/#/community/{}/channel/{}",
        base(server_url)?,
        id(community_id)?,
        id(channel_id)?
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SERVER: &str = "https://chat.example";
    const UUID: &str = "123e4567-e89b-12d3-a456-426614174000";
    const UUID2: &str = "00000000-0000-4000-8000-000000000001";

    fn message(
        community: Option<&str>,
        conversation: Conversation,
        message: Option<&str>,
        thread: Option<&str>,
    ) -> Option<AppLink> {
        Some(AppLink::Message {
            link: MessageLink {
                community_id: community.map(Into::into),
                conversation,
                message_id: message.map(Into::into),
            },
            thread_parent_id: thread.map(Into::into),
        })
    }

    #[test]
    fn deep_links_read_as_app_links() {
        assert_eq!(
            parse_app_link(
                None,
                &format!("semaphore://community/{UUID}/channel/{UUID2}")
            ),
            Some(AppLink::Channel {
                community_id: UUID.into(),
                channel_id: UUID2.into()
            })
        );
        assert_eq!(
            parse_app_link(Some(SERVER), "semaphore://direct-messages"),
            Some(AppLink::DmInbox)
        );
        assert_eq!(
            parse_app_link(None, "semaphore://join/aB3_-x"),
            Some(AppLink::Invite {
                invite_code: "aB3_-x".into()
            })
        );
        assert_eq!(
            parse_app_link(None, "semaphore://reset-password?token=t0k"),
            Some(AppLink::ResetPassword {
                token: Some("t0k".into())
            })
        );
    }

    #[test]
    fn this_servers_web_links_read_as_messages() {
        assert_eq!(
            parse_app_link(
                Some(SERVER),
                "https://chat.example/#/community/c1/channel/x1?highlight=m1"
            ),
            message(
                Some("c1"),
                Conversation::Channel { id: "x1".into() },
                Some("m1"),
                None
            )
        );
        assert_eq!(
            parse_app_link(
                Some(SERVER),
                "https://chat.example/#/community/c1/channel/x1?highlight=p1&thread=p1"
            ),
            message(
                Some("c1"),
                Conversation::Channel { id: "x1".into() },
                Some("p1"),
                Some("p1")
            )
        );
        // Signed out there is no server to compare with: a web link is nobody's.
        assert_eq!(
            parse_app_link(None, "https://chat.example/#/community/c1/channel/x1"),
            None
        );
        // Another server's link is a web link.
        assert_eq!(
            parse_app_link(
                Some(SERVER),
                "https://chat.example.evil.com/#/community/c1/channel/x1"
            ),
            None
        );
        // A thread id the server would not have made is dropped; the rest of the link still opens,
        // as it did before `thread=` was read.
        for thread in ["../x", "", "a%2fb"] {
            assert_eq!(
                parse_app_link(
                    Some(SERVER),
                    &format!(
                        "https://chat.example/#/community/c1/channel/x1?highlight=m1&thread={thread}"
                    )
                ),
                message(
                    Some("c1"),
                    Conversation::Channel { id: "x1".into() },
                    Some("m1"),
                    None
                ),
                "{thread:?}"
            );
        }
        assert_eq!(
            crate::links::parse_message_link(
                SERVER,
                "https://chat.example/#/community/c1/channel/x1?highlight=m1&thread="
            ),
            Some(MessageLink {
                community_id: Some("c1".into()),
                conversation: Conversation::Channel { id: "x1".into() },
                message_id: Some("m1".into()),
            }),
            "desktop's parser keeps the link"
        );
    }

    /// Self-hosted servers often sit on a port of their own: the port is part of the match, not a
    /// reason to refuse (only a `semaphore://` link refuses a port).
    #[test]
    fn a_server_on_its_own_port_keeps_its_links() {
        let server = "https://chat.example:8443";
        assert_eq!(
            parse_app_link(
                Some(server),
                "https://chat.example:8443/#/community/c1/channel/x1?highlight=m1"
            ),
            message(
                Some("c1"),
                Conversation::Channel { id: "x1".into() },
                Some("m1"),
                None
            )
        );
        for other in [
            "https://chat.example/#/community/c1/channel/x1",
            "https://chat.example:9443/#/community/c1/channel/x1",
            "http://chat.example:8443/#/community/c1/channel/x1",
        ] {
            assert_eq!(parse_app_link(Some(server), other), None, "{other}");
        }
        assert_eq!(
            parse_app_link(None, &format!("semaphore://community:8443/{UUID}")),
            None
        );
        let built = message_link_url(
            server,
            Some("c1"),
            &Conversation::Channel { id: "x1".into() },
            "m1",
            None,
        )
        .unwrap();
        assert_eq!(
            built,
            "https://chat.example:8443/#/community/c1/channel/x1?highlight=m1"
        );
    }

    #[test]
    fn built_links_read_back_as_what_they_were_built_from() {
        for server in [
            SERVER,
            "https://chat.example/",
            "http://localhost:3000",
            "https://host.example/chat",
        ] {
            let channel = Conversation::Channel { id: "x1".into() };
            let dm = Conversation::DirectMessage { id: "g1".into() };
            let cases = [
                (Some("c1"), channel.clone(), "m1", None, Some("m1")),
                (Some("c1"), channel.clone(), "r1", Some("p1"), Some("p1")),
                (None, dm.clone(), "m2", None, Some("m2")),
                (None, dm.clone(), "r2", Some("p2"), Some("p2")),
            ];
            for (community, conversation, message_id, thread, highlight) in cases {
                let url = message_link_url(server, community, &conversation, message_id, thread)
                    .unwrap_or_else(|| panic!("{server} {conversation:?}"));
                assert_eq!(
                    parse_app_link(Some(server), &url),
                    message(community, conversation.clone(), highlight, thread),
                    "{url}"
                );
            }
            let url = channel_link_url(server, "c1", "x1").unwrap();
            assert_eq!(
                parse_app_link(Some(server), &url),
                message(Some("c1"), channel, None, None),
                "{url}"
            );
        }
    }

    #[test]
    fn builders_refuse_what_the_server_would_not_have_made() {
        let channel = Conversation::Channel { id: "x1".into() };
        assert_eq!(
            message_link_url(SERVER, None, &channel, "m1", None),
            None,
            "a channel with no community"
        );
        assert_eq!(
            message_link_url(SERVER, Some("c1"), &channel, "../m", None),
            None
        );
        assert_eq!(
            message_link_url(
                SERVER,
                None,
                &Conversation::Thread {
                    parent_message_id: "p".into()
                },
                "m",
                None
            ),
            None
        );
        assert_eq!(channel_link_url(SERVER, "c1", "x/1"), None);
        assert_eq!(channel_link_url("not a url", "c1", "x1"), None);
        assert_eq!(channel_link_url("ftp://chat.example", "c1", "x1"), None);
    }

    #[test]
    fn hostile_input_is_refused() {
        let long = format!("{SERVER}/#/community/c1/channel/{}", "x".repeat(3000));
        for bad in [
            "",
            "javascript:alert(1)",
            "https://chat.example@evil.example/#/community/c1/channel/x1",
            "https://evil.example/#/community/c1/channel/x1",
            "https://chat.example/#/community/c%2f1/channel/x1",
            "https://chat.example/#/community/../channel/x1",
            "semaphore://community/not-a-uuid",
            "semaphore://user@community/x",
            long.as_str(),
        ] {
            assert_eq!(parse_app_link(Some(SERVER), bad), None, "{bad:?}");
        }
    }
}
