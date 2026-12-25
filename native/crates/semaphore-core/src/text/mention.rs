//! The mention being typed in the composer, and inserting a picked one. From `mentionParser.ts`
//! (`getCurrentMention`, `insertMention`, `resolveMentionText`). Offsets are bytes into the text.

use super::SpanInput;
use super::compose::UserRef;
use super::js::{char_before, is_name};
use super::shortcuts::floor_boundary;
use crate::model::{DraftMention, MentionCandidate, MentionKind};
use std::collections::{BTreeSet, HashMap};
use std::ops::Range;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trigger {
    User,
    Special,
    Channel,
}

/// A `@query` or `#query` the cursor is at the end of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CurrentMention {
    pub kind: Trigger,
    pub query: String,
    /// Includes the `@` or `#`.
    pub start: usize,
    pub end: usize,
}

/// The mention being typed at `cursor`, if any.
pub fn get_current_mention(text: &str, cursor: usize) -> Option<CurrentMention> {
    text.get(..cursor)?;
    let mut start = cursor;
    while start > 0 {
        let c = char_before(text, start)?;
        match c {
            '@' | '#' => {
                let query = &text[start..cursor];
                let kind = match c {
                    '#' => Trigger::Channel,
                    _ if query == "here" || query == "channel" => Trigger::Special,
                    _ => Trigger::User,
                };
                return Some(CurrentMention {
                    kind,
                    query: query.to_owned(),
                    start: start - 1,
                    end: cursor,
                });
            }
            c if is_name(c) => start -= c.len_utf8(),
            _ => break,
        }
    }
    None
}

/// What the picker inserted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MentionTarget {
    User(String),
    Special(String),
    Channel(String),
    Alias(String),
}

impl MentionTarget {
    fn insert_text(&self) -> String {
        match self {
            Self::User(name) | Self::Special(name) | Self::Alias(name) => format!("@{name}"),
            Self::Channel(name) => format!("#{name}"),
        }
    }
}

/// Replace the mention being typed with `target` and a trailing space, or insert at the cursor.
/// Returns the new text and the cursor after the inserted mention.
pub fn insert_mention(text: &str, cursor: usize, target: &MentionTarget) -> (String, usize) {
    let (range, insert) = mention_edit(text, cursor, &target.insert_text());
    let cursor = range.start + insert.len();
    let mut text = text.to_owned();
    text.replace_range(range, &insert);
    (text, cursor)
}

/// What inserting a picked `insert_text` changes: the range of `text` it replaces (the mention being
/// typed, else nothing at the cursor) and what goes there, with its trailing space. A cursor past
/// the end or inside a character moves back to the nearest boundary. Text with no `@` or `#` of its
/// own gets an `@`.
pub fn mention_edit(text: &str, cursor: usize, insert_text: &str) -> (Range<usize>, String) {
    let cursor = floor_boundary(text, cursor);
    let sigil = if insert_text.starts_with(['@', '#']) {
        ""
    } else {
        "@"
    };
    let range = get_current_mention(text, cursor)
        .map_or(cursor..cursor, |current| current.start..current.end);
    (range, format!("{sigil}{insert_text} "))
}

/// Finds the mentions in an outgoing draft, by byte range: at each `@` or `#` that starts a token,
/// the longest picked insert text that is there whole, or else the token typed out in full if
/// `lookup` knows it (on the web it also becomes a mention without the dropdown). A picked
/// `:emoji:` is found where a word starts. Text changed after picking simply no longer matches,
/// which is why ranges aren't tracked through edits.
pub fn resolve_mentions(
    text: &str,
    picked: &[MentionCandidate],
    lookup: impl Fn(&str) -> Option<MentionCandidate>,
) -> Vec<DraftMention> {
    let picks = Picks::new(picked);
    let mut found = Vec::new();
    let mut at = 0;
    while let Some(c) = text[at..].chars().next() {
        let rest = &text[at..];
        let before = text[..at].chars().next_back();
        let in_word = before.is_some_and(is_name);
        let sigil = c == '@' || c == '#';
        let (starts, pick) = if sigil {
            let starts = !in_word && before != Some('.');
            (starts, starts.then(|| picks.longest(rest, false)).flatten())
        } else {
            // Only an emoji's `:name:` can start anywhere else.
            let pick = (!in_word && c == ':')
                .then(|| picks.longest(rest, true))
                .flatten();
            (pick.is_some(), pick)
        };
        if !starts {
            at += c.len_utf8();
            continue;
        }
        let token_len = c.len_utf8()
            + rest[c.len_utf8()..]
                .chars()
                .take_while(|c| is_name(*c))
                .count();
        let token = &rest[..token_len];
        let candidate = pick.cloned().or_else(|| {
            (sigil && token_len > 1)
                .then(|| lookup(token))?
                .filter(|known| known.insert_text == token)
        });
        match candidate {
            Some(candidate) => {
                let end = at + candidate.insert_text.len();
                found.push(DraftMention {
                    start: at as u32,
                    end: end as u32,
                    kind: candidate.kind,
                    id: candidate.id,
                });
                at = end;
            }
            None => at += token_len,
        }
    }
    found
}

/// The picked candidates by insert text, so that finding the one at a place costs the same however
/// many were picked.
struct Picks<'a> {
    /// Of one insert text, the latest pick, and the latest that is an emoji.
    by_text: HashMap<&'a str, (&'a MentionCandidate, Option<&'a MentionCandidate>)>,
    /// The insert texts' lengths in bytes, longest first.
    lengths: Vec<usize>,
}

impl<'a> Picks<'a> {
    fn new(picked: &'a [MentionCandidate]) -> Self {
        let mut by_text = HashMap::new();
        let mut lengths = BTreeSet::new();
        for pick in picked {
            let insert = pick.insert_text.as_str();
            if insert.is_empty() {
                continue;
            }
            let emoji = pick.kind == MentionKind::Emoji
                && insert.len() >= 3
                && insert.starts_with(':')
                && insert.ends_with(':');
            let entry = by_text.entry(insert).or_insert((pick, None));
            entry.0 = pick;
            if emoji {
                entry.1 = Some(pick);
            }
            lengths.insert(insert.len());
        }
        Self {
            by_text,
            lengths: lengths.into_iter().rev().collect(),
        }
    }

    /// The longest pick `rest` starts with, among all of them or the emoji alone.
    fn longest(&self, rest: &str, emoji_only: bool) -> Option<&'a MentionCandidate> {
        self.lengths.iter().find_map(|&len| {
            let insert = rest.get(..len)?;
            let &(any, emoji) = self.by_text.get(insert)?;
            // A name must end where the pick does; a pick ending otherwise ends itself.
            if insert.ends_with(is_name) && rest[len..].starts_with(is_name) {
                return None;
            }
            if emoji_only { emoji } else { Some(any) }
        })
    }
}

/// A mention's text for display (`resolveMentionText`): a user shows their display name.
pub fn resolve_mention_text(span: &SpanInput, users: &[UserRef]) -> String {
    let text = span.text.clone().unwrap_or_default();
    match span.kind.as_str() {
        "USER_MENTION" => {
            let user = span
                .user_id
                .as_deref()
                .and_then(|id| users.iter().find(|u| u.id == id));
            match user {
                Some(u) => format!(
                    "@{}",
                    u.display_name
                        .as_deref()
                        .filter(|d| !d.is_empty())
                        .unwrap_or(&u.username)
                ),
                None if text.is_empty() => "@unknown".into(),
                None => text,
            }
        }
        "SPECIAL_MENTION" if text.is_empty() => {
            format!("@{}", span.special_kind.as_deref().unwrap_or_default())
        }
        _ => text,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn candidate(kind: MentionKind, id: &str, insert: &str) -> MentionCandidate {
        MentionCandidate {
            kind,
            id: id.into(),
            label: insert.into(),
            insert_text: insert.into(),
            avatar_file_id: None,
        }
    }

    fn ids(text: &str, picked: &[MentionCandidate]) -> Vec<(u32, String)> {
        resolve_mentions(text, picked, |_| None)
            .into_iter()
            .map(|m| (m.start, m.id))
            .collect()
    }

    #[test]
    fn a_mention_starts_a_token_and_a_name_ends_with_its_pick() {
        let ava = [candidate(MentionKind::User, "u", "@ava")];
        assert_eq!(
            ids("(@ava) 😀@ava", &ava),
            [(1, "u".into()), (11, "u".into())]
        );
        assert!(ids("a@ava x.@ava @avalon @ava_", &ava).is_empty());
        // A pick that ends in no name character ends itself.
        let ops = [candidate(MentionKind::Alias, "a", "@ops!")];
        assert_eq!(ids("@ops!now", &ops), [(0, "a".into())]);
    }

    #[test]
    fn the_longest_pick_wins_then_the_latest() {
        let picked = [
            candidate(MentionKind::Alias, "short", "@night"),
            candidate(MentionKind::Alias, "long", "@night crew"),
            candidate(MentionKind::Alias, "again", "@night crew"),
        ];
        assert_eq!(ids("@night crew", &picked), [(0, "again".into())]);
    }

    #[test]
    fn a_picked_emoji_is_found_only_at_a_word_start() {
        let party = [candidate(MentionKind::Emoji, "e", ":party:")];
        assert_eq!(
            ids(":party::party:x:party: é:party:", &party),
            [(0, "e".into()), (7, "e".into()), (25, "e".into())]
        );
    }

    #[test]
    fn a_typed_token_is_asked_for_and_must_be_answered_whole() {
        let asked = std::cell::RefCell::new(Vec::new());
        let found = resolve_mentions("@ # @ben, @bo", &[], |token| {
            asked.borrow_mut().push(token.to_owned());
            Some(candidate(MentionKind::User, "u", "@ben"))
        });
        assert_eq!(*asked.borrow(), ["@ben", "@bo"]);
        assert_eq!((found.len(), found[0].start, found[0].end), (1, 4, 8));
    }

    #[test]
    fn inserting_prefixes_clamps_and_stays_on_boundaries() {
        assert_eq!(mention_edit("@s", 2, "sam"), (0..2, "@sam ".into()));
        assert_eq!(mention_edit("😀", 1, "@sam"), (0..0, "@sam ".into()));
        assert_eq!(mention_edit("x", 50, "#de"), (1..1, "#de ".into()));
    }

    /// The straightforward way, a look through every pick at every place: what
    /// `resolve_mentions` must answer like.
    fn by_scanning_every_pick(
        text: &str,
        picked: &[MentionCandidate],
        lookup: impl Fn(&str) -> Option<MentionCandidate>,
    ) -> Vec<DraftMention> {
        let emoji = |pick: &MentionCandidate| {
            pick.kind == MentionKind::Emoji
                && pick.insert_text.len() >= 3
                && pick.insert_text.starts_with(':')
                && pick.insert_text.ends_with(':')
        };
        let mut found = Vec::new();
        let mut at = 0;
        while let Some(c) = text[at..].chars().next() {
            let rest = &text[at..];
            let before = text[..at].chars().next_back();
            let in_word = before.is_some_and(is_name);
            let sigil = c == '@' || c == '#';
            let starts = if sigil {
                !in_word && before != Some('.')
            } else {
                !in_word
                    && picked
                        .iter()
                        .any(|p| emoji(p) && rest.starts_with(p.insert_text.as_str()))
            };
            if !starts {
                at += c.len_utf8();
                continue;
            }
            let pick = picked
                .iter()
                .filter(|p| {
                    let insert = p.insert_text.as_str();
                    (sigil || emoji(p))
                        && !insert.is_empty()
                        && rest.starts_with(insert)
                        // A name must end where the pick does; a pick ending otherwise ends itself.
                        && !(insert.ends_with(is_name) && rest[insert.len()..].starts_with(is_name))
                })
                .max_by_key(|p| p.insert_text.len())
                .cloned();
            let token_len = c.len_utf8()
                + rest[c.len_utf8()..]
                    .chars()
                    .take_while(|c| is_name(*c))
                    .count();
            let token = &rest[..token_len];
            let candidate = pick.or_else(|| {
                (sigil && token_len > 1)
                    .then(|| lookup(token))?
                    .filter(|known| known.insert_text == token)
            });
            match candidate {
                Some(candidate) => {
                    let end = at + candidate.insert_text.len();
                    found.push(DraftMention {
                        start: at as u32,
                        end: end as u32,
                        kind: candidate.kind,
                        id: candidate.id,
                    });
                    at = end;
                }
                None => at += token_len,
            }
        }
        found
    }

    #[test]
    fn answers_like_a_look_through_every_pick() {
        const PIECES: &[&str] = &[
            "@",
            "#",
            ":",
            ".",
            " ",
            "-",
            "_",
            "a",
            "b",
            "ab",
            "!",
            "é",
            "😀",
            "👨‍👩‍👧",
            "\u{202e}",
            "שלום",
            "مرحبا",
            "@ab",
            "@a b",
            "#ab",
            ":ab:",
            "\n",
        ];
        // A xorshift, so that a failure repeats.
        let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
        let mut next = move |below: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % below as u64) as usize
        };
        let kinds = [MentionKind::User, MentionKind::Alias, MentionKind::Emoji];
        let lookup = |token: &str| {
            (token.len() % 2 == 1).then(|| candidate(MentionKind::Channel, token, token))
        };
        let mut matched = 0;
        for round in 0..4000 {
            let picked: Vec<_> = (0..next(8))
                .map(|i| {
                    let insert: String = (0..next(4)).map(|_| PIECES[next(PIECES.len())]).collect();
                    candidate(kinds[next(3)], &i.to_string(), &insert)
                })
                .collect();
            let text: String = (0..next(40))
                .map(|_| match picked.len() {
                    n if n > 0 && next(3) == 0 => picked[next(n)].insert_text.clone(),
                    _ => PIECES[next(PIECES.len())].to_owned(),
                })
                .collect();
            let expected = by_scanning_every_pick(&text, &picked, lookup);
            matched += expected.len();
            assert_eq!(
                resolve_mentions(&text, &picked, lookup),
                expected,
                "round {round}: {text:?} with {picked:?}"
            );
        }
        assert!(matched > 4000, "the input hardly ever matches: {matched}");
    }

    #[test]
    fn a_huge_paste_with_many_picks_is_quick() {
        let picked: Vec<_> = (0..50_000)
            .map(|i| candidate(MentionKind::User, &i.to_string(), &format!("@person{i}")))
            .collect();
        let text = picked
            .iter()
            .map(|p| format!("{} said hello 😀 שלום to everyone ", p.insert_text))
            .collect::<String>();
        let (send, done) = std::sync::mpsc::channel();
        std::thread::spawn(move || send.send(resolve_mentions(&text, &picked, |_| None).len()));
        // A fraction of a second when linear, even unoptimised; minutes when every pick is
        // tried at every place.
        let found = done.recv_timeout(std::time::Duration::from_secs(20));
        assert_eq!(found, Ok(50_000), "the paste took too long");
    }
}
