//! Quitting while files are on their way asks first: closing the window when that quits, Quit in
//! the menu, its keys and the tray, and the updater's restart. Closing to the tray doesn't ask,
//! and neither does anything the system does to end the app (shutdown, logout): those never come
//! through here.

use super::AppRoot;
use gpui_kit::*;
use semaphore_core::model::OutgoingState;
use std::sync::Arc;

/// What "Quit anyway" goes on to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuitThen {
    Quit,
    /// The updater's restart, which starts the new build and then quits.
    Restart,
}

/// Sends with files that core doesn't have yet: the composer's files are still being opened.
#[derive(Default)]
struct Preparing(Arc<()>);

impl Global for Preparing {}

/// Counts a send with files as on its way for as long as the result is held.
pub(crate) fn preparing(cx: &mut App) -> Arc<()> {
    cx.default_global::<Preparing>().0.clone()
}

/// Quit, unless there is something to ask first.
pub(crate) fn request(root: &WeakEntity<AppRoot>, cx: &mut App) {
    let held = root
        .update(cx, |root, cx| root.hold_quit(QuitThen::Quit, cx))
        .unwrap_or(false);
    if !held {
        quit(cx);
    }
}

#[cfg(test)]
#[derive(Default)]
pub(crate) struct Quits(pub usize);

#[cfg(test)]
impl Global for Quits {}

fn quit(cx: &mut App) {
    // The test platform's quit does nothing that can be seen.
    #[cfg(test)]
    {
        cx.default_global::<Quits>().0 += 1;
    }
    cx.quit();
}

impl AppRoot {
    /// A file of some message, in any conversation, is still on its way. One that failed and
    /// waits for Retry is not.
    fn uploading(&self, cx: &App) -> bool {
        cx.try_global::<Preparing>()
            .is_some_and(|preparing| Arc::strong_count(&preparing.0) > 1)
            || self.core().is_some_and(|core| {
                core.outgoing()
                    .files
                    .iter()
                    .any(|file| !matches!(file.state, OutgoingState::Failed { .. }))
            })
    }

    /// While files are on their way, asks (bringing the window up) and returns true: the caller
    /// leaves the app running. Asking again keeps the one dialog, for the latest request.
    pub(crate) fn hold_quit(&mut self, then: QuitThen, cx: &mut Context<Self>) -> bool {
        if !self.uploading(cx) {
            return false;
        }
        self.quit_question = Some(then);
        // The caller may be inside the window's update: show it once that is over.
        cx.defer(crate::desktop::bring_up);
        cx.notify();
        true
    }

    /// The uploads ended under the question: nothing left to ask, and the app stays open.
    pub(super) fn settle_quit_question(&mut self, cx: &mut Context<Self>) {
        if self.quit_question.is_some() && !self.uploading(cx) {
            self.quit_question = None;
            cx.notify();
        }
    }

    pub(super) fn quit_dialog(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.quit_question?;
        let keep = cx.entity().downgrade();
        let anyway = cx.entity().downgrade();
        Some(
            semaphore_ui::quit_question::quit_question(
                move |_, cx| {
                    keep.update(cx, |root, cx| {
                        root.quit_question = None;
                        cx.notify();
                    })
                    .ok();
                },
                move |_, cx| {
                    anyway.update(cx, |root, cx| root.quit_anyway(cx)).ok();
                },
            )
            .into_any_element(),
        )
    }

    fn quit_anyway(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        match self.quit_question.take() {
            Some(QuitThen::Quit) => quit(cx),
            Some(QuitThen::Restart) => self.restart_to_update(true, cx),
            None => {}
        }
    }
}
