//! Android's screens link no Rust, so the shared words they draw are written into a Kotlin file
//! here, as `permission_catalog.rs` does for permission names.

use std::path::Path;

use semaphore_core::channel_presets::{VIEW_DESCRIPTION, VIEW_LABEL};
use semaphore_core::model::themes::{
    self, ACCENT, ANY_COLOR, BACKGROUND, CUSTOM, CUSTOM_LINE, DARK_THEMES, DESCRIPTION,
    LIGHT_THEMES, LOAD_FAILED, MADE_DARKER, MADE_LIGHTER, RESET, SAVE_FAILED, SHADE,
    START_FROM_THEME, STRENGTH, USED_WHEN_DARK, USED_WHEN_LIGHT, WITHOUT_CONTRAST, WITHOUT_FRAME,
    WITHOUT_FRAME_AND_CONTRAST,
};
use semaphore_core::model::{ModerationActionKind, NotAllowed, ThemeMode};
use semaphore_core::moderation::{
    BAN_DEFAULT_SECONDS, REASON_MAX, TIMEOUT_DEFAULT_SECONDS, blocked_reason, log_action_label,
};
use semaphore_core::wording::YOU_SUFFIX;

#[test]
fn androids_copy_is_up_to_date() {
    use ModerationActionKind::*;
    let logs: String = [
        Ban,
        Unban,
        Kick,
        Timeout,
        RemoveTimeout,
        DeleteMessage,
        PinMessage,
        UnpinMessage,
        Unknown,
    ]
    .map(|kind| {
        format!(
            "    const val LOG_{} = \"{}\"\n",
            screaming(&format!("{kind:?}")),
            log_action_label(kind)
        )
    })
    .concat();
    let theme_words: String = [
        ("DARK_THEMES", DARK_THEMES),
        ("LIGHT_THEMES", LIGHT_THEMES),
        ("THEMES_DESCRIPTION", DESCRIPTION),
        ("THEME_CUSTOM", CUSTOM),
        ("THEME_CUSTOM_LINE", CUSTOM_LINE),
        ("USED_WHEN_DARK", USED_WHEN_DARK),
        ("USED_WHEN_LIGHT", USED_WHEN_LIGHT),
        ("BACKGROUND", BACKGROUND),
        ("ACCENT", ACCENT),
        ("ANY_COLOR", ANY_COLOR),
        ("STRENGTH", STRENGTH),
        ("SHADE", SHADE),
        ("START_FROM_THEME", START_FROM_THEME),
        ("RESET", RESET),
        ("THEME_SAVE_FAILED", SAVE_FAILED),
        ("THEMES_LOAD_FAILED", LOAD_FAILED),
        ("WITHOUT_FRAME", WITHOUT_FRAME),
        ("WITHOUT_CONTRAST", WITHOUT_CONTRAST),
        ("WITHOUT_FRAME_AND_CONTRAST", WITHOUT_FRAME_AND_CONTRAST),
        ("MADE_LIGHTER", MADE_LIGHTER),
        ("MADE_DARKER", MADE_DARKER),
    ]
    .map(|(name, words)| format!("    const val {name} = \"{words}\"\n"))
    .concat();
    let expected = format!(
        "// Generated from semaphore-core's moderation.rs, channel_presets.rs, wording.rs and model/themes.rs. Don't edit:\n\
         // change those, then run `SEMAPHORE_WRITE_WORDS=1 cargo test -p semaphore-core --test shared_words`.\n\
         package app.semaphorechat.android.screens\n\n\
         internal object SharedWords {{\n\
         \x20   const val BLOCKED_RANK = \"{}\"\n\
         \x20   const val BLOCKED_SELF = \"{}\"\n\
         \x20   const val BLOCKED_MISSING = \"{}\"\n\
         \x20   const val REASON_MAX = {REASON_MAX}\n\
         \x20   const val BAN_DEFAULT_SECONDS = {BAN_DEFAULT_SECONDS}\n\
         \x20   const val TIMEOUT_DEFAULT_SECONDS = {TIMEOUT_DEFAULT_SECONDS}\n\
         \x20   const val VIEW_LABEL = \"{VIEW_LABEL}\"\n\
         \x20   const val VIEW_DESCRIPTION = \"{VIEW_DESCRIPTION}\"\n\
         \x20   const val YOU_SUFFIX = \"{YOU_SUFFIX}\"\n\
         {logs}{theme_words}}}\n",
        blocked_reason(NotAllowed::Rank),
        blocked_reason(NotAllowed::SelfTarget),
        blocked_reason(NotAllowed::Missing),
    );
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(
        "../../android/screens/src/main/java/app/semaphorechat/android/screens/SharedWords.kt",
    );
    if std::env::var_os("SEMAPHORE_WRITE_WORDS").is_some() {
        std::fs::write(&path, &expected).unwrap();
    }
    let actual = std::fs::read_to_string(&path).unwrap_or_default();
    assert!(actual == expected, "SharedWords.kt is out of date");
}

/// The named themes for the Android stories, which run without the Rust library: what
/// `theme_grid` would give them.
#[test]
fn the_android_stories_themes_are_up_to_date() {
    let list = |mode: ThemeMode| -> String {
        themes::themes_of(mode)
            .map(|theme| {
                let roles: Vec<String> = theme
                    .palette
                    .roles()
                    .iter()
                    .map(|role| format!("{:08x}", role.0))
                    .collect();
                format!(
                    "        StoryNamedTheme(\n\
                     \x20           \"{}\",\n\
                     \x20           \"{}\",\n\
                     \x20           \"{}\",\n\
                     \x20           \"{} \" +\n\
                     \x20               \"{}\",\n\
                     \x20       ),\n",
                    theme.id,
                    theme.name,
                    themes::tile_description(theme),
                    roles[..10].join(" "),
                    roles[10..].join(" "),
                )
            })
            .collect()
    };
    let expected = format!(
        "// Generated from semaphore-core's model/themes.rs. Don't edit: change the themes, then run\n\
         // `SEMAPHORE_WRITE_WORDS=1 cargo test -p semaphore-core --test shared_words`.\n\
         package app.semaphorechat.android.kit.stories\n\n\
         /** A named theme: its roles as `#rrggbbaa` in [app.semaphorechat.android.kit.KitPalette]'s order. */\n\
         class StoryNamedTheme(val id: String, val name: String, val line: String, val roles: String)\n\n\
         object StoryNamedThemes {{\n\
         \x20   val dark: List<StoryNamedTheme> = listOf(\n{}    )\n\n\
         \x20   val light: List<StoryNamedTheme> = listOf(\n{}    )\n\
         }}\n",
        list(ThemeMode::Dark),
        list(ThemeMode::Light),
    );
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(
        "../../android/kit/src/storyShared/java/app/semaphorechat/android/kit/stories/StoryNamedThemes.kt",
    );
    if std::env::var_os("SEMAPHORE_WRITE_WORDS").is_some() {
        std::fs::write(&path, &expected).unwrap();
    }
    let actual = std::fs::read_to_string(&path).unwrap_or_default();
    assert!(actual == expected, "StoryNamedThemes.kt is out of date");
}

/// "RemoveTimeout" -> "REMOVE_TIMEOUT".
fn screaming(name: &str) -> String {
    let mut out = String::new();
    for (index, letter) in name.chars().enumerate() {
        if index > 0 && letter.is_uppercase() {
            out.push('_');
        }
        out.push(letter.to_ascii_uppercase());
    }
    out
}
