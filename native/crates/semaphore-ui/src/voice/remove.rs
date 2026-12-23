//! "Remove from call" asks first (the web's `RoomUserMenu`, Android's `ParticipantSheet`): the
//! kit's destructive confirmation, open as long as this view lives. It takes someone out of the
//! voice call alone; "Kick" removes them from the community.

use crate::kit::{ConfirmOptions, confirm_destructive};
use gpui_kit::*;
use semaphore_design::behaviour::confirm_destructive::Phase;
use std::rc::Rc;

pub const REMOVE_TEXT: &str = "They can join again.";

pub fn remove_title(name: &str) -> String {
    format!("Remove {name} from the call?")
}

/// Shown when the server gave no words of its own.
pub fn remove_error(name: &str) -> String {
    format!("Couldn't remove {name} from the call.")
}

/// Takes them out: `Err` is what the dialog shows.
pub type RemoveRun = Rc<dyn Fn(&mut Window, &mut App) -> Task<Result<(), String>>>;

/// Cancelled, or removed: the owner drops the view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RemoveDialogClosed;

pub struct RemoveFromCallDialog {
    name: String,
    run: RemoveRun,
    asked: bool,
    closed: bool,
    working: bool,
    refused: bool,
    /// Stories: press Remove once the question is up.
    answer: bool,
}

impl EventEmitter<RemoveDialogClosed> for RemoveFromCallDialog {}

impl RemoveFromCallDialog {
    pub fn new(name: String, run: RemoveRun) -> Self {
        Self {
            name,
            run,
            asked: false,
            closed: false,
            working: false,
            refused: false,
            answer: false,
        }
    }

    /// For stories: the question is answered "Remove" as soon as it is up, to draw what follows.
    #[cfg(feature = "stories")]
    pub(crate) fn answered(mut self) -> Self {
        self.answer = true;
        self
    }

    /// The server has been asked and hasn't answered: the dialog stays for the answer, even
    /// though they may have left the call by then.
    pub fn working(&self) -> bool {
        self.working
    }

    /// The server said no, and the reason is up.
    pub fn refused(&self) -> bool {
        self.refused
    }
}

impl Render for RemoveFromCallDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let run = self.run.clone();
        let confirm = confirm_destructive(
            SharedString::from(format!("remove-from-call-{}", cx.entity_id())),
            ConfirmOptions::new(
                remove_title(&self.name),
                REMOVE_TEXT,
                "Remove",
                move |window, cx| run(window, cx),
            ),
            window,
            cx,
        );
        self.working = confirm.phase == Phase::Working;
        self.refused = confirm.phase == Phase::Failed;
        if self.answer && confirm.phase == Phase::Confirming {
            self.answer = false;
            let press = confirm.confirm.clone();
            window.defer(cx, move |window, cx| press(window, cx));
        }
        if confirm.phase == Phase::Idle {
            let this = cx.entity().downgrade();
            let (asked, request) = (self.asked, confirm.request.clone());
            window.defer(cx, move |window, cx| {
                let Some(this) = this.upgrade() else {
                    return;
                };
                if asked {
                    this.update(cx, |dialog, cx| {
                        if !std::mem::replace(&mut dialog.closed, true) {
                            cx.emit(RemoveDialogClosed);
                        }
                    });
                } else {
                    this.update(cx, |dialog, _| dialog.asked = true);
                    request(window, cx);
                }
            });
        }
        div().children(confirm.dialog)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dms::rig::{Rig, rig};
    use gpui_kit::TestAppContext;
    use std::cell::Cell;
    use std::prelude::rust_2024::test;

    type Dialog = Rig<RemoveFromCallDialog, RemoveDialogClosed>;

    fn dialog(
        cx: &mut TestAppContext,
        answer: Result<(), &'static str>,
    ) -> (Dialog, Rc<Cell<u32>>) {
        let runs = Rc::new(Cell::new(0));
        let count = runs.clone();
        let rig = rig(cx, 900., move |_, _| {
            RemoveFromCallDialog::new(
                "Sam".into(),
                Rc::new(move |_, _| {
                    count.set(count.get() + 1);
                    Task::ready(answer.map_err(str::to_owned))
                }),
            )
        });
        // Drawn once to ask, again to show what was asked.
        rig.with(cx, |_, _, _| ());
        rig.with(cx, |_, _, _| ());
        (rig, runs)
    }

    #[test]
    fn the_words_are_androids() {
        assert_eq!(remove_title("Sam"), "Remove Sam from the call?");
        assert_eq!(REMOVE_TEXT, "They can join again.");
        assert_eq!(remove_error("Sam"), "Couldn't remove Sam from the call.");
    }

    #[gpui_kit::test]
    fn it_asks_first_and_cancel_removes_nobody(cx: &mut TestAppContext) {
        let (rig, runs) = dialog(cx, Ok(()));
        assert!(rig.has(cx, "confirm-run"));
        assert_eq!(runs.get(), 0);
        rig.click(cx, "confirm-cancel");
        rig.with(cx, |_, _, _| ());
        assert_eq!(runs.get(), 0);
        assert_eq!(rig.events(), [RemoveDialogClosed]);
    }

    #[gpui_kit::test]
    fn remove_runs_once_then_closes(cx: &mut TestAppContext) {
        let (rig, runs) = dialog(cx, Ok(()));
        rig.click(cx, "confirm-run");
        rig.with(cx, |_, _, _| ());
        assert_eq!(runs.get(), 1);
        assert_eq!(rig.events(), [RemoveDialogClosed]);
    }

    #[gpui_kit::test]
    fn a_refusal_stays_in_the_dialog(cx: &mut TestAppContext) {
        let (rig, runs) = dialog(cx, Err("You can only remove someone you outrank"));
        rig.click(cx, "confirm-run");
        rig.with(cx, |_, _, _| ());
        assert_eq!(runs.get(), 1);
        assert!(rig.has(cx, "confirm-error"));
        assert!(rig.has(cx, "confirm-run"), "it can be tried again");
        assert!(rig.events().is_empty());
    }
}
