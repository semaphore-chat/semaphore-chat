//! The emoji picker's data and search, for the mobile pickers. The data lives in
//! `semaphore_core::emoji`; this flattens its sections into the hits a list view can draw.

use crate::SemaphoreCore;
use semaphore_core::emoji::{self as core_emoji, Cell, Section};

/// One category of built-in emoji, in the web picker's order.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct EmojiCategory {
    pub name: String,
    pub emoji: Vec<String>,
}

/// The built-in picker's data: its categories and the quick reactions.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct EmojiCatalogue {
    pub categories: Vec<EmojiCategory>,
    pub quick_reactions: Vec<String>,
}

/// One result of the picker's search: a built-in character, or one of the community's emoji.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum EmojiHit {
    /// `label` is what a screen reader says (its first name, or the character itself).
    Unicode { emoji: String, label: String },
    /// `file_id` is the emoji's image, loaded like any other file.
    Custom {
        id: String,
        name: String,
        file_id: String,
    },
}

fn catalogue() -> EmojiCatalogue {
    let data = core_emoji::catalogue();
    EmojiCatalogue {
        categories: data
            .categories
            .iter()
            .map(|category| EmojiCategory {
                name: category.name.clone(),
                emoji: category.emoji.clone(),
            })
            .collect(),
        quick_reactions: data.quick_reactions.clone(),
    }
}

fn hit(cell: Cell) -> EmojiHit {
    match cell {
        Cell::Unicode(character) => EmojiHit::Unicode {
            label: core_emoji::label(&character),
            emoji: character,
        },
        Cell::Custom(emoji) => EmojiHit::Custom {
            id: emoji.id,
            name: emoji.name,
            file_id: emoji.file_id,
        },
    }
}

/// The picker's order, as one list: the community's emoji first, then each category, dropping the
/// section titles.
fn hits(sections: Vec<Section>) -> Vec<EmojiHit> {
    sections
        .into_iter()
        .flat_map(|section| section.cells)
        .map(hit)
        .collect()
}

#[uniffi::export]
impl SemaphoreCore {
    /// The built-in categories and quick reactions.
    pub fn emoji_catalogue(&self) -> EmojiCatalogue {
        self.sync(|_| catalogue())
    }

    /// The picker's search: the community's custom emoji first, then the built-in ones, in the
    /// order the picker shows them. `community_id` None (no community) reads only built-ins.
    pub fn search_emoji(&self, query: String, community_id: Option<String>) -> Vec<EmojiHit> {
        self.sync(move |core| {
            let custom = community_id
                .map(|id| core.custom_emojis(id))
                .unwrap_or_default();
            hits(core_emoji::sections(&custom, &query))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CoreListener, WallClock};
    use semaphore_core::CoreEvent;
    use semaphore_core::emoji::QUICK_REACTIONS as CORE_QUICK_REACTIONS;
    use semaphore_core::model::EmojiView;
    use std::sync::Arc;

    struct FixedClock;
    impl WallClock for FixedClock {
        fn now_ms(&self) -> u64 {
            1_000
        }
    }

    struct Listener;
    impl CoreListener for Listener {
        fn on_event(&self, _event: CoreEvent) {}
    }

    fn core() -> Arc<SemaphoreCore> {
        SemaphoreCore::new(Arc::new(FixedClock), Arc::new(Listener))
    }

    fn custom(id: &str, name: &str) -> EmojiView {
        EmojiView {
            id: id.into(),
            name: name.into(),
            file_id: format!("file-{id}"),
        }
    }

    #[test]
    fn the_catalogue_is_cores_categories_and_quick_reactions() {
        let catalogue = core().emoji_catalogue();
        assert_eq!(catalogue.categories.len(), 6);
        assert_eq!(catalogue.categories[0].name, "Frequently Used");
        assert_eq!(
            catalogue.categories[0].emoji[..8],
            CORE_QUICK_REACTIONS.map(str::to_owned)
        );
        assert_eq!(catalogue.quick_reactions, CORE_QUICK_REACTIONS);
    }

    #[test]
    fn custom_emoji_come_first_then_built_ins_with_their_labels() {
        let hits = hits(core_emoji::sections(&[custom("e1", "party_blob")], "party"));
        assert_eq!(
            hits.first(),
            Some(&EmojiHit::Custom {
                id: "e1".into(),
                name: "party_blob".into(),
                file_id: "file-e1".into(),
            })
        );
        assert_eq!(
            hits.get(1),
            Some(&EmojiHit::Unicode {
                emoji: "\u{1F389}".into(),
                label: "party".into(),
            }),
            "the first built-in match, labelled by its first name"
        );
    }

    #[test]
    fn searching_without_a_community_reads_only_built_ins() {
        let hits = core().search_emoji("thumbs".into(), None);
        assert_eq!(
            hits.first(),
            Some(&EmojiHit::Unicode {
                emoji: "\u{1F44D}".into(),
                label: "thumbs up".into(),
            })
        );
        assert!(core().search_emoji("zzzz".into(), None).is_empty());
    }
}
