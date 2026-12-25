//! The composer's text rules. No GPUI, so they are tested as plain functions.
//!
//! The mention rules are core's (`core/src/text`); `get_current_mention` keeps the composer's own
//! trigger type. Offsets here are bytes, where the web's are UTF-16 units,
//! because the kit's caret is a byte offset.

use semaphore_core::text::{self, Trigger};
use std::ops::Range;

/// Which character opened the mention under the caret.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MentionTrigger {
    /// `@`: users, aliases and special mentions.
    At,
    /// `#`: channels.
    Hash,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CurrentMention {
    pub trigger: MentionTrigger,
    pub query: String,
    pub start: usize,
    pub end: usize,
}

/// The mention being typed at `cursor`, by U6's `getCurrentMention` port in core. As on the web,
/// `\w` is ASCII, so a non-ASCII character ends the search, and an email address matches.
pub fn get_current_mention(text: &str, cursor: usize) -> Option<CurrentMention> {
    // Core wants a char boundary; the kit's caret is one, but a stale caret may not be.
    let cursor = cursor.min(text.len());
    if !text.is_char_boundary(cursor) {
        return None;
    }
    let current = text::get_current_mention(text, cursor)?;
    Some(CurrentMention {
        trigger: match current.kind {
            Trigger::Channel => MentionTrigger::Hash,
            Trigger::User | Trigger::Special => MentionTrigger::At,
        },
        query: current.query,
        start: current.start,
        end: current.end,
    })
}

/// Replaces the mention being typed, or inserts at the caret if none is, by core's `mention_edit`.
/// Returns the text and the caret after it.
pub fn insert_mention(text: &str, cursor: usize, insert_text: &str) -> (String, usize) {
    let (range, insert) = text::mention_edit(text, cursor, insert_text);
    let caret = range.start + insert.len();
    let mut text = text.to_owned();
    text.replace_range(range, &insert);
    (text, caret)
}

pub use semaphore_core::text::resolve_mentions;

/// What Ctrl/Cmd+B or I does: the text and the selection after it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wrapped {
    pub text: String,
    pub selection: Range<usize>,
}

/// Port of `wrapSelection` in `richTextShortcuts.ts`: wraps the selection in `marker`, or takes the
/// marker off if it is already there, just outside the selection or just inside it.
pub fn wrap_selection(text: &str, selection: Range<usize>, marker: &str) -> Wrapped {
    let before = &text[..selection.start];
    let selected = &text[selection.clone()];
    let after = &text[selection.end..];
    let len = marker.len();
    if before.ends_with(marker) && after.starts_with(marker) {
        let start = selection.start - len;
        return Wrapped {
            text: format!("{}{selected}{}", &before[..start], &after[len..]),
            selection: start..start + selected.len(),
        };
    }
    if selected.starts_with(marker) && selected.ends_with(marker) && selected.len() >= len * 2 {
        let inner = &selected[len..selected.len() - len];
        return Wrapped {
            text: format!("{before}{inner}{after}"),
            selection: selection.start..selection.start + inner.len(),
        };
    }
    let start = selection.start + len;
    Wrapped {
        text: format!("{before}{marker}{selected}{marker}{after}"),
        selection: start..start + selected.len(),
    }
}

/// The marker for a formatting key, as `markerForShortcut`.
pub fn marker_for_shortcut(key: &str) -> Option<&'static str> {
    match key {
        "b" | "B" => Some("**"),
        "i" | "I" => Some("_"),
        _ => None,
    }
}

/// `replySnippet`'s whitespace rule, so a multi-line message previews on one line.
pub fn collapse_whitespace(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use semaphore_core::model::{MentionCandidate, MentionKind};

    fn candidate(kind: MentionKind, id: &str, insert: &str) -> MentionCandidate {
        MentionCandidate {
            kind,
            id: id.into(),
            label: insert[1..].into(),
            insert_text: insert.into(),
            avatar_file_id: None,
        }
    }

    #[test]
    fn current_mention_follows_the_web_rules() {
        let at = |text: &str| get_current_mention(text, text.len());
        assert_eq!(at("hi @av").unwrap().query, "av");
        assert_eq!(at("hi @av").unwrap().start, 3);
        assert_eq!(at("hi @").unwrap().query, "");
        assert_eq!(at("see #gen").unwrap().trigger, MentionTrigger::Hash);
        assert_eq!(at("hi @a b"), None);
        assert_eq!(at("plain"), None);
        // Web quirk kept: `\w` runs back to the `@` of an address.
        assert_eq!(at("me@host").unwrap().query, "host");
        // The caret, not the end of the text, decides.
        assert_eq!(get_current_mention("@av more", 3).unwrap().query, "av");
        // A non-ASCII character ends the search, and its bytes must not panic.
        assert_eq!(at("@日本"), None);
    }

    #[test]
    fn insert_mention_replaces_the_query_and_adds_a_space() {
        assert_eq!(
            insert_mention("hi @av there", 6, "@ava"),
            ("hi @ava  there".to_owned(), 8)
        );
        assert_eq!(insert_mention("hi ", 3, "@ava"), ("hi @ava ".to_owned(), 8));
    }

    #[test]
    fn typed_and_picked_mentions_both_resolve_with_byte_ranges() {
        let ava = candidate(MentionKind::User, "u1", "@ava");
        let crew = candidate(MentionKind::Alias, "a1", "@night crew");
        let lookup =
            |token: &str| (token == "@ben").then(|| candidate(MentionKind::User, "u2", "@ben"));
        let mentions = resolve_mentions(
            "日本 @ava, @ben @night crew @nobody a@ava",
            &[ava, crew],
            lookup,
        );
        let got: Vec<_> = mentions
            .iter()
            .map(|m| (m.start, m.end, m.id.as_str()))
            .collect();
        assert_eq!(got, [(7, 11, "u1"), (13, 17, "u2"), (18, 29, "a1")]);
    }

    #[test]
    fn a_picked_mention_the_user_then_edited_is_not_a_mention() {
        let ava = candidate(MentionKind::User, "u1", "@ava");
        assert!(resolve_mentions("@avalon", &[ava], |_| None).is_empty());
    }

    #[test]
    fn wrap_selection_matches_rich_text_shortcuts() {
        assert_eq!(
            wrap_selection("hello", 0..5, "**"),
            Wrapped {
                text: "**hello**".into(),
                selection: 2..7
            }
        );
        assert_eq!(
            wrap_selection("hi", 2..2, "_"),
            Wrapped {
                text: "hi__".into(),
                selection: 3..3
            }
        );
        assert_eq!(
            wrap_selection("**hello**", 2..7, "**"),
            Wrapped {
                text: "hello".into(),
                selection: 0..5
            }
        );
        assert_eq!(
            wrap_selection("**hello**", 0..9, "**"),
            Wrapped {
                text: "hello".into(),
                selection: 0..5
            }
        );
    }
}
