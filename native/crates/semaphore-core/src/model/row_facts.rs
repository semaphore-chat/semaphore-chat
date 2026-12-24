//! What a message row says about itself, decided once for every client: who it is by, the name to
//! show, whether it addresses the reader, and whether it continues the row above it.
//! `fixtures/rows/grouping.json` holds the grouping cases the web and the Android app also run.

use super::{MessageRow, SegKind, TextSeg, UserView, WebhookView, webhook_name};
use jiff::Timestamp;
use jiff::tz::TimeZone;

/// Rows this close together, by one poster on one day, are one group (the web's `GROUP_WINDOW_MS`).
const GROUP_WINDOW_MS: i64 = 5 * 60 * 1000;

/// Shown for a message whose author's account is gone.
pub const DELETED_USER: &str = "[Deleted User]";

/// Shown for an integration's message whose name has nothing left to show.
pub const NAMELESS_WEBHOOK: &str = "Webhook";

/// Who a row shows as: a webhook's name first (its post has no author), else the display name,
/// else the username. Empty while the user is still being read: an id is no name.
pub fn author_name(webhook: Option<&WebhookView>, author: &UserView) -> String {
    name_to_show(webhook.map(|webhook| webhook.name.as_str()), author)
}

/// [`author_name`], for a caller that has only the webhook's name.
pub(super) fn name_to_show(webhook: Option<&str>, author: &UserView) -> String {
    if let Some(name) = webhook.and_then(webhook_name) {
        return name;
    }
    let person = author
        .display_name
        .as_deref()
        .filter(|name| !name.is_empty())
        .unwrap_or(&author.username);
    if person.is_empty() && author.id.is_empty() {
        let nobody = webhook.map_or(DELETED_USER, |_| NAMELESS_WEBHOOK);
        return nobody.to_owned();
    }
    person.to_owned()
}

/// Whether a message addresses `user_id`: by name, by `@here`, `@channel` or `@everyone`, or by
/// one of `group_ids`, the mention groups the user is in. A reply alone doesn't.
pub fn mentions_user(segs: &[TextSeg], user_id: &str, group_ids: &[String]) -> bool {
    !user_id.is_empty()
        && segs.iter().any(|seg| match &seg.kind {
            SegKind::UserMention { user_id: id } => id == user_id,
            SegKind::SpecialMention { kind } => {
                matches!(kind.as_str(), "here" | "channel" | "everyone")
            }
            SegKind::AliasMention { alias_id } => group_ids.contains(alias_id),
            _ => false,
        })
}

/// What grouping reads of a row. A client without a `jiff` zone fills it in itself.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RowStamp {
    /// Empty for a deleted account.
    pub author_id: String,
    pub webhook: Option<WebhookView>,
    pub sent_at_ms: i64,
    /// The viewer's zone's offset from UTC at `sent_at_ms`, for the calendar day.
    pub utc_offset_secs: i32,
    /// It quotes another message.
    pub reply: bool,
    /// Replies in its thread.
    pub reply_count: u32,
}

impl RowStamp {
    pub fn new(row: &MessageRow, zone: &TimeZone) -> Self {
        Self {
            author_id: row.author.id.clone(),
            webhook: row.webhook.clone(),
            sent_at_ms: row.sent_at_ms,
            utc_offset_secs: Timestamp::from_millisecond(row.sent_at_ms)
                .map_or(0, |at| zone.to_offset(at).seconds()),
            reply: row.reply_to.is_some(),
            reply_count: row.reply_count,
        }
    }

    /// Whether both have the same poster: the same author, or one webhook under one name (an
    /// integration may post under any). Nobody is the same poster as a deleted account.
    fn same_poster(&self, other: &Self) -> bool {
        match (&self.webhook, &other.webhook) {
            (Some(a), Some(b)) => a.id == b.id && a.name == b.name,
            (None, None) => !self.author_id.is_empty() && self.author_id == other.author_id,
            _ => false,
        }
    }

    fn day(&self) -> i64 {
        self.sent_at_ms
            .saturating_add(i64::from(self.utc_offset_secs) * 1000)
            .div_euclid(24 * 60 * 60 * 1000)
    }

    /// Whether this row is drawn under `previous`, with no avatar or name of its own.
    fn continues(&self, previous: &Self) -> bool {
        self.same_poster(previous)
            && (0..GROUP_WINDOW_MS).contains(&self.sent_at_ms.saturating_sub(previous.sent_at_ms))
            && self.day() == previous.day()
            && !self.reply
            && previous.reply_count == 0
    }
}

/// Whether `row` continues `previous`, the row above it, for a reader in `zone`. A list still
/// starts a new group at its own breaks (the unread divider, a thread's reply count).
pub fn continues(previous: &MessageRow, row: &MessageRow, zone: &TimeZone) -> bool {
    RowStamp::new(row, zone).continues(&RowStamp::new(previous, zone))
}

/// For each row of a list, oldest first, whether it continues the one before it.
pub fn continuations(rows: &[RowStamp]) -> Vec<bool> {
    let first = rows.first().map(|_| false);
    first
        .into_iter()
        .chain(rows.windows(2).map(|pair| pair[1].continues(&pair[0])))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ReplyToView, TextStyle};
    use serde_json::Value;

    fn user(id: &str, username: &str, display: Option<&str>) -> UserView {
        UserView {
            id: id.into(),
            username: username.into(),
            display_name: display.map(Into::into),
            ..UserView::default()
        }
    }

    fn hook(name: &str) -> WebhookView {
        WebhookView {
            id: "w1".into(),
            name: name.into(),
            avatar_url: None,
        }
    }

    #[test]
    fn the_name_to_show() {
        let ava = user("u1", "ava", Some("Ava"));
        assert_eq!(author_name(None, &ava), "Ava");
        assert_eq!(author_name(None, &user("u1", "ava", Some(""))), "ava");
        assert_eq!(author_name(None, &user("u1", "", None)), "", "still read");
        assert_eq!(author_name(None, &UserView::default()), DELETED_USER);
        let none = UserView::default();
        assert_eq!(
            author_name(Some(&hook("Deploy\u{202e}\nbot")), &none),
            "Deploybot"
        );
        assert_eq!(
            author_name(Some(&hook("\u{202e}")), &none),
            NAMELESS_WEBHOOK
        );
        // A quote is named as the message it quotes.
        let quote = crate::model::quote_author_name;
        assert_eq!(quote(None, &none), DELETED_USER);
        assert_eq!(quote(None, &ava), "Ava");
        assert_eq!(quote(Some("Deploy\nbot"), &none), "Deploybot");
    }

    #[test]
    fn who_a_message_addresses() {
        let seg = |kind| {
            [TextSeg {
                end: 1,
                kind,
                style: TextStyle::default(),
            }]
        };
        let named = seg(SegKind::UserMention {
            user_id: "me".into(),
        });
        assert!(mentions_user(&named, "me", &[]));
        assert!(!mentions_user(&named, "you", &[]));
        for kind in ["here", "channel", "everyone", "newer"] {
            let special = seg(SegKind::SpecialMention { kind: kind.into() });
            assert_eq!(
                mentions_user(&special, "me", &[]),
                kind != "newer",
                "{kind}"
            );
            assert!(!mentions_user(&special, "", &[]), "signed out");
        }
        let group = seg(SegKind::AliasMention {
            alias_id: "g1".into(),
        });
        assert!(mentions_user(&group, "me", &["g1".into()]));
        assert!(!mentions_user(&group, "me", &["g2".into()]));
        assert!(!mentions_user(&[], "me", &[]));
    }

    fn row(v: &Value) -> MessageRow {
        MessageRow {
            author: user(v["authorId"].as_str().unwrap_or_default(), "", None),
            webhook: v["webhook"].as_object().map(|webhook| WebhookView {
                id: webhook["id"].as_str().unwrap().into(),
                name: webhook["name"].as_str().unwrap().into(),
                avatar_url: None,
            }),
            sent_at_ms: v["sentAt"]
                .as_str()
                .unwrap()
                .parse::<Timestamp>()
                .unwrap()
                .as_millisecond(),
            reply_to: v["reply"]
                .as_bool()
                .unwrap_or(false)
                .then(ReplyToView::default),
            reply_count: v["replyCount"].as_u64().unwrap_or(0) as u32,
            removed: v["removed"].as_bool().unwrap_or(false),
            ..MessageRow::default()
        }
    }

    #[test]
    fn grouping_vectors() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../fixtures/rows/grouping.json"
        );
        let vectors: Vec<Value> =
            serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        assert!(!vectors.is_empty(), "no vectors");
        for v in &vectors {
            let zone = TimeZone::get(v["zone"].as_str().unwrap()).unwrap();
            let (previous, next) = (row(&v["previous"]), row(&v["row"]));
            let expected = v["continues"].as_bool().unwrap();
            assert_eq!(
                continues(&previous, &next, &zone),
                expected,
                "{}",
                v["name"]
            );
            let stamps = [RowStamp::new(&previous, &zone), RowStamp::new(&next, &zone)];
            assert_eq!(continuations(&stamps), [false, expected], "{}", v["name"]);
        }
        assert!(continuations(&[]).is_empty());
    }
}
