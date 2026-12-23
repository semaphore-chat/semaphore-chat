//! Whether a notification the server sent should raise an OS notification, and with what sound.
//! Pure: everything it reads is in [`NotifyInput`], so the rules are tested as a table.
//!
//! The server has already applied most rules before it sends `newNotification`: it never notifies
//! the author, a muted channel gets nothing (not even a mention), `mentions` channels get no
//! channel-message notifications, and `dmNotifications: false` stops DM ones. Core checks those
//! again from what it has cached, because a setting changed on another device may not have reached
//! the server's decision yet, and adds what the server leaves to the client, as the web's
//! `useNotificationSideEffects` does:
//!
//! 1. once per notification id (a reconnect can replay one);
//! 2. not when already read, nor for this user's own message;
//! 3. not shown when desktop notifications are off (`desktopEnabled`), but
//!    its sound still plays when `playSound` is on (`Verdict::SoundOnly`);
//! 4. DMs only with `dmNotifications`; a channel's level (its own, else the default): `Muted`
//!    stops everything, `Mentions` stops channel messages; thread replies ignore the level;
//! 5. not while the window is focused on that conversation (its channel or DM is the main view,
//!    or its thread is the open thread);
//! 6. not during do-not-disturb, DMs included.
//!
//! Sound: none without `playSound`. The `default` sound type picks one by kind as the web does
//! (a DM its own, a mention or thread reply the mention sound, a channel message the default);
//! `mention` or `dm` is the user's choice for every kind.

use crate::commands::notify::{friend_request_alert, friend_request_tag, tag_for};
use crate::model::{
    CallCancelReason, Conversation, FriendRequestAlert, MessageLink, NotificationKind,
    NotificationSettings, NotifyLevel, NotifySound, OsNotification, PushPayload, PushedCallCancel,
    PushedCallRing, UserView,
};
use serde_json::Value;

/// The most a decrypted push payload may be. The backend's body is 100 characters (the web's
/// `formatPushBody`), so this leaves room for the ids, the action token and the envelope, and
/// bounds what a push service can hand the decoder. A longer one is dropped, not logged.
pub const MAX_PUSH_PAYLOAD_BYTES: usize = 4096;

/// One OS notification from a decrypted Web Push payload, or `None` when the bytes are not one.
///
/// The server encrypts this JSON to the device's subscription (`aes128gcm`, RFC 8291); a
/// UnifiedPush connector decrypts it before the app sees it:
///
/// ```text
/// {"title": "...", "body": "...", "tag": "<notificationId>",
///  "data": {"notificationId": "...", "channelId": "...", "communityId": "...",
///           "directMessageGroupId": "...", "type": "USER_MENTION",
///           "markReadToken": "...", "messageId": "...", "parentMessageId": "..."}}
/// ```
///
/// The ids may be `null` where they do not apply; `markReadToken` is for the PWA's action button
/// and is ignored here. Nothing is trusted: malformed JSON, a payload over
/// [`MAX_PUSH_PAYLOAD_BYTES`], a missing notification id, and no channel or DM all give `None`.
/// The title and body are never logged.
///
/// The push carries no notification settings, so `sound` is [`decide`]'s choice by kind with the
/// server's defaults: the receiving host must honour the user's sound-off setting, because the
/// payload's kind-based sound ignores it.
pub fn from_push_payload(bytes: &[u8]) -> Option<OsNotification> {
    if bytes.len() > MAX_PUSH_PAYLOAD_BYTES {
        return None;
    }
    let payload: Value = serde_json::from_slice(bytes).ok()?;
    let title = payload.get("title").and_then(Value::as_str)?;
    let body = payload
        .get("body")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let data = payload.get("data")?;
    let id = pushed_str(data, "notificationId")?;
    let conversation = match (
        pushed_str(data, "channelId"),
        pushed_str(data, "directMessageGroupId"),
    ) {
        (Some(channel_id), _) => Conversation::Channel {
            id: channel_id.to_owned(),
        },
        (None, Some(group_id)) => Conversation::DirectMessage {
            id: group_id.to_owned(),
        },
        (None, None) => return None,
    };
    // One per conversation, as a socket notification's: a newer one replaces it.
    let tag = tag_for(&conversation)?;
    let kind = kind_from_push(data);
    let is_group = match &conversation {
        Conversation::Channel { .. } => true,
        _ => data
            .get("isGroup")
            .and_then(Value::as_bool)
            .unwrap_or(false),
    };
    let sound = match kind {
        NotificationKind::DirectMessage => NotifySound::Dm,
        NotificationKind::Mention
        | NotificationKind::MentionEveryone
        | NotificationKind::ThreadReply => NotifySound::Mention,
        NotificationKind::ChannelMessage | NotificationKind::IncomingCall => NotifySound::Default,
    };
    Some(OsNotification {
        id: id.to_owned(),
        tag,
        kind,
        title: title.to_owned(),
        body: body.to_owned(),
        link: MessageLink {
            community_id: pushed_str(data, "communityId").map(str::to_owned),
            conversation,
            message_id: pushed_str(data, "messageId").map(str::to_owned),
        },
        parent_message_id: pushed_str(data, "parentMessageId").map(str::to_owned),
        sound: Some(sound),
        // Newer servers name the sender and the conversation; an older one leaves them out.
        sender: pushed_str(data, "authorId").map(|author_id| UserView {
            id: author_id.to_owned(),
            username: pushed_str(data, "authorUsername")
                .unwrap_or_default()
                .to_owned(),
            display_name: pushed_str(data, "authorName").map(str::to_owned),
            avatar_file_id: pushed_str(data, "authorAvatarFileId").map(str::to_owned),
        }),
        conversation_title: pushed_str(data, "conversationName").map(str::to_owned),
        is_group,
        sent_at_ms: data.get("sentAt").and_then(Value::as_i64),
    })
}

/// The DM call payloads' schema version this build reads (`DM_CALL_PUSH_VERSION`).
pub const DM_CALL_PUSH_VERSION: u64 = 1;

/// What a decrypted Web Push payload is, or `None` when it is none this build understands.
///
/// A message notification is [`from_push_payload`]'s. The DM call payloads (#1001) are told apart
/// by `data.type` and carry no notification id, which is why builds before them drop them:
///
/// ```text
/// {"title", "body", "tag": "dm-call:<dmGroupId>",
///  "data": {"type": "DM_CALL_RING", "v": 1, "directMessageGroupId", "callerId", "callerName",
///           "isGroup", "startedAt", "expiresAt", "declineToken"?}}
/// {"title", "body", "tag",
///  "data": {"type": "DM_CALL_CANCEL", "v": 1, "directMessageGroupId",
///           "reason": "ended" | "declined" | "answered", "callerName", "startedAt"?}}
/// ```
///
/// The test push (`POST /api/push/test`) is `{"title", "body", "tag": "test-<ms>",
/// "data": {"type": "TEST"}}` and becomes [`PushPayload::Test`]. A read push is
///
/// ```text
/// {"title": "", "body": "", "data": {"type": "NOTIFICATIONS_READ", "v": 1,
///  "scope": "channel" | "directMessage" | "all", "readUpTo": <epoch ms>, "channelId"?,
///  "directMessageGroupId"?}}
/// ```
///
/// and becomes [`PushPayload::Read`] with the conversation's tag, or `None` for all.
///
/// Friend requests (#1251, see the wire contract) are `data.type` `FRIEND_REQUEST`, which becomes
/// [`PushPayload::FriendRequest`], and `FRIEND_REQUEST_WITHDRAWN`; both `v` 1, ids UUIDs.
///
/// Compatibility: a call payload with a `v` above [`DM_CALL_PUSH_VERSION`] (or none) is dropped,
/// and a read payload with a `v` above 1 or a scope missing its id; as is an unknown `type` with
/// no notification id. An unknown cancel `reason` still stops the ring. The same
/// [`MAX_PUSH_PAYLOAD_BYTES`] cap applies, and nothing is logged.
pub fn parse_push(bytes: &[u8]) -> Option<PushPayload> {
    if bytes.len() > MAX_PUSH_PAYLOAD_BYTES {
        return None;
    }
    let payload: Value = serde_json::from_slice(bytes).ok()?;
    let data = payload.get("data")?;
    match data.get("type").and_then(Value::as_str) {
        Some("DM_CALL_RING") => call_ring(data).map(|ring| PushPayload::CallRing { ring }),
        Some("DM_CALL_CANCEL") => {
            call_cancel(data).map(|cancel| PushPayload::CallCancel { cancel })
        }
        Some("NOTIFICATIONS_READ") => read_push(data),
        Some("FRIEND_REQUEST") => {
            friend_request_push(data).map(|request| PushPayload::FriendRequest { request })
        }
        Some("FRIEND_REQUEST_WITHDRAWN") => friend_request_withdrawn(data),
        Some("TEST") => Some(PushPayload::Test {
            title: payload.get("title").and_then(Value::as_str)?.to_owned(),
            body: payload
                .get("body")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
        }),
        _ => from_push_payload(bytes).map(|notification| PushPayload::Message { notification }),
    }
}

/// The friend request payloads' schema version this build reads (`FRIEND_REQUEST_PUSH_VERSION`).
pub const FRIEND_REQUEST_PUSH_VERSION: u64 = 1;

fn friend_request_version_ok(data: &Value) -> bool {
    data.get("v")
        .and_then(Value::as_u64)
        .is_some_and(|v| (1..=FRIEND_REQUEST_PUSH_VERSION).contains(&v))
}

/// A field that is a hyphenated UUID, as the backend's ids are.
fn pushed_id<'a>(data: &'a Value, key: &str) -> Option<&'a str> {
    pushed_str(data, key).filter(|id| id.len() == 36 && uuid::Uuid::parse_str(id).is_ok())
}

/// The title and body are core's own, from the sender's name alone: the payload's are not read.
fn friend_request_push(data: &Value) -> Option<FriendRequestAlert> {
    if !friend_request_version_ok(data) {
        return None;
    }
    let name = pushed_str(data, "senderName")?;
    let sender = UserView {
        id: pushed_id(data, "senderId")?.to_owned(),
        username: name.to_owned(),
        display_name: Some(name.to_owned()),
        avatar_file_id: pushed_id(data, "senderAvatarFileId").map(str::to_owned),
    };
    friend_request_alert(
        pushed_id(data, "friendshipId")?,
        sender,
        data.get("sentAt")
            .and_then(Value::as_i64)
            .unwrap_or_default(),
    )
}

fn friend_request_withdrawn(data: &Value) -> Option<PushPayload> {
    if !friend_request_version_ok(data) {
        return None;
    }
    let friendship_id = pushed_id(data, "friendshipId")?;
    Some(PushPayload::FriendRequestWithdrawn {
        friendship_id: friendship_id.to_owned(),
        tag: friend_request_tag(friendship_id),
    })
}

/// The read push's schema version this build reads.
const NOTIFICATIONS_READ_PUSH_VERSION: u64 = 1;

fn read_push(data: &Value) -> Option<PushPayload> {
    if !data
        .get("v")
        .and_then(Value::as_u64)
        .is_some_and(|v| (1..=NOTIFICATIONS_READ_PUSH_VERSION).contains(&v))
    {
        return None;
    }
    let tag = match data.get("scope").and_then(Value::as_str) {
        Some("channel") => Some(tag_for(&Conversation::Channel {
            id: pushed_str(data, "channelId")?.to_owned(),
        })?),
        Some("directMessage") => Some(tag_for(&Conversation::DirectMessage {
            id: pushed_str(data, "directMessageGroupId")?.to_owned(),
        })?),
        Some("all") => None,
        _ => return None,
    };
    Some(PushPayload::Read {
        tag,
        read_up_to_ms: data.get("readUpTo").and_then(Value::as_i64),
    })
}

/// The version check every call payload passes first: an integer no newer than this build's.
fn call_version_ok(data: &Value) -> bool {
    data.get("v")
        .and_then(Value::as_u64)
        .is_some_and(|v| (1..=DM_CALL_PUSH_VERSION).contains(&v))
}

fn call_ring(data: &Value) -> Option<PushedCallRing> {
    if !call_version_ok(data) {
        return None;
    }
    let started_at_ms = data.get("startedAt").and_then(Value::as_u64)?;
    let expires_at_ms = data.get("expiresAt").and_then(Value::as_u64)?;
    if expires_at_ms <= started_at_ms {
        return None;
    }
    Some(PushedCallRing {
        dm_group_id: pushed_str(data, "directMessageGroupId")?.to_owned(),
        caller_id: pushed_str(data, "callerId")?.to_owned(),
        caller_name: pushed_str(data, "callerName")?.to_owned(),
        is_group: data
            .get("isGroup")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        started_at_ms,
        expires_at_ms,
        decline_token: pushed_str(data, "declineToken").map(str::to_owned),
    })
}

fn call_cancel(data: &Value) -> Option<PushedCallCancel> {
    if !call_version_ok(data) {
        return None;
    }
    let reason = match data.get("reason").and_then(Value::as_str) {
        Some("ended") => CallCancelReason::Ended,
        Some("declined") => CallCancelReason::Declined,
        Some("answered") => CallCancelReason::Answered,
        _ => CallCancelReason::Other,
    };
    Some(PushedCallCancel {
        dm_group_id: pushed_str(data, "directMessageGroupId")?.to_owned(),
        reason,
        caller_name: pushed_str(data, "callerName")
            .unwrap_or_default()
            .to_owned(),
        started_at_ms: data.get("startedAt").and_then(Value::as_u64),
    })
}

/// A non-empty string field, or `None` for a missing, `null` or empty one.
fn pushed_str<'a>(data: &'a Value, key: &str) -> Option<&'a str> {
    data.get(key)
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
}

/// `data.type`, the Prisma `NotificationType`. Every value the backend has maps to its kind;
/// wire-contract rule: an unknown type is a channel message.
fn kind_from_push(data: &Value) -> NotificationKind {
    match data.get("type").and_then(Value::as_str) {
        Some("DIRECT_MESSAGE") => NotificationKind::DirectMessage,
        Some("USER_MENTION") => NotificationKind::Mention,
        Some("SPECIAL_MENTION") => NotificationKind::MentionEveryone,
        Some("THREAD_REPLY") => NotificationKind::ThreadReply,
        _ => NotificationKind::ChannelMessage,
    }
}

/// What [`decide`] looks at.
#[derive(Debug, Clone)]
pub struct NotifyInput<'a> {
    pub kind: NotificationKind,
    pub author_id: &'a str,
    pub read: bool,
    /// Its channel or DM.
    pub conversation: &'a Conversation,
    /// Set when the server says which thread a reply is in.
    pub parent_message_id: Option<&'a str>,
    pub me_id: &'a str,
    /// Raised for this id already.
    pub already_raised: bool,
    /// The user's settings, or the server's defaults while they load.
    pub settings: &'a NotificationSettings,
    /// The channel's own level, when known.
    pub channel_level: Option<NotifyLevel>,
    pub window_focused: bool,
    pub main_conversation: Option<&'a Conversation>,
    pub thread_conversation: Option<&'a Conversation>,
    pub now_ms: u64,
}

/// Why no notification is raised.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Skip {
    AlreadyRaised,
    Read,
    Own,
    DesktopOff,
    DmsOff,
    ChannelLevel,
    Focused,
    DoNotDisturb,
    FriendRequestsOff,
}

/// Why a friend request the server sent an alert for raises none here. The server has checked the
/// setting and the repeat limits; the setting is checked again as for messages.
pub fn friend_request_skip(
    settings: &NotificationSettings,
    window_focused: bool,
    now_ms: u64,
) -> Option<Skip> {
    if !settings.desktop_enabled {
        Some(Skip::DesktopOff)
    } else if settings.friend_requests == Some(false) {
        Some(Skip::FriendRequestsOff)
    } else if window_focused {
        Some(Skip::Focused)
    } else if dnd_active(settings, now_ms) {
        Some(Skip::DoNotDisturb)
    } else {
        None
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Raise {
        sound: Option<NotifySound>,
    },
    /// Desktop notifications are off, but the sound still plays.
    SoundOnly {
        sound: NotifySound,
    },
    Skip(Skip),
}

pub fn decide(input: &NotifyInput<'_>) -> Verdict {
    let settings = input.settings;
    if input.already_raised {
        return Verdict::Skip(Skip::AlreadyRaised);
    }
    if input.read {
        return Verdict::Skip(Skip::Read);
    }
    if !input.me_id.is_empty() && input.author_id == input.me_id {
        return Verdict::Skip(Skip::Own);
    }
    match input.conversation {
        Conversation::DirectMessage { .. } => {
            if !settings.dm_notifications {
                return Verdict::Skip(Skip::DmsOff);
            }
        }
        _ if input.kind == NotificationKind::ThreadReply => {}
        _ => match input.channel_level.unwrap_or(settings.default_level) {
            NotifyLevel::Muted => return Verdict::Skip(Skip::ChannelLevel),
            NotifyLevel::Mentions if input.kind == NotificationKind::ChannelMessage => {
                return Verdict::Skip(Skip::ChannelLevel);
            }
            _ => {}
        },
    }
    if input.window_focused {
        let main = input.main_conversation == Some(input.conversation);
        let thread = input.parent_message_id.is_some_and(|parent| {
            matches!(input.thread_conversation,
                Some(Conversation::Thread { parent_message_id }) if parent_message_id == parent)
        });
        if main || thread {
            return Verdict::Skip(Skip::Focused);
        }
    }
    if dnd_active(settings, input.now_ms) {
        return Verdict::Skip(Skip::DoNotDisturb);
    }
    let sound = settings.play_sound.then_some(match settings.sound {
        NotifySound::Default => match input.kind {
            NotificationKind::DirectMessage => NotifySound::Dm,
            NotificationKind::Mention
            | NotificationKind::MentionEveryone
            | NotificationKind::ThreadReply => NotifySound::Mention,
            NotificationKind::ChannelMessage | NotificationKind::IncomingCall => {
                NotifySound::Default
            }
        },
        chosen => chosen,
    });
    if !settings.desktop_enabled {
        return match sound {
            Some(sound) => Verdict::SoundOnly { sound },
            None => Verdict::Skip(Skip::DesktopOff),
        };
    }
    Verdict::Raise { sound }
}

/// Minutes since midnight for `HH:mm`, or `None` if malformed.
pub(crate) fn parse_time(value: Option<&str>) -> Option<u32> {
    let value = value?;
    let (hours, minutes) = value.split_once(':')?;
    if hours.len() != 2 || minutes.len() != 2 {
        return None;
    }
    let (hours, minutes): (u32, u32) = (hours.parse().ok()?, minutes.parse().ok()?);
    (hours < 24 && minutes < 60).then_some(hours * 60 + minutes)
}

/// Do-not-disturb in effect at `now_ms`, as the server's `isDndActive`: off when off; always on
/// without a well-formed window, or when start equals end; otherwise inside the window in the
/// user's timezone (UTC when unset or unknown), an overnight window wrapping midnight.
pub fn dnd_active(settings: &NotificationSettings, now_ms: u64) -> bool {
    if !settings.dnd {
        return false;
    }
    let (Some(start), Some(end)) = (
        parse_time(settings.dnd_start.as_deref()),
        parse_time(settings.dnd_end.as_deref()),
    ) else {
        return true;
    };
    if start == end {
        return true;
    }
    let current = local_minutes(settings.dnd_timezone.as_deref(), now_ms);
    if start > end {
        current >= start || current < end
    } else {
        current >= start && current < end
    }
}

/// This device's IANA time zone, such as `Europe/Berlin`, which do-not-disturb hours are saved
/// with. `None` when the system's zone can't be read or has no IANA name (a bare offset or a
/// copied `/etc/localtime`); hours saved without a zone count as UTC, as on the server.
pub fn system_timezone() -> Option<String> {
    iana_name(&jiff::tz::TimeZone::try_system().ok()?)
}

fn iana_name(tz: &jiff::tz::TimeZone) -> Option<String> {
    tz.iana_name().map(Into::into)
}

/// Minutes past midnight at `now_ms` in `timezone`. The database is the system's (Linux, macOS,
/// Android, iOS) or, on Windows, the copy jiff bundles.
fn local_minutes(timezone: Option<&str>, now_ms: u64) -> u32 {
    let tz = timezone
        .and_then(|name| jiff::tz::TimeZone::get(name).ok())
        .unwrap_or(jiff::tz::TimeZone::UTC);
    let zoned = jiff::Timestamp::from_millisecond(now_ms as i64)
        .unwrap_or_default()
        .to_zoned(tz);
    (zoned.hour() as u32) * 60 + zoned.minute() as u32
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const ME: &str = "00000000-0000-4000-8000-0000000000aa";
    const THEM: &str = "00000000-0000-4000-8000-0000000000bb";
    const CHANNEL: &str = "00000000-0000-4000-8000-0000000000c1";
    const DM: &str = "00000000-0000-4000-8000-0000000000d1";
    const PARENT: &str = "00000000-0000-4000-8000-0000000000e1";

    /// 2026-11-11T12:00:00Z.
    const NOON_UTC: u64 = 1_794_398_400_000;

    fn channel() -> Conversation {
        Conversation::Channel { id: CHANNEL.into() }
    }

    fn dm() -> Conversation {
        Conversation::DirectMessage { id: DM.into() }
    }

    fn at(hour: u64, minute: u64) -> u64 {
        NOON_UTC - 12 * 3_600_000 + hour * 3_600_000 + minute * 60_000
    }

    struct Case {
        kind: NotificationKind,
        conversation: Conversation,
        settings: NotificationSettings,
        level: Option<NotifyLevel>,
        focused_on: Option<Conversation>,
        thread_open: Option<Conversation>,
        parent: Option<&'static str>,
        author: &'static str,
        read: bool,
        raised: bool,
        now: u64,
    }

    fn case(kind: NotificationKind, conversation: Conversation) -> Case {
        Case {
            kind,
            conversation,
            settings: NotificationSettings::default(),
            level: None,
            focused_on: None,
            thread_open: None,
            parent: None,
            author: THEM,
            read: false,
            raised: false,
            now: NOON_UTC,
        }
    }

    fn run(case: &Case) -> Verdict {
        decide(&NotifyInput {
            kind: case.kind,
            author_id: case.author,
            read: case.read,
            conversation: &case.conversation,
            parent_message_id: case.parent,
            me_id: ME,
            already_raised: case.raised,
            settings: &case.settings,
            channel_level: case.level,
            window_focused: case.focused_on.is_some() || case.thread_open.is_some(),
            main_conversation: case.focused_on.as_ref(),
            thread_conversation: case.thread_open.as_ref(),
            now_ms: case.now,
        })
    }

    fn dnd(start: Option<&str>, end: Option<&str>, tz: Option<&str>) -> NotificationSettings {
        NotificationSettings {
            dnd: true,
            dnd_start: start.map(Into::into),
            dnd_end: end.map(Into::into),
            dnd_timezone: tz.map(Into::into),
            ..NotificationSettings::default()
        }
    }

    use NotificationKind::*;

    #[test]
    fn the_system_zone_is_named_only_when_it_has_an_iana_name() {
        let berlin = jiff::tz::TimeZone::get("Europe/Berlin").unwrap();
        assert_eq!(iana_name(&berlin).as_deref(), Some("Europe/Berlin"));
        let offset = jiff::tz::TimeZone::fixed(jiff::tz::offset(2));
        assert_eq!(iana_name(&offset), None);
        if let Some(zone) = system_timezone() {
            assert!(
                jiff::tz::TimeZone::get(&zone).is_ok(),
                "{zone} is a real zone"
            );
        }
    }

    #[test]
    fn the_decision_table() {
        let raise = |sound| Verdict::Raise { sound: Some(sound) };
        let skip = Verdict::Skip;
        let rows: Vec<(&str, Case, Verdict)> = vec![
            (
                "a mention",
                case(Mention, channel()),
                raise(NotifySound::Mention),
            ),
            ("a DM", case(DirectMessage, dm()), raise(NotifySound::Dm)),
            (
                "a thread reply",
                case(ThreadReply, channel()),
                raise(NotifySound::Mention),
            ),
            (
                "a channel message in an `all` channel",
                Case {
                    level: Some(NotifyLevel::All),
                    ..case(ChannelMessage, channel())
                },
                raise(NotifySound::Default),
            ),
            (
                "raised before",
                Case {
                    raised: true,
                    ..case(Mention, channel())
                },
                skip(Skip::AlreadyRaised),
            ),
            (
                "already read",
                Case {
                    read: true,
                    ..case(Mention, channel())
                },
                skip(Skip::Read),
            ),
            (
                "my own message",
                Case {
                    author: ME,
                    ..case(DirectMessage, dm())
                },
                skip(Skip::Own),
            ),
            (
                "desktop notifications off",
                Case {
                    settings: NotificationSettings {
                        desktop_enabled: false,
                        ..Default::default()
                    },
                    ..case(DirectMessage, dm())
                },
                Verdict::SoundOnly {
                    sound: NotifySound::Dm,
                },
            ),
            (
                "desktop notifications off, a mention",
                Case {
                    settings: NotificationSettings {
                        desktop_enabled: false,
                        ..Default::default()
                    },
                    ..case(Mention, channel())
                },
                Verdict::SoundOnly {
                    sound: NotifySound::Mention,
                },
            ),
            (
                "desktop notifications off, sounds off",
                Case {
                    settings: NotificationSettings {
                        desktop_enabled: false,
                        play_sound: false,
                        ..Default::default()
                    },
                    ..case(DirectMessage, dm())
                },
                skip(Skip::DesktopOff),
            ),
            (
                "desktop notifications off, DND",
                Case {
                    settings: NotificationSettings {
                        desktop_enabled: false,
                        ..dnd(None, None, None)
                    },
                    ..case(Mention, channel())
                },
                skip(Skip::DoNotDisturb),
            ),
            (
                "desktop notifications off, focused",
                Case {
                    settings: NotificationSettings {
                        desktop_enabled: false,
                        ..Default::default()
                    },
                    focused_on: Some(channel()),
                    ..case(Mention, channel())
                },
                skip(Skip::Focused),
            ),
            (
                "desktop notifications off, a muted channel",
                Case {
                    settings: NotificationSettings {
                        desktop_enabled: false,
                        ..Default::default()
                    },
                    level: Some(NotifyLevel::Muted),
                    ..case(Mention, channel())
                },
                skip(Skip::ChannelLevel),
            ),
            (
                "DM notifications off",
                Case {
                    settings: NotificationSettings {
                        dm_notifications: false,
                        ..Default::default()
                    },
                    ..case(DirectMessage, dm())
                },
                skip(Skip::DmsOff),
            ),
            (
                "a muted channel, even a mention",
                Case {
                    level: Some(NotifyLevel::Muted),
                    ..case(Mention, channel())
                },
                skip(Skip::ChannelLevel),
            ),
            (
                "muted by default",
                Case {
                    settings: NotificationSettings {
                        default_level: NotifyLevel::Muted,
                        ..Default::default()
                    },
                    ..case(Mention, channel())
                },
                skip(Skip::ChannelLevel),
            ),
            (
                "a channel's own level beats the default",
                Case {
                    settings: NotificationSettings {
                        default_level: NotifyLevel::Muted,
                        ..Default::default()
                    },
                    level: Some(NotifyLevel::Mentions),
                    ..case(Mention, channel())
                },
                raise(NotifySound::Mention),
            ),
            (
                "a channel message in a `mentions` channel",
                case(ChannelMessage, channel()),
                skip(Skip::ChannelLevel),
            ),
            (
                "a thread reply in a muted channel",
                Case {
                    level: Some(NotifyLevel::Muted),
                    ..case(ThreadReply, channel())
                },
                raise(NotifySound::Mention),
            ),
            (
                "focused on that channel",
                Case {
                    focused_on: Some(channel()),
                    ..case(Mention, channel())
                },
                skip(Skip::Focused),
            ),
            (
                "focused on that DM",
                Case {
                    focused_on: Some(dm()),
                    ..case(DirectMessage, dm())
                },
                skip(Skip::Focused),
            ),
            (
                "focused elsewhere",
                Case {
                    focused_on: Some(dm()),
                    ..case(Mention, channel())
                },
                raise(NotifySound::Mention),
            ),
            (
                "the reply's thread is open",
                Case {
                    parent: Some(PARENT),
                    thread_open: Some(Conversation::Thread {
                        parent_message_id: PARENT.into(),
                    }),
                    ..case(ThreadReply, channel())
                },
                skip(Skip::Focused),
            ),
            (
                "another thread is open",
                Case {
                    parent: Some(PARENT),
                    thread_open: Some(Conversation::Thread {
                        parent_message_id: "other".into(),
                    }),
                    ..case(ThreadReply, channel())
                },
                raise(NotifySound::Mention),
            ),
            (
                "DND with no window",
                Case {
                    settings: dnd(None, None, None),
                    ..case(Mention, channel())
                },
                skip(Skip::DoNotDisturb),
            ),
            (
                "DND silences DMs too",
                Case {
                    settings: dnd(None, None, None),
                    ..case(DirectMessage, dm())
                },
                skip(Skip::DoNotDisturb),
            ),
            (
                "DND outside its window",
                Case {
                    settings: dnd(Some("22:00"), Some("08:00"), None),
                    ..case(Mention, channel())
                },
                raise(NotifySound::Mention),
            ),
            (
                "no sound",
                Case {
                    settings: NotificationSettings {
                        play_sound: false,
                        ..Default::default()
                    },
                    ..case(Mention, channel())
                },
                Verdict::Raise { sound: None },
            ),
            (
                "a chosen sound for every kind",
                Case {
                    settings: NotificationSettings {
                        sound: NotifySound::Dm,
                        ..Default::default()
                    },
                    ..case(Mention, channel())
                },
                raise(NotifySound::Dm),
            ),
        ];
        for (name, case, expected) in rows {
            assert_eq!(run(&case), expected, "{name}");
        }
    }

    #[test]
    fn do_not_disturb_windows() {
        let rows = [
            // (start, end, timezone, now, active)
            ("22:00", "08:00", None, at(23, 30), true),
            ("22:00", "08:00", None, at(7, 59), true),
            ("22:00", "08:00", None, at(8, 0), false),
            ("22:00", "08:00", None, at(21, 59), false),
            ("09:00", "17:00", None, at(9, 0), true),
            ("09:00", "17:00", None, at(17, 0), false),
            ("10:00", "10:00", None, at(3, 0), true),
            ("25:00", "08:00", None, at(12, 0), true),
            ("9:00", "17:00", None, at(3, 0), true),
            // Berlin is UTC+1 in November: 12:00 UTC is 13:00 there.
            ("12:30", "13:30", Some("Europe/Berlin"), at(12, 0), true),
            ("12:30", "13:30", Some("Not/AZone"), at(12, 0), false),
            ("12:30", "13:30", Some("Not/AZone"), at(12, 45), true),
            // New York is UTC-5 in November: 03:00 UTC is 22:00 the day before.
            ("21:00", "23:00", Some("America/New_York"), at(3, 0), true),
        ];
        for (start, end, tz, now, active) in rows {
            assert_eq!(
                dnd_active(&dnd(Some(start), Some(end), tz), now),
                active,
                "{start}-{end} {tz:?} at {now}"
            );
        }
        assert!(!dnd_active(&NotificationSettings::default(), NOON_UTC));
    }

    #[test]
    fn summer_time_moves_the_window() {
        // 2026-07-01T12:00:00Z: Berlin is UTC+2, so 14:00 there.
        let july = 1_782_907_200_000;
        let settings = dnd(Some("13:30"), Some("14:30"), Some("Europe/Berlin"));
        assert!(dnd_active(&settings, july));
        assert!(!dnd_active(&settings, NOON_UTC));
    }

    // --- Push payloads (D8) ---

    const PUSH_CHANNEL: &str = "00000000-0000-4000-8000-0000000000c7";
    const PUSH_COMMUNITY: &str = "00000000-0000-4000-8000-0000000000a7";
    const PUSH_DM: &str = "00000000-0000-4000-8000-0000000000d7";
    const PUSH_NOTIFICATION: &str = "00000000-0000-4000-8000-0000000000f1";
    const PUSH_MESSAGE: &str = "00000000-0000-4000-8000-0000000000f2";
    const PUSH_PARENT: &str = "00000000-0000-4000-8000-0000000000f3";

    fn push_payload(data: Value) -> Vec<u8> {
        serde_json::json!({
            "title": "Ada",
            "body": "the message",
            "tag": PUSH_NOTIFICATION,
            "data": data,
        })
        .to_string()
        .into_bytes()
    }

    fn channel_data(kind: &str) -> Value {
        serde_json::json!({
            "notificationId": PUSH_NOTIFICATION,
            "channelId": PUSH_CHANNEL,
            "communityId": PUSH_COMMUNITY,
            "directMessageGroupId": null,
            "type": kind,
            "markReadToken": "token",
            "messageId": PUSH_MESSAGE,
            "parentMessageId": null,
        })
    }

    #[test]
    fn every_push_type_maps_to_its_notification_kind() {
        let rows = [
            ("USER_MENTION", Mention),
            ("SPECIAL_MENTION", MentionEveryone),
            ("DIRECT_MESSAGE", DirectMessage),
            ("THREAD_REPLY", ThreadReply),
            ("CHANNEL_MESSAGE", ChannelMessage),
            // A type from a newer server, and a missing one.
            ("NEW_TYPE_FROM_A_NEWER_SERVER", ChannelMessage),
            ("", ChannelMessage),
        ];
        for (raw, expected) in rows {
            let mut data = channel_data(raw);
            if raw == "DIRECT_MESSAGE" {
                data["channelId"] = Value::Null;
                data["communityId"] = Value::Null;
                data["directMessageGroupId"] = Value::String(PUSH_DM.into());
            }
            let notification = from_push_payload(&push_payload(data)).expect(raw);
            assert_eq!(notification.kind, expected, "{raw}");
        }
    }

    #[test]
    fn a_direct_message_push_opens_the_dm_and_replaces_its_socket_notification() {
        let data = serde_json::json!({
            "notificationId": PUSH_NOTIFICATION,
            "channelId": null,
            "communityId": null,
            "directMessageGroupId": PUSH_DM,
            "type": "DIRECT_MESSAGE",
            "markReadToken": "token",
            "messageId": PUSH_MESSAGE,
            "parentMessageId": null,
        });
        let notification = from_push_payload(&push_payload(data)).expect("a DM push");

        assert_eq!(notification.id, PUSH_NOTIFICATION);
        assert_eq!(notification.title, "Ada");
        assert_eq!(notification.body, "the message");
        assert_eq!(notification.kind, DirectMessage);
        assert_eq!(
            notification.link.conversation,
            Conversation::DirectMessage { id: PUSH_DM.into() }
        );
        assert_eq!(notification.link.community_id, None);
        assert_eq!(notification.link.message_id.as_deref(), Some(PUSH_MESSAGE));
        assert_eq!(notification.parent_message_id, None);
        assert_eq!(notification.sound, Some(NotifySound::Dm));
        // `w2_raise` builds a socket notification of the same conversation with `tag_for`: the
        // two must replace each other.
        assert_eq!(
            notification.tag,
            tag_for(&Conversation::DirectMessage { id: PUSH_DM.into() }).unwrap()
        );
    }

    #[test]
    fn a_push_from_a_newer_server_names_the_sender_and_the_conversation() {
        let mut data = channel_data("CHANNEL_MESSAGE");
        data["authorId"] = Value::String("author-1".into());
        data["authorUsername"] = Value::String("ada".into());
        data["authorName"] = Value::String("Ada L".into());
        data["authorAvatarFileId"] = Value::String("file-1".into());
        data["conversationName"] = Value::String("#general".into());
        let notification = from_push_payload(&push_payload(data)).expect("a channel push");
        assert_eq!(
            notification.sender,
            Some(UserView {
                id: "author-1".into(),
                username: "ada".into(),
                display_name: Some("Ada L".into()),
                avatar_file_id: Some("file-1".into()),
            })
        );
        assert_eq!(notification.conversation_title.as_deref(), Some("#general"));
        assert!(notification.is_group, "a channel is a group");

        let mut dm = channel_data("DIRECT_MESSAGE");
        dm["channelId"] = Value::Null;
        dm["directMessageGroupId"] = Value::String(PUSH_DM.into());
        dm["isGroup"] = Value::Bool(true);
        let group = from_push_payload(&push_payload(dm.clone())).expect("a group DM push");
        assert!(group.is_group);
        dm["isGroup"] = Value::Bool(false);
        assert!(!from_push_payload(&push_payload(dm)).unwrap().is_group);
    }

    #[test]
    fn a_push_from_an_older_server_has_no_sender() {
        let notification =
            from_push_payload(&push_payload(channel_data("USER_MENTION"))).expect("a push");
        assert_eq!(notification.sender, None);
        assert_eq!(notification.conversation_title, None);
        assert!(notification.is_group);

        let mut dm = channel_data("DIRECT_MESSAGE");
        dm["channelId"] = Value::Null;
        dm["directMessageGroupId"] = Value::String(PUSH_DM.into());
        assert!(!from_push_payload(&push_payload(dm)).unwrap().is_group);
    }

    #[test]
    fn a_thread_reply_push_keeps_the_channel_tag_and_the_parent() {
        let mut data = channel_data("THREAD_REPLY");
        data["parentMessageId"] = Value::String(PUSH_PARENT.into());
        let notification = from_push_payload(&push_payload(data)).expect("a thread push");

        assert_eq!(notification.kind, ThreadReply);
        assert_eq!(notification.sound, Some(NotifySound::Mention));
        assert_eq!(notification.parent_message_id.as_deref(), Some(PUSH_PARENT));
        let conversation = Conversation::Channel {
            id: PUSH_CHANNEL.into(),
        };
        assert_eq!(notification.link.conversation, conversation);
        assert_eq!(
            notification.link.community_id.as_deref(),
            Some(PUSH_COMMUNITY)
        );
        assert_eq!(notification.tag, tag_for(&conversation).unwrap());
    }

    #[test]
    fn a_channel_message_push_is_a_channel_message() {
        let notification =
            from_push_payload(&push_payload(channel_data("CHANNEL_MESSAGE"))).expect("a push");
        assert_eq!(notification.kind, ChannelMessage);
        assert_eq!(notification.sound, Some(NotifySound::Default));
        assert_eq!(notification.parent_message_id, None);
        assert_eq!(notification.tag, format!("channel:{PUSH_CHANNEL}"));
    }

    #[test]
    fn a_payload_that_is_not_one_gives_nothing() {
        assert!(from_push_payload(b"").is_none(), "empty");
        assert!(from_push_payload(b"not json").is_none(), "not JSON");
        assert!(from_push_payload(b"[]").is_none(), "not an object");
        assert!(
            from_push_payload(br#"{"body": "no title", "data": {}}"#).is_none(),
            "no title"
        );
        assert!(
            from_push_payload(br#"{"title": "a", "body": "b"}"#).is_none(),
            "no data"
        );

        let mut no_notification = channel_data("CHANNEL_MESSAGE");
        no_notification["notificationId"] = Value::Null;
        assert!(
            from_push_payload(&push_payload(no_notification)).is_none(),
            "no notification id"
        );

        let mut empty_notification = channel_data("CHANNEL_MESSAGE");
        empty_notification["notificationId"] = Value::String(String::new());
        assert!(
            from_push_payload(&push_payload(empty_notification)).is_none(),
            "empty id"
        );

        let mut no_conversation = channel_data("CHANNEL_MESSAGE");
        no_conversation["channelId"] = Value::Null;
        assert!(
            from_push_payload(&push_payload(no_conversation)).is_none(),
            "no conversation"
        );
    }

    const CALL_DM: &str = "00000000-0000-4000-8000-0000000000d7";

    fn ring_data() -> Value {
        serde_json::json!({
            "type": "DM_CALL_RING",
            "v": 1,
            "directMessageGroupId": CALL_DM,
            "callerId": "00000000-0000-4000-8000-0000000000a1",
            "callerName": "Alice",
            "isGroup": false,
            "startedAt": 1_000_000u64,
            "expiresAt": 1_030_000u64,
            "declineToken": "decline-token",
        })
    }

    fn call_payload(title: &str, data: Value) -> Vec<u8> {
        serde_json::json!({
            "title": title,
            "body": "Incoming voice call",
            "tag": format!("dm-call:{CALL_DM}"),
            "data": data,
        })
        .to_string()
        .into_bytes()
    }

    fn cancel_data(reason: &str) -> Value {
        serde_json::json!({
            "type": "DM_CALL_CANCEL",
            "v": 1,
            "directMessageGroupId": CALL_DM,
            "reason": reason,
            "callerName": "Alice",
        })
    }

    #[test]
    fn a_ring_push_is_a_call_ring_with_every_field() {
        let parsed = parse_push(&call_payload("Alice is calling", ring_data()));
        assert_eq!(
            parsed,
            Some(PushPayload::CallRing {
                ring: PushedCallRing {
                    dm_group_id: CALL_DM.into(),
                    caller_id: "00000000-0000-4000-8000-0000000000a1".into(),
                    caller_name: "Alice".into(),
                    is_group: false,
                    started_at_ms: 1_000_000,
                    expires_at_ms: 1_030_000,
                    decline_token: Some("decline-token".into()),
                }
            })
        );
        // The old reader drops it: there is no notification id.
        assert!(from_push_payload(&call_payload("Alice is calling", ring_data())).is_none());
    }

    #[test]
    fn a_ring_without_a_token_or_group_flag_still_rings() {
        let mut data = ring_data();
        data.as_object_mut().unwrap().remove("declineToken");
        data.as_object_mut().unwrap().remove("isGroup");
        let Some(PushPayload::CallRing { ring }) = parse_push(&call_payload("x", data)) else {
            panic!("not a ring");
        };
        assert_eq!(ring.decline_token, None);
        assert!(!ring.is_group);
    }

    #[test]
    fn each_cancel_reason_maps_and_an_unknown_one_only_stops_the_ring() {
        for (wire, reason) in [
            ("ended", CallCancelReason::Ended),
            ("declined", CallCancelReason::Declined),
            ("answered", CallCancelReason::Answered),
            ("hung-up-in-2030", CallCancelReason::Other),
        ] {
            assert_eq!(
                parse_push(&call_payload("Missed call from Alice", cancel_data(wire))),
                Some(PushPayload::CallCancel {
                    cancel: PushedCallCancel {
                        dm_group_id: CALL_DM.into(),
                        reason,
                        caller_name: "Alice".into(),
                        started_at_ms: None,
                    }
                }),
                "{wire}"
            );
        }
    }

    #[test]
    fn a_cancel_says_which_call_it_is_about() {
        let mut data = cancel_data("ended");
        data["startedAt"] = Value::from(1_000_000_u64);
        let Some(PushPayload::CallCancel { cancel }) = parse_push(&call_payload("x", data)) else {
            panic!("not a cancel");
        };
        assert_eq!(cancel.started_at_ms, Some(1_000_000));
    }

    #[test]
    fn a_call_payload_from_a_newer_or_unversioned_schema_is_dropped() {
        for v in [
            Value::from(2),
            Value::Null,
            Value::from("1"),
            Value::from(0),
        ] {
            let mut ring = ring_data();
            ring["v"] = v.clone();
            assert!(parse_push(&call_payload("x", ring)).is_none(), "ring v={v}");
            let mut cancel = cancel_data("ended");
            cancel["v"] = v.clone();
            assert!(
                parse_push(&call_payload("x", cancel)).is_none(),
                "cancel v={v}"
            );
        }
        let mut ring = ring_data();
        ring.as_object_mut().unwrap().remove("v");
        assert!(parse_push(&call_payload("x", ring)).is_none(), "no v");
    }

    #[test]
    fn a_ring_missing_what_it_needs_is_dropped() {
        for field in [
            "directMessageGroupId",
            "callerId",
            "callerName",
            "startedAt",
            "expiresAt",
        ] {
            let mut ring = ring_data();
            ring.as_object_mut().unwrap().remove(field);
            assert!(parse_push(&call_payload("x", ring)).is_none(), "{field}");
        }
        let mut backwards = ring_data();
        backwards["expiresAt"] = Value::from(999_999u64);
        assert!(
            parse_push(&call_payload("x", backwards)).is_none(),
            "expires first"
        );
        let mut cancel = cancel_data("ended");
        cancel["directMessageGroupId"] = Value::from("");
        assert!(
            parse_push(&call_payload("x", cancel)).is_none(),
            "empty DM id"
        );
    }

    #[test]
    fn the_backends_test_push_is_a_test_payload() {
        // `push-notifications.controller.ts::sendTestPushToSelf`, byte for byte in shape.
        let bytes = serde_json::to_vec(&serde_json::json!({
            "title": "Test Push Notification",
            "body": "Push notifications are working! You will receive notifications for mentions and messages.",
            "tag": "test-1733300000000",
            "data": {"type": "TEST"},
        }))
        .unwrap();
        assert_eq!(
            parse_push(&bytes),
            Some(PushPayload::Test {
                title: "Test Push Notification".into(),
                body: "Push notifications are working! You will receive notifications for mentions and messages.".into(),
            })
        );
        // Not a message: from_push_payload alone still refuses it (no id, no conversation).
        assert!(from_push_payload(&bytes).is_none());

        let no_body = br#"{"title":"T","data":{"type":"TEST"}}"#;
        assert_eq!(
            parse_push(no_body),
            Some(PushPayload::Test {
                title: "T".into(),
                body: String::new()
            })
        );
        assert!(
            parse_push(br#"{"body":"b","data":{"type":"TEST"}}"#).is_none(),
            "no title"
        );
        let mut huge = br#"{"title":"T","data":{"type":"TEST"},"body":""#.to_vec();
        huge.extend(std::iter::repeat_n(b'x', MAX_PUSH_PAYLOAD_BYTES));
        huge.extend(br#""}"#);
        assert!(parse_push(&huge).is_none(), "over the cap");
    }

    #[test]
    fn an_unknown_type_without_a_notification_id_is_dropped_and_messages_still_parse() {
        let mut unknown = ring_data();
        unknown["type"] = Value::from("DM_CALL_VIDEO_RING");
        assert!(parse_push(&call_payload("x", unknown)).is_none());

        let message = push_payload(channel_data("USER_MENTION"));
        assert_eq!(
            parse_push(&message),
            from_push_payload(&message).map(|notification| PushPayload::Message { notification })
        );
        assert!(parse_push(&message).is_some());
    }

    fn read_push_bytes(scope: &str, channel: Option<&str>, dm: Option<&str>) -> Vec<u8> {
        let mut data = serde_json::json!({
            "type": "NOTIFICATIONS_READ",
            "v": 1,
            "scope": scope,
            "readUpTo": 1_790_000_000_000_i64,
        });
        if let Some(id) = channel {
            data["channelId"] = Value::String(id.into());
        }
        if let Some(id) = dm {
            data["directMessageGroupId"] = Value::String(id.into());
        }
        serde_json::json!({"title": "", "body": "", "data": data})
            .to_string()
            .into_bytes()
    }

    #[test]
    fn a_read_push_names_its_conversation_or_all() {
        assert_eq!(
            parse_push(&read_push_bytes("channel", Some(PUSH_CHANNEL), None)),
            Some(PushPayload::Read {
                tag: Some(format!("channel:{PUSH_CHANNEL}")),
                read_up_to_ms: Some(1_790_000_000_000),
            })
        );
        assert_eq!(
            parse_push(&read_push_bytes("directMessage", None, Some(PUSH_DM))),
            Some(PushPayload::Read {
                tag: Some(format!("dm:{PUSH_DM}")),
                read_up_to_ms: Some(1_790_000_000_000),
            })
        );
        assert_eq!(
            parse_push(&read_push_bytes("all", None, None)),
            Some(PushPayload::Read {
                tag: None,
                read_up_to_ms: Some(1_790_000_000_000)
            })
        );
        assert_eq!(
            parse_push(br#"{"data":{"type":"NOTIFICATIONS_READ","v":1,"scope":"all"}}"#),
            Some(PushPayload::Read {
                tag: None,
                read_up_to_ms: None
            }),
            "no cut-off: everything goes"
        );
        assert_eq!(
            parse_push(&read_push_bytes("channel", None, Some(PUSH_DM))),
            None,
            "a channel scope without its id"
        );
        assert_eq!(
            parse_push(&read_push_bytes("directMessage", Some(PUSH_CHANNEL), None)),
            None,
            "a direct message scope without its id"
        );
        assert_eq!(
            parse_push(&read_push_bytes("unknown", None, None)),
            None,
            "an unknown scope"
        );
        for v in [Value::from(2), Value::from(0), Value::Null] {
            let bytes = serde_json::to_vec(&serde_json::json!({
                "data": {"type": "NOTIFICATIONS_READ", "v": v, "scope": "all"}
            }))
            .unwrap();
            assert_eq!(parse_push(&bytes), None, "v={v}");
        }
        let no_v = br#"{"data":{"type":"NOTIFICATIONS_READ","scope":"all"}}"#;
        assert_eq!(parse_push(no_v), None, "no v");
    }

    #[test]
    fn a_message_push_says_when_it_was_sent() {
        let sent_at = |extra: &str| {
            let body = format!(
                r#"{{"title":"aiko","body":"hi","data":{{"notificationId":"n1","channelId":"{PUSH_CHANNEL}"{extra}}}}}"#
            );
            from_push_payload(body.as_bytes()).unwrap().sent_at_ms
        };
        assert_eq!(
            sent_at(r#","sentAt":1790000000000"#),
            Some(1_790_000_000_000)
        );
        assert_eq!(sent_at(""), None, "an older server");
        assert_eq!(sent_at(r#","sentAt":"soon""#), None, "not a number");
    }

    #[test]
    fn a_call_payload_over_the_cap_is_dropped() {
        let mut ring = call_payload("x", ring_data());
        ring.resize(MAX_PUSH_PAYLOAD_BYTES + 1, b' ');
        assert!(parse_push(&ring).is_none());
    }

    #[test]
    fn a_payload_over_the_cap_is_dropped_but_one_at_the_cap_is_not() {
        let mut at_cap = push_payload(channel_data("CHANNEL_MESSAGE"));
        at_cap.resize(MAX_PUSH_PAYLOAD_BYTES, b' ');
        assert_eq!(at_cap.len(), MAX_PUSH_PAYLOAD_BYTES);
        assert!(from_push_payload(&at_cap).is_some());

        let mut over = at_cap;
        over.push(b' ');
        assert!(from_push_payload(&over).is_none());
    }

    const FRIENDSHIP: &str = "00000000-0000-4000-8000-0000000000f7";

    fn friend_push(data: Value) -> Option<PushPayload> {
        parse_push(
            &serde_json::to_vec(&json!({
                "title": "not read", "body": "not read either", "data": data,
            }))
            .unwrap(),
        )
    }

    fn friend_data(over: Value) -> Value {
        let mut data = json!({
            "type": "FRIEND_REQUEST", "v": 1, "friendshipId": FRIENDSHIP, "senderId": THEM,
            "senderName": "Ada", "sentAt": 9,
        });
        for (key, value) in over.as_object().cloned().unwrap_or_default() {
            data[key] = value;
        }
        data
    }

    #[test]
    fn a_friend_request_push_shows_the_sender_name_alone() {
        let long = format!("\u{202E}{}", "a".repeat(100));
        let Some(PushPayload::FriendRequest { request }) =
            friend_push(friend_data(json!({ "senderName": long })))
        else {
            panic!("a friend request");
        };
        assert_eq!(request.title, format!("{}\u{2026}", "a".repeat(64)));
        assert_eq!(request.body, "Sent you a friend request");
        assert_eq!(request.tag, format!("friend-request:{FRIENDSHIP}"));
        assert_eq!(request.sent_at_ms, 9);
    }

    #[test]
    fn a_friend_request_push_that_does_not_check_out_is_dropped() {
        for bad in [
            json!({ "v": 2 }),
            json!({ "v": null }),
            json!({ "friendshipId": "not-a-uuid" }),
            json!({ "senderId": "../x" }),
            json!({ "senderName": "" }),
            json!({ "senderName": "\u{202E}" }),
        ] {
            assert_eq!(friend_push(friend_data(bad.clone())), None, "{bad}");
        }
        let withdrawn = |over: Value| {
            let mut data = json!({
                "type": "FRIEND_REQUEST_WITHDRAWN", "v": 1, "friendshipId": FRIENDSHIP,
            });
            for (key, value) in over.as_object().cloned().unwrap_or_default() {
                data[key] = value;
            }
            friend_push(data)
        };
        assert_eq!(
            withdrawn(json!({})),
            Some(PushPayload::FriendRequestWithdrawn {
                friendship_id: FRIENDSHIP.into(),
                tag: format!("friend-request:{FRIENDSHIP}"),
            })
        );
        assert_eq!(withdrawn(json!({ "v": 2 })), None);
        assert_eq!(withdrawn(json!({ "friendshipId": "x" })), None);
    }
}
