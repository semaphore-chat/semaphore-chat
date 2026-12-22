//! The older clipboard keys of Linux and Windows in every text field: Shift+Insert pastes,
//! Ctrl+Insert copies, Shift+Delete cuts. The field's own Copy and Cut keep a password out of the
//! clipboard, whichever key asked.

use gpui_kit::App;

#[cfg(not(target_os = "macos"))]
pub(crate) fn bind(cx: &mut App) {
    use gpui_kit::KeyBinding;
    use gpui_kit::component::input::{Copy, Cut, Paste};

    // The text field's key context. Bound after the field's own, so Shift+Delete cuts rather than
    // only deleting.
    const FIELD: Option<&str> = Some("Input");
    cx.bind_keys([
        KeyBinding::new("shift-insert", Paste, FIELD),
        KeyBinding::new("ctrl-insert", Copy, FIELD),
        KeyBinding::new("shift-delete", Cut, FIELD),
    ]);
}

/// macOS has no Insert key and no such convention.
#[cfg(target_os = "macos")]
pub(crate) fn bind(_: &mut App) {}
