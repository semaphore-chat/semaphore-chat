//! The destructive-confirmation host (`design/guide/behaviour.md`, "Confirm destructive" and "One
//! dialog, two patterns"), the native side of the web's `useConfirmDestructive`: a kit Dialog that
//! asks before an irreversible action, runs it, and stays open with the error when it fails.
//!
//! ```ignore
//! let remove = confirm_destructive("delete-channel", ConfirmOptions::new(
//!     "Delete #general?", "This removes 214 messages for everyone.", "Delete channel",
//!     move |window, cx| delete(window, cx),        // a Task<Result<(), String>>
//! ), window, cx);
//! Button::new("delete", "Delete").danger().on_click(move |_, w, cx| (remove.request)(w, cx));
//! // and draw `remove.dialog` somewhere in the screen
//! ```
//!
//! The dialog is a layer of the window's overlay stack: Escape and the scrim become `cancel`,
//! which the pattern ignores while the action runs. `parentClosed` (the layer it was opened from
//! closed) is a cancel before the action and after a failure; while the action runs, the run goes
//! on, and a failure has no dialog to show in, so it becomes a danger toast.

use super::machine::{Machine, drive};
use super::toasts::{ToastRequest, Toasts};
use crate::kit::{
    Alert, Button, Dialog, DialogCloseReason, Severity, TextField, submit_on_enter, text_state,
    type_text,
};
use gpui_kit::component::input::InputState;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_design::behaviour::confirm_destructive::{
    self as pattern, CancelReason, Effect, Event, Params, Phase, State,
};
use semaphore_design::lounge::{SPACE_MD, TEXT_BODY};
use std::rc::Rc;
use std::time::Duration;

/// How long the action may take before it counts as failed.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(30);
pub const DEFAULT_ERROR_MESSAGE: &str = "Couldn't finish that. Try again.";
/// The result of a timed-out action is unknown, so the user checks before trying again.
pub const TIMEOUT_MESSAGE: &str =
    "This is taking too long. It may still have worked, so check before you try again.";
/// The toast id a failure without a dialog uses: `confirm-<id>`, one per confirmation, so two
/// screens' failures never replace each other.
pub fn confirm_notify_id(id: &ElementId) -> String {
    format!("confirm-{id}")
}

/// `typed` confirms `phrase`: the same text, case and accents included; spaces around either
/// don't count. An empty phrase is never confirmed. The same rule in every client
/// (`design/guide/components.md`, ConfirmDialog).
pub fn confirms_phrase(typed: &str, phrase: &str) -> bool {
    let wanted = trim_phrase(phrase);
    !wanted.is_empty() && trim_phrase(typed) == wanted
}

/// One set of edge spaces in every client: Unicode White_Space and U+FEFF (`str::trim` would
/// keep the latter).
fn trim_phrase(text: &str) -> &str {
    text.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}')
}

/// A typed confirmation, for a loss too large for one press (delete a community): the confirm
/// button works only once `phrase` is typed into the field. The owner holds `input` (from
/// [`text_state`]), observes it, clears it when the dialog closes, and calls its confirm on
/// Enter with [`submit_on_enter`].
#[derive(Clone)]
pub struct ConfirmPhrase {
    pub phrase: SharedString,
    /// Names the field.
    pub label: SharedString,
    pub input: Entity<InputState>,
}

impl ConfirmPhrase {
    pub fn confirmed(&self, cx: &App) -> bool {
        confirms_phrase(&self.input.read(cx).value(), &self.phrase)
    }
}

/// The dialog that asks before something can't be undone, as data: Cancel first, then the red
/// button, which stays the same on retry. For a screen that holds the phase itself (a change
/// sent to core); [`confirm_destructive`] draws the same dialog for an action it runs.
pub struct ConfirmView {
    pub id: ElementId,
    pub title: SharedString,
    pub description: SharedString,
    pub confirm_label: SharedString,
    /// The action is on its way: the button is busy, Cancel and the field are locked.
    pub busy: bool,
    /// Something else is in the way (a save on its way): the confirm button waits.
    pub unavailable: bool,
    /// The failure, shown until the next try.
    pub error: Option<Alert>,
    pub phrase: Option<ConfirmPhrase>,
    /// The element ids of Cancel, the confirm button and the field.
    pub ids: [SharedString; 3],
}

impl ConfirmView {
    pub fn new(
        id: impl Into<ElementId>,
        title: impl Into<SharedString>,
        description: impl Into<SharedString>,
        confirm_label: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            description: description.into(),
            confirm_label: confirm_label.into(),
            busy: false,
            unavailable: false,
            error: None,
            phrase: None,
            ids: ["confirm-cancel", "confirm-run", "confirm-phrase"].map(SharedString::from),
        }
    }

    /// The dialog. Its `on_close` (Escape, the scrim) is the caller's to add, and to ignore
    /// while busy.
    pub fn dialog(
        self,
        on_confirm: impl Fn(&mut Window, &mut App) + 'static,
        on_cancel: impl Fn(&mut Window, &mut App) + 'static,
        cx: &App,
    ) -> Dialog {
        let [cancel_id, confirm_id, field_id] = self.ids;
        let confirmed = self
            .phrase
            .as_ref()
            .is_none_or(|phrase| phrase.confirmed(cx));
        let busy = self.busy;
        let mut dialog = Dialog::new(self.id, self.title).description(self.description);
        if let Some(phrase) = self.phrase {
            let line: SharedString = format!(
                "Type \u{201c}{}\u{201d} to confirm.",
                trim_phrase(&phrase.phrase)
            )
            .into();
            dialog = dialog.aria_note(line.clone()).focus_body().body(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(SPACE_MD))
                    .children(self.error)
                    .child(type_text(TEXT_BODY, line))
                    .child(TextField::new(field_id, &phrase.input, phrase.label).disabled(busy)),
            );
        } else if let Some(error) = self.error {
            dialog = dialog.body(error);
        }
        dialog
            .action(
                Button::new(cancel_id, "Cancel")
                    .ghost()
                    .disabled(busy)
                    .on_click(move |_, window, cx| on_cancel(window, cx)),
            )
            .action(
                Button::new(confirm_id, self.confirm_label)
                    .danger()
                    .disabled((!confirmed || self.unavailable) && !busy)
                    .loading(busy)
                    .on_click(move |_, window, cx| on_confirm(window, cx)),
            )
    }
}

type Run = Rc<dyn Fn(&mut Window, &mut App) -> Task<Result<(), String>>>;
type Done = Rc<dyn Fn(&mut Window, &mut App)>;
/// One of the confirmation's actions.
pub type ConfirmAction = Rc<dyn Fn(&mut Window, &mut App)>;

/// What the confirmation asks and does.
#[derive(Clone)]
pub struct ConfirmOptions {
    /// Names what is lost: "Delete #general?".
    pub title: SharedString,
    /// What goes with it: "This removes 214 messages for everyone."
    pub description: SharedString,
    /// The confirm button, and the retry button after a failure: "Delete channel".
    pub confirm_label: SharedString,
    /// The action: `Err(message)` is a failure, and the dialog shows the message.
    pub run: Run,
    pub timeout: Duration,
    /// A typed confirmation: the phrase to type and the field's label. The confirmation holds
    /// what is typed and clears it each time it opens.
    pub phrase: Option<(SharedString, SharedString)>,
    /// Called once the action worked and the dialog has closed.
    pub on_done: Option<Done>,
}

impl ConfirmOptions {
    pub fn new(
        title: impl Into<SharedString>,
        description: impl Into<SharedString>,
        confirm_label: impl Into<SharedString>,
        run: impl Fn(&mut Window, &mut App) -> Task<Result<(), String>> + 'static,
    ) -> Self {
        Self {
            title: title.into(),
            description: description.into(),
            confirm_label: confirm_label.into(),
            run: Rc::new(run),
            timeout: DEFAULT_TIMEOUT,
            phrase: None,
            on_done: None,
        }
    }

    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    pub fn phrase(
        mut self,
        phrase: impl Into<SharedString>,
        label: impl Into<SharedString>,
    ) -> Self {
        self.phrase = Some((phrase.into(), label.into()));
        self
    }

    pub fn on_done(mut self, done: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_done = Some(Rc::new(done));
        self
    }
}

/// What a screen gets back: the request to wire to its dangerous button, and the dialog to draw
/// while the confirmation is open.
pub struct ConfirmDestructive {
    pub request: ConfirmAction,
    /// What the dialog's confirm button does, for rigs and stories that drive it without a press.
    pub confirm: ConfirmAction,
    pub dialog: Option<ConfirmDialog>,
    pub phase: Phase,
}

/// The confirmation's dialog, to draw anywhere in the screen. Drawn again after the layer it was
/// opened from closed and reopened while the action runs, a failure shows in it again (the
/// web's `viewBack()`).
#[derive(IntoElement)]
pub struct ConfirmDialog {
    dialog: Dialog,
    state: Entity<Confirm>,
}

impl RenderOnce for ConfirmDialog {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        self.state
            .update(cx, |confirm, _| confirm.parent_gone = false);
        self.dialog
    }
}

type ConfirmMachine = Machine<State, Event, Effect, Params>;

struct Confirm {
    machine: ConfirmMachine,
    options: ConfirmOptions,
    /// The attempt whose result has not been reported yet.
    open: Option<u32>,
    /// The dialog went with its parent while the action worked: a failure has nowhere to show.
    parent_gone: bool,
    /// The current attempt's run and its timeout; dropping the run stops it.
    answer: Option<Task<()>>,
    timer: Option<Task<()>>,
    /// The toast id a failure without a dialog uses.
    notify_id: String,
    /// The typed confirmation's field, made when the options first ask for one.
    input: Option<Entity<InputState>>,
    _subscriptions: Vec<Subscription>,
}

/// The confirmation's typed field, if its options ask for one.
fn phrase_of(state: &Entity<Confirm>, cx: &App) -> Option<ConfirmPhrase> {
    let confirm = state.read(cx);
    let (phrase, label) = confirm.options.phrase.clone()?;
    Some(ConfirmPhrase {
        phrase,
        label,
        input: confirm.input.clone()?,
    })
}

/// The field, made once: a change redraws the screen, and Enter in it confirms.
fn make_input(state: &Entity<Confirm>, window: &mut Window, cx: &mut App) {
    if state.read(cx).options.phrase.is_none() || state.read(cx).input.is_some() {
        return;
    }
    let input = text_state(window, cx, false);
    state.update(cx, |confirm, cx| {
        confirm._subscriptions =
            submit_on_enter(std::slice::from_ref(&input), window, cx, |_, window, cx| {
                let this = cx.entity();
                window.defer(cx, move |window, cx| {
                    send(&this, Event::Confirm, window, cx)
                });
            });
        confirm
            ._subscriptions
            .push(cx.observe(&input, |_, _, cx| cx.notify()));
        confirm.input = Some(input);
    });
}

fn machine(confirm: &mut Confirm) -> &mut ConfirmMachine {
    &mut confirm.machine
}

/// The confirmation `id` names in the screen's element state, with the latest `options`.
pub fn confirm_destructive(
    id: impl Into<ElementId>,
    options: ConfirmOptions,
    window: &mut Window,
    cx: &mut App,
) -> ConfirmDestructive {
    let id: ElementId = id.into();
    let latest = options.clone();
    let state = window.use_keyed_state(id.clone(), cx, |_, _| Confirm {
        machine: Machine::new(pattern::step, pattern::initial(&Params), Params),
        options: latest,
        open: None,
        parent_gone: false,
        answer: None,
        timer: None,
        notify_id: confirm_notify_id(&id),
        input: None,
        _subscriptions: Vec::new(),
    });
    state.update(cx, |confirm, _| confirm.options = options.clone());
    make_input(&state, window, cx);
    let phase = state.read(cx).machine.state().phase;
    let request: ConfirmAction = {
        let state = state.clone();
        Rc::new(move |window, cx| send(&state, Event::Request, window, cx))
    };
    let confirm_now: ConfirmAction = {
        let state = state.clone();
        Rc::new(move |window, cx| send(&state, Event::Confirm, window, cx))
    };
    let dialog_state = state.clone();
    let dialog = (phase != Phase::Idle).then(|| {
        let working = phase == Phase::Working;
        let error = state.read(cx).machine.state().error.clone();
        let (cancel, confirm, close) = (state.clone(), state.clone(), state.clone());
        let mut view = ConfirmView::new(
            id.clone(),
            options.title.clone(),
            options.description.clone(),
            options.confirm_label.clone(),
        );
        view.busy = working;
        view.error = error.map(|error| Alert::new("confirm-error", Severity::Danger, error));
        view.phrase = phrase_of(&state, cx);
        view.dialog(
            move |window, cx| send(&confirm, Event::Confirm, window, cx),
            move |window, cx| {
                send(
                    &cancel,
                    Event::Cancel {
                        reason: CancelReason::Button,
                    },
                    window,
                    cx,
                )
            },
            cx,
        )
        .on_request_close(move |reason, window, cx| match reason {
            DialogCloseReason::Escape => send(
                &close,
                Event::Cancel {
                    reason: CancelReason::Escape,
                },
                window,
                cx,
            ),
            DialogCloseReason::Scrim => send(
                &close,
                Event::Cancel {
                    reason: CancelReason::Scrim,
                },
                window,
                cx,
            ),
            DialogCloseReason::ParentClosed => parent_closed(&close, window, cx),
        })
    });
    let dialog = dialog.map(|dialog| ConfirmDialog {
        dialog,
        state: dialog_state,
    });
    ConfirmDestructive {
        request,
        confirm: confirm_now,
        dialog,
        phase,
    }
}

/// The dialog went with the layer it was opened from: a cancel, unless the action is running.
fn parent_closed(state: &Entity<Confirm>, window: &mut Window, cx: &mut App) {
    match state.read(cx).machine.state().phase {
        Phase::Working => state.update(cx, |confirm, _| confirm.parent_gone = true),
        Phase::Idle => {}
        _ => send(
            state,
            Event::Cancel {
                reason: CancelReason::Button,
            },
            window,
            cx,
        ),
    }
}

fn send(state: &Entity<Confirm>, event: Event, window: &mut Window, cx: &mut App) {
    match event {
        // A new confirmation starts with an empty field.
        Event::Request if state.read(cx).machine.state().phase == Phase::Idle => {
            if let Some(input) = state.read(cx).input.clone() {
                input.update(cx, |input, cx| input.set_value("", window, cx));
            }
        }
        // Enter, or a driver without a press, before the phrase is typed.
        Event::Confirm if phrase_of(state, cx).is_some_and(|phrase| !phrase.confirmed(cx)) => {
            return;
        }
        _ => {}
    }
    drive(state, machine, event, window, cx, |effect, window, cx| {
        apply(state, effect, window, cx)
    });
    window.refresh();
}

fn apply(state: &Entity<Confirm>, effect: Effect, window: &mut Window, cx: &mut App) {
    match effect {
        Effect::Run { attempt } => {
            let (run, timeout) = state.update(cx, |confirm, _| {
                confirm.open = Some(attempt);
                (confirm.options.run.clone(), confirm.options.timeout)
            });
            let running = run(window, cx);
            let weak = state.downgrade();
            // Exactly one result per attempt: the answer or the timeout, whichever comes first.
            let answer = window.spawn(cx, {
                let weak = weak.clone();
                async move |cx| {
                    let result = running.await;
                    cx.update(|window, cx| {
                        if let Some(state) = weak.upgrade() {
                            let event = match result {
                                Ok(()) => Event::Succeeded { attempt },
                                Err(message) if message.trim().is_empty() => Event::Failed {
                                    attempt,
                                    message: DEFAULT_ERROR_MESSAGE.into(),
                                },
                                Err(message) => Event::Failed { attempt, message },
                            };
                            state.update(cx, |confirm, _| confirm.timer = None);
                            report(&state, attempt, event, window, cx);
                        }
                    })
                    .ok();
                }
            });
            let timer = window.spawn(cx, async move |cx| {
                cx.background_executor().timer(timeout).await;
                cx.update(|window, cx| {
                    if let Some(state) = weak.upgrade() {
                        let event = Event::Failed {
                            attempt,
                            message: TIMEOUT_MESSAGE.into(),
                        };
                        // The answer no longer counts: stop the run, as the web aborts its
                        // signal, so a retry never runs alongside it.
                        state.update(cx, |confirm, _| confirm.answer = None);
                        report(&state, attempt, event, window, cx);
                    }
                })
                .ok();
            });
            // One run and one timer at a time: a new attempt drops the last one's.
            state.update(cx, |confirm, _| {
                confirm.answer = Some(answer);
                confirm.timer = Some(timer);
            });
        }
        Effect::Done => {
            if let Some(done) = state.read(cx).options.on_done.clone() {
                // After the dialog has closed and focus has gone back.
                window.defer(cx, move |window, cx| done(window, cx));
            }
        }
    }
}

/// The run's one result. A failure whose dialog went with its parent closes the confirmation
/// and becomes a danger toast.
fn report(state: &Entity<Confirm>, attempt: u32, event: Event, window: &mut Window, cx: &mut App) {
    let gone = state.update(cx, |confirm, _| {
        if confirm.open != Some(attempt) {
            return None;
        }
        confirm.open = None;
        Some(std::mem::replace(&mut confirm.parent_gone, false))
    });
    let Some(gone) = gone else { return };
    let failure = match &event {
        Event::Failed { message, .. } => Some(message.clone()),
        _ => None,
    };
    send(state, event, window, cx);
    if gone && let Some(message) = failure {
        send(
            state,
            Event::Cancel {
                reason: CancelReason::Button,
            },
            window,
            cx,
        );
        let id = state.read(cx).notify_id.clone();
        if let Some(toasts) = Toasts::of(window, cx) {
            toasts.show(ToastRequest::new(message).id(id).danger(), cx);
        }
    }
}
