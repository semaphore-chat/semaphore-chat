//! The window's full screen, while a video overlay wants it.
//!
//! The platform only offers a toggle, and on Wayland the window reports the new state when the
//! compositor answers, not at once: a second toggle before that repeats the first request instead
//! of taking it back. So one request is out at a time; what is wanted is remembered, and settled
//! when the window reports the state that was asked for.

use gpui_kit::*;
use std::collections::HashMap;
use std::time::Duration;

/// How often the window is asked while a request is out.
pub(super) const POLL: Duration = Duration::from_millis(50);
/// How many times before the request is taken as refused.
const TRIES: u32 = 100;

#[derive(Default)]
struct Hold {
    /// Overlays drawn in this window now.
    holders: u32,
    /// The window wasn't full screen before: leaving it again is ours to do.
    ours: bool,
    /// The state a request is out for.
    asked: Option<bool>,
}

#[derive(Default)]
struct Holds(HashMap<WindowId, Hold>);

impl Global for Holds {}

/// An overlay is drawn.
pub(super) fn hold(window: &mut Window, cx: &mut App) {
    let full = is_fullscreen(window, cx);
    let id = window.window_handle().window_id();
    let hold = cx.default_global::<Holds>().0.entry(id).or_default();
    if hold.holders == 0 && hold.asked.is_none() {
        hold.ours = !full;
    }
    hold.holders += 1;
    settle(window, cx);
}

/// An overlay is gone.
pub(super) fn release(window: &mut Window, cx: &mut App) {
    let id = window.window_handle().window_id();
    if let Some(hold) = cx.default_global::<Holds>().0.get_mut(&id) {
        hold.holders = hold.holders.saturating_sub(1);
    }
    settle(window, cx);
}

/// Asks the window for what is wanted, unless a request is already out.
fn settle(window: &mut Window, cx: &mut App) {
    let full = is_fullscreen(window, cx);
    let id = window.window_handle().window_id();
    let Some(hold) = cx.default_global::<Holds>().0.get_mut(&id) else {
        return;
    };
    if hold.asked.is_some() {
        return;
    }
    let wanted = hold.holders > 0;
    if !hold.ours || wanted == full {
        if !wanted {
            cx.default_global::<Holds>().0.remove(&id);
        }
        return;
    }
    hold.asked = Some(wanted);
    toggle(window, cx);
    // Some platforms have done it by now; the others are watched.
    if !answered(window, cx) {
        window
            .spawn(cx, async move |cx| {
                for _ in 0..TRIES {
                    cx.background_executor().timer(POLL).await;
                    if !matches!(cx.update(answered), Ok(false)) {
                        return;
                    }
                }
                cx.update(|window, cx| {
                    let id = window.window_handle().window_id();
                    if let Some(hold) = cx.default_global::<Holds>().0.get_mut(&id) {
                        hold.asked = None;
                    }
                })
                .ok();
            })
            .detach();
    }
}

/// Whether the window reports the state asked for; if so, settles what was wanted meanwhile.
fn answered(window: &mut Window, cx: &mut App) -> bool {
    let full = is_fullscreen(window, cx);
    let id = window.window_handle().window_id();
    match cx.default_global::<Holds>().0.get_mut(&id) {
        Some(hold) if hold.asked == Some(full) => hold.asked = None,
        Some(hold) => return hold.asked.is_none(),
        None => return true,
    }
    settle(window, cx);
    true
}

/// A test window that answers when told to, as a Wayland compositor does: a toggle asks for the
/// opposite of the state last reported.
#[cfg(test)]
#[derive(Default)]
pub(super) struct LateWindow {
    pub full: bool,
    pub asked: Option<bool>,
}

#[cfg(test)]
impl Global for LateWindow {}

#[cfg(test)]
impl LateWindow {
    pub fn answer(cx: &mut App) {
        let window = cx.global_mut::<Self>();
        if let Some(full) = window.asked.take() {
            window.full = full;
        }
    }
}

fn is_fullscreen(window: &Window, _cx: &App) -> bool {
    #[cfg(test)]
    if let Some(late) = _cx.try_global::<LateWindow>() {
        return late.full;
    }
    window.is_fullscreen()
}

fn toggle(window: &mut Window, _cx: &mut App) {
    #[cfg(test)]
    if _cx.has_global::<LateWindow>() {
        let late = _cx.global_mut::<LateWindow>();
        late.asked = Some(!late.full);
        return;
    }
    window.toggle_fullscreen();
}
