//! Made-up encrypted chats for the stories and the tests, and the page with its dialogs over it.

use super::{E2eeScreens, E2eeUiEvent, SessionsEvent, SessionsSettings};
use crate::messages::TimeFormat;
use crate::messages::fixture::NOW_MS;
use crate::panel::PanelClock;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::e2ee::words;
use semaphore_core::model::{
    E2eeAsk, E2eeDevice, E2eePhase, E2eeQuestion, E2eeRole, E2eeStep, E2eeStopped, E2eeUnavailable,
    E2eeView, E2eeWaiting, E2eeWayOut, LoadState, SessionRow, SessionsView,
};

const DAY: i64 = 24 * 60 * 60 * 1000;

pub(crate) const LONG_NAME: &str =
    "Semaphore Desktop on the second-hand workstation in the back room of the Board Game Society";

pub(crate) fn session(id: &str, name: &str, current: bool) -> SessionRow {
    SessionRow {
        id: id.into(),
        device_name: Some(name.into()),
        ip_address: Some("203.0.113.9".into()),
        created_at_ms: NOW_MS - 20 * DAY,
        last_used_at_ms: NOW_MS - 5 * 60 * 1000,
        expires_at_ms: NOW_MS + 10 * DAY,
        is_current: current,
        busy: false,
    }
}

pub(crate) fn sessions() -> SessionsView {
    SessionsView {
        state: LoadState::Ready,
        sessions: vec![
            session("s-here", "Semaphore Desktop on Linux", true),
            session("s-phone", "Semaphore for Android", false),
            session("s-laptop", "Firefox on macOS", false),
        ],
        revoking_others: false,
    }
}

pub(crate) fn device(id: &str, name: &str, session: Option<&str>) -> E2eeDevice {
    E2eeDevice {
        id: id.into(),
        session_id: session.map(str::to_owned),
        name: name.into(),
        last_used_at_ms: Some((NOW_MS - 3 * DAY) as u64),
        role: E2eeRole::App,
        this_device: false,
        added_by: "d-here".into(),
        removing: false,
        note: None,
        sending_older: false,
        can_send_older: false,
    }
}

pub(crate) fn this_device() -> E2eeDevice {
    E2eeDevice {
        this_device: true,
        ..device("d-here", "Semaphore Desktop on Linux", Some("s-here"))
    }
}

pub(crate) fn view(phase: E2eePhase) -> E2eeView {
    E2eeView {
        phase,
        ..E2eeView::default()
    }
}

/// This device can read; the phone can be sent older messages, and one device is signed out.
pub(crate) fn listed() -> E2eeView {
    E2eeView {
        devices: vec![
            this_device(),
            E2eeDevice {
                can_send_older: true,
                ..device("d-phone", "Semaphore for Android", Some("s-phone"))
            },
            E2eeDevice {
                note: Some(words::SOME_NOT_SENT.into()),
                ..device("d-old", words::SIGNED_OUT_DEVICE, None)
            },
        ],
        ..view(E2eePhase::Listed)
    }
}

/// Ten devices with long names, one being sent to, one being removed.
pub(crate) fn ten() -> E2eeView {
    let mut devices = vec![this_device()];
    devices.push(E2eeDevice {
        sending_older: true,
        ..device("d-phone", LONG_NAME, Some("s-phone"))
    });
    devices.push(E2eeDevice {
        removing: true,
        note: Some(words::STILL_REMOVING.into()),
        ..device("d-laptop", "Firefox on macOS", Some("s-laptop"))
    });
    for at in 3..10 {
        devices.push(device(
            &format!("d-{at}"),
            &format!("{LONG_NAME} {at}"),
            None,
        ));
    }
    E2eeView {
        devices,
        ..view(E2eePhase::Listed)
    }
}

/// This device is let in by none yet.
pub(crate) fn waiting(ways: &[E2eeWayOut]) -> E2eeView {
    E2eeView {
        line: Some(words::THIS_WAITS.into()),
        ways_out: ways.to_vec(),
        devices: vec![device("d-phone", "Semaphore for Android", Some("s-phone"))],
        ..view(E2eePhase::Waiting)
    }
}

pub(crate) fn stopped(why: E2eeStopped) -> E2eeView {
    let (line, ways, doubt) = match why {
        E2eeStopped::StartedOver => (
            words::STARTED_OVER,
            vec![E2eeWayOut::ThatWasMe, E2eeWayOut::StartOver],
            None,
        ),
        E2eeStopped::Forked => (
            words::DISAGREE,
            vec![E2eeWayOut::UseServerDevices, E2eeWayOut::StartOver],
            Some("shown".to_owned()),
        ),
        E2eeStopped::Removed => (words::REMOVED, Vec::new(), None),
    };
    E2eeView {
        line: Some(line.into()),
        ways_out: ways,
        doubt,
        devices: vec![
            this_device(),
            device("d-phone", "Semaphore for Android", Some("s-phone")),
        ],
        ..view(E2eePhase::Stopped(why))
    }
}

pub(crate) fn unavailable(why: E2eeUnavailable, ways: &[E2eeWayOut], retry: bool) -> E2eeView {
    let line = match why {
        E2eeUnavailable::KeysUnreadable => words::KEYS_UNREADABLE,
        E2eeUnavailable::TooNew => words::UPDATE_APP,
        E2eeUnavailable::OtherRun => words::OTHER_RUN,
        E2eeUnavailable::CannotSave => words::CANNOT_SAVE,
        _ => words::KEYS_GONE,
    };
    E2eeView {
        line: Some(line.into()),
        ways_out: ways.to_vec(),
        can_retry: retry,
        ..view(E2eePhase::Unavailable(why))
    }
}

pub(crate) fn question() -> E2eeQuestion {
    E2eeQuestion {
        device: "d-new".into(),
        revision: 1,
        title: words::QUESTION_TITLE.into(),
        name: "Semaphore for Android".into(),
        signed_in: Some(words::SIGNED_IN_NOW.into()),
        phone: true,
        warning: Some(words::YES_WARNING.into()),
        older_label: Some(words::OLDER_LABEL.into()),
        older_hint: Some(words::OLDER_HINT.into()),
        yes: Some(words::YES_BUTTON.into()),
        no: Some(words::NO_BUTTON.into()),
        done: None,
        note: None,
        error: None,
        busy: None,
        step: E2eeStep::Ask,
    }
}

/// Listed, asked about the device that waits in the laptop's session.
pub(crate) fn asking(question: Option<E2eeQuestion>) -> E2eeView {
    E2eeView {
        waiting: vec![E2eeWaiting {
            id: "d-new".into(),
            session_id: Some("s-laptop".into()),
            name: Some("Firefox on macOS".into()),
            signed_in_at_ms: Some(NOW_MS as u64),
            ask: E2eeAsk::Ask,
            shown: "shown".into(),
        }],
        question,
        ..listed()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Said {
    E2ee(E2eeUiEvent),
    Page(SessionsEvent),
}

/// The sessions page with the dialogs over it, as the app draws them.
pub(crate) struct Screen {
    pub page: Entity<SessionsSettings>,
    pub screens: Entity<E2eeScreens>,
    _subscriptions: [Subscription; 2],
}

impl EventEmitter<Said> for Screen {}

impl Screen {
    pub fn new(view: E2eeView, sessions: SessionsView, cx: &mut Context<Self>) -> Self {
        let screens = cx.new(E2eeScreens::new);
        let page = cx.new(SessionsSettings::new);
        screens.update(cx, |screens, cx| {
            screens.set_clock(PanelClock::fixed(NOW_MS), cx);
            screens.set_view(view, cx);
        });
        page.update(cx, |page, cx| {
            page.set_clock(PanelClock::fixed(NOW_MS), cx);
            page.set_time(TimeFormat::fixed(NOW_MS), cx);
            page.set_view(sessions, cx);
            page.set_e2ee(screens.clone(), cx);
        });
        let subscriptions = [
            cx.subscribe(&screens, |_, _, event: &E2eeUiEvent, cx| {
                cx.emit(Said::E2ee(event.clone()))
            }),
            cx.subscribe(&page, |_, _, event: &SessionsEvent, cx| {
                cx.emit(Said::Page(event.clone()))
            }),
        ];
        Self {
            page,
            screens,
            _subscriptions: subscriptions,
        }
    }
}

impl Render for Screen {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .relative()
            .size_full()
            .child(self.page.clone())
            .child(self.screens.clone())
    }
}
