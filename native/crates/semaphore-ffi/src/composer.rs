//! The message box's rules for a caller that counts in UTF-16 units (Kotlin). Core counts UTF-8
//! bytes; this is where the two are converted. Text must be well formed (no lone surrogate).

use std::sync::Arc;

use semaphore_core::composer::{self, PostRefusal};
use semaphore_core::model::{ChannelPermissions, DraftMention, MentionCandidate};
use semaphore_core::text;

/// The byte offset of UTF-16 index `index`: past the end is the end, and inside a surrogate pair
/// is where the pair starts.
fn byte_at(text: &str, index: u32) -> usize {
    let mut units = 0;
    for (byte, c) in text.char_indices() {
        units += c.len_utf16() as u32;
        if units > index {
            return byte;
        }
    }
    text.len()
}

/// The UTF-16 index of byte offset `byte`, which is on a character boundary.
fn utf16_at(text: &str, byte: usize) -> u32 {
    text[..byte].encode_utf16().count() as u32
}

/// Where the mention being typed at `cursor` starts (its `@` or `#`), if one is. None for a cursor
/// past the end or inside a surrogate pair.
#[uniffi::export]
pub fn current_mention_start(text: String, cursor: u32) -> Option<u32> {
    let at = byte_at(&text, cursor);
    if utf16_at(&text, at) != cursor {
        return None;
    }
    text::get_current_mention(&text, at).map(|current| utf16_at(&text, current.start))
}

/// Replace `from..to` (UTF-16) with `insert`; the caret goes after it.
#[derive(uniffi::Record)]
pub struct MentionEdit {
    pub from: u32,
    pub to: u32,
    pub insert: String,
}

#[uniffi::export]
pub fn mention_edit(text: String, cursor: u32, insert_text: String) -> MentionEdit {
    let (range, insert) = text::mention_edit(&text, byte_at(&text, cursor), &insert_text);
    MentionEdit {
        from: utf16_at(&text, range.start),
        to: utf16_at(&text, range.end),
        insert,
    }
}

/// What a token typed out in full (`@sam`, `#design`) names, if the app knows.
#[uniffi::export(with_foreign)]
pub trait MentionLookup: Send + Sync {
    fn lookup(&self, token: String) -> Option<MentionCandidate>;
}

/// A mention in a draft: where it is in UTF-16 units, and as core sends it (bytes).
#[derive(uniffi::Record)]
pub struct FoundDraftMention {
    pub start: u32,
    pub end: u32,
    pub mention: DraftMention,
}

#[uniffi::export]
pub fn resolve_mentions(
    text: String,
    picked: Vec<MentionCandidate>,
    lookup: Arc<dyn MentionLookup>,
) -> Vec<FoundDraftMention> {
    text::resolve_mentions(&text, &picked, |token| lookup.lookup(token.to_owned()))
        .into_iter()
        .map(|mention| FoundDraftMention {
            start: utf16_at(&text, mention.start as usize),
            end: utf16_at(&text, mention.end as usize),
            mention,
        })
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum PostBlockKind {
    TimedOut,
    NoPermission,
    ReadOnly,
}

/// Why the reader may not post, and the sentence that says so.
#[derive(uniffi::Record)]
pub struct PostBlock {
    pub kind: PostBlockKind,
    pub text: String,
}

/// `channel_name` is empty when unknown.
#[uniffi::export]
pub fn post_block(
    permissions: ChannelPermissions,
    may_post: bool,
    channel_name: String,
    now_ms: i64,
) -> Option<PostBlock> {
    let name = Some(channel_name.as_str());
    let (kind, text) = match composer::post_refusal(&permissions, may_post, now_ms)? {
        PostRefusal::TimedOut { left } => (PostBlockKind::TimedOut, composer::timed_out_line(left)),
        PostRefusal::NoPermission => (
            PostBlockKind::NoPermission,
            composer::no_permission_line(name),
        ),
        PostRefusal::ReadOnly => (
            PostBlockKind::ReadOnly,
            composer::read_only_line(name, &permissions.posting_role_names),
        ),
    };
    Some(PostBlock { kind, text })
}

#[cfg(test)]
mod tests {
    use super::*;

    const AWKWARD: [&str; 7] = [
        "a😀b",
        "👩‍👩‍👧‍👦 x",
        "🇬🇧🇯🇵",
        "e\u{301}é",
        "שלום مرحبا",
        "日本",
        "",
    ];

    #[test]
    fn positions_convert_both_ways_at_every_boundary() {
        for text in AWKWARD {
            for (byte, _) in text.char_indices().chain([(text.len(), ' ')]) {
                let units = utf16_at(text, byte);
                assert_eq!(units as usize, text[..byte].encode_utf16().count());
                assert_eq!(byte_at(text, units), byte, "{text}");
            }
            let end = text.encode_utf16().count() as u32;
            assert_eq!(byte_at(text, end + 9), text.len());
            assert_eq!(byte_at(text, u32::MAX), text.len());
        }
        // Inside the pair: where it starts.
        assert_eq!(byte_at("a😀b", 2), 1);
    }

    #[test]
    fn a_name_after_awkward_text_is_found_and_replaced_in_utf16() {
        for before in AWKWARD {
            let text = format!("{before}@pr");
            let start = before.encode_utf16().count() as u32;
            // A name directly before the `@` still counts while typing, as on the web.
            assert_eq!(
                current_mention_start(text.clone(), start + 3),
                Some(start),
                "{text}"
            );
            let edit = mention_edit(text, start + 3, "@priya".into());
            assert_eq!(
                (edit.from, edit.to, edit.insert.as_str()),
                (start, start + 3, "@priya ")
            );
        }
    }

    #[test]
    fn a_cursor_inside_a_pair_or_past_the_end_is_harmless() {
        assert_eq!(current_mention_start("@ab😀".into(), 4), None);
        assert_eq!(current_mention_start("@a".into(), 5), None);
        let edit = mention_edit("😀".into(), 1, "@a".into());
        assert_eq!((edit.from, edit.to), (0, 0));
    }

    struct Nobody;
    impl MentionLookup for Nobody {
        fn lookup(&self, _: String) -> Option<MentionCandidate> {
            None
        }
    }

    #[test]
    fn found_mentions_carry_both_positions() {
        let pick = MentionCandidate {
            kind: semaphore_core::model::MentionKind::User,
            id: "u".into(),
            label: "Priya".into(),
            insert_text: "@priya".into(),
            avatar_file_id: None,
        };
        let found = resolve_mentions("😀 @priya".into(), vec![pick], Arc::new(Nobody));
        assert_eq!((found[0].start, found[0].end), (3, 9));
        assert_eq!((found[0].mention.start, found[0].mention.end), (5, 11));
    }
}
