//! The web's built-in emoji (`emojiData.ts`, exported to `assets/emoji/emoji.json` by
//! `scripts/gen-emoji.sh`) and the picker's search over them and the community's own.
//!
//! Core owns the data because the gpui picker and the mobile bindings both read and search it:
//! one copy, compiled in with `include_str!`, one search. The picker's UI stays in its own crate.

use crate::model::EmojiView;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::LazyLock;

const JSON: &str = include_str!("../../assets/emoji/emoji.json");

/// `QUICK_REACTIONS`: the first eight of "Frequently Used".
pub const QUICK_REACTIONS: [&str; 8] = [
    "\u{1F44D}",
    "\u{1F44E}",
    "\u{2764}\u{FE0F}",
    "\u{1F602}",
    "\u{1F62E}",
    "\u{1F622}",
    "\u{1F621}",
    "\u{1F44F}",
];

/// One category of built-in emoji, in the web picker's order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Category {
    pub name: String,
    pub emoji: Vec<String>,
}

/// The built-in picker's data: its categories and the quick reactions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Catalogue {
    pub categories: Vec<Category>,
    pub quick_reactions: Vec<String>,
}

struct Data {
    catalogue: Catalogue,
    /// `EMOJI_NAMES`: the first is the accessible label, all of them are search terms.
    names: HashMap<String, Vec<String>>,
}

fn strings(value: &Value) -> Vec<String> {
    value
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

fn parse(json: &str) -> Result<Data, String> {
    let root: Value = serde_json::from_str(json).map_err(|error| error.to_string())?;
    let categories = root["categories"]
        .as_array()
        .ok_or("no categories")?
        .iter()
        .map(|category| Category {
            name: category["name"].as_str().unwrap_or_default().to_owned(),
            emoji: strings(&category["emoji"]),
        })
        .collect();
    let names = root["names"]
        .as_object()
        .ok_or("no names")?
        .iter()
        .map(|(emoji, names)| (emoji.clone(), strings(names)))
        .collect();
    Ok(Data {
        catalogue: Catalogue {
            categories,
            quick_reactions: strings(&root["quickReactions"]),
        },
        names,
    })
}

static DATA: LazyLock<Data> = LazyLock::new(|| {
    // Checked in and covered by a test, so a bad file can't reach a build that runs.
    parse(JSON).unwrap_or_else(|error| panic!("assets/emoji/emoji.json: {error}"))
});

/// The built-in categories and quick reactions, in the web picker's order.
pub fn catalogue() -> &'static Catalogue {
    &DATA.catalogue
}

/// What a screen reader says for a built-in emoji: its first name, or the character itself.
pub fn label(emoji: &str) -> String {
    DATA.names
        .get(emoji)
        .and_then(|names| names.first().cloned())
        .unwrap_or_else(|| emoji.to_owned())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SectionKey {
    Custom,
    Category(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Cell {
    Unicode(String),
    Custom(EmojiView),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section {
    pub key: SectionKey,
    pub title: String,
    pub cells: Vec<Cell>,
}

/// The picker's sections for `query`, as `EmojiPickerContent` filters: the community's emoji whose
/// names contain it, first, then each category's emoji whose character or any name contains it.
/// Case doesn't matter; an empty query keeps everything. A section with nothing left is dropped.
pub fn sections(custom: &[EmojiView], query: &str) -> Vec<Section> {
    let query = query.trim().to_lowercase();
    let mut out = Vec::new();
    let custom: Vec<Cell> = custom
        .iter()
        .filter(|emoji| query.is_empty() || emoji.name.to_lowercase().contains(&query))
        .cloned()
        .map(Cell::Custom)
        .collect();
    if !custom.is_empty() {
        out.push(Section {
            key: SectionKey::Custom,
            title: "Custom".to_owned(),
            cells: custom,
        });
    }
    let data = &*DATA;
    for category in &data.catalogue.categories {
        let cells: Vec<Cell> = category
            .emoji
            .iter()
            .filter(|emoji| {
                query.is_empty()
                    || emoji.contains(&query)
                    || data.names.get(*emoji).is_some_and(|names| {
                        names
                            .iter()
                            .any(|name| name.to_lowercase().contains(&query))
                    })
            })
            .cloned()
            .map(Cell::Unicode)
            .collect();
        if cells.is_empty() {
            continue;
        }
        let title = if query.is_empty() {
            category.name.clone()
        } else {
            format!("{} ({})", category.name, cells.len())
        };
        out.push(Section {
            key: SectionKey::Category(category.name.clone()),
            title,
            cells,
        });
    }
    out
}

#[cfg(test)]
mod tests;
