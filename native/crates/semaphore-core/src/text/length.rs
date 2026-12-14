//! How long a message is, as the server counts it: `shared/src/messageLimits.ts`
//! (`messageTextLength`), ported. The count is Unicode code points of the text the spans produce,
//! with mentions counted by what readers draw for them.

use super::{SpanInput, draft_to_spans};
use crate::model::{DraftLength, MessageDraft};

/// What a channel mention counts as: readers fall back to `#unknown-channel` for a channel they
/// can't see, and the server has no name of its own to count (`CHANNEL_MENTION_TEXT`).
const CHANNEL_MENTION_TEXT: &str = "#unknown-channel";

/// The special mention kinds the server takes (`SPECIAL_MENTION_KINDS`). A span naming another
/// kind is refused, so an edit of an older message turns it into plain text.
pub const SPECIAL_MENTION_KINDS: [&str; 2] = ["here", "channel"];

/// The visible text one span contributes (`messageSpanText`).
fn span_text(span: &SpanInput) -> String {
    let text = span.text.as_deref().unwrap_or_default();
    let or_id = |id: &Option<String>| {
        if text.is_empty() {
            id.as_deref().map(|id| format!("@{id}")).unwrap_or_default()
        } else {
            text.to_owned()
        }
    };
    match span.kind.as_str() {
        "USER_MENTION" => or_id(&span.user_id),
        "SPECIAL_MENTION" => {
            // The longer of the stored text and `@kind`, compared in UTF-16 units as shared does.
            let drawn = format!("@{}", span.special_kind.as_deref().unwrap_or_default());
            if text.encode_utf16().count() > drawn.encode_utf16().count() {
                text.to_owned()
            } else {
                drawn
            }
        }
        "COMMUNITY_MENTION" => or_id(&span.community_id),
        "ALIAS_MENTION" => or_id(&span.alias_id),
        "CHANNEL_MENTION" => CHANNEL_MENTION_TEXT.to_owned(),
        _ => text.to_owned(),
    }
}

/// A message's length in code points (`messageTextLength`): the number `maxMessageLength` limits.
pub fn message_text_length(spans: &[SpanInput]) -> u32 {
    let count: usize = spans
        .iter()
        .map(|span| span_text(span).chars().count())
        .sum();
    u32::try_from(count).unwrap_or(u32::MAX)
}

/// The draft's length against `limit` (0: the default), and whether the composer shows a counter:
/// only in the last tenth of the limit, as Discord does, and always once over it.
pub fn draft_length(draft: &MessageDraft, limit: u32) -> DraftLength {
    let count = message_text_length(&draft_to_spans(draft));
    // No limit: a server older than `maxMessageLength` (#1215) enforces none, so neither do we.
    if limit == 0 {
        return DraftLength {
            count,
            ..DraftLength::default()
        };
    }
    let remaining = i64::from(limit) - i64::from(count);
    DraftLength {
        count,
        limit,
        remaining,
        show_counter: remaining <= i64::from(limit / 10),
        over: remaining < 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{DraftMention, MentionKind};

    fn span(kind: &str, text: Option<&str>) -> SpanInput {
        SpanInput {
            kind: kind.into(),
            text: text.map(Into::into),
            ..SpanInput::default()
        }
    }

    fn plain(text: &str) -> MessageDraft {
        MessageDraft {
            text: text.into(),
            ..MessageDraft::default()
        }
    }

    #[test]
    fn counts_code_points_not_bytes_or_utf16_units() {
        // "é" is 2 bytes, "😀" 4 bytes and 2 UTF-16 units: each is one code point.
        assert_eq!(message_text_length(&[span("PLAINTEXT", Some("é😀a"))]), 3);
        // A combining sequence counts each of its code points.
        assert_eq!(
            message_text_length(&[span("PLAINTEXT", Some("e\u{301}"))]),
            2
        );
        assert_eq!(message_text_length(&[]), 0);
    }

    #[test]
    fn a_channel_mention_counts_sixteen_whatever_its_name() {
        let mut channel = span("CHANNEL_MENTION", None);
        channel.channel_id = Some("c1".into());
        assert_eq!(message_text_length(&[channel]), 16);
    }

    #[test]
    fn a_special_mention_counts_the_longer_of_its_text_and_kind() {
        let mut here = span("SPECIAL_MENTION", Some("@here"));
        here.special_kind = Some("here".into());
        assert_eq!(message_text_length(std::slice::from_ref(&here)), 5);
        here.text = Some("@h".into());
        assert_eq!(message_text_length(std::slice::from_ref(&here)), 5);
        here.text = Some("@here-and-now".into());
        assert_eq!(message_text_length(std::slice::from_ref(&here)), 13);
        here.text = None;
        assert_eq!(message_text_length(&[here]), 5);
    }

    #[test]
    fn mentions_without_text_count_their_id() {
        let mut user = span("USER_MENTION", None);
        user.user_id = Some("abc".into());
        let mut alias = span("ALIAS_MENTION", Some(""));
        alias.alias_id = Some("xy".into());
        let mut community = span("COMMUNITY_MENTION", Some("@Lumen"));
        community.community_id = Some("unused".into());
        assert_eq!(message_text_length(&[user, alias, community]), 4 + 3 + 6);
        assert_eq!(message_text_length(&[span("USER_MENTION", None)]), 0);
    }

    #[test]
    fn formatting_markers_do_not_count() {
        // `**bold**` sends "bold" with bold on: the markers are not text.
        assert_eq!(draft_length(&plain("**bold**"), 4000).count, 4);
    }

    #[test]
    fn a_drafted_mention_counts_as_sent() {
        let draft = MessageDraft {
            text: "hi #general".into(),
            mentions: vec![DraftMention {
                start: 3,
                end: 11,
                kind: MentionKind::Channel,
                id: "c1".into(),
            }],
            ..MessageDraft::default()
        };
        assert_eq!(draft_length(&draft, 4000).count, 3 + 16);
    }

    #[test]
    fn the_counter_shows_in_the_last_tenth_and_over_the_limit() {
        let at = |n: usize| draft_length(&plain(&"a".repeat(n)), 4000);
        let below = at(3599);
        assert_eq!(
            (below.remaining, below.show_counter, below.over),
            (401, false, false)
        );
        let edge = at(3600);
        assert_eq!(
            (edge.remaining, edge.show_counter, edge.over),
            (400, true, false)
        );
        let full = at(4000);
        assert_eq!(
            (full.remaining, full.show_counter, full.over),
            (0, true, false)
        );
        let over = at(4001);
        assert_eq!(
            (over.remaining, over.show_counter, over.over),
            (-1, true, true)
        );
    }

    #[test]
    fn no_limit_means_no_counter_and_never_over() {
        let length = draft_length(&plain(&"a".repeat(100_000)), 0);
        assert_eq!(length.count, 100_000);
        assert!(!length.show_counter && !length.over);
        assert_eq!(draft_length(&plain("abc"), 10).remaining, 7);
    }
}
