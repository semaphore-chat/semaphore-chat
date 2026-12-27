//! Quitting while files are on their way, or a replay clip waits to be uploaded, asks first: closing the window when that quits, Quit in
//! the menu, its keys and the tray, and the updater's restart. Closing to the tray doesn't ask,
//! and neither does a system shutdown, which never comes through here. A Linux desktop such as
//! KDE closes windows at logout as the close button does, so that asks too (then "Log Out Anyway").

use super::AppRoot;
use gpui_kit::*;
use semaphore_core::model::OutgoingState;
use semaphore_core::wording::{CLIP_NOT_UPLOADED, UPLOAD_RUNNING};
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
struct Preparing {
    held: Arc<()>,
    /// Who last asked, to be told when a send stops counting.
    asked: Option<WeakEntity<AppRoot>>,
}

impl Global for Preparing {}

/// Dropped in this order: the count is down by the time the channel closes.
pub(crate) struct PreparingSend {
    _held: Arc<()>,
    _dropped: async_channel::Sender<()>,
}

/// Counts a send with files as on its way for as long as the result is held. Letting go settles
/// an open question, whether or not the send, or its pane, is still there to say anything.
pub(crate) fn preparing(cx: &mut App) -> PreparingSend {
    let held = cx.default_global::<Preparing>().held.clone();
    let (sender, dropped) = async_channel::bounded::<()>(1);
    cx.spawn(async move |cx| {
        let _ = dropped.recv().await;
        cx.update(|cx| {
            if let Some(root) = cx.default_global::<Preparing>().asked.clone() {
                root.update(cx, |root, cx| root.settle_quit_question(cx))
                    .ok();
            }
        });
    })
    .detach();
    PreparingSend {
        _held: held,
        _dropped: sender,
    }
}

/// Quit, unless there is something to ask first. Asked again while the window is not in front,
/// it quits: a question nobody can see must not keep the app running.
pub(crate) fn request(root: &WeakEntity<AppRoot>, cx: &mut App) {
    let held = root
        .update(cx, |root, cx| {
            let unseen = root.quit_question.is_some() && cx.active_window() != Some(root.window);
            !unseen && root.hold_quit(QuitThen::Quit, cx)
        })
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

pub(crate) fn quit(cx: &mut App) {
    // The test platform's quit does nothing that can be seen.
    #[cfg(test)]
    {
        cx.default_global::<Quits>().0 += 1;
    }
    cx.quit();
}

impl AppRoot {
    /// What quitting now would cost, to ask about: a running upload, or a clip that stopped.
    fn at_stake(&self, cx: &App) -> Option<&'static str> {
        if self.uploading(cx) {
            return Some(UPLOAD_RUNNING);
        }
        // A stopped clip is deleted with the app: there is no other copy.
        self.cores(cx)
            .iter()
            .any(|(_, core)| !core.clip_uploads().is_empty())
            .then_some(CLIP_NOT_UPLOADED)
    }

    /// A file of some message, in any conversation, is still on its way. One that failed and
    /// waits for Retry is not.
    fn uploading(&self, cx: &App) -> bool {
        cx.try_global::<Preparing>()
            .is_some_and(|preparing| Arc::strong_count(&preparing.held) > 1)
            // Any server's: quitting ends them all.
            || self.cores(cx).iter().any(|(_, core)| {
                core.outgoing()
                    .files
                    .iter()
                    .any(|file| !matches!(file.state, OutgoingState::Failed { .. }))
                    // A replay clip made here, on its way to the server.
                    || core.clip_uploads().iter().any(|clip| clip.failed.is_none())
            })
    }

    /// While files are on their way, asks (bringing the window up) and returns true: the caller
    /// leaves the app running. Asking again keeps the one dialog, for the latest request.
    pub(crate) fn hold_quit(&mut self, then: QuitThen, cx: &mut Context<Self>) -> bool {
        if self.at_stake(cx).is_none() {
            return false;
        }
        self.quit_question = Some(then);
        cx.default_global::<Preparing>().asked = Some(cx.entity().downgrade());
        // The caller may be inside the window's update: show it once that is over.
        cx.defer(crate::desktop::bring_up);
        cx.notify();
        true
    }

    /// The uploads ended under the question: nothing left to ask, and the app stays open.
    pub(super) fn settle_quit_question(&mut self, cx: &mut Context<Self>) {
        if self.quit_question.is_some() && self.at_stake(cx).is_none() {
            self.quit_question = None;
            cx.notify();
        }
    }

    pub(super) fn quit_dialog(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.quit_question?;
        let why = self.at_stake(cx).unwrap_or(UPLOAD_RUNNING);
        let keep = cx.entity().downgrade();
        let anyway = cx.entity().downgrade();
        Some(
            semaphore_ui::quit_question::quit_question(
                why,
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
