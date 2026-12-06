use super::*;
use std::sync::LazyLock;

static US: LazyLock<Arc<spellbook::Dictionary>> =
    LazyLock::new(|| Arc::new(SpellLanguage::EnUs.parse()));
static GB: LazyLock<Arc<spellbook::Dictionary>> =
    LazyLock::new(|| Arc::new(SpellLanguage::EnGb.parse()));

fn us(personal: &[&str]) -> SpellSnapshot {
    SpellSnapshot::new(
        vec![US.clone()],
        personal.iter().map(|w| w.to_string()).collect(),
    )
}

fn flagged(text: &str, snapshot: &SpellSnapshot) -> Vec<String> {
    snapshot
        .misspelled(text, None, &HashSet::new())
        .into_iter()
        .map(|range| text[range].to_owned())
        .collect()
}

#[test]
fn flags_misspelled_words_only() {
    let s = us(&[]);
    assert_eq!(
        flagged("The quick brwn fox jumpd over the lazy dog.", &s),
        ["brwn", "jumpd"]
    );
    assert_eq!(flagged("Don't worry, it's fine.", &s), Vec::<String>::new());
    // A typographic apostrophe reads as a plain one.
    assert_eq!(flagged("Don\u{2019}t worry", &s), Vec::<String>::new());
}

#[test]
fn skips_code_links_mentions_channels_and_shortcodes() {
    let s = us(&[]);
    let text = "hey @dropbear see #tomatillo-chat and `fn mispeled()` at https://exampel.test/pathh \
                :smiley_cat: ```\nlet wrng = 1;\n``` but this wrod counts";
    assert_eq!(flagged(text, &s), ["wrod"]);
}

#[test]
fn skips_addresses_acronyms_camel_case_and_numbers() {
    let s = us(&[]);
    let text =
        "mail pri@exampel.test or see exampel.test, the NASAX team, iPhonez, abc123 and snake_wrd";
    assert_eq!(flagged(text, &s), Vec::<String>::new());
}

#[test]
fn the_word_being_typed_is_left_alone() {
    let s = us(&[]);
    let text = "hello wrld";
    let ranges = s.misspelled(text, Some(text.len()), &HashSet::new());
    assert!(ranges.is_empty());
    let ranges = s.misspelled(text, Some(2), &HashSet::new());
    assert_eq!(ranges, vec![6..10]);
}

#[test]
fn personal_and_ignored_words_are_accepted() {
    let s = us(&["dropbear", "Tomatillo"]);
    assert!(s.accepts("dropbear"));
    assert!(s.accepts("Dropbear"));
    assert!(s.accepts("dropbear's"));
    assert!(s.accepts("Tomatillo"));
    assert!(!s.accepts("tomatillo") || US.check("tomatillo"));
    let ignored: HashSet<String> = ["gracie".to_owned()].into();
    assert!(s.misspelled("hi gracie", None, &ignored).is_empty());
}

#[test]
fn suggestions_are_capped_and_sensible() {
    let s = us(&[]);
    let suggestions = s.suggest("wrod");
    assert!(suggestions.len() <= MAX_SUGGESTIONS && !suggestions.is_empty());
    assert!(suggestions.iter().any(|w| w == "word"), "{suggestions:?}");
}

#[test]
fn british_and_american_spellings() {
    let gb = SpellSnapshot::new(vec![GB.clone()], HashSet::new());
    assert!(gb.accepts("colour"));
    assert!(us(&[]).accepts("color"));
    assert!(!us(&[]).accepts("colour"));
    let both = SpellSnapshot::new(vec![US.clone(), GB.clone()], HashSet::new());
    assert!(both.accepts("colour") && both.accepts("color"));
}

#[test]
fn languages_and_locales() {
    assert_eq!(SpellLanguage::from_code("en-gb"), Some(SpellLanguage::EnGb));
    assert_eq!(SpellLanguage::from_code("fr-FR"), None);
    assert_eq!(
        SpellLanguage::default_for_locale("en_GB.UTF-8"),
        SpellLanguage::EnGb
    );
    assert_eq!(
        SpellLanguage::default_for_locale("en-AU"),
        SpellLanguage::EnGb
    );
    assert_eq!(
        SpellLanguage::default_for_locale("en_US.UTF-8"),
        SpellLanguage::EnUs
    );
    assert_eq!(SpellLanguage::default_for_locale("C"), SpellLanguage::EnUs);
}

#[test]
fn checkable_ranges_are_char_boundaries() {
    let text = "naïve café “quoted” 'wrds' — émoji 😀 straße";
    for range in checkable_words(text, None) {
        assert!(text.is_char_boundary(range.start) && text.is_char_boundary(range.end));
        assert!(is_checkable(&text[range]));
    }
}

proptest::proptest! {
    #[test]
    fn ranges_stay_inside_prose(text in "[a-zA-Z@#:`'’ ./_0-9é😀\n]{0,60}") {
        let skipped = skipped_regions(&text);
        for range in checkable_words(&text, None) {
            proptest::prop_assert!(text.is_char_boundary(range.start));
            proptest::prop_assert!(text.is_char_boundary(range.end));
            proptest::prop_assert!(!skipped.iter().any(|r| r.start < range.end && range.start < r.end));
        }
    }
}

/// The cost of parsing en-US, for the design notes: run with
/// `cargo test --release -p semaphore-ui --lib spell::tests::load_cost -- --ignored --nocapture`.
#[test]
#[ignore]
fn load_cost() {
    fn rss_kb() -> u64 {
        std::fs::read_to_string("/proc/self/status")
            .ok()
            .and_then(|s| {
                s.lines()
                    .find(|l| l.starts_with("VmRSS:"))
                    .and_then(|l| l.split_whitespace().nth(1))
                    .and_then(|n| n.parse().ok())
            })
            .unwrap_or(0)
    }
    let before = rss_kb();
    let start = std::time::Instant::now();
    let dictionary = SpellLanguage::EnUs.parse();
    let parse = start.elapsed();
    let after = rss_kb();
    let start = std::time::Instant::now();
    let mut out = Vec::new();
    dictionary.suggest("wrod", &mut out);
    let suggest = start.elapsed();
    println!(
        "en-US: parse {parse:?}, RSS +{} KiB, suggest(\"wrod\") {suggest:?}",
        after.saturating_sub(before)
    );
}

#[test]
fn only_scripts_a_loaded_dictionary_covers_are_checked() {
    let s = us(&[]);
    // Cyrillic and Hangul: no bundled dictionary covers them, so nothing is flagged.
    assert!(flagged("привет, как дела", &s).is_empty());
    assert!(flagged("안녕하세요 반갑습니다", &s).is_empty());
    // A mixed-script word is left alone too; Latin around them is still checked.
    assert_eq!(flagged("wrod привет wrodпривет fine", &s), ["wrod"]);
    assert!(is_checkable("naïve"));
    assert!(!is_checkable("дела"));
}

#[test]
fn personal_words_with_a_curly_apostrophe_match_either_form() {
    let s = us(&["y\u{2019}allz"]);
    assert!(s.accepts("y'allz"));
    assert!(s.accepts("y\u{2019}allz"));
}
