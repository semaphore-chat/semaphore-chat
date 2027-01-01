//! What one server's encrypted chats ask of the person: the question about a new device, the
//! dialogs behind each way out, and the taps of Settings > Sessions. Draws what core's
//! [`E2eeView`] says and reports each tap as an [`E2eeUiEvent`]; the owner runs it against that
//! server's core and hands the answer back through [`E2eeScreens::answered`].
//!
//! Nothing is drawn while the server has encrypted chats off.

mod recovery;
mod sign_out;

pub use recovery::MadeKey;
pub(super) use recovery::key_of;
pub use sign_out::{SignOutChoice, SignOutDialog, SignOutEvent};

use crate::kit::{
    Alert, Button, Dialog, DialogSize, PasswordField, Pill, PillTone, RadioGroup, RadioOption,
    Severity, Skeleton, Switch, TextField, Variant, other_layer_open, spacing, submit_on_enter,
    text, text_state,
};
use crate::panel::PanelClock;
use crate::panel::common::{design_icon, relative_time};
use crate::theme::SemTheme;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::input::InputState;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::e2ee::words;
use semaphore_core::model::{
    E2eeAnswer, E2eeBusy, E2eeDevice, E2eePhase, E2eeQuestion, E2eeRole, E2eeStep, E2eeView,
    E2eeWayOut,
};
use semaphore_design::LoungeIcon;
use std::collections::HashMap;
use std::fmt;
use std::time::Duration;
use zeroize::Zeroizing;

/// A question takes no press until it has been drawn this long, counted from where the press
/// began: it must not open under a finger that is already pressing. So does the button that takes
/// the server's devices, for the list it is drawn with.
pub const PRESS_GUARD: Duration = Duration::from_millis(500);

/// A typed password or recovery key on its way to core: wiped on drop, never printed.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(pub Zeroizing<String>);

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(..)")
    }
}

/// One call to the server's core.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum E2eeTap {
    /// `Core::e2ee_yes`.
    Yes {
        device: String,
        revision: u64,
        older: bool,
    },
    /// `Core::e2ee_no`: also how a device is signed out or removed.
    No { device: String },
    /// `Core::e2ee_close_question`.
    Close { device: String, revision: u64 },
    /// `Core::e2ee_ask`.
    Ask { device: String },
    /// `Core::e2ee_send_older`.
    SendOlder { device: String },
    /// `Core::e2ee_no` for each; the answer is the first that is not `Taken`.
    NoToEach { devices: Vec<String> },
    /// `Core::e2ee_recover`.
    Recover {
        typed: Secret,
        remove: Option<String>,
    },
    /// `Core::e2ee_start_over`.
    StartOver { password: Option<Secret> },
    /// `Core::e2ee_that_was_me`.
    ThatWasMe,
    /// `Core::e2ee_use_server_devices`.
    UseServerDevices { doubt: String },
    /// `Core::e2ee_set_up_again`.
    SetUpAgain,
    /// `Core::e2ee_older_seen`.
    OlderSeen,
    /// `Core::e2ee_recovery_confirm`.
    RecoveryConfirm { draft: u64, typed: Secret },
    /// `Core::e2ee_recovery_cancel`.
    RecoveryCancel { draft: u64 },
    /// `Core::e2ee_recovery_remove`.
    RecoveryRemove { id: String },
    /// `Core::e2ee_recovery_later`.
    RecoveryLater,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum E2eeUiEvent {
    /// Run `tap`, then [`E2eeScreens::answered`] with `seq`.
    Tap { seq: u64, tap: E2eeTap },
    /// `Core::e2ee_recovery_make`, then [`E2eeScreens::made`] with `seq`.
    MakeKey { seq: u64 },
    /// A toast; `danger` for what failed.
    Say { text: String, danger: bool },
    /// End a session whose device could not be taken off the list, then say it is still listed.
    SignOutSession { session_id: String, name: String },
    /// "Sign out all other devices", after their entries were asked to go. `still_listed`: one
    /// could not be, which is to be said once their sessions are ended.
    RevokeOthers { still_listed: bool },
    /// A device was signed out: the sessions are read again.
    SessionsChanged,
    /// "Try again": `Core::e2ee_retry`.
    Retry,
}

/// A listed device of a row, signed out or removed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum RowEnd {
    /// Its session is signed out.
    SignOut { session_id: String, name: String },
    /// No session is left of it.
    Remove,
}

/// What a tap under way was for.
#[derive(Debug, Clone)]
enum Pending {
    /// A yes or a no, and whether its question was closed while it ran.
    Question {
        device: String,
        closed: bool,
    },
    /// A row of the sessions list, by device id, and what its button did.
    Row {
        device: String,
        end: Option<RowEnd>,
    },
    SignOutOthers,
    ThatWasMe,
    OlderSeen,
    StartOver,
    Recover,
    SetUp,
    UseServer,
    RecoveryConfirm,
    /// `warn`: the screen of the key closed by itself.
    RecoveryCancel {
        warn: bool,
    },
    RecoveryRemove,
    RecoveryLater,
}

/// A dialog the person opened. `busy` is the tap under way.
enum Own {
    Recovery(recovery::Stage),
    Recover {
        input: Entity<InputState>,
        line: Option<&'static str>,
        busy: Option<u64>,
        _subscriptions: Vec<Subscription>,
    },
    /// The list is full: which device to take off. Holds the key until that is picked.
    Choose {
        key: Secret,
        selected: Option<String>,
    },
    StartOver {
        stage: StartStage,
        /// "It wasn't me".
        not_me: bool,
    },
    SetUp {
        deletes_keys: bool,
        line: Option<&'static str>,
        busy: Option<u64>,
    },
    /// The devices the server has, as they were drawn, with what goes back to core.
    Devices {
        doubt: String,
        line: Option<&'static str>,
        busy: Option<u64>,
    },
}

enum StartStage {
    /// Core is asked, with this tap, whether a password is needed.
    Checking(u64),
    Password {
        input: Entity<InputState>,
        warn: bool,
        line: Option<&'static str>,
        busy: Option<u64>,
    },
    Browser,
    Failed(&'static str),
}

/// Something with guarded buttons, as drawn: ready once it has stood [`PRESS_GUARD`]. Kept in the
/// window's element state, so it starts anew after any frame that did not draw it.
struct Standing {
    ready: bool,
    _timer: Task<()>,
}

#[derive(Clone)]
struct Guard {
    /// What stands there: another device, revision or list is another key.
    key: SharedString,
    standing: Entity<Standing>,
}

impl Guard {
    fn ready(&self, cx: &App) -> bool {
        self.standing.read(cx).ready
    }

    fn new<T: 'static>(key: String, window: &mut Window, cx: &mut Context<T>) -> Self {
        let key = SharedString::from(key);
        let standing = window.use_keyed_state(ElementId::Name(key.clone()), cx, |_, cx| {
            let timer = cx.spawn(async move |this, cx| {
                cx.background_executor().timer(PRESS_GUARD).await;
                this.update(cx, |this: &mut Standing, cx| {
                    this.ready = true;
                    cx.notify();
                })
                .ok();
            });
            Standing {
                ready: false,
                _timer: timer,
            }
        });
        Self { key, standing }
    }
}

pub struct E2eeScreens {
    pub(super) view: E2eeView,
    /// The server's name while there is more than one.
    server: Option<SharedString>,
    clock: PanelClock,
    own: Option<Own>,
    /// The switch of the question, and the device it is set for.
    older: bool,
    asked: Option<String>,
    /// What the press now held began on; `Some(None)` if that took none yet. `None` without one,
    /// as with a click from assistive technology.
    began: Option<Option<SharedString>>,
    /// The key the tap `.0` has, for the choice of a device should the list be full.
    typed: Option<(u64, Secret)>,
    /// Where a new question puts the focus: on no button.
    anchor: FocusHandle,
    pending: HashMap<u64, Pending>,
    next: u64,
}

impl EventEmitter<E2eeUiEvent> for E2eeScreens {}

fn phone_name(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    ["android", "iphone", "ipad", "phone", "mobile"]
        .iter()
        .any(|word| name.contains(word))
}

/// A device in a dialog: its whole name, on as many lines as it takes, as it is to be told
/// apart by it.
fn device_block(
    icon: LoungeIcon,
    name: &str,
    under: Option<String>,
    trailing: Option<Pill>,
    cx: &App,
) -> Div {
    let sem = cx.sem();
    div()
        .flex()
        .items_center()
        .gap(spacing(1.5))
        .py(spacing(0.5))
        .child(design_icon(icon, 24., sem.role.text_secondary))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(text(Variant::Body2, name.to_owned()).text_color(sem.role.text))
                .children(under.map(|under| {
                    text(Variant::Caption, under).text_color(sem.role.text_secondary)
                })),
        )
        .children(trailing)
}

/// An entry that stays on the list for now: older messages are still moved from it. Core refuses
/// its removal.
fn still_moving_from(device: &E2eeDevice) -> bool {
    matches!(
        device.note.as_deref(),
        Some(words::OLDER_MOVING | words::OLDER_MOVE_WAITS)
    )
}

fn line(id: &'static str, severity: Severity, message: &'static str) -> Alert {
    Alert::new(id, severity, message)
}

impl E2eeScreens {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            view: E2eeView::default(),
            server: None,
            clock: PanelClock::default(),
            own: None,
            older: true,
            asked: None,
            began: None,
            typed: None,
            anchor: cx.focus_handle().tab_stop(true),
            pending: HashMap::new(),
            next: 0,
        }
    }

    pub fn view(&self) -> &E2eeView {
        &self.view
    }

    pub fn set_server(&mut self, server: Option<String>, cx: &mut Context<Self>) {
        let server = server.map(SharedString::from);
        if self.server != server {
            self.server = server;
            cx.notify();
        }
    }

    pub fn set_clock(&mut self, clock: PanelClock, cx: &mut Context<Self>) {
        self.clock = clock;
        cx.notify();
    }

    /// The server's `Core::e2ee`, on each `ViewKey::E2ee`.
    pub fn set_view(&mut self, view: E2eeView, cx: &mut Context<Self>) {
        let asked = view.question.as_ref().map(|q| q.device.clone());
        if asked != self.asked {
            self.older = true;
            self.asked = asked;
        }
        self.view = view;
        self.follow_view(cx);
        cx.notify();
    }

    /// Closes a dialog whose way out is gone, unless its tap is under way.
    fn follow_view(&mut self, cx: &mut Context<Self>) {
        let has = |way: E2eeWayOut| self.view.ways_out.contains(&way);
        let off = self.view.phase == E2eePhase::Off;
        let stays = match &mut self.own {
            None => return,
            Some(Own::Recovery(stage)) => stage.stays(&self.view.recovery),
            Some(Own::Recover { busy, .. }) => busy.is_some() || has(E2eeWayOut::UseRecoveryKey),
            Some(Own::Choose { .. }) => has(E2eeWayOut::UseRecoveryKey),
            Some(Own::StartOver { stage, .. }) => {
                matches!(stage, StartStage::Password { busy: Some(_), .. })
                    || has(E2eeWayOut::StartOver)
            }
            Some(Own::SetUp {
                deletes_keys, busy, ..
            }) => {
                busy.is_some()
                    || has(E2eeWayOut::SetUpAgain {
                        deletes_keys: *deletes_keys,
                    })
            }
            Some(Own::Devices { doubt, line, busy }) => {
                // A list that changed under the dialog is drawn anew, and said to have.
                if busy.is_none()
                    && let Some(now) = &self.view.doubt
                    && now != doubt
                {
                    *doubt = now.clone();
                    *line = Some(words::CHANGED);
                }
                busy.is_some() || has(E2eeWayOut::UseServerDevices)
            }
        };
        if off || !stays {
            self.take_back(cx);
        }
    }

    /// [`Self::close_dialogs`] for a server that left the screen, which the person did not ask
    /// of the dialog: a new key that goes with it is said not to count.
    pub fn leave_screen(&mut self, cx: &mut Context<Self>) {
        if self.own.is_some() {
            self.take_back(cx);
            cx.notify();
        }
    }

    /// Closes the dialog by itself. A new key that was on it was not turned on, and that is
    /// said: now if it was never sent, else once core says it was dropped unsent.
    fn take_back(&mut self, cx: &mut Context<Self>) {
        let (unsent, sending) = match &self.own {
            Some(Own::Recovery(recovery::Stage::Show { .. })) => (true, false),
            Some(Own::Recovery(recovery::Stage::Check { busy, .. })) => {
                (busy.is_none(), busy.is_some())
            }
            _ => (false, false),
        };
        self.close_own_warning(sending, cx);
        if unsent {
            self.say(words::RECOVERY_NOT_TURNED_ON, true, cx);
        }
    }

    /// Closes what the person opened, and drops what was typed.
    pub fn close_dialogs(&mut self, cx: &mut Context<Self>) {
        if self.own.is_some() {
            self.close_own(cx);
            cx.notify();
        }
    }

    /// Drops the open dialog with what it holds: a typed key, and a new key's draft.
    fn close_own(&mut self, cx: &mut Context<Self>) {
        self.close_own_warning(false, cx);
    }

    fn close_own_warning(&mut self, warn: bool, cx: &mut Context<Self>) {
        self.typed = None;
        if let Some(Own::Recovery(stage)) = self.own.take()
            && let Some(draft) = stage.draft()
        {
            self.cancel_draft(draft, warn, cx);
        }
    }

    /// Whether a dialog is to be drawn: 2 for one the person opened, 1 for the question.
    pub fn dialog_rank(&self) -> u8 {
        match (&self.own, &self.view.question) {
            (Some(_), _) => 2,
            (None, Some(_)) => 1,
            (None, None) => 0,
        }
    }

    /// Whether the question is to wait: another dialog, menu or popover is open.
    pub fn question_held(&self, window: &Window, cx: &App) -> bool {
        self.own.is_none()
            && self.view.question.is_some()
            && other_layer_open(window, cx, &self.anchor)
    }

    // The press guard

    fn press_starts(&mut self, guard: &Guard, held: bool, cx: &App) {
        // A repeat of a press that began here changes nothing; one that began elsewhere counts
        // for nothing.
        if held && self.began.is_some() {
            return;
        }
        let ready = !held && guard.standing.read(cx).ready;
        self.began = Some(ready.then(|| guard.key.clone()));
    }

    /// Whether a press on what `guard` stands for counts.
    fn accepts(&mut self, guard: &Guard, cx: &App) -> bool {
        let began = self.began.take();
        guard.standing.read(cx).ready && began.is_none_or(|on| on.as_ref() == Some(&guard.key))
    }

    /// `button`, doing `run` only for a press `guard` accepts.
    fn guarded(
        &self,
        button: Button,
        guard: &Guard,
        cx: &mut Context<Self>,
        run: impl Fn(&mut Self, &mut Context<Self>) + 'static,
    ) -> Button {
        let (weak, at) = (cx.weak_entity(), guard.clone());
        let (clicked, guard) = (weak.clone(), guard.clone());
        button
            .on_press_start(move |held, _, cx| {
                weak.update(cx, |this, cx| this.press_starts(&at, held, cx))
                    .ok();
            })
            .on_click(move |_, _, cx| {
                clicked
                    .update(cx, |this, cx| {
                        if this.accepts(&guard, cx) {
                            run(this, cx);
                        }
                    })
                    .ok();
            })
    }

    // Taps

    fn tap(&mut self, pending: Pending, tap: E2eeTap, cx: &mut Context<Self>) -> u64 {
        self.next += 1;
        let seq = self.next;
        self.pending.insert(seq, pending);
        cx.emit(E2eeUiEvent::Tap { seq, tap });
        cx.notify();
        seq
    }

    fn say(&self, text: impl Into<String>, danger: bool, cx: &mut Context<Self>) {
        cx.emit(E2eeUiEvent::Say {
            text: text.into(),
            danger,
        });
    }

    fn say_answer(&self, answer: E2eeAnswer, cx: &mut Context<Self>) {
        if let Some(text) = words::answer_line(answer) {
            self.say(text, true, cx);
        }
    }

    /// Whether the row of this device has a tap under way.
    pub(super) fn running(&self, device: &str) -> bool {
        self.pending.values().any(
            |pending| matches!(pending, Pending::Row { device: of, .. } if of.as_str() == device),
        )
    }

    pub(super) fn that_was_me_running(&self) -> bool {
        (self.pending.values()).any(|pending| matches!(pending, Pending::ThatWasMe))
    }

    pub(super) fn later_running(&self) -> bool {
        (self.pending.values()).any(|pending| matches!(pending, Pending::RecoveryLater))
    }

    /// Whether "Sign out all other devices" still takes their entries off the list.
    pub(super) fn signing_out_others(&self) -> bool {
        (self.pending.values()).any(|pending| matches!(pending, Pending::SignOutOthers))
    }

    /// "Answer" on a waiting device's row.
    pub(super) fn ask(&mut self, device: String, cx: &mut Context<Self>) {
        if !self.running(&device) {
            let pending = Pending::Row {
                device: device.clone(),
                end: None,
            };
            self.tap(pending, E2eeTap::Ask { device }, cx);
        }
    }

    pub(super) fn send_older(&mut self, device: String, cx: &mut Context<Self>) {
        if !self.running(&device) {
            let pending = Pending::Row {
                device: device.clone(),
                end: None,
            };
            self.tap(pending, E2eeTap::SendOlder { device }, cx);
        }
    }

    /// Signs a listed device's session out, or removes one that has none.
    pub(super) fn end(&mut self, device: String, end: RowEnd, cx: &mut Context<Self>) {
        if !self.running(&device) {
            let pending = Pending::Row {
                device: device.clone(),
                end: Some(end),
            };
            self.tap(pending, E2eeTap::No { device }, cx);
        }
    }

    pub(super) fn sign_out_others(&mut self, devices: Vec<String>, cx: &mut Context<Self>) {
        self.tap(Pending::SignOutOthers, E2eeTap::NoToEach { devices }, cx);
    }

    pub(super) fn older_seen(&mut self, cx: &mut Context<Self>) {
        self.tap(Pending::OlderSeen, E2eeTap::OlderSeen, cx);
    }

    /// One of the view's ways out was pressed.
    pub(super) fn open(&mut self, way: E2eeWayOut, window: &mut Window, cx: &mut Context<Self>) {
        match way {
            E2eeWayOut::UseRecoveryKey => self.open_recover(None, window, cx),
            E2eeWayOut::StartOver => {
                let not_me = matches!(
                    self.view.phase,
                    E2eePhase::Stopped(semaphore_core::model::E2eeStopped::StartedOver)
                );
                self.own = Some(Own::StartOver {
                    stage: StartStage::Checking(self.next + 1),
                    not_me,
                });
                self.tap(
                    Pending::StartOver,
                    E2eeTap::StartOver { password: None },
                    cx,
                );
            }
            E2eeWayOut::ThatWasMe => {
                if !(self.pending.values()).any(|p| matches!(p, Pending::ThatWasMe)) {
                    self.tap(Pending::ThatWasMe, E2eeTap::ThatWasMe, cx);
                }
            }
            E2eeWayOut::UseServerDevices => {
                if let Some(doubt) = self.view.doubt.clone() {
                    self.own = Some(Own::Devices {
                        doubt,
                        line: None,
                        busy: None,
                    });
                    cx.notify();
                }
            }
            E2eeWayOut::SetUpAgain { deletes_keys } => {
                self.own = Some(Own::SetUp {
                    deletes_keys,
                    line: None,
                    busy: None,
                });
                cx.notify();
            }
        }
    }

    pub(super) fn retry(&mut self, cx: &mut Context<Self>) {
        cx.emit(E2eeUiEvent::Retry);
    }

    fn open_recover(
        &mut self,
        said: Option<&'static str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input = text_state(window, cx, false);
        let subscriptions = submit_on_enter(
            std::slice::from_ref(&input),
            window,
            cx,
            |this, window, cx| this.submit_key(window, cx),
        );
        self.own = Some(Own::Recover {
            input,
            line: said,
            busy: None,
            _subscriptions: subscriptions,
        });
        cx.notify();
    }

    fn submit_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Own::Recover {
            input, line, busy, ..
        }) = &mut self.own
        else {
            return;
        };
        if busy.is_some() {
            return;
        }
        let typed = Zeroizing::new(input.read(cx).value().to_string());
        if typed.trim().is_empty() {
            return;
        }
        if words::is_typo(&typed) {
            *line = Some(words::RECOVERY_TYPO);
            cx.notify();
            return;
        }
        *line = None;
        input.update(cx, |input, cx| input.set_value("", window, cx));
        // Kept only for the choice of a device to remove, should the list be full.
        let key = Secret(typed);
        let seq = self.next + 1;
        *busy = Some(seq);
        self.tap(
            Pending::Recover,
            E2eeTap::Recover {
                typed: key.clone(),
                remove: None,
            },
            cx,
        );
        self.typed = Some((seq, key));
    }

    fn remove_and_recover(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Own::Choose {
            key,
            selected: Some(device),
        }) = &self.own
        else {
            return;
        };
        // The list may have changed under the dialog.
        if !(self.view.devices.iter()).any(|d| d.id == *device && !still_moving_from(d)) {
            return;
        }
        let (key, device) = (key.clone(), device.clone());
        self.open_recover(None, window, cx);
        let seq = self.next + 1;
        if let Some(Own::Recover { busy, .. }) = &mut self.own {
            *busy = Some(seq);
        }
        self.tap(
            Pending::Recover,
            E2eeTap::Recover {
                typed: key,
                remove: Some(device),
            },
            cx,
        );
    }

    fn submit_password(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Own::StartOver {
            stage: StartStage::Password {
                input, line, busy, ..
            },
            ..
        }) = &mut self.own
        else {
            return;
        };
        let password = Zeroizing::new(input.read(cx).value().to_string());
        if busy.is_some() || password.is_empty() {
            return;
        }
        input.update(cx, |input, cx| input.set_value("", window, cx));
        *line = None;
        *busy = Some(self.next + 1);
        let password = Some(Secret(password));
        self.tap(Pending::StartOver, E2eeTap::StartOver { password }, cx);
    }

    fn set_up_again(&mut self, cx: &mut Context<Self>) {
        let Some(Own::SetUp { line, busy, .. }) = &mut self.own else {
            return;
        };
        if busy.is_none() {
            *line = None;
            *busy = Some(self.next + 1);
            self.tap(Pending::SetUp, E2eeTap::SetUpAgain, cx);
        }
    }

    /// `doubt` is the one of the list the button was drawn with.
    fn use_server_devices(&mut self, doubt: String, cx: &mut Context<Self>) {
        let Some(Own::Devices { line, busy, .. }) = &mut self.own else {
            return;
        };
        if busy.is_none() {
            *line = None;
            *busy = Some(self.next + 1);
            self.tap(Pending::UseServer, E2eeTap::UseServerDevices { doubt }, cx);
        }
    }

    /// Whether the open dialog waits for `seq`.
    fn waits(&self, seq: u64) -> bool {
        match &self.own {
            Some(Own::Recovery(stage)) => stage.waits(seq),
            Some(Own::Recover { busy, .. })
            | Some(Own::SetUp { busy, .. })
            | Some(Own::Devices { busy, .. }) => *busy == Some(seq),
            Some(Own::StartOver {
                stage: StartStage::Password { busy, .. },
                ..
            }) => *busy == Some(seq),
            Some(Own::StartOver {
                stage: StartStage::Checking(asked),
                ..
            }) => *asked == seq,
            _ => false,
        }
    }

    /// What core answered to the tap `seq`.
    pub fn answered(
        &mut self,
        seq: u64,
        answer: E2eeAnswer,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(pending) = self.pending.remove(&seq) else {
            return;
        };
        let typed = self.typed.take_if(|(of, _)| *of == seq).map(|(_, key)| key);
        let waited = self.waits(seq);
        cx.notify();
        match pending {
            // The question says its own errors; one closed or gone by now is said here.
            Pending::Question { device, closed } => {
                let shows =
                    !closed && (self.view.question.as_ref()).is_some_and(|q| q.device == device);
                if !shows && answer != E2eeAnswer::Stale {
                    self.say_answer(answer, cx);
                }
            }
            Pending::Row { device, end } => match end {
                None => {
                    if answer != E2eeAnswer::Taken {
                        self.say_answer(answer, cx);
                    }
                }
                Some(end) => self.ended(&device, end, answer, cx),
            },
            Pending::SignOutOthers => cx.emit(E2eeUiEvent::RevokeOthers {
                still_listed: answer != E2eeAnswer::Taken,
            }),
            Pending::ThatWasMe => {
                if answer != E2eeAnswer::Taken {
                    self.say_answer(answer, cx);
                }
            }
            Pending::OlderSeen => {
                // Closing a line that is gone already is no news.
                if !matches!(answer, E2eeAnswer::Taken | E2eeAnswer::Stale) {
                    self.say_answer(answer, cx);
                }
            }
            Pending::RecoveryConfirm => self.confirmed(answer, waited, cx),
            // Taken: nothing was sent, which is news only if the person did not close it.
            Pending::RecoveryCancel { warn } => match answer {
                E2eeAnswer::Underway => self.say(words::RECOVERY_SENT, true, cx),
                E2eeAnswer::Taken if warn => self.say(words::RECOVERY_NOT_TURNED_ON, true, cx),
                _ => {}
            },
            Pending::RecoveryLater => {
                if answer != E2eeAnswer::Taken {
                    self.say_answer(answer, cx);
                }
            }
            Pending::RecoveryRemove if waited => match answer {
                E2eeAnswer::Taken => self.own = None,
                _ => {
                    if let Some(Own::Recovery(recovery::Stage::Remove { line, busy, .. })) =
                        &mut self.own
                    {
                        *line = words::answer_line(answer);
                        *busy = None;
                    }
                    self.follow_view(cx);
                    if self.own.is_none() {
                        self.say_answer(answer, cx);
                    }
                }
            },
            Pending::StartOver if waited => self.start_answered(answer, window, cx),
            Pending::Recover if waited => self.recover_answered(answer, typed, window, cx),
            Pending::SetUp | Pending::UseServer if waited => match answer {
                E2eeAnswer::Taken => self.own = None,
                E2eeAnswer::Stale if matches!(self.own, Some(Own::SetUp { .. })) => {
                    self.own = None;
                    self.say_answer(answer, cx);
                }
                _ => {
                    if let Some(Own::SetUp { line, busy, .. } | Own::Devices { line, busy, .. }) =
                        &mut self.own
                    {
                        *line = words::answer_line(answer);
                        *busy = None;
                    }
                    // The view came ahead of the answer, while the dialog was busy: it is taken
                    // up now.
                    self.follow_view(cx);
                    if self.own.is_none() {
                        self.say_answer(answer, cx);
                    }
                }
            },
            // Its dialog was closed while it ran. A question for a password is moot then.
            Pending::StartOver
            | Pending::Recover
            | Pending::SetUp
            | Pending::UseServer
            | Pending::RecoveryRemove => {
                let moot = matches!(
                    answer,
                    E2eeAnswer::NeedsProof { .. } | E2eeAnswer::StartOverInBrowser
                );
                if !moot {
                    self.say_answer(answer, cx);
                }
            }
        }
    }

    fn ended(&mut self, device: &str, end: RowEnd, answer: E2eeAnswer, cx: &mut Context<Self>) {
        use E2eeAnswer as A;
        // The one entry that stays on purpose: nothing changed, and its session stays too.
        if answer == A::StillMoving {
            let note = self
                .view
                .devices
                .iter()
                .find(|d| d.id == device)
                .and_then(|d| d.note.clone());
            self.say(
                note.unwrap_or_else(|| words::OLDER_MOVING.to_owned()),
                true,
                cx,
            );
            return;
        }
        match end {
            RowEnd::SignOut { session_id, name } => match answer {
                A::Taken => cx.emit(E2eeUiEvent::SessionsChanged),
                A::SessionOnly => {
                    self.say(words::signed_out_still_listed(&name), true, cx);
                    cx.emit(E2eeUiEvent::SessionsChanged);
                }
                A::Underway => self.say_answer(answer, cx),
                // The list could not be changed: the session is ended all the same.
                _ => cx.emit(E2eeUiEvent::SignOutSession { session_id, name }),
            },
            RowEnd::Remove => match answer {
                A::Taken => self.say(words::REMOVED_DEVICE, false, cx),
                A::SessionOnly => self.say(words::FAILED, true, cx),
                _ => self.say_answer(answer, cx),
            },
        }
    }

    fn start_answered(&mut self, answer: E2eeAnswer, window: &mut Window, cx: &mut Context<Self>) {
        let checking = matches!(
            self.own,
            Some(Own::StartOver {
                stage: StartStage::Checking(_),
                ..
            })
        );
        let failed = words::answer_line(answer).unwrap_or(words::FAILED);
        if answer == E2eeAnswer::Stale {
            self.own = None;
            self.say_answer(answer, cx);
            return;
        }
        if checking {
            let stage = match answer {
                E2eeAnswer::NeedsProof { warn } => StartStage::Password {
                    input: text_state(window, cx, true),
                    warn,
                    line: None,
                    busy: None,
                },
                E2eeAnswer::StartOverInBrowser => StartStage::Browser,
                _ => StartStage::Failed(failed),
            };
            if let Some(Own::StartOver { stage: now, .. }) = &mut self.own {
                *now = stage;
            }
        } else if answer == E2eeAnswer::Taken {
            self.own = None;
        } else if let Some(Own::StartOver {
            stage: StartStage::Password { line, busy, .. },
            ..
        }) = &mut self.own
        {
            *line = Some(failed);
            *busy = None;
        }
    }

    fn recover_answered(
        &mut self,
        answer: E2eeAnswer,
        typed: Option<Secret>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match (answer, typed) {
            (E2eeAnswer::Taken, _) => self.own = None,
            (E2eeAnswer::Full, Some(key)) => {
                self.own = Some(Own::Choose {
                    key,
                    selected: None,
                });
            }
            _ => {
                // The key is gone by now: it is typed again.
                if matches!(self.own, Some(Own::Recover { .. })) {
                    if let Some(Own::Recover { line, busy, .. }) = &mut self.own {
                        *line = words::answer_line(answer);
                        *busy = None;
                    }
                } else {
                    self.open_recover(words::answer_line(answer), window, cx);
                }
            }
        }
    }

    // The question

    fn yes(&mut self, question: &E2eeQuestion, cx: &mut Context<Self>) {
        if question.busy.is_none() && !self.questioning() {
            let pending = Pending::Question {
                device: question.device.clone(),
                closed: false,
            };
            let tap = E2eeTap::Yes {
                device: question.device.clone(),
                revision: question.revision,
                older: self.older,
            };
            self.tap(pending, tap, cx);
        }
    }

    fn no(&mut self, question: &E2eeQuestion, cx: &mut Context<Self>) {
        if question.busy.is_none() && !self.questioning() {
            let device = question.device.clone();
            let pending = Pending::Question {
                device: device.clone(),
                closed: false,
            };
            self.tap(pending, E2eeTap::No { device }, cx);
        }
    }

    /// Whether a yes or a no is under way.
    fn questioning(&self) -> bool {
        self.pending
            .values()
            .any(|pending| matches!(pending, Pending::Question { .. }))
    }

    fn close_question(&mut self, question: &E2eeQuestion, cx: &mut Context<Self>) {
        for pending in self.pending.values_mut() {
            if let Pending::Question { device, closed } = pending
                && *device == question.device
            {
                *closed = true;
            }
        }
        let tap = E2eeTap::Close {
            device: question.device.clone(),
            revision: question.revision,
        };
        // Its answer changes nothing the view does not.
        self.next += 1;
        cx.emit(E2eeUiEvent::Tap {
            seq: self.next,
            tap,
        });
    }

    fn question_dialog(
        &self,
        question: &E2eeQuestion,
        guard: &Guard,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let busy = question.busy;
        // Another question's yes or no is under way: this one takes neither yet.
        let held = busy.is_none() && self.questioning();
        let icon = if question.phone {
            LoungeIcon::Smartphone
        } else {
            LoungeIcon::Laptop
        };
        let device = device_block(icon, &question.name, question.signed_in.clone(), None, cx);
        let mut body = div().flex().flex_col().gap(spacing(1.5)).child(
            div()
                .id("e2ee-question-who")
                .test_support()
                .role(Role::Group)
                .aria_label(question.name.clone())
                .track_focus(&self.anchor)
                .child(device),
        );
        if let Some(label) = &question.older_label {
            let mut switch = Switch::new("e2ee-question-older", label.clone(), self.older)
                .disabled(busy.is_some())
                .on_change({
                    let (weak, guard) = (cx.weak_entity(), guard.clone());
                    move |on, _, cx| {
                        weak.update(cx, |this, cx| {
                            if this.accepts(&guard, cx) {
                                this.older = on;
                                cx.notify();
                            }
                        })
                        .ok();
                    }
                });
            if let Some(hint) = &question.older_hint {
                switch = switch.description(hint.clone());
            }
            let (by_mouse, by_key) = (cx.weak_entity(), cx.weak_entity());
            let (at_mouse, at_key) = (guard.clone(), guard.clone());
            body = body.child(
                div()
                    .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                        by_mouse
                            .update(cx, |this, cx| this.press_starts(&at_mouse, false, cx))
                            .ok();
                    })
                    .on_key_down(move |event, _, cx| {
                        if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                            by_key
                                .update(cx, |this, cx| {
                                    this.press_starts(&at_key, event.is_held, cx)
                                })
                                .ok();
                        }
                    })
                    .child(switch),
            );
        }
        let alert = |id: &'static str, severity, message: &str| {
            Alert::new(id, severity, message.to_owned())
        };
        if let Some(warning) = &question.warning {
            body = body
                .child(alert("e2ee-question-warning", Severity::Warning, warning).announce(false));
        }
        if let Some(note) = &question.note {
            let severity = match question.step {
                E2eeStep::Ask => Severity::Warning,
                _ => Severity::Info,
            };
            body = body.child(alert("e2ee-question-note", severity, note));
        }
        if let Some(error) = &question.error {
            body = body.child(alert("e2ee-question-error", Severity::Danger, error));
        }
        let close = cx.weak_entity();
        let (closed, standing) = (question.clone(), guard.standing.clone());
        let mut dialog = Dialog::new("e2ee-question", question.title.clone())
            .focus_body()
            .body(body)
            .on_close(move |_, cx| {
                // An Escape or a click meant for what was there before does not close it.
                if !standing.read(cx).ready {
                    return;
                }
                close
                    .update(cx, |this, cx| this.close_question(&closed, cx))
                    .ok();
            });
        dialog = self.named(dialog);
        if let Some(done) = &question.done {
            let button = Button::new("e2ee-question-done", done.clone()).primary();
            let question = question.clone();
            dialog = dialog.action(self.guarded(button, guard, cx, move |this, cx| {
                this.close_question(&question, cx)
            }));
        }
        if let Some(no) = &question.no {
            let button = Button::new("e2ee-question-no", no.clone())
                .soft()
                .loading(busy == Some(E2eeBusy::No))
                .unavailable(held || busy == Some(E2eeBusy::Yes));
            let question = question.clone();
            dialog = dialog
                .action(self.guarded(button, guard, cx, move |this, cx| this.no(&question, cx)));
        }
        if let Some(yes) = &question.yes {
            let button = Button::new("e2ee-question-yes", yes.clone())
                .primary()
                .loading(busy == Some(E2eeBusy::Yes))
                .unavailable(held || busy == Some(E2eeBusy::No));
            let question = question.clone();
            dialog = dialog
                .action(self.guarded(button, guard, cx, move |this, cx| this.yes(&question, cx)));
        }
        dialog.into_any_element()
    }

    // The dialogs the person opened

    /// The server's name under the title, while there is more than one.
    fn named(&self, dialog: Dialog) -> Dialog {
        match &self.server {
            Some(server) => dialog.description(server.clone()),
            None => dialog,
        }
    }

    /// `waits`: a tap that can't be taken back runs.
    fn cancel(&self, cx: &mut Context<Self>, waits: bool) -> Button {
        Button::new("e2ee-cancel", words::CANCEL)
            .ghost()
            .unavailable(waits)
            .on_click(cx.listener(|this, _, _, cx| this.close_dialogs(cx)))
    }

    fn dialog(&self, id: &'static str, title: &str, cx: &mut Context<Self>) -> Dialog {
        let close = cx.weak_entity();
        let dialog = Dialog::new(id, title.to_owned()).on_close(move |_, cx| {
            close
                .update(cx, |this, cx| {
                    // A start over that was sent can't be taken back.
                    let sent = matches!(
                        this.own,
                        Some(Own::StartOver {
                            stage: StartStage::Password { busy: Some(_), .. },
                            ..
                        })
                    );
                    if !sent {
                        this.close_dialogs(cx);
                    }
                })
                .ok();
        });
        self.named(dialog)
    }

    fn device_line(&self, device: &E2eeDevice) -> Option<String> {
        device
            .last_used_at_ms
            .and_then(|at| i64::try_from(at).ok())
            .map(|at| format!("Last active: {}", relative_time(self.clock.now_ms(), at)))
    }

    fn own_dialog(&self, own: &Own, guard: Option<&Guard>, cx: &mut Context<Self>) -> AnyElement {
        let sem = cx.sem().clone();
        let column = || div().w_full().flex().flex_col().gap(spacing(1.5));
        match own {
            Own::Recovery(stage) => self.recovery_dialog(stage, guard, cx),
            Own::Recover {
                input,
                line: said,
                busy,
                ..
            } => {
                let busy = busy.is_some();
                let body = column()
                    .child(TextField::new("e2ee-key", input, words::RECOVERY_TYPE).disabled(busy))
                    .children(said.map(|said| line("e2ee-line", Severity::Danger, said)));
                let submit = Button::new("e2ee-key-submit", words::RECOVERY_USE)
                    .primary()
                    .loading(busy)
                    .on_click(cx.listener(|this, _, window, cx| this.submit_key(window, cx)));
                self.dialog("e2ee-recover", words::RECOVERY_USE, cx)
                    .focus_body()
                    .body(body)
                    .action(self.cancel(cx, false))
                    .action(submit)
                    .into_any_element()
            }
            Own::Choose { selected, .. } => {
                let apps: Vec<&E2eeDevice> = (self.view.devices.iter())
                    .filter(|d| d.role == E2eeRole::App && !d.this_device)
                    .collect();
                let options = apps
                    .iter()
                    .map(|device| {
                        let option = RadioOption::new(device.name.clone())
                            .disabled(still_moving_from(device));
                        let under: Vec<String> = (self.device_line(device).into_iter())
                            .chain(device.note.clone())
                            .collect();
                        if under.is_empty() {
                            option
                        } else {
                            option.description(under.join(". "))
                        }
                    })
                    .collect();
                let at = selected
                    .as_ref()
                    .and_then(|id| apps.iter().position(|d| d.id == *id));
                let ids: Vec<String> = apps.iter().map(|d| d.id.clone()).collect();
                let pick = cx.listener(move |this, index: &usize, _, cx| {
                    if let Some(Own::Choose { selected, .. }) = &mut this.own {
                        *selected = ids.get(*index).cloned();
                        cx.notify();
                    }
                });
                let body = column()
                    .child(line("e2ee-line", Severity::Warning, words::RECOVERY_FULL))
                    .child(
                        RadioGroup::new("e2ee-choose", words::RECOVERY_FULL, options, at)
                            .label_hidden()
                            .on_change(move |index, window, cx| pick(&index, window, cx)),
                    );
                let can = at.is_some_and(|at| !still_moving_from(apps[at]));
                let remove = Button::new("e2ee-choose-remove", words::REMOVE)
                    .danger()
                    .disabled(!can)
                    .on_click(
                        cx.listener(|this, _, window, cx| this.remove_and_recover(window, cx)),
                    );
                self.dialog("e2ee-full", words::RECOVERY_USE, cx)
                    .size(DialogSize::Md)
                    .body(body)
                    .action(self.cancel(cx, false))
                    .action(remove)
                    .into_any_element()
            }
            Own::StartOver { stage, not_me } => {
                let mut body =
                    column().children(not_me.then(|| {
                        text(Variant::Body2, words::WASNT_ME_DO).text_color(sem.role.text)
                    }));
                let mut go = None;
                let mut busy = false;
                let mut field = false;
                match stage {
                    StartStage::Checking(_) => {
                        body = body.child(
                            div()
                                .id("e2ee-checking")
                                .test_support()
                                .role(Role::ProgressIndicator)
                                .aria_label(words::CHECKING)
                                .child(Skeleton::text("e2ee-checking-lines", 2)),
                        );
                    }
                    StartStage::Browser => {
                        body = body.child(text(Variant::Body2, words::START_OVER_IN_BROWSER));
                    }
                    StartStage::Failed(said) => {
                        body = body.child(line("e2ee-line", Severity::Danger, said));
                    }
                    StartStage::Password {
                        input,
                        warn,
                        line: said,
                        busy: tapped,
                    } => {
                        busy = tapped.is_some();
                        field = true;
                        if *warn {
                            let has_key = self.view.ways_out.contains(&E2eeWayOut::UseRecoveryKey);
                            let lost = if has_key {
                                words::RECOVERY_LOST_TOO
                            } else {
                                words::CANT_BE_BROUGHT_BACK
                            };
                            body = body.child(
                                line("e2ee-warning", Severity::Warning, lost).announce(false),
                            );
                        }
                        body = body
                            .children(said.map(|said| line("e2ee-line", Severity::Danger, said)))
                            .child(
                                PasswordField::new("e2ee-password", input, words::PASSWORD)
                                    .disabled(busy),
                            );
                        go = Some(
                            Button::new("e2ee-start-over", words::START_OVER)
                                .danger()
                                .loading(busy)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.submit_password(window, cx)
                                })),
                        );
                    }
                }
                let leave = match stage {
                    StartStage::Browser => Button::new("e2ee-done", words::DONE)
                        .primary()
                        .on_click(cx.listener(|this, _, _, cx| this.close_dialogs(cx))),
                    _ => self.cancel(cx, busy),
                };
                let mut dialog = self.dialog("e2ee-start", words::START_OVER_TITLE, cx);
                if field {
                    dialog = dialog.focus_body();
                }
                dialog
                    .body(body)
                    .action(leave)
                    .when_some(go, |dialog, go| dialog.action(go))
                    .into_any_element()
            }
            Own::SetUp {
                deletes_keys,
                line: said,
                busy,
            } => {
                let busy = busy.is_some();
                let mut body = column();
                if *deletes_keys {
                    body = body.child(
                        line(
                            "e2ee-warning",
                            Severity::Warning,
                            words::SET_UP_AGAIN_DELETES,
                        )
                        .announce(false),
                    );
                }
                let body = body
                    .child(text(Variant::Body2, words::SET_UP_AGAIN_ASK))
                    .children(said.map(|said| line("e2ee-line", Severity::Danger, said)));
                let go = Button::new("e2ee-set-up", words::SET_UP_AGAIN)
                    .loading(busy)
                    .on_click(cx.listener(|this, _, _, cx| this.set_up_again(cx)));
                let go = if *deletes_keys {
                    go.danger()
                } else {
                    go.primary()
                };
                self.dialog("e2ee-set-up-again", words::SET_UP_AGAIN, cx)
                    .body(body)
                    .action(self.cancel(cx, false))
                    .action(go)
                    .into_any_element()
            }
            Own::Devices {
                doubt,
                line: said,
                busy,
            } => {
                let busy = busy.is_some();
                let rows: Vec<AnyElement> = (self.view.devices.iter())
                    .filter(|d| d.role == E2eeRole::App)
                    .map(|device| {
                        let icon = if phone_name(&device.name) {
                            LoungeIcon::Smartphone
                        } else {
                            LoungeIcon::Laptop
                        };
                        let this = device
                            .this_device
                            .then(|| Pill::new("This device").tone(PillTone::Accent));
                        let id = SharedString::from(format!("e2ee-listed-{}", device.id));
                        let used = self.device_line(device);
                        let label = match (&used, device.this_device) {
                            (_, true) => format!("{}, this device", device.name),
                            (Some(used), false) => format!("{}, {used}", device.name),
                            (None, false) => device.name.clone(),
                        };
                        device_block(icon, &device.name, used, this, cx)
                            .id(id)
                            .test_support()
                            .role(Role::ListItem)
                            .aria_label(label)
                            .into_any_element()
                    })
                    .collect();
                let body = column()
                    .child(
                        line(
                            "e2ee-warning",
                            Severity::Warning,
                            words::USE_SERVER_DEVICES_ASK,
                        )
                        .announce(false),
                    )
                    .child(
                        div()
                            .id("e2ee-listed")
                            .test_support()
                            .role(Role::List)
                            .aria_label("Devices")
                            .flex()
                            .flex_col()
                            .children(rows),
                    )
                    .children(said.map(|said| line("e2ee-line", Severity::Danger, said)));
                let go = Button::new("e2ee-use-devices", words::USE_SERVER_DEVICES)
                    .primary()
                    .loading(busy);
                let go = match guard {
                    Some(guard) => {
                        let doubt = doubt.clone();
                        self.guarded(go, guard, cx, move |this, cx| {
                            this.use_server_devices(doubt.clone(), cx)
                        })
                    }
                    None => go,
                };
                self.dialog("e2ee-devices", words::USE_SERVER_DEVICES, cx)
                    .size(DialogSize::Md)
                    .body(body)
                    .action(self.cancel(cx, false))
                    .action(go)
                    .into_any_element()
            }
        }
    }
}

/// What a story shows without a server behind it.
#[cfg(any(test, feature = "stories"))]
impl E2eeScreens {
    /// The answer to the open dialog's tap, or to the latest one.
    pub(super) fn show_answer(
        &mut self,
        answer: E2eeAnswer,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let waiting = match &self.own {
            Some(Own::Recover { .. }) => {
                self.next += 1;
                let seq = self.next;
                self.pending.insert(seq, Pending::Recover);
                if let Some(Own::Recover { busy, .. }) = &mut self.own {
                    *busy = Some(seq);
                }
                seq
            }
            Some(Own::StartOver { .. }) if !self.pending.is_empty() => self.next,
            _ => {
                self.next += 1;
                let seq = self.next;
                self.pending.insert(seq, Pending::StartOver);
                if let Some(Own::StartOver {
                    stage: StartStage::Password { busy, .. },
                    ..
                }) = &mut self.own
                {
                    *busy = Some(seq);
                }
                seq
            }
        };
        self.answered(waiting, answer, window, cx);
    }

    #[cfg(test)]
    pub(super) fn holds_typed(&self) -> bool {
        self.typed.is_some()
    }

    /// The choice of a device to remove, as after a full list.
    pub(super) fn show_full(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.own = Some(Own::Choose {
            key: Secret(Zeroizing::new(String::new())),
            selected: None,
        });
        let _ = window;
        cx.notify();
    }
}

impl Render for E2eeScreens {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Out of `self` while it is drawn, as drawing takes the context too.
        let own = self.own.take();
        let dialog = match &own {
            Some(own) => {
                let guard = match own {
                    Own::Devices { doubt, .. } => Some(Guard::new(
                        format!("e2ee-devices-guard-{doubt}"),
                        window,
                        cx,
                    )),
                    Own::Recovery(recovery::Stage::Remove { id, .. }) => Some(Guard::new(
                        format!("e2ee-key-removal-guard-{id}"),
                        window,
                        cx,
                    )),
                    _ => None,
                };
                Some(self.own_dialog(own, guard.as_ref(), cx))
            }
            None => self.view.question.clone().map(|question| {
                let key = format!("e2ee-question-{}-{}", question.device, question.revision);
                let guard = Guard::new(key.clone(), window, cx);
                // Everything in it is this question's alone: the next one starts with its own
                // focus, on no button.
                div()
                    .id(SharedString::from(format!("{key}-asked")))
                    .child(self.question_dialog(&question, &guard, cx))
                    .into_any_element()
            }),
        };
        self.own = own;
        div().children(dialog)
    }
}
