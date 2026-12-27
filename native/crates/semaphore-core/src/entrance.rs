//! Entrance sounds: the words both native apps show and the view state they render.
//!
//! The server stores one sound per member and community and plays it to the voice channel when
//! that member joins. The dialog picks it; the preview plays it on this device only.

use crate::model::{EntranceState, LoadState};

/// The dialog's title, the community menu row and the select's field.
pub const TITLE: &str = "Entrance sound";
/// The dialog's note, with the community's name.
pub fn note(community: &str) -> String {
    format!("Plays for everyone when you join a voice channel in {community}. Up to 6 seconds.")
}

pub const NONE: &str = "None";
/// The preview button, while nothing plays.
pub const PREVIEW: &str = "Play";
/// The preview button, while it plays.
pub const STOP: &str = "Stop";
pub const EMPTY: &str = "No sounds yet. An admin can add some in community settings.";
pub const DELETED: &str = "The sound you picked was deleted. Pick another one.";
pub const NO_RIGHT: &str =
    "You can't use the soundboard in this community, so no sound plays when you join.";
pub const LOAD_FAILED: &str = "Couldn't load your entrance sound.";
pub const TRY_AGAIN: &str = "Try again";
pub const SAVE_FAILED: &str = "Couldn't save your entrance sound. Try again.";
pub const OLD_SERVER: &str = "This server doesn't have entrance sounds yet. It needs an update.";
/// A sound that couldn't be listed by name.
pub const YOUR_SOUND: &str = "Your sound";
/// The listener's switch.
pub const SWITCH: &str = "Play entrance sounds";
pub const SWITCH_HELP: &str = "Sounds people picked for when they join. To silence one person, use \"Mute soundboard\" in their menu.";
/// An entrance is heard this long, and a preview stops after it.
pub const ENTRANCE_MAX_MS: u64 = 6_000;
/// The note's community while its name isn't known.
pub const THIS_COMMUNITY: &str = "this community";

/// The entrance view's state, in the order the checks decide it.
pub fn entrance_state(
    entrance: LoadState,
    roles: LoadState,
    sounds: LoadState,
    old_server: bool,
    can_use_soundboard: bool,
    has_sounds: bool,
    sound_deleted: bool,
) -> EntranceState {
    if matches!(entrance, LoadState::Loading)
        || matches!(roles, LoadState::Loading)
        || matches!(sounds, LoadState::Loading)
    {
        return EntranceState::Loading;
    }
    if matches!(entrance, LoadState::Failed { .. })
        || matches!(roles, LoadState::Failed { .. })
        || matches!(sounds, LoadState::Failed { .. })
    {
        return EntranceState::Failed;
    }
    if old_server {
        return EntranceState::OldServer;
    }
    if !can_use_soundboard {
        return EntranceState::NoRight;
    }
    if !has_sounds {
        return EntranceState::NoSounds;
    }
    if sound_deleted {
        return EntranceState::Deleted;
    }
    EntranceState::Ready
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_state_checks_follow_the_documented_order() {
        let ready = || LoadState::Ready;
        let loading = LoadState::Loading;
        let failed = LoadState::Failed {
            error: crate::model::ErrorView {
                code: "X".into(),
                message: String::new(),
                retryable: false,
                retry_after_ms: None,
            },
        };
        assert_eq!(
            entrance_state(
                loading,
                failed.clone(),
                failed.clone(),
                true,
                false,
                false,
                true
            ),
            EntranceState::Loading
        );
        assert_eq!(
            entrance_state(failed.clone(), ready(), ready(), true, true, false, true),
            EntranceState::Failed
        );
        assert_eq!(
            entrance_state(ready(), ready(), ready(), true, false, false, true),
            EntranceState::OldServer
        );
        assert_eq!(
            entrance_state(ready(), ready(), ready(), false, false, false, true),
            EntranceState::NoRight
        );
        assert_eq!(
            entrance_state(ready(), ready(), ready(), false, true, false, true),
            EntranceState::NoSounds
        );
        assert_eq!(
            entrance_state(ready(), ready(), ready(), false, true, true, true),
            EntranceState::Deleted
        );
        assert_eq!(
            entrance_state(ready(), ready(), ready(), false, true, true, false),
            EntranceState::Ready
        );
    }

    #[test]
    fn the_words_are_the_ones_both_apps_show() {
        assert_eq!(TITLE, "Entrance sound");
        assert_eq!(
            note("Squad"),
            "Plays for everyone when you join a voice channel in Squad. Up to 6 seconds."
        );
        assert_eq!(NONE, "None");
        assert_eq!(PREVIEW, "Play");
        assert_eq!(STOP, "Stop");
        assert_eq!(
            EMPTY,
            "No sounds yet. An admin can add some in community settings."
        );
        assert_eq!(
            DELETED,
            "The sound you picked was deleted. Pick another one."
        );
        assert_eq!(
            NO_RIGHT,
            "You can't use the soundboard in this community, so no sound plays when you join."
        );
        assert_eq!(LOAD_FAILED, "Couldn't load your entrance sound.");
        assert_eq!(SAVE_FAILED, "Couldn't save your entrance sound. Try again.");
        assert_eq!(
            OLD_SERVER,
            "This server doesn't have entrance sounds yet. It needs an update."
        );
        assert_eq!(YOUR_SOUND, "Your sound");
        assert_eq!(TRY_AGAIN, "Try again");
        assert_eq!(SWITCH, "Play entrance sounds");
        assert_eq!(ENTRANCE_MAX_MS, 6_000);
    }
}
