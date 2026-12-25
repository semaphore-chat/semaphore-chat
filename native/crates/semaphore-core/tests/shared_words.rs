//! Android's screens link no Rust, so the shared words they draw are written into a Kotlin file
//! here, as `permission_catalog.rs` does for permission names.

use std::path::Path;

use semaphore_core::channel_presets::{VIEW_DESCRIPTION, VIEW_LABEL};
use semaphore_core::model::{ModerationActionKind, NotAllowed};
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
    let expected = format!(
        "// Generated from semaphore-core's moderation.rs, channel_presets.rs and wording.rs. Don't edit:\n\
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
         {logs}}}\n",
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
