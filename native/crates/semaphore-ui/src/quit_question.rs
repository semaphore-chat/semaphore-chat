//! The question before a quit that would cut an upload off (a kit [`Dialog`], drawn over whatever
//! is on screen). "Keep open" is first, so it has the focus, and is what Escape and a press
//! outside do.

#[cfg(feature = "stories")]
pub mod stories;

use crate::kit::{Button, Dialog};
use gpui_kit::*;
use semaphore_core::wording::UPLOAD_RUNNING;
use std::rc::Rc;

pub const TITLE: &str = "Quit Semaphore Chat?";

pub fn quit_question(
    on_keep: impl Fn(&mut Window, &mut App) + 'static,
    on_quit: impl Fn(&mut Window, &mut App) + 'static,
) -> Dialog {
    let keep = Rc::new(on_keep);
    let close = keep.clone();
    Dialog::new("quit-question", TITLE)
        .description(UPLOAD_RUNNING)
        .action(
            Button::new("quit-keep", "Keep open")
                .ghost()
                .on_click(move |_, window, cx| keep(window, cx)),
        )
        .action(
            Button::new("quit-anyway", "Quit anyway")
                .danger()
                .on_click(move |_, window, cx| on_quit(window, cx)),
        )
        .on_close(move |window, cx| close(window, cx))
}

#[cfg(feature = "stories")]
pub fn stories() -> Vec<crate::stories::Story> {
    stories::stories()
}
