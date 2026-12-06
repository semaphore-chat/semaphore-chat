//! Which words of a message are checked. Code (fenced and inline), links, `@mentions`, `#channels`
//! and `:shortcodes:` are skipped, found with the same parsers core sends a message with, so what is
//! skipped here is what the message shows as something other than prose. Of the rest, a word is
//! checked when it reads as one: letters with at most inner apostrophes, two or more of them, no
//! digits or underscores, not an acronym in capitals and not camelCase. Only words in the Latin
//! script are checked, the only one the bundled dictionaries cover: a word in Cyrillic, Greek,
//! Hangul or any other script is left alone, never flagged.

use semaphore_core::text::{code_regions, find_mentions, link_ranges};
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation as _;

/// The byte ranges of `text` that are not prose: code, links, mentions, channels and shortcodes,
/// plus any whitespace-separated run that reads as an address (an e-mail, a path, a domain).
pub fn skipped_regions(text: &str) -> Vec<Range<usize>> {
    let mut regions: Vec<Range<usize>> = code_regions(text)
        .into_iter()
        .map(|(start, end)| start..end)
        .collect();
    regions.extend(link_ranges(text));
    regions.extend(find_mentions(text).into_iter().map(|m| m.start..m.end));
    regions.extend(shortcodes(text));
    regions.extend(addresses(text));
    regions.sort_by_key(|r| (r.start, r.end));
    regions
}

/// `:name:` runs, as the emoji picker inserts them: letters, digits, `_`, `+` and `-` between colons.
fn shortcodes(text: &str) -> Vec<Range<usize>> {
    let bytes = text.as_bytes();
    let mut found = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b':' {
            let name = bytes[i + 1..]
                .iter()
                .take_while(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'+' | b'-'))
                .count();
            let close = i + 1 + name;
            if name > 0 && bytes.get(close) == Some(&b':') {
                found.push(i..close + 1);
                i = close + 1;
                continue;
            }
        }
        i += 1;
    }
    found
}

/// Whitespace-separated runs that read as an address rather than words: with an `@` after their
/// first character, a `/` or `\`, or a dot between two letters (`example.com`, `e.g`).
fn addresses(text: &str) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    let mut start = None;
    for (i, c) in text
        .char_indices()
        .chain(std::iter::once((text.len(), ' ')))
    {
        if !c.is_whitespace() {
            start.get_or_insert(i);
            continue;
        }
        let Some(s) = start.take() else { continue };
        let run = &text[s..i];
        let chars: Vec<char> = run.chars().collect();
        let dotted = chars
            .windows(3)
            .any(|w| w[0].is_alphabetic() && w[1] == '.' && w[2].is_alphabetic());
        let at = run.char_indices().any(|(i, c)| c == '@' && i > 0);
        if dotted || at || run.contains('/') || run.contains('\\') {
            found.push(s..i);
        }
    }
    found
}

/// The words of `text` to check, as byte ranges: outside [`skipped_regions`], and words by
/// [`is_checkable`]. A word that ends where the caret is (`caret`) is still being typed and is
/// left alone.
pub fn checkable_words(text: &str, caret: Option<usize>) -> Vec<Range<usize>> {
    let skipped = skipped_regions(text);
    let overlaps = |range: &Range<usize>| {
        skipped
            .iter()
            .any(|r| r.start < range.end && range.start < r.end)
    };
    text.split_word_bound_indices()
        .filter_map(|(start, word)| {
            let range = trim_apostrophes(word, start)?;
            let word = &text[range.clone()];
            (is_checkable(word) && !overlaps(&range) && caret != Some(range.end)).then_some(range)
        })
        .collect()
}

fn is_apostrophe(c: char) -> bool {
    c == '\'' || c == '\u{2019}'
}

/// The word without leading or trailing apostrophes (quotes around it), or `None` if nothing is
/// left.
fn trim_apostrophes(word: &str, start: usize) -> Option<Range<usize>> {
    let lead = word.len() - word.trim_start_matches(is_apostrophe).len();
    let trimmed = word.trim_matches(is_apostrophe);
    (!trimmed.is_empty()).then(|| start + lead..start + lead + trimmed.len())
}

/// Whether a letter is in the Latin script: the blocks the bundled dictionaries' words use.
pub fn is_latin(c: char) -> bool {
    matches!(c,
        'A'..='Z' | 'a'..='z'
        | '\u{00AA}' | '\u{00BA}'
        | '\u{00C0}'..='\u{00D6}' | '\u{00D8}'..='\u{00F6}' | '\u{00F8}'..='\u{024F}'
        | '\u{1E00}'..='\u{1EFF}'
        | '\u{2C60}'..='\u{2C7F}'
        | '\u{A720}'..='\u{A7FF}'
        | '\u{AB30}'..='\u{AB6F}'
        | '\u{FB00}'..='\u{FB06}'
        | '\u{FF21}'..='\u{FF3A}' | '\u{FF41}'..='\u{FF5A}')
}

/// Whether a word is one a dictionary can judge.
pub fn is_checkable(word: &str) -> bool {
    let letters = word.chars().filter(|c| c.is_alphabetic()).count();
    if letters < 2 || !word.chars().all(|c| is_latin(c) || is_apostrophe(c)) {
        return false;
    }
    let upper = word.chars().filter(|c| c.is_uppercase()).count();
    // An acronym (NASA, URLs' "URL") or camelCase (iPhone, someVariable).
    if upper == letters || word.chars().skip(1).any(char::is_uppercase) {
        return false;
    }
    true
}

/// The word as dictionaries spell it: a typographic apostrophe is a plain one.
pub fn normalized(word: &str) -> String {
    word.replace('\u{2019}', "'")
}
