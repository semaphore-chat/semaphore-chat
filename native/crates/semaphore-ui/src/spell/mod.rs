//! Spellcheck for the composer: bundled Hunspell dictionaries read by `spellbook` (pure Rust), the
//! rules for which words are checked (`tokens`), and [`Spelling`], the app-wide state the host
//! configures and every composer reads.
//!
//! - The dictionaries are bundled: English (United States) and English (United Kingdom), from
//!   wooorm/dictionaries (SCOWL-derived, MIT AND BSD; `assets/dictionaries/`). Nothing downloads.
//! - A dictionary is parsed off the UI thread the first time spelling is on with its language, and
//!   kept for the life of the app.
//! - The personal dictionary is the user's own (core's `Core::dictionary`, kept per user on the
//!   server): the host hands its words to [`Spelling::set_personal_words`].
//! - "Check spelling" and the languages are this device's settings: the host stores them and calls
//!   [`Spelling::configure`].

mod tokens;

#[cfg(test)]
mod tests;

pub use tokens::{checkable_words, is_checkable, normalized, skipped_regions};

use gpui_kit::{App, AppContext as _, Global};
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

/// The most suggestions a misspelled word offers.
pub const MAX_SUGGESTIONS: usize = 5;

/// A bundled dictionary.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum SpellLanguage {
    EnUs,
    EnGb,
}

impl SpellLanguage {
    /// Every bundled language, in the order settings lists them.
    pub const ALL: [SpellLanguage; 2] = [SpellLanguage::EnUs, SpellLanguage::EnGb];

    /// The BCP 47 tag the settings store keeps.
    pub fn code(self) -> &'static str {
        match self {
            SpellLanguage::EnUs => "en-US",
            SpellLanguage::EnGb => "en-GB",
        }
    }

    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|language| language.code().eq_ignore_ascii_case(code))
    }

    /// What settings calls it.
    pub fn label(self) -> &'static str {
        match self {
            SpellLanguage::EnUs => "English (United States)",
            SpellLanguage::EnGb => "English (United Kingdom)",
        }
    }

    /// The language a new install checks in, from the system's locale (`LANG`-style, `en_GB.UTF-8`
    /// or `en-GB`): British English for a British, Irish, Australian or New Zealand locale, and
    /// American English otherwise.
    pub fn default_for_locale(locale: &str) -> Self {
        let region = locale
            .split(['.', '@'])
            .next()
            .unwrap_or_default()
            .split(['_', '-'])
            .nth(1)
            .unwrap_or_default()
            .to_ascii_uppercase();
        match region.as_str() {
            "GB" | "IE" | "AU" | "NZ" => SpellLanguage::EnGb,
            _ => SpellLanguage::EnUs,
        }
    }

    fn sources(self) -> (&'static str, &'static str) {
        match self {
            SpellLanguage::EnUs => (
                include_str!("../../assets/dictionaries/en_US.aff"),
                include_str!("../../assets/dictionaries/en_US.dic"),
            ),
            SpellLanguage::EnGb => (
                include_str!("../../assets/dictionaries/en_GB.aff"),
                include_str!("../../assets/dictionaries/en_GB.dic"),
            ),
        }
    }

    /// Parses the bundled dictionary. Slow (tens of milliseconds): call it off the UI thread.
    pub fn parse(self) -> spellbook::Dictionary {
        let (aff, dic) = self.sources();
        spellbook::Dictionary::new(aff, dic).expect("the bundled dictionaries parse")
    }
}

/// What checking needs, cheap to clone and send to a background task: the loaded dictionaries and
/// the personal words.
#[derive(Clone, Default)]
pub struct SpellSnapshot {
    dictionaries: Vec<Arc<spellbook::Dictionary>>,
    personal: Arc<HashSet<String>>,
}

impl SpellSnapshot {
    /// `personal` as typed: apostrophes are made plain here, as words are when checked.
    pub fn new(dictionaries: Vec<Arc<spellbook::Dictionary>>, personal: HashSet<String>) -> Self {
        Self {
            dictionaries,
            personal: Arc::new(personal.iter().map(|word| normalized(word)).collect()),
        }
    }

    /// Whether a word is spelled right: a dictionary takes it, or the personal dictionary has it.
    /// A personal word in lower case also takes its capitalised form, as a dictionary word does,
    /// and either takes its possessive (`dropbear's`).
    pub fn accepts(&self, word: &str) -> bool {
        let word = normalized(word);
        if self.dictionaries.iter().any(|d| d.check(&word)) || self.personal_has(&word) {
            return true;
        }
        word.strip_suffix("'s").is_some_and(|stem| {
            self.dictionaries.iter().any(|d| d.check(stem)) || self.personal_has(stem)
        })
    }

    fn personal_has(&self, word: &str) -> bool {
        if self.personal.contains(word) {
            return true;
        }
        let mut chars = word.chars();
        match chars.next() {
            Some(first) if first.is_uppercase() => {
                let lowered: String = first.to_lowercase().chain(chars).collect();
                self.personal.contains(&lowered)
            }
            _ => false,
        }
    }

    /// The misspelled words of `text`, as byte ranges, in order. `caret`: the word being typed
    /// there is left alone. `ignored`: words to accept in this message only.
    pub fn misspelled(
        &self,
        text: &str,
        caret: Option<usize>,
        ignored: &HashSet<String>,
    ) -> Vec<Range<usize>> {
        checkable_words(text, caret)
            .into_iter()
            .filter(|range| {
                let word = &text[range.clone()];
                !ignored.contains(word) && !self.accepts(word)
            })
            .collect()
    }

    /// Up to [`MAX_SUGGESTIONS`] spellings for a word, best first, from every dictionary.
    pub fn suggest(&self, word: &str) -> Vec<String> {
        let word = normalized(word);
        let mut found: Vec<String> = Vec::new();
        for dictionary in &self.dictionaries {
            let mut out = Vec::new();
            dictionary.suggest(&word, &mut out);
            for suggestion in out {
                if !found.contains(&suggestion) {
                    found.push(suggestion);
                }
            }
        }
        found.truncate(MAX_SUGGESTIONS);
        found
    }
}

/// The app's spelling: on or off, the languages and their loaded dictionaries, and the personal
/// words. A global, so every composer reads the same one and is told (`observe_global`) when it
/// changes.
#[derive(Default)]
pub struct Spelling {
    enabled: bool,
    languages: Vec<SpellLanguage>,
    loaded: HashMap<SpellLanguage, Arc<spellbook::Dictionary>>,
    loading: HashSet<SpellLanguage>,
    /// Normalised (`normalized`), and shared with every snapshot rather than copied per check.
    personal: Arc<HashSet<String>>,
}

impl Global for Spelling {}

impl Spelling {
    /// Turns spelling on or off and picks the languages. A language not loaded yet is parsed in
    /// the background; composers check once it is in.
    pub fn configure(enabled: bool, languages: Vec<SpellLanguage>, cx: &mut App) {
        let mut languages = languages;
        languages.sort();
        languages.dedup();
        if cx.try_global::<Spelling>().is_some_and(|spelling| {
            spelling.enabled == enabled
                && spelling.languages == languages
                && languages
                    .iter()
                    .all(|l| spelling.loaded.contains_key(l) || spelling.loading.contains(l))
        }) {
            return;
        }
        let spelling = cx.default_global::<Spelling>();
        spelling.enabled = enabled;
        spelling.languages = languages.clone();
        if !enabled {
            return;
        }
        for language in languages {
            let spelling = cx.global_mut::<Spelling>();
            if spelling.loaded.contains_key(&language) || !spelling.loading.insert(language) {
                continue;
            }
            let parse = cx.background_spawn(async move { language.parse() });
            cx.spawn(async move |cx| {
                let dictionary = Arc::new(parse.await);
                cx.update(|cx| {
                    let spelling = cx.global_mut::<Spelling>();
                    spelling.loading.remove(&language);
                    spelling.loaded.insert(language, dictionary);
                });
            })
            .detach();
        }
    }

    /// The same, parsing on this thread: for stories and tests, which draw at once.
    pub fn configure_now(enabled: bool, languages: Vec<SpellLanguage>, cx: &mut App) {
        let spelling = cx.default_global::<Spelling>();
        for language in &languages {
            spelling
                .loaded
                .entry(*language)
                .or_insert_with(|| Arc::new(language.parse()));
        }
        Self::configure(enabled, languages, cx);
    }

    /// The signed-in user's own words, from their personal dictionary; none while signed out or
    /// while that account's dictionary isn't loaded, so no other account's words are accepted.
    /// Apostrophes are made plain, as checked words are.
    pub fn set_personal_words(words: impl IntoIterator<Item = String>, cx: &mut App) {
        let words: HashSet<String> = words.into_iter().map(|word| normalized(&word)).collect();
        if cx
            .try_global::<Spelling>()
            .is_some_and(|spelling| *spelling.personal == words)
        {
            return;
        }
        cx.default_global::<Spelling>().personal = Arc::new(words);
    }

    /// Whether spelling is on.
    pub fn enabled(cx: &App) -> bool {
        cx.try_global::<Spelling>().is_some_and(|s| s.enabled)
    }

    /// What a composer checks with, or `None` while spelling is off or no chosen dictionary is
    /// loaded yet.
    pub fn snapshot(cx: &App) -> Option<SpellSnapshot> {
        let spelling = cx.try_global::<Spelling>()?;
        if !spelling.enabled {
            return None;
        }
        let dictionaries: Vec<_> = spelling
            .languages
            .iter()
            .filter_map(|language| spelling.loaded.get(language).cloned())
            .collect();
        (!dictionaries.is_empty()).then(|| SpellSnapshot {
            dictionaries,
            personal: spelling.personal.clone(),
        })
    }
}
