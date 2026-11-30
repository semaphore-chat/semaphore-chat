//! The exported data and the search over it.

use super::{Cell, QUICK_REACTIONS, SectionKey, catalogue, label, parse, sections};
use crate::model::EmojiView;

fn emoji(id: &str, name: &str) -> EmojiView {
    EmojiView {
        id: id.into(),
        name: name.into(),
        file_id: format!("file-{id}"),
    }
}

fn custom() -> Vec<EmojiView> {
    vec![
        emoji("e1", "party_blob"),
        emoji("e2", "Cat_Jam"),
        emoji("e3", "shipit"),
        emoji("e4", "heart_spin"),
        emoji("e5", "wave"),
    ]
}

#[test]
fn the_export_parses_and_matches_quick_reactions() {
    let data = catalogue();
    let names: Vec<&str> = data.categories.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "Frequently Used",
            "Smileys & People",
            "Animals & Nature",
            "Food & Drink",
            "Activities & Sports",
            "Objects & Symbols"
        ]
    );
    assert_eq!(data.quick_reactions, QUICK_REACTIONS);
    assert_eq!(
        data.categories[0].emoji[..8],
        QUICK_REACTIONS.map(str::to_owned)
    );
    assert_eq!(label("\u{1F44D}"), "thumbs up");
    assert_eq!(label("\u{1F9C4}"), "\u{1F9C4}", "no name: the character");
    assert!(parse("{").is_err());
}

fn titles(query: &str) -> Vec<String> {
    sections(&custom(), query)
        .into_iter()
        .map(|section| section.title)
        .collect()
}

#[test]
fn no_query_keeps_everything_with_custom_first() {
    let all = sections(&custom(), "  ");
    assert_eq!(all[0].key, SectionKey::Custom);
    assert_eq!(all[0].cells.len(), 5);
    assert_eq!(all.len(), 7);
    assert_eq!(all[1].title, "Frequently Used", "no counts without a query");
    assert!(
        sections(&[], "")
            .iter()
            .all(|s| s.key != SectionKey::Custom)
    );
}

#[test]
fn search_matches_names_case_blind_and_counts_per_category() {
    assert_eq!(
        titles("HEART"),
        [
            "Custom",
            "Frequently Used (2)",
            "Smileys & People (1)",
            "Objects & Symbols (1)"
        ]
    );
    let cat = sections(&custom(), "cat");
    assert_eq!(
        cat[0].cells,
        [Cell::Custom(emoji("e2", "Cat_Jam"))],
        "custom names match case-blind"
    );
}

#[test]
fn search_matches_the_character_itself() {
    let found = sections(&[], "\u{1F355}");
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].cells, [Cell::Unicode("\u{1F355}".into())]);
}

#[test]
fn no_match_leaves_no_sections() {
    assert!(sections(&custom(), "zzzz").is_empty());
}
