//! Core's events on the UI thread. `CoreEvent` arrives at an `EventSink` on any thread; the app
//! brings it to the main thread and calls [`emit_core_event`], and so does `rig-shot`'s `emit` step.
//! Views subscribe with [`on_core_event`], so a story and the real client take the same path.
//! Every event comes from one server's core and a view hears only its own server's: two servers
//! hand out ids that may be the same (#1575).

use gpui_kit::{App, Context, Global, WeakEntity};
use semaphore_core::CoreEvent;
use semaphore_core::servers::ServerId;
use std::rc::Rc;

type Listener = Rc<dyn Fn(&CoreEvent, &mut App) -> bool>;

#[derive(Default)]
struct Bus {
    listeners: Vec<(ServerId, Listener)>,
}

impl Global for Bus {}

/// The server of stories and tests, which have one and name no other. No real server gets it: a
/// random [`ServerId`] of all zeros is not to be expected.
pub fn story_server() -> ServerId {
    ServerId::try_from("0000000000000000".to_owned()).expect("16 hex digits")
}

/// Sends `server`'s event to every live subscriber of that server, in subscription order.
pub fn emit_core_event(server: &ServerId, event: &CoreEvent, cx: &mut App) {
    let listeners = cx.default_global::<Bus>().listeners.clone();
    let mut alive = Vec::with_capacity(listeners.len());
    for (of, listener) in listeners {
        if of != *server || listener(event, cx) {
            alive.push((of, listener));
        }
    }
    cx.default_global::<Bus>().listeners = alive;
}

/// Calls `handler` on `view` for each event of `server`'s core, until the view is dropped.
pub fn on_core_event<V: 'static>(
    server: &ServerId,
    view: WeakEntity<V>,
    handler: impl Fn(&mut V, &CoreEvent, &mut Context<V>) + 'static,
    cx: &mut App,
) {
    let listener: Listener = Rc::new(move |event, cx| {
        view.update(cx, |view, cx| {
            handler(view, event, cx);
            cx.notify();
        })
        .is_ok()
    });
    cx.default_global::<Bus>()
        .listeners
        .push((server.clone(), listener));
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;
    use gpui_kit::{AppContext as _, TestAppContext};

    #[derive(Default)]
    struct Heard(usize);

    #[gpui_kit::test]
    fn a_view_hears_its_own_servers_events_and_no_others(cx: &mut TestAppContext) {
        let a = story_server();
        let b = ServerId::try_from("00000000000000b0".to_owned()).unwrap();
        let views = [&a, &b].map(|server| {
            let view = cx.new(|_| Heard::default());
            cx.update(|cx| on_core_event(server, view.downgrade(), |v, _, _| v.0 += 1, cx));
            view
        });
        let event = CoreEvent::ViewChanged {
            view: semaphore_core::model::ViewKey::Communities,
        };
        cx.update(|cx| {
            emit_core_event(&a, &event, cx);
            emit_core_event(&a, &event, cx);
            emit_core_event(&b, &event, cx);
        });
        let heard = views.map(|view| view.read_with(cx, |v, _| v.0));
        assert_eq!(heard, [2, 1]);
    }
}
