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
//! 3. not when desktop notifications are off (`desktopEnabled`, which the web ignores);
//! 4. DMs only with `dmNotifications`; a channel's level (its own, else the default): `Muted`
//!    stops everything, `Mentions` stops channel messages; thread replies ignore the level;
//! 5. not while the window is focused on that conversation (its channel or DM is the main view,
//!    or its thread is the open thread);
//! 6. not during do-not-disturb, DMs included.
//!
//! Sound: none without `playSound`. The `default` sound type picks one by kind as the web does
//! (a DM its own, a mention or thread reply the mention sound, a channel message the default);
//! `mention` or `dm` is the user's choice for every kind.

use crate::commands::notify::tag_for;
use crate::model::{
    Conversation, MessageLink, NotificationKind, NotificationSettings, NotifyLevel, NotifySound,
    OsNotification,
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
    let sound = match kind {
        NotificationKind::DirectMessage => NotifySound::Dm,
        NotificationKind::Mention | NotificationKind::ThreadReply => NotifySound::Mention,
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
        Some("USER_MENTION" | "SPECIAL_MENTION") => NotificationKind::Mention,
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
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Raise { sound: Option<NotifySound> },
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
    if !settings.desktop_enabled {
        return Verdict::Skip(Skip::DesktopOff);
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
            NotificationKind::Mention | NotificationKind::ThreadReply => NotifySound::Mention,
            NotificationKind::ChannelMessage | NotificationKind::IncomingCall => {
                NotifySound::Default
            }
        },
        chosen => chosen,
    });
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
                skip(Skip::DesktopOff),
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
            ("SPECIAL_MENTION", Mention),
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
}
