//! What a person does with the trimmer: the "Last" row, "Start here" and "End here", Play, the
//! zoom button, and the drags on the picture, the timeline, its ends and the bar over it, plus
//! the wheel and the keys. The zoom never changes while a button is down.

use super::{TrimEvent, TrimPreview, TrimTimeline, paint, secs, trim_of};
use crate::kit::{Politeness, announce, reduced_motion};
use gpui_kit::*;
use semaphore_core::trimmer::view::{GLIDE_MS, GUTTER, Side, Window as Span, scroll_side};
use semaphore_core::trimmer::{Clip, End, PICTURE_SECONDS_PER_PX, map, words};
use std::time::Duration;

/// How long the large time and a button's changed time stay.
const FLASH: Duration = Duration::from_millis(700);
const POP: Duration = Duration::from_millis(900);
/// The frame clock of a held end at a side.
const FRAME: Duration = Duration::from_millis(16);
/// Pointer movement under this is a tap.
const SLOP: f64 = 3.;
/// A press this close to the playhead takes it where it is.
const HEAD_REACH: f64 = 14.;
/// Seconds the keys move, with the arrows, Shift or Page, and comma or period.
pub(super) const STEP: f64 = 1.;
const BIG_STEP: f64 = 10.;
const FINE_STEP: f64 = 0.1;

/// What a press took hold of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Target {
    Picture,
    Head,
    End(End),
    Map,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Drag {
    pub(super) target: Target,
    /// Where the press was and where the pointer is, in the window.
    pressed: f64,
    x: f64,
    moved: bool,
    /// How far the press was from what it took.
    offset: f64,
    /// The playhead at the press.
    head: f64,
    /// Bar: the press was on the part in view, and where the playhead sits in it.
    on_view: bool,
    share: f64,
    /// Seconds an end has been scrolling on.
    held: f64,
}

impl TrimTimeline {
    /// The end slider's focus (tests).
    #[cfg(test)]
    pub(crate) fn end_slider(&self) -> FocusHandle {
        self.end_focus.clone()
    }

    pub(crate) fn px(&self) -> f64 {
        f64::from(self.width.get()).max(2. * GUTTER + 1.)
    }

    /// The window the view is going to.
    pub(crate) fn goal(&self, max: f64) -> Span {
        self.zoom.unwrap_or_else(|| Span::whole(max, self.px()))
    }

    /// The window drawn now, part way along a glide.
    pub(super) fn window_at(&mut self, max: f64, cx: &App) -> Span {
        let goal = self.goal(max);
        let Some((from, began)) = self.tween else {
            return goal;
        };
        let since = cx
            .background_executor()
            .now()
            .saturating_duration_since(began);
        let k = since.as_secs_f64() / (GLIDE_MS as f64 / 1000.);
        if k >= 1. {
            self.tween = None;
            return goal;
        }
        from.glide(&goal, k)
    }

    /// A button pressed with the pointer hands the focus to the timeline, so Space then plays
    /// instead of pressing it again. By keyboard the focus stays on the button.
    pub(super) fn clicked(&self, event: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(event, ClickEvent::Mouse(_)) && self.clip.is_some() {
            window.focus(&self.head_focus.clone(), cx);
        }
    }

    pub fn zoomed(&self) -> bool {
        self.zoom.is_some()
    }

    fn glide_to(&mut self, zoom: Option<Span>, cx: &mut Context<Self>) {
        let Some(clip) = self.clip else {
            return;
        };
        let from = self.window_at(clip.max, cx);
        self.zoom = zoom;
        self.tween = (!reduced_motion(cx)).then(|| (from, cx.background_executor().now()));
        cx.notify();
    }

    /// After anything but a drag of an end that may have left the view: keep it while the
    /// playhead is in it, else show it all.
    fn settle(&mut self, cx: &mut Context<Self>) {
        let Some(clip) = self.clip else {
            return;
        };
        if self.zoom.is_some_and(|window| !window.contains(clip.head)) {
            self.glide_to(None, cx);
        }
        cx.notify();
    }

    /// After a button set the clip: a short one is fitted, a long one all shown.
    fn show_clip(&mut self, cx: &mut Context<Self>) {
        let Some(clip) = self.clip else {
            return;
        };
        self.glide_to(clip.short().then(|| Span::fit(&clip)), cx);
    }

    fn changed(&mut self, before: Option<Clip>, cx: &mut Context<Self>) {
        if let (Some(clip), Some(before)) = (self.clip, before)
            && (clip.start, clip.end) != (before.start, before.end)
        {
            cx.emit(TrimEvent::Changed(trim_of(&clip)));
        }
        cx.notify();
    }

    /// Puts the playhead at `at` and shows that frame; a drag asks for it as often as the source
    /// allows.
    fn look(&mut self, at: f64, cx: &mut Context<Self>) {
        let Some(clip) = &mut self.clip else {
            return;
        };
        clip.set_head(at);
        // The very end has no frame of its own.
        let shown = if clip.head >= clip.max {
            clip.max - 0.04
        } else {
            clip.head
        };
        if let Some((preview, _)) = &self.preview {
            preview.update(cx, |preview, cx| preview.scrub(secs(shown), cx));
        }
        cx.notify();
    }

    fn flash(&mut self, cx: &mut Context<Self>) {
        self.flash = true;
        self.flash_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(FLASH).await;
            this.update(cx, |view, cx| {
                view.flash = false;
                cx.notify();
            })
            .ok();
        }));
    }

    fn pop(&mut self, start: bool, end: bool, cx: &mut Context<Self>) {
        self.popped = (start, end);
        self.pop_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(POP).await;
            this.update(cx, |view, cx| {
                view.popped = (false, false);
                cx.notify();
            })
            .ok();
        }));
    }

    /// Moves one end to `seconds` (a test, a story).
    pub fn set_handle(&mut self, end: End, seconds: f64, cx: &mut Context<Self>) {
        let before = self.clip;
        let Some(clip) = &mut self.clip else {
            return;
        };
        clip.set_end(end, seconds);
        self.by_hand = true;
        self.changed(before, cx);
    }

    /// A story's way in: an end held part way through a drag.
    #[cfg(feature = "stories")]
    pub(crate) fn story_drag(&mut self, end: End, to: f64, cx: &mut Context<Self>) {
        self.drag = Some(Drag {
            target: Target::End(end),
            pressed: 0.,
            x: 0.,
            moved: true,
            offset: 0.,
            head: 0.,
            on_view: false,
            share: 0.,
            held: 0.,
        });
        self.drag_end(end, to, cx);
    }

    /// Moves the playhead (a test, a story).
    pub fn set_head(&mut self, seconds: f64, cx: &mut Context<Self>) {
        self.look(seconds, cx);
        self.settle(cx);
    }

    /// The "Last" row: the last `seconds` of the replay, taking a fresh copy of the buffer when
    /// the one on screen is old.
    pub fn last(&mut self, seconds: u32, window: &mut Window, cx: &mut Context<Self>) {
        self.choose_last(seconds, cx);
        if let Some(clip) = self.clip {
            let line = format!("The last {}", words::span(clip.length()));
            announce(line, Politeness::Polite, window, cx);
        }
    }

    /// As [`Self::last`], saying nothing.
    pub fn choose_last(&mut self, seconds: u32, cx: &mut Context<Self>) {
        self.last_picked = seconds;
        self.by_hand = false;
        self.stop(cx);
        self.note = None;
        let before = self.clip;
        let Some(clip) = self.clip else {
            cx.notify();
            return;
        };
        let mut next = Clip::last(clip.max, f64::from(seconds));
        next.head = next.start;
        self.clip = Some(next);
        self.look(next.head, cx);
        self.pop(true, true, cx);
        let fit = (self.zoomed() && next.short()).then(|| Span::fit(&next));
        self.glide_to(fit, cx);
        self.changed(before, cx);
        if self.stale(cx.background_executor().now()) {
            self.refresh(cx);
        }
    }

    /// "Start here" and "End here".
    pub fn here(&mut self, end: End, window: &mut Window, cx: &mut Context<Self>) {
        self.pause_here(cx);
        let before = self.clip;
        let Some(clip) = &mut self.clip else {
            return;
        };
        let moved = clip.here(end);
        let clip = *clip;
        self.by_hand = true;
        self.note = words::moved_note(moved);
        let far = self.note.is_some();
        self.pop(far || end == End::Start, far || end == End::End, cx);
        self.show_clip(cx);
        self.changed(before, cx);
        let what = match end {
            End::Start => format!("Clip starts at {}", words::time(clip.start)),
            End::End => format!("Clip ends at {}", words::time(clip.end)),
        };
        let note = self.note.map(|note| format!(" {note}")).unwrap_or_default();
        let line = format!("{what}. It is {} long.{note}", words::span(clip.length()));
        announce(line, Politeness::Polite, window, cx);
    }

    /// The playhead, as far as playing has got.
    pub(super) fn take_position(&mut self, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        if let (Some(clip), Some((preview, _))) = (&mut self.clip, &self.preview) {
            let preview = preview.read(cx);
            if preview.playing() {
                clip.set_head(preview.position_now(now).as_secs_f64());
            }
        }
    }

    pub fn playing(&self, cx: &App) -> bool {
        self.preview
            .as_ref()
            .is_some_and(|(preview, _)| preview.read(cx).playing())
    }

    /// Pauses. The playhead stays where the caller has it: the player's last report, which the
    /// pause falls back to, is up to a quarter of a second old.
    fn stop(&mut self, cx: &mut Context<Self>) {
        if let Some((preview, _)) = &self.preview {
            preview.update(cx, |preview, cx| preview.pause(cx));
        }
        self.was_playing = false;
    }

    /// Pauses where playing has got to, and shows that frame.
    fn pause_here(&mut self, cx: &mut Context<Self>) {
        if !self.playing(cx) {
            return;
        }
        self.take_position(cx);
        self.stop(cx);
        if let Some(clip) = self.clip {
            self.look(clip.head, cx);
        }
    }

    /// Play or pause. Inside the clip it plays to the clip's end; parked at the end, it starts
    /// the clip again; outside the clip it plays on.
    pub fn toggle_play(&mut self, cx: &mut Context<Self>) {
        if self.playing(cx) {
            self.pause_here(cx);
            return self.settle(cx);
        }
        let Some(clip) = self.clip else {
            return;
        };
        self.note = None;
        if (clip.head - clip.end).abs() < 0.1 || clip.head >= clip.max - 0.05 {
            if let Some((preview, _)) = &self.preview {
                preview.update(cx, |preview, cx| preview.seek(secs(clip.start), cx));
            }
            if let Some(clip) = &mut self.clip {
                clip.head = clip.start;
            }
        }
        let head = self.clip.map_or(0., |clip| clip.head);
        let inside = head >= clip.start - 0.05 && head < clip.end;
        let stop = if inside { clip.end } else { clip.max };
        self.settle(cx);
        self.flash = false;
        if let Some((preview, _)) = &self.preview {
            preview.update(cx, |preview, cx| preview.play_until(secs(stop), cx));
        }
        cx.notify();
    }

    /// The preview moved on its own: while playing, or as it stopped, the playhead follows.
    pub(super) fn follow_preview(&mut self, preview: Entity<TrimPreview>, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        let preview = preview.read(cx);
        let playing = preview.playing();
        let at = preview.position_now(now).as_secs_f64();
        let was = std::mem::replace(&mut self.was_playing, playing);
        if playing || was {
            if let Some(clip) = &mut self.clip {
                clip.set_head(at);
            }
            // Never a change of zoom under a finger.
            if self.drag.is_none() {
                self.settle(cx);
            }
        }
        cx.notify();
    }

    /// The zoom button. Moves no time.
    pub fn toggle_zoom(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(clip) = self.clip else {
            return;
        };
        let to = match self.zoom {
            Some(_) => None,
            None => Some(Span::zoom_in(&clip, self.px())),
        };
        self.glide_to(to, cx);
        let goal = self.goal(clip.max);
        let line = words::shows(goal.from.max(0.), goal.to().min(clip.max));
        announce(line, Politeness::Polite, window, cx);
    }

    /// The pointer's x on the drawn timeline.
    fn on_timeline(&self, x: f64) -> f64 {
        x - f64::from(self.bounds.get().origin.x) - f64::from(paint::BLEED)
    }

    fn on_map(&self, x: f64) -> (f64, f64) {
        let bounds = self.map_bounds.get();
        (
            x - f64::from(bounds.origin.x),
            f64::from(bounds.size.width).max(1.),
        )
    }

    /// A press on one of the trimmer's four things.
    pub(super) fn press(&mut self, target: Target, x: f64, cx: &mut Context<Self>) {
        let Some(clip) = self.clip else {
            return;
        };
        if self.drag.is_some() {
            return;
        }
        self.take_position(cx);
        self.stop(cx);
        // A glide stops where it is.
        if self.tween.is_some() {
            let at = self.window_at(clip.max, cx);
            self.tween = None;
            if self.zoom.is_some() {
                self.zoom = Some(at);
            }
        }
        let window = self.goal(clip.max);
        let px = self.px();
        let mut drag = Drag {
            target,
            pressed: x,
            x,
            moved: false,
            offset: 0.,
            head: clip.head,
            on_view: false,
            share: 0.5,
            held: 0.,
        };
        match target {
            Target::Picture => {}
            Target::Head => {
                self.note = None;
                let at = self.on_timeline(x);
                let off = at - window.x_of(clip.head, px);
                drag.offset = if off.abs() <= HEAD_REACH { off } else { 0. };
                let quarter = GUTTER / 4.;
                let at = (at - drag.offset).clamp(quarter, px - quarter);
                self.look(window.time_at(at, px), cx);
                self.flash(cx);
            }
            Target::End(end) => {
                let value = clip.at(end);
                drag.offset = self.on_timeline(x) - window.x_of(value, px);
                self.look(value, cx);
                self.flash(cx);
                self.edge_loop(cx);
            }
            Target::Map => {
                let (at, wide) = self.on_map(x);
                drag.on_view = map::on_view(&window, at, clip.max, wide);
                drag.offset = map::grab(&window, at, clip.max, wide);
                if window.contains(clip.head) {
                    drag.share = (clip.head - window.from) / window.width;
                }
            }
        }
        self.drag = Some(drag);
        cx.notify();
    }

    pub(super) fn pointer_moved(&mut self, x: f64, cx: &mut Context<Self>) {
        let Some(mut drag) = self.drag else {
            return;
        };
        let Some(clip) = self.clip else {
            return;
        };
        let first = !drag.moved;
        if first && (x - drag.pressed).abs() < SLOP {
            return;
        }
        let mut slop = 0.;
        if first {
            drag.moved = true;
            slop = (x - drag.pressed).clamp(-SLOP, SLOP);
        }
        drag.x = x;
        self.drag = Some(drag);
        let px = self.px();
        let window = self.goal(clip.max);
        match drag.target {
            Target::Picture => {
                if first {
                    self.looked = true;
                    self.note = None;
                    if let Some(drag) = &mut self.drag {
                        drag.offset = slop;
                    }
                }
                let offset = self.drag.map_or(0., |drag| drag.offset);
                let by = (x - drag.pressed - offset) * PICTURE_SECONDS_PER_PX;
                self.look(drag.head + by, cx);
                self.flash(cx);
            }
            Target::Head => {
                self.note = None;
                let at = (self.on_timeline(x) - drag.offset).clamp(0., px);
                self.look(window.time_at(at, px), cx);
                self.flash(cx);
            }
            Target::End(end) => {
                if first {
                    drag.offset += slop;
                    self.drag = Some(drag);
                }
                let at = window.time_at(self.on_timeline(x) - drag.offset, px);
                self.drag_end(end, at, cx);
            }
            Target::Map => {
                self.note = None;
                if self.zoom.is_none() {
                    return;
                }
                let (at, wide) = self.on_map(x);
                let slid = map::slid(&window, at, drag.offset, clip.max, wide, px);
                self.zoom = Some(slid);
                // The playhead keeps its place on screen, so the picture shows what is slid over.
                self.look(slid.from + drag.share * slid.width, cx);
                self.flash(cx);
            }
        }
    }

    fn drag_end(&mut self, end: End, at: f64, cx: &mut Context<Self>) {
        let before = self.clip;
        let Some(clip) = &mut self.clip else {
            return;
        };
        self.note = None;
        clip.set_end(end, at.clamp(0., clip.max));
        self.by_hand = true;
        let at = clip.at(end);
        self.look(at, cx);
        self.flash(cx);
        self.changed(before, cx);
    }

    pub(super) fn released(&mut self, x: f64, cx: &mut Context<Self>) {
        self.pointer_moved(x, cx);
        let Some(drag) = self.drag.take() else {
            return;
        };
        let Some(clip) = self.clip else {
            return;
        };
        let px = self.px();
        match (drag.target, drag.moved) {
            (Target::Picture, false) => {
                self.toggle_play(cx);
                return;
            }
            (Target::Picture, true) | (Target::Head, false) => self.settle(cx),
            (Target::Head, true) | (Target::Map, true) => cx.notify(),
            (Target::End(end), true) => {
                self.pop(end == End::Start, end == End::End, cx);
                let goal = self.goal(clip.max);
                match self.zoom {
                    None if clip.short() => {
                        self.glide_to(Some(goal.around(clip.at(end), &clip, px)), cx)
                    }
                    Some(_) => {
                        if let Some(to) = goal.reframe(end, &clip, px) {
                            self.glide_to(Some(to), cx);
                        }
                    }
                    None => {}
                }
            }
            (Target::End(end), false) => match self.zoom {
                Some(_) => self.settle(cx),
                None => {
                    let goal = self.goal(clip.max);
                    self.glide_to(Some(goal.around(clip.at(end), &clip, px)), cx);
                }
            },
            (Target::Map, false) => self.tap_map(drag, cx),
        }
        self.flash(cx);
        cx.notify();
    }

    fn tap_map(&mut self, drag: Drag, cx: &mut Context<Self>) {
        let (Some(clip), Some(window)) = (self.clip, self.zoom) else {
            return;
        };
        let (at, wide) = self.on_map(drag.pressed);
        self.note = None;
        match map::tap(&window, &clip, at, wide) {
            map::Tap::Nothing => {}
            map::Tap::FitClip => {
                let fit = Span::fit(&clip);
                if !fit.contains(clip.head) {
                    self.look(clip.start, cx);
                }
                self.glide_to(Some(fit), cx);
            }
            map::Tap::LookAt(time) => {
                self.look(time, cx);
                self.glide_to(
                    Some(Span::centered(time, window.width, clip.max, self.px())),
                    cx,
                );
            }
        }
    }

    /// While an end is held at a side of a zoomed-in timeline, the view slides that way at the
    /// same width and the end follows.
    fn edge_loop(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(FRAME).await;
                let held = this.update(cx, |view, cx| view.edge_step(cx));
                if !matches!(held, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
    }

    fn edge_step(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(mut drag) = self.drag else {
            return false;
        };
        let Target::End(end) = drag.target else {
            return false;
        };
        let (Some(clip), Some(window), true) = (self.clip, self.zoom, drag.moved) else {
            return true;
        };
        let px = self.px();
        let (x, pressed) = (self.on_timeline(drag.x), self.on_timeline(drag.pressed));
        let side: Option<Side> = scroll_side(end, x, pressed, &clip, px);
        let Some(side) = side else {
            drag.held = 0.;
            self.drag = Some(drag);
            return true;
        };
        drag.held += FRAME.as_secs_f64();
        self.drag = Some(drag);
        let next = window.scrolled(side, x, drag.held, FRAME.as_secs_f64(), clip.max, px);
        self.zoom = Some(next);
        self.drag_end(end, next.time_at(x - drag.offset, px), cx);
        true
    }

    /// The wheel: over the timeline a notch is a step, on the picture only sideways, so the
    /// dialog still scrolls. `true` when it was taken.
    pub(super) fn wheel(
        &mut self,
        delta: Point<Pixels>,
        picture: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(clip) = self.clip else {
            return false;
        };
        let (x, y) = (f64::from(delta.x), f64::from(delta.y));
        let sideways = x.abs() > y.abs();
        if self.drag.is_some() || (picture && !sideways) {
            return false;
        }
        // A wheel turned down, or a finger moved left, goes on in time.
        let by = -if sideways { x } else { y };
        if by == 0. {
            return false;
        }
        self.take_position(cx);
        self.stop(cx);
        self.note = None;
        let pace = if picture {
            PICTURE_SECONDS_PER_PX
        } else {
            self.goal(clip.max).width / self.px() / 4.
        };
        self.look(clip.head + by * pace, cx);
        if self
            .zoom
            .is_some_and(|window| self.clip.is_some_and(|clip| !window.contains(clip.head)))
        {
            self.glide_to(None, cx);
        }
        self.flash(cx);
        true
    }

    /// The dialog's keys: I and O set the start and end, Space plays, and on a focused slider the
    /// arrows move 1 s (Shift or Page: 10 s), comma and period 0.1 s, Home and End all the way.
    /// `true` when the key was taken.
    pub fn key(&mut self, stroke: &Keystroke, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let held = &stroke.modifiers;
        if held.control || held.alt || held.platform || self.clip.is_none() {
            return false;
        }
        let end = if self.start_focus.is_focused(window) {
            Some(End::Start)
        } else if self.end_focus.is_focused(window) {
            Some(End::End)
        } else {
            None
        };
        let slider = end.is_some() || self.head_focus.is_focused(window);
        let key = stroke.key.as_str();
        match key {
            "i" => self.here(End::Start, window, cx),
            "o" => self.here(End::End, window, cx),
            "space" if slider => self.toggle_play(cx),
            _ if slider => {
                let big = if held.shift { BIG_STEP } else { STEP };
                let by = match key {
                    "right" | "up" => big,
                    "left" | "down" => -big,
                    "." | ">" => FINE_STEP,
                    "," | "<" => -FINE_STEP,
                    "pageup" => BIG_STEP,
                    "pagedown" => -BIG_STEP,
                    "home" => f64::NEG_INFINITY,
                    "end" => f64::INFINITY,
                    _ => return false,
                };
                self.step(end, by, cx);
            }
            _ => return false,
        }
        true
    }

    pub(super) fn step(&mut self, end: Option<End>, by: f64, cx: &mut Context<Self>) {
        self.take_position(cx);
        self.stop(cx);
        self.note = None;
        let Some(clip) = self.clip else {
            return;
        };
        match end {
            None => {
                self.look((clip.head + by).clamp(0., clip.max), cx);
                self.settle(cx);
            }
            Some(end) => {
                self.drag_end(end, (clip.at(end) + by).clamp(0., clip.max), cx);
                self.keep(end);
            }
        }
        self.flash(cx);
    }

    /// Zoomed in, an end moved by key stays in view: a short clip is refitted, a long one
    /// scrolls at the same width.
    fn keep(&mut self, end: End) {
        let (Some(clip), Some(window)) = (self.clip, self.zoom) else {
            return;
        };
        if clip.short() {
            self.zoom = Some(Span::fit(&clip));
            self.tween = None;
            return;
        }
        let px = self.px();
        let x = window.x_of(clip.at(end), px);
        let edge = semaphore_core::trimmer::view::EDGE;
        if x < edge || x > px - edge {
            let to = if x < edge { edge } else { px - edge };
            let from = clip.at(end) - to / px * window.width;
            let middle = from + window.width / 2.;
            self.zoom = Some(Span::centered(middle, window.width, clip.max, px));
            self.tween = None;
        }
    }

    /// The bar over the timeline moved by assistive technology: a tenth of the part in view,
    /// the playhead keeping its place on screen as in a drag.
    pub(crate) fn pan(&mut self, tenths: f64, cx: &mut Context<Self>) {
        let (Some(clip), Some(window)) = (self.clip, self.zoom) else {
            return;
        };
        let share = (clip.head - window.from) / window.width;
        let middle = window.from + window.width * (tenths / 10. + 0.5);
        let next = Span::centered(middle, window.width, clip.max, self.px());
        self.zoom = Some(next);
        self.tween = None;
        self.look(next.from + share * next.width, cx);
    }

    /// An end slider reached by the keyboard: a short clip is brought into view. The focus moves
    /// no time, so the playhead stays.
    pub(super) fn focus_moved(&mut self, end: Option<End>, cx: &mut Context<Self>) {
        if self.focused_end == end {
            return;
        }
        self.focused_end = end;
        let (Some(_), None, Some(clip)) = (end, self.drag, self.clip) else {
            return;
        };
        if !self.playing(cx) && clip.short() {
            self.show_clip(cx);
        }
    }
}
