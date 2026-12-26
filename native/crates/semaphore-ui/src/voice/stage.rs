//! The call view, on the design system: a grid of rounded tiles with gaps, one large tile with a
//! strip, or one tile alone, as the layout buttons choose (the web's Grid, Sidebar and Spotlight).
//! Someone else's camera or screen is a "Watch" tile until watched, and only watched pictures are
//! asked for. A picture can also fill the whole window, until Esc.

use super::bar::voice_bar;
use super::connection::{quality_bars, quality_title};
use super::demands::{self, DemandKeeper};
use super::frames::{Fit, VideoFrames};
use super::model::{
    CallViewPrefs, QualityLevel, StageLayout, StageMode, StageView, StreamKind, Tile, TileContent,
    TileDemand, TileFilter, VoiceController, VoiceStageModel, Watch, build_tiles, display_name,
    filter_tiles, grid_columns, initial, stage_layout, stream_key, tile_hue,
};
use super::offer::OfferRow;
use super::soundboard::SoundboardBar;
use crate::kit::{
    Avatar, AvatarSize, Button, Card, ControlSize, Icon, IconButton, IconButtonVariant, ListRow,
    MediaKind, MediaStatus, MediaTile, Padding, RowSize, Slider, Surface, SurfaceScope,
    ToastAnchor, VideoFit, media_tile_status_label, tipped_mark, type_text, with_tip,
};
use crate::theme::Sem;
use crate::theme::SemTheme;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::slider::{SliderEvent, SliderState, SliderValue};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use semaphore_core::model::{
    LocalShare, ParticipantView, PlayingSoundView, VoiceRoom, VoiceStatus,
};
use semaphore_core::wording::ONLY_SHOW_SHARING;
use semaphore_design::LoungeIcon;
use semaphore_design::lounge::{
    BORDER_HAIRLINE, ICON_MD, RADIUS_CARD, RADIUS_FULL, RADIUS_SM, SPACE_MD, SPACE_SM, SPACE_XS,
    TEXT_META, TEXT_TITLE,
};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

/// `isMobile` on the web.
const NARROW_WIDTH: f32 = 768.;
/// `GRID_TILE_MAX_WIDTH`: a tile needn't grow past what a person needs.
const GRID_TILE_MAX_WIDTH: f32 = 640.;
const STRIP_WIDTH: f32 = 200.;
/// The strip in a narrow window that is wider than tall (480x360): it leaves the large tile room.
const NARROW_STRIP_WIDTH: f32 = 120.;
const PHONE_ROW_HEIGHT: f32 = 120.;
/// `PHONE_COMPACT_TILE_THRESHOLD` and friends: past this many on a phone, tiles stop shrinking.
const PHONE_COMPACT_THRESHOLD: usize = 6;
const COMPACT_TILE_MIN_WIDTH: f32 = 96.;
const COMPACT_TILE_HEIGHT: f32 = 104.;
const COMPACT_AVATAR: f32 = 52.;
const COMPACT_GAP: f32 = 6.;
/// The picture's shape, as the kit's [`MediaTile`] draws it.
const TILE_RATIO: f32 = 16. / 9.;
/// How often the view looks for new frames. Half a vsync, so a frame waits at most that long, and
/// it costs next to nothing when none arrived.
const FRAME_POLL: Duration = Duration::from_millis(8);
const IDLE_POLL: Duration = Duration::from_millis(100);

/// How many shares Spotlight names in rows over the stage before "and N more".
const MAX_OFFERS: usize = 2;
/// The rows over Spotlight are one compact column, never wider than this.
const OFFERS_MAX_WIDTH: f32 = 480.;

/// What Spotlight says about shares it doesn't show.
pub(crate) struct SpotlightOffers<'a> {
    /// The shares to name, at most [`MAX_OFFERS`].
    pub shown: Vec<&'a Tile>,
    /// How many more there are, behind "and N more".
    pub more: usize,
}

/// The shares Spotlight leaves out of sight and the user hasn't opened: someone else's, not
/// watched (so a placeholder), not the one on stage, not dismissed.
pub(crate) fn spotlight_offers<'a>(
    tiles: &'a [Tile],
    main: &str,
    dismissed: &HashSet<String>,
) -> SpotlightOffers<'a> {
    let mut all: Vec<&Tile> = tiles
        .iter()
        .filter(|tile| {
            tile.content == TileContent::Placeholder(StreamKind::Screen)
                && !tile.participant.is_self
                && tile.key != main
                && !dismissed.contains(&tile.key)
        })
        .collect();
    let more = all.len().saturating_sub(MAX_OFFERS);
    all.truncate(MAX_OFFERS);
    SpotlightOffers { shown: all, more }
}

/// What a grid slot gives up of its width, in logical pixels.
const GRID_SLOT_MARGIN: f32 = 0.01;

/// Where a tile is drawn, which decides what a click on it does (the web's `VideoTiles.tsx`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    /// In the grid (or the phone's list, or the solo corner): a click spotlights it.
    Grid,
    /// Large in Sidebar: a click spotlights it.
    Main,
    /// In Sidebar's strip: a click makes it the large one.
    Strip,
    /// Alone in Spotlight: a click goes back to the grid.
    Alone,
    /// Filling the window: clicks do nothing; Esc or the button leave.
    Fill,
}

impl Place {
    fn focused(self) -> bool {
        matches!(self, Place::Main | Place::Alone | Place::Fill)
    }
}

/// Which of your own pictures you hid and that exist to hide: what the toolbar's pills bring back.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Hidden {
    camera: bool,
    screen: bool,
}

/// The volume a screen share's mute button gives back: what it was before the mute, else as sent.
fn unmuted_volume(before: Option<u32>) -> u32 {
    before.filter(|percent| *percent > 0).unwrap_or(100)
}

/// The most a screen share's volume goes to, as the participant menu's slider.
const MAX_SHARE_VOLUME: u32 = 200;
/// A drag this close to 100% lands on it.
const VOLUME_SNAP: u32 = 6;
/// The tile's volume slider, open.
const VOLUME_SLIDER_WIDTH: f32 = 112.;

/// Where the tile's volume slider puts a value: whole percents from 0 to 200, and 100 when near it.
pub(crate) fn snap_volume(value: f32) -> u32 {
    let percent = value.round().clamp(0., MAX_SHARE_VOLUME as f32) as u32;
    if percent.abs_diff(100) <= VOLUME_SNAP {
        100
    } else {
        percent
    }
}

/// The volume control's keys, while its speaker has the focus: arrows step 10%, Home and End go to
/// 0% and 200%, then the slider's snap. `None` for any other key. Pure.
pub(crate) fn key_volume(percent: u32, key: &str) -> Option<u32> {
    let percent = percent.min(MAX_SHARE_VOLUME) as f32;
    let next = match key {
        "left" | "down" => percent - 10.,
        "right" | "up" => percent + 10.,
        "home" => 0.,
        "end" => MAX_SHARE_VOLUME as f32,
        _ => return None,
    };
    Some(snap_volume(next))
}

/// What a screen-share tile's volume control shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct VolumeChrome {
    /// The speaker (mute) button.
    pub button: bool,
    /// The percentage: the pill when it isn't 100%, or beside the open slider.
    pub percent: bool,
    pub slider: bool,
}

/// At 100% the speaker shows only with the tile's other buttons (`hovered`); muted, it always shows;
/// anywhere else the percentage stays. `open`: the pointer (or the focus) is on the control, and it
/// opens to a slider where there's room for one (`can_open`: not in Sidebar's strip). Pure.
pub(crate) fn volume_chrome(
    percent: u32,
    hovered: bool,
    open: bool,
    can_open: bool,
) -> VolumeChrome {
    let slider = open && can_open;
    VolumeChrome {
        button: hovered || open || percent == 0,
        percent: slider || (percent != 100 && percent != 0),
        slider,
    }
}

/// The share's speaker while you're deafened: its name and hover text.
const DEAFENED_VOLUME: &str = "Screen volume unavailable: you're deafened";

/// The volume slider of the screen share whose control is open.
struct VolumeSlider {
    identity: String,
    state: Entity<SliderState>,
    /// The last percent handed to the controller (or the one it was opened at).
    sent: u32,
    /// While dragging: the percent the drag started from, which a drag down to 0 mutes from.
    drag_from: Option<u32>,
    /// The pointer left mid-drag: close once it lets go.
    close_after_drag: bool,
    _events: Subscription,
}

/// What a tile asks the SFU for as "focused" (the top layer whatever its size): only a screen on
/// stage. A pinned camera is judged by its size like any other. Pure.
pub(crate) fn demand_focused(focused: bool, is_screen: bool) -> bool {
    focused && is_screen
}

/// The width of one grid slot (tile and gap) in a room of `width` x `height`: the room's width
/// split over the columns, or what the rows' height allows at 16:9, whichever is smaller, so every
/// tile fits without scrolling; at most `max_width`. Pure.
pub(crate) fn grid_tile_width(
    width: f32,
    height: f32,
    columns: usize,
    count: usize,
    max_width: Option<f32>,
) -> f32 {
    let columns = columns.max(1);
    let rows = count.max(1).div_ceil(columns);
    let fit = (width / columns as f32).min(height / rows as f32 * TILE_RATIO);
    // A hair under, so the columns' sum never passes the row's width in f32 (a fractional width at
    // a 1.25x scale does), which would wrap the last column off the grid.
    let fit = (fit - GRID_SLOT_MARGIN).max(0.);
    max_width.map_or(fit, |max| fit.min(max))
}

/// A thing on a tile that takes the keyboard's focus.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Part {
    /// The tile itself: a press on it (Watch, spotlight, pin).
    Tile,
    /// Stop watching, or Hide on your own.
    Unwatch,
    /// Stop sharing, on your own screen.
    StopShare,
    /// Fill window, and the way out while filling.
    Fill,
    /// A screen share's volume.
    Volume,
}

/// A focus stop that was drawn, or the one that has the focus.
#[derive(Clone)]
struct Drawn {
    key: String,
    part: Part,
    focus: FocusHandle,
}

pub struct VoiceStage {
    model: VoiceStageModel,
    frames: Arc<VideoFrames>,
    controller: Arc<dyn VoiceController>,
    /// The layout, the large tile, the picture filling the window and what of yours is hidden: the
    /// view's own, for the call.
    view: StageView,
    /// The tile under the pointer, whose buttons show.
    hovered: Option<String>,
    /// The Tab stops of the tiles and their buttons, by tile key and part, so the focus follows a
    /// tile from one layout to another. Buttons stay mounted (unseen) while their tile isn't
    /// hovered, and show while the tile or one of them has the focus.
    stops: RefCell<HashMap<(String, Part), FocusHandle>>,
    /// The stops drawn this frame, in Tab order.
    drawn: RefCell<Vec<Drawn>>,
    /// The tile (by key) holding the focus this draw, itself or one of its buttons.
    focused_key: Option<String>,
    /// The stop that had the focus at the last draw, and its tile's place among the tiles: if it
    /// is gone at the next, the focus moves to a neighbour.
    focus_at: Option<(Drawn, usize)>,
    /// A tile to focus at the next draw: what the pressed pill or row brought up.
    focus_next: Option<String>,
    /// Holds the focus when there is no tile left to give it to, so the app's keys still work.
    body_focus: FocusHandle,
    /// Where each tile was drawn, for the participant menu opened from the keyboard.
    tile_bounds: Rc<RefCell<HashMap<String, Bounds<Pixels>>>>,
    /// The phone's list: its scroll, and the stream to bring into view at its next draw (once).
    compact_scroll: ScrollHandle,
    scroll_to: Option<String>,
    /// A screen share's volume before its mute button muted it, by identity.
    muted_from: HashMap<String, u32>,
    /// The screen share (by identity) whose volume control the pointer is on.
    volume_hover: Option<String>,
    /// The one whose control is open this draw: hovered, or holding the focus.
    volume_open: Option<String>,
    volume_slider: Option<VolumeSlider>,
    /// Each volume control's speaker's focus, by identity: a Tab stop even while it isn't drawn,
    /// and its focus opens the control.
    volume_focus: HashMap<String, FocusHandle>,
    /// Volumes the tile sent that core hasn't echoed back yet, by identity, so `set_model` can
    /// tell an echo of ours from a change made elsewhere (the participant menu).
    volume_sent: HashMap<String, Vec<u32>>,
    /// Takes the focus while a picture fills the window, so Esc is its.
    fill_focus: FocusHandle,
    /// While a picture fills the window: what had the focus before (`None` inside: nothing did),
    /// to give it back on leaving, so push to talk and the app's keys work again.
    focus_before: Option<Option<FocusHandle>>,
    soundboard: SoundboardBar,
    /// Shares (by tile key) whose "is sharing" row in Spotlight was dismissed. A key goes when its
    /// share ends, so the next share by the same person is offered again.
    dismissed_offers: HashSet<String>,
    /// Filled while tiles prepaint, read at the end of paint.
    visible: Rc<RefCell<Vec<TileDemand>>>,
    /// What the stage asked core for, given back while it doesn't draw.
    demands: Rc<RefCell<DemandKeeper>>,
    _redraw: Task<()>,
}

impl VoiceStage {
    pub fn new(
        model: VoiceStageModel,
        frames: Arc<VideoFrames>,
        controller: Arc<dyn VoiceController>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        // Frames arrive off-thread and park for the next draw, so all the UI has to do is draw
        // again, and only if something came in. A stage that doesn't draw them (the window hidden,
        // or the stage off screen) gives its pictures back: see `DemandKeeper`.
        let watched = frames.clone();
        let demands: Rc<RefCell<DemandKeeper>> = Rc::default();
        let keeper = demands.clone();
        let give_back = controller.clone();
        let redraw = cx.spawn_in(window, async move |this, cx| {
            loop {
                let poll = match this.read_with(cx, |stage, _| stage.has_video()) {
                    Ok(true) => FRAME_POLL,
                    Ok(false) => IDLE_POLL,
                    Err(_) => return,
                };
                cx.background_executor().timer(poll).await;
                let now = cx.background_executor().now();
                let arrived = watched.take_dirty();
                if arrived && this.update(cx, |_, cx| cx.notify()).is_err() {
                    return;
                }
                match cx.update(|window, _| demands::watch(&keeper, arrived, now, window)) {
                    Err(_) => return,
                    Ok(Some(nothing)) => give_back.set_video_demands(nothing),
                    Ok(None) => {}
                }
            }
        });
        Self {
            model,
            frames,
            controller,
            view: StageView::default(),
            hovered: None,
            stops: RefCell::default(),
            drawn: RefCell::default(),
            focused_key: None,
            focus_at: None,
            focus_next: None,
            body_focus: cx.focus_handle(),
            tile_bounds: Rc::default(),
            compact_scroll: ScrollHandle::new(),
            scroll_to: None,
            muted_from: HashMap::new(),
            volume_hover: None,
            volume_open: None,
            volume_slider: None,
            volume_focus: HashMap::new(),
            volume_sent: HashMap::new(),
            fill_focus: cx.focus_handle(),
            focus_before: None,
            soundboard: SoundboardBar::default(),
            dismissed_offers: HashSet::new(),
            visible: Rc::default(),
            demands,
            _redraw: redraw,
        }
    }

    /// The call as this view was last handed it.
    pub fn model(&self) -> &VoiceStageModel {
        &self.model
    }

    pub fn set_model(&mut self, model: VoiceStageModel, cx: &mut Context<Self>) {
        // Leaving the call forgets the view, as the web's `SetDisconnected`: the next call starts
        // on the grid with nothing hidden. So does a move straight to another room (core's
        // `join_room` goes A to B without a disconnect). A fill cleared here gives its focus back
        // at the next draw.
        let left = model.voice.status == VoiceStatus::Disconnected
            && self.model.voice.status != VoiceStatus::Disconnected;
        if left || model.voice.room != self.model.voice.room {
            self.view = StageView::starting(self.view.prefs);
            self.hovered = None;
            self.scroll_to = None;
            self.muted_from.clear();
            self.volume_hover = None;
            self.volume_slider = None;
            self.volume_focus.clear();
            self.stops.get_mut().clear();
            self.focus_next = None;
            self.volume_sent.clear();
            self.dismissed_offers.clear();
        } else {
            self.forget_stale_unmutes(&model);
            // A share that ended is forgotten: the next one is a new share.
            self.dismissed_offers.retain(|key| {
                model.voice.participants.iter().any(|person| {
                    person.screen_share.is_some()
                        && Watch::new(&person.identity, StreamKind::Screen).tile_key() == *key
                })
            });
        }
        if self.model != model {
            self.model = model;
            cx.notify();
        }
    }

    /// W4: the soundboard's button and popover on the bar (`view: Some` in a channel call).
    pub fn set_soundboard(&mut self, soundboard: SoundboardBar, cx: &mut Context<Self>) {
        if self.soundboard != soundboard {
            self.soundboard = soundboard;
            cx.notify();
        }
    }

    /// Something else (the call surface) asked core for other pictures: ask again for the stage's
    /// the next time it draws, even if they're the same as before.
    pub fn forget_demands(&mut self) {
        self.demands.borrow_mut().forget();
    }

    pub fn frames(&self) -> &Arc<VideoFrames> {
        &self.frames
    }

    /// The layout and the rest of the view's own state, for stories and tests.
    pub fn set_view(&mut self, view: StageView, cx: &mut Context<Self>) {
        self.view = view;
        cx.notify();
    }

    /// What the app remembered from earlier calls (the layout last chosen, who gets a tile), when
    /// the stage starts: the view starts on it. Choices made on the stage go back through
    /// [`VoiceController::remember_call_view`].
    pub fn set_prefs(&mut self, prefs: CallViewPrefs, cx: &mut Context<Self>) {
        self.view = StageView::starting(prefs);
        cx.notify();
    }

    /// The call surface's thumbnail or Watch, or the floating card's Open: that stream, in the
    /// layout last chosen, when the call view shows. A fill it clears gives its focus back at the
    /// next draw.
    pub fn focus_stream(&mut self, watch: &Watch, cx: &mut Context<Self>) {
        let key = watch.tile_key();
        self.view.open(&key);
        self.scroll_to = Some(key);
        cx.notify();
    }

    /// The call surface's "Watching N more": the grid, every watched picture on it.
    pub fn show_all(&mut self, cx: &mut Context<Self>) {
        self.view.show_all();
        cx.notify();
    }

    /// The tile under the pointer, for stories (rig-shot never hovers).
    pub fn set_hovered(&mut self, key: Option<String>, cx: &mut Context<Self>) {
        self.hovered = key;
        cx.notify();
    }

    /// Opens a screen share's volume control as if the pointer were on it, for stories.
    pub fn set_volume_hover(&mut self, identity: Option<String>, cx: &mut Context<Self>) {
        self.volume_hover = identity;
        cx.notify();
    }

    pub fn view(&self) -> &StageView {
        &self.view
    }

    fn update_view(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut StageView)) {
        change(&mut self.view);
        cx.notify();
    }

    /// A layout button: the layout, and the one the next call starts on.
    fn choose_mode(&mut self, mode: StageMode, cx: &mut Context<Self>) {
        self.view.choose_mode(mode);
        self.controller.remember_call_view(self.view.prefs);
        cx.notify();
    }

    /// The "only show people sharing" switch.
    fn toggle_filter(&mut self, cx: &mut Context<Self>) {
        self.view.prefs.tiles = match self.view.prefs.tiles {
            TileFilter::Everyone => TileFilter::Sharing,
            TileFilter::Sharing => TileFilter::Everyone,
        };
        self.controller.remember_call_view(self.view.prefs);
        cx.notify();
    }

    /// A press on a tile, where it is drawn: Watch on a placeholder, otherwise the
    /// web's spotlight or pin.
    fn press(&mut self, tile: &Tile, place: Place, cx: &mut Context<Self>) {
        if !tile.is_shown() {
            // Only someone else's stream is a placeholder: yours, hidden, has no tile at all.
            if let Some(watch) = tile.watch() {
                self.controller.set_watching(watch, true);
                // Watched from the strip: it goes large (`handleWatchAndPin`).
                if place == Place::Strip {
                    self.view.pin(&tile.key);
                }
            }
            cx.notify();
            return;
        }
        match place {
            Place::Grid | Place::Main | Place::Alone => self.view.toggle_spotlight(&tile.key),
            Place::Strip => self.view.toggle_pin(&tile.key),
            Place::Fill => return,
        }
        cx.notify();
    }

    /// A tile's focus stop, made on first use and kept while the tile is there, and noted as drawn.
    fn stop(&self, key: &str, part: Part, cx: &App) -> FocusHandle {
        let focus = self
            .stops
            .borrow_mut()
            .entry((key.to_owned(), part))
            .or_insert_with(|| cx.focus_handle().tab_stop(true))
            .clone();
        self.drawn.borrow_mut().push(Drawn {
            key: key.to_owned(),
            part,
            focus: focus.clone(),
        });
        focus
    }

    /// Keeps the keyboard's place: a focused tile or button that wasn't drawn this time gives the
    /// focus to its tile, else to the tile now where its tile was, else to the view itself (so
    /// push to talk and the app's keys go on working). `focused`: what had the focus at this draw.
    fn keep_focus(
        &mut self,
        focused: Option<FocusHandle>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let drawn = self.drawn.borrow().clone();
        let tiles: Vec<&Drawn> = drawn
            .iter()
            .filter(|stop| stop.part == Part::Tile)
            .collect();
        let place = |key: &str| tiles.iter().position(|tile| tile.key == key);
        let on = |stop: &Drawn| Some((stop.clone(), place(&stop.key).unwrap_or(0)));
        let move_to = |target: FocusHandle, window: &mut Window, cx: &mut Context<Self>| {
            cx.defer_in(window, move |_, window, cx| window.focus(&target, cx));
        };
        if let Some(key) = self.focus_next.take()
            && let Some(at) = place(&key)
        {
            self.focus_at = on(tiles[at]);
            move_to(tiles[at].focus.clone(), window, cx);
        } else if let Some(now) = drawn
            .iter()
            .find(|stop| Some(&stop.focus) == focused.as_ref())
        {
            self.focus_at = on(now);
        } else if let Some((was, at)) = &self.focus_at
            && Some(&was.focus) == focused.as_ref()
        {
            let target = place(&was.key)
                .map(|same| tiles[same])
                .or_else(|| tiles.get((*at).min(tiles.len().saturating_sub(1))).copied());
            let handle = target.map_or_else(|| self.body_focus.clone(), |stop| stop.focus.clone());
            self.focus_at = target.and_then(on);
            move_to(handle, window, cx);
        } else if !self.fill_focus.contains_focused(window, cx) {
            // Filling the window keeps the place, for the way back.
            self.focus_at = None;
        }
    }

    fn enter_fill(&mut self, key: String, window: &mut Window, cx: &mut Context<Self>) {
        self.view.fill = Some(key);
        if self.focus_before.is_none() {
            self.focus_before = Some(window.focused(cx));
        }
        window.focus(&self.fill_focus, cx);
        cx.notify();
    }

    fn leave_fill(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.view.fill = None;
        self.give_focus_back(window, cx);
        cx.notify();
    }

    /// The focus the fill took goes back where it was (as `close_viewer` gives the root its own),
    /// unless something else took it meanwhile.
    fn give_focus_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(before) = self.focus_before.take() else {
            return;
        };
        // Its own exit button may have it by now: anything inside the layer counts.
        if self.fill_focus.contains_focused(window, cx) {
            match before {
                Some(handle) => window.focus(&handle, cx),
                None => window.blur(cx),
            }
        }
    }

    /// A volume changed somewhere other than this tile (the participant menu): the volume its
    /// speaker would bring back is no longer the one before the mute, so it goes. An echo of what
    /// the tile sent itself is only crossed off.
    fn forget_stale_unmutes(&mut self, model: &VoiceStageModel) {
        for participant in &model.voice.participants {
            let identity = &participant.identity;
            let percent = participant.screen_share_volume_percent;
            let before = self
                .model
                .voice
                .participants
                .iter()
                .find(|p| &p.identity == identity)
                .map(|p| p.screen_share_volume_percent);
            if before == Some(percent) {
                continue;
            }
            let sent = self.volume_sent.entry(identity.clone()).or_default();
            if let Some(at) = sent.iter().position(|v| *v == percent) {
                sent.drain(..=at);
            } else if percent > 0 {
                self.muted_from.remove(identity);
            }
        }
    }

    /// Hands a screen share's volume to the controller, noting it as the tile's own.
    fn send_volume(&mut self, identity: &str, percent: u32) {
        let sent = self.volume_sent.entry(identity.to_owned()).or_default();
        sent.push(percent);
        if sent.len() > 32 {
            sent.remove(0);
        }
        self.controller
            .set_screen_share_volume(identity.to_owned(), percent);
    }

    /// The screen-share tile's speaker: mute, or back to the volume before.
    pub(super) fn toggle_share_audio(&mut self, identity: &str, percent: u32) {
        if percent > 0 {
            self.muted_from.insert(identity.to_owned(), percent);
            self.send_volume(identity, 0);
        } else {
            let back = unmuted_volume(self.muted_from.remove(identity));
            self.send_volume(identity, back);
        }
    }

    /// An arrow, Home or End on the speaker: the new volume, through the slider's snap, and a step
    /// down to 0 mutes from the volume before, as a drag does.
    fn key_step(
        &mut self,
        identity: &str,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(before) = self
            .model
            .voice
            .participants
            .iter()
            .find(|p| p.identity == identity)
            .map(|p| p.screen_share_volume_percent)
        else {
            return false;
        };
        if self.model.voice.deafened {
            return false;
        }
        let Some(next) = key_volume(before, key) else {
            return false;
        };
        if next != before {
            if next == 0 {
                self.muted_from.insert(identity.to_owned(), before);
            } else {
                self.muted_from.remove(identity);
            }
            self.send_volume(identity, next);
            if let Some(slider) = self
                .volume_slider
                .as_mut()
                .filter(|slider| slider.identity == identity)
            {
                slider.sent = next;
                slider
                    .state
                    .update(cx, |state, cx| state.set_value(next as f32, window, cx));
            }
            cx.notify();
        }
        true
    }

    /// The control to open this draw, and its slider ready: the one under the pointer, else one
    /// holding the focus. A slider follows the volume set elsewhere (the participant menu), except
    /// mid-drag.
    /// `live`: the screen shares with a volume control drawn now. A control whose tile went (the
    /// share stopped, it was unwatched) under the pointer or mid-drag forgets both, so it doesn't
    /// open by itself when the tile comes back.
    fn open_volume(&mut self, live: &[String], window: &mut Window, cx: &mut Context<Self>) {
        if self
            .volume_hover
            .as_ref()
            .is_some_and(|identity| !live.contains(identity))
        {
            self.volume_hover = None;
        }
        if self
            .volume_slider
            .as_ref()
            .is_some_and(|slider| !live.contains(&slider.identity))
        {
            self.volume_slider = None;
        }
        let focused = self
            .volume_focus
            .iter()
            .find(|(_, focus)| focus.contains_focused(window, cx))
            .map(|(identity, _)| identity.clone());
        let dragging = self
            .volume_slider
            .as_ref()
            .filter(|slider| slider.drag_from.is_some())
            .map(|slider| slider.identity.clone());
        self.volume_open = dragging.or_else(|| self.volume_hover.clone()).or(focused);
        // Deafened, the speaker stays a Tab stop but never opens.
        if self.model.voice.deafened {
            self.volume_open = None;
        }
        let Some(identity) = self.volume_open.clone() else {
            self.volume_slider = None;
            return;
        };
        let Some(percent) = self
            .model
            .voice
            .participants
            .iter()
            .find(|p| p.identity == identity)
            .map(|p| p.screen_share_volume_percent.min(MAX_SHARE_VOLUME))
        else {
            self.volume_open = None;
            self.volume_slider = None;
            return;
        };
        if let Some(slider) = &self.volume_slider
            && slider.identity == identity
            && (slider.drag_from.is_some() || slider.sent == percent)
        {
            return;
        }
        let state = cx.new(|_| {
            SliderState::new()
                .min(0.)
                .max(MAX_SHARE_VOLUME as f32)
                .step(1.)
                .default_value(percent as f32)
        });
        let events = cx.subscribe_in(
            &state,
            window,
            |stage: &mut Self, state, event, window, cx| stage.slid(state, event, window, cx),
        );
        self.volume_slider = Some(VolumeSlider {
            identity,
            state,
            sent: percent,
            drag_from: None,
            close_after_drag: false,
            _events: events,
        });
    }

    /// The open slider moved, or let go: snap near 100%, hand the volume on (the same call as the
    /// mute button, kept like the participant menu's slider), and a drag down to 0 mutes from where
    /// it began, so the speaker brings that back (as the web's control).
    fn slid(
        &mut self,
        state: &Entity<SliderState>,
        event: &SliderEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (value, released) = match *event {
            SliderEvent::Change(SliderValue::Single(value)) => (value, false),
            SliderEvent::Release(SliderValue::Single(value)) => (value, true),
            _ => return,
        };
        let Some(slider) = self.volume_slider.as_mut() else {
            return;
        };
        let percent = snap_volume(value);
        if (value - percent as f32).abs() >= 0.5 {
            state.update(cx, |state, cx| state.set_value(percent as f32, window, cx));
        }
        let identity = slider.identity.clone();
        let from = *slider.drag_from.get_or_insert(slider.sent);
        let changed = percent != slider.sent;
        slider.sent = percent;
        if released {
            slider.drag_from = None;
            if slider.close_after_drag {
                slider.close_after_drag = false;
                if self.volume_hover.as_ref() == Some(&identity) {
                    self.volume_hover = None;
                }
            }
        }
        if changed {
            self.send_volume(&identity, percent);
        }
        if percent > 0 {
            self.muted_from.remove(&identity);
        } else if released && from > 0 {
            self.muted_from.insert(identity, from);
        }
        cx.notify();
    }

    /// The open slider, for tests that drive it.
    #[cfg(test)]
    pub(super) fn volume_slider_state(&self) -> Option<Entity<SliderState>> {
        self.volume_slider
            .as_ref()
            .map(|slider| slider.state.clone())
    }

    /// The tile whose buttons show, for tests.
    #[cfg(test)]
    pub(super) fn hovered(&self) -> Option<&str> {
        self.hovered.as_deref()
    }

    /// Your own screen's Hide, for tests.
    #[cfg(test)]
    pub(super) fn own_hide_focus(&self) -> FocusHandle {
        let key = self
            .model
            .voice
            .participants
            .iter()
            .find(|p| p.is_self)
            .map(|p| format!("{}-screen", p.identity))
            .unwrap_or_default();
        self.stops.borrow()[&(key, Part::Unwatch)].clone()
    }

    /// The phone's list's scroll, for tests.
    #[cfg(test)]
    pub(super) fn compact_scroll(&self) -> ScrollHandle {
        self.compact_scroll.clone()
    }

    /// What of the stage has the focus, as "tile-key Part" ("body" for the view itself), for tests.
    #[cfg(test)]
    pub(super) fn focused_stop(&self, window: &Window, cx: &App) -> Option<String> {
        let focused = window.focused(cx)?;
        if focused == self.body_focus {
            return Some("body".into());
        }
        self.drawn
            .borrow()
            .iter()
            .find(|stop| stop.focus == focused)
            .map(|stop| format!("{} {:?}", stop.key, stop.part))
    }

    /// A screen share's speaker's focus, for tests.
    #[cfg(test)]
    pub(super) fn volume_focus_of(&self, identity: &str) -> Option<FocusHandle> {
        self.volume_focus.get(identity).cloned()
    }

    fn has_video(&self) -> bool {
        self.model
            .voice
            .participants
            .iter()
            .any(|p| p.camera.is_some() || p.screen_share.is_some())
    }

    fn quality_of(&self, tile: &Tile) -> QualityLevel {
        if tile.participant.is_self {
            self.model.local_quality
        } else {
            self.model
                .quality
                .get(&tile.participant.identity)
                .copied()
                .unwrap_or_default()
        }
    }

    /// One rounded kit tile: the name pill, the marks and the speaking ring are the kit's. The
    /// wrapper keeps the click that focuses it and the right-click menu, and the rig's tile id.
    fn tile(
        &self,
        tile: &Tile,
        place: Place,
        narrow: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let focused = place.focused();
        let placeholder = !tile.is_shown();
        let speaking = tile_speaks(tile);
        // Only a screen on stage wants the top layer: a pinned camera is still a camera.
        let demand_focused = demand_focused(focused, tile.is_screen());
        let sem = cx.sem().clone();
        let key = tile.key.clone();
        let kind = match tile.content {
            TileContent::Avatar => MediaKind::Avatar,
            TileContent::Camera(_) | TileContent::Placeholder(StreamKind::Camera) => {
                MediaKind::Camera
            }
            TileContent::Screen(_) | TileContent::Placeholder(StreamKind::Screen) => {
                MediaKind::Screen
            }
        };
        let mut media = MediaTile::new(
            SharedString::from(format!("tile-{key}-media")),
            tile_label(tile),
            kind,
        )
        .speaking(speaking)
        .avatar_file(tile.participant.user.avatar_file_id.as_deref())
        .status(tile_marks(tile));
        if placeholder {
            // Only someone else's stream is a placeholder: yours, hidden, has no tile at all.
            media = media.watch(display_name(&tile.participant).to_owned(), "Click to watch");
        }
        // A press is the tile's, by pointer or keyboard, except while it fills the window.
        let focus = (place != Place::Fill).then(|| self.stop(&tile.key, Part::Tile, cx));
        if let Some(focus) = &focus {
            let pressed = tile.clone();
            let stage = cx.entity().downgrade();
            media = media.track_focus(focus).on_press(move |_, cx| {
                stage
                    .update(cx, |stage, cx| stage.press(&pressed, place, cx))
                    .ok();
            });
        }
        if let Some(sound) = tile_sound(tile, &self.model.voice.sounds_playing) {
            media = media.sound(sound.emoji.as_deref(), &sound.name);
        }
        if let Some(sid) = tile.track_sid() {
            let sid = sid.to_owned();
            let frames = self.frames.clone();
            let visible = self.visible.clone();
            if focused {
                // The tile on stage has the room: show the whole picture, not a crop.
                media = media.fit(VideoFit::Contain);
            }
            media = media.video(move |slot| {
                let demand_sid = sid.clone();
                let paint_sid = sid.clone();
                let frames = frames.clone();
                let visible = visible.clone();
                canvas(
                    move |bounds, window, _| {
                        let on_screen = window.content_mask().bounds.intersect(&bounds);
                        if f32::from(on_screen.size.width) > 0.0
                            && f32::from(on_screen.size.height) > 0.0
                        {
                            let scale = window.scale_factor();
                            visible.borrow_mut().push(TileDemand {
                                track_sid: demand_sid,
                                width_px: (f32::from(bounds.size.width) * scale) as u32,
                                height_px: (f32::from(bounds.size.height) * scale) as u32,
                                focused: demand_focused,
                            });
                        }
                    },
                    move |bounds, _, window, cx| {
                        let fit = match slot.fit {
                            VideoFit::Contain => Fit::Contain,
                            VideoFit::Cover => Fit::Cover {
                                corners: slot.corners,
                            },
                        };
                        frames.paint(&paint_sid, bounds, slot.radius, fit, window, cx);
                    },
                )
                .absolute()
                .size_full()
                .into_any_element()
            });
        }
        let quality = self.quality_of(tile);
        let controller = self.controller.clone();
        let identity = tile.participant.identity.clone();
        let pressed = tile.clone();
        let hover_key = key.clone();
        let buttons = self.tile_buttons(tile, place, cx);
        let wraps = place == Place::Strip && narrow;
        let volume = self.volume_control(tile, place, narrow, cx);
        let trouble = quality.is_trouble().then(|| {
            tipped_mark(
                SharedString::from(format!("tile-{key}-quality")),
                quality_bars(quality, &sem),
                quality_title(quality),
            )
            .test_support()
            .p(px(SPACE_XS))
            .rounded(px(RADIUS_SM))
            .bg(sem.role.surface)
        });
        // Unseen buttons sit outside the picture's row, taking no room in it, so nothing beside
        // them moves; they are still Tab stops.
        let (buttons, unseen) = match buttons {
            Some((row, true)) => (Some(row), None),
            Some((row, false)) => (None, Some(row)),
            None => (None, None),
        };
        // In the narrow strip the marks and buttons wrap inside the tile instead of running
        // past it.
        let controls = [
            trouble.map(IntoElement::into_any_element),
            buttons.map(IntoElement::into_any_element),
        ];
        media = media.controls(controls.into_iter().flatten(), wraps);
        let menu = self.controller.clone();
        let menu_identity = tile.participant.identity.clone();
        let menu_key = key.clone();
        let bounds = self.tile_bounds.clone();
        let measured = self.tile_bounds.clone();
        let measured_key = key.clone();
        let card = div()
            .id(SharedString::from(format!("tile-{key}")))
            .test_support()
            .relative()
            .size_full()
            .min_w_0()
            .min_h_0()
            .flex()
            .items_center()
            .justify_center()
            .cursor(if place == Place::Fill {
                CursorStyle::Arrow
            } else {
                CursorStyle::PointingHand
            })
            .on_click(cx.listener(move |this, _, _, cx| this.press(&pressed, place, cx)))
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                let now = hovered.then(|| hover_key.clone());
                if *hovered || this.hovered.as_ref() == Some(&hover_key) {
                    this.hovered = now;
                    cx.notify();
                }
            }))
            .on_mouse_down(MouseButton::Right, move |event, _, cx| {
                cx.stop_propagation();
                controller.open_participant_menu(identity.clone(), event.position);
            })
            // The menu key or Shift+F10 on the focused tile: the participant menu, at its foot.
            .on_key_down(move |event, window, cx| {
                let asks = event.keystroke.key == "menu"
                    || (event.keystroke.key == "f10" && event.keystroke.modifiers.shift);
                if asks && focus.as_ref().is_some_and(|focus| focus.is_focused(window)) {
                    cx.stop_propagation();
                    if let Some(at) = bounds.borrow().get(&menu_key) {
                        menu.open_participant_menu(menu_identity.clone(), at.bottom_left());
                    }
                }
            })
            .child(media)
            .child(
                canvas(
                    move |at, _, _| {
                        measured.borrow_mut().insert(measured_key, at);
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .size_full(),
            );
        card.children(unseen.map(|row| {
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_0()
                .overflow_hidden()
                .opacity(0.)
                .child(row)
        }))
        .children(volume.map(|volume| {
            div()
                .absolute()
                .bottom(px(SPACE_SM))
                .right(px(SPACE_SM))
                .child(volume)
        }))
    }

    /// A remote screen share's sound, at the tile's bottom-right: the speaker mutes it or brings
    /// back the volume before; the pointer (or the focus) on it opens a 0 to 200% slider with a
    /// mark at 100%. See [`volume_chrome`] for what shows when.
    fn volume_control(
        &self,
        tile: &Tile,
        place: Place,
        narrow: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let participant = &tile.participant;
        if !tile.is_screen() || participant.is_self || !participant.screen_share_audio {
            return None;
        }
        // The narrow strip's tile is too small for it beside Fill window: it stays on the large
        // tile and in the right-click menu.
        if place == Place::Strip && narrow {
            return None;
        }
        let identity = participant.identity.clone();
        let percent = participant.screen_share_volume_percent;
        // Like the tile's other buttons, the speaker shows while the tile has the focus.
        let hovered = matches!(place, Place::Alone | Place::Fill)
            || self.hovered.as_deref() == Some(tile.key.as_str())
            || self.focused_key.as_deref() == Some(tile.key.as_str());
        // Deafened, nothing is heard: the control says why and changes nothing, as on the web.
        let deafened = self.model.voice.deafened;
        let open = !deafened && self.volume_open.as_deref() == Some(identity.as_str());
        let chrome = volume_chrome(percent, hovered, open, place != Place::Strip);
        // Always there, so the speaker is a Tab stop; drawn only when `chrome` says so.
        let drawn = chrome.button || chrome.percent;
        let sem = cx.sem().clone();
        let key = &tile.key;
        let name = display_name(participant).to_owned();
        let hover_identity = identity.clone();
        let key_identity = identity.clone();
        let mut control = div()
            .id(SharedString::from(format!("tile-{key}-volume-control")))
            .test_support()
            .flex()
            .items_center()
            .gap(px(SPACE_XS))
            .p(px(SPACE_XS))
            .rounded(px(RADIUS_SM))
            .when(drawn, |control| control.bg(sem.role.surface))
            .cursor(CursorStyle::Arrow)
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                if this.key_step(&key_identity, &event.keystroke.key, window, cx) {
                    cx.stop_propagation();
                }
            }))
            // Its presses are its own, not the tile's (which would spotlight it).
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(|_, _, cx| cx.stop_propagation())
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                if *hovered {
                    this.volume_hover = Some(hover_identity.clone());
                    if let Some(slider) = &mut this.volume_slider {
                        slider.close_after_drag = false;
                    }
                } else if this.volume_hover.as_ref() == Some(&hover_identity) {
                    match &mut this.volume_slider {
                        Some(slider) if slider.drag_from.is_some() => {
                            slider.close_after_drag = true
                        }
                        _ => this.volume_hover = None,
                    }
                }
                cx.notify();
            }));
        let slider = self
            .volume_slider
            .as_ref()
            .filter(|slider| chrome.slider && slider.identity == identity);
        if let Some(slider) = slider {
            control = control.child(
                div().w(px(VOLUME_SLIDER_WIDTH)).px(px(SPACE_XS)).child(
                    Slider::new(&slider.state, format!("Screen share volume for {name}"))
                        .label_hidden()
                        .tick(0.5),
                ),
            );
        }
        if chrome.percent {
            control = control.child(
                div()
                    .id(SharedString::from(format!("tile-{key}-volume-percent")))
                    .test_support()
                    .px(px(SPACE_XS))
                    .child(type_text(TEXT_META, format!("{percent}%")).text_color(sem.role.text)),
            );
        }
        // Its name carries the value, for a screen reader: arrows, Home and End change it.
        let (label, icon, variant) = if deafened {
            (
                DEAFENED_VOLUME.to_owned(),
                LoungeIcon::VolumeX,
                IconButtonVariant::Soft,
            )
        } else if percent == 0 {
            (
                "Screen volume, muted. Unmute".to_owned(),
                LoungeIcon::VolumeX,
                IconButtonVariant::Danger,
            )
        } else {
            (
                format!("Screen volume, {percent}%. Mute"),
                LoungeIcon::Volume2,
                IconButtonVariant::Soft,
            )
        };
        let stage = cx.entity().downgrade();
        let mut speaker = IconButton::new(
            SharedString::from(format!("tile-{key}-volume")),
            icon,
            label,
        )
        .small()
        .variant(variant)
        .unavailable(deafened)
        .on_click(move |_, _, cx| {
            cx.stop_propagation();
            stage
                .update(cx, |stage, cx| {
                    stage.toggle_share_audio(&identity, percent);
                    cx.notify();
                })
                .ok();
        });
        if let Some(focus) = self.volume_focus.get(&participant.identity) {
            speaker = speaker.track_focus(focus);
            self.drawn.borrow_mut().push(Drawn {
                key: key.clone(),
                part: Part::Volume,
                focus: focus.clone(),
            });
        }
        let holder = div()
            .id(SharedString::from(format!("tile-{key}-volume-holder")))
            .when(!chrome.button, |hidden| hidden.opacity(0.))
            .child(speaker)
            // Opacity can't be read back, so tests look for this.
            .when(chrome.button, |holder| {
                holder.child(
                    div()
                        .id(SharedString::from(format!("tile-{key}-volume-shown")))
                        .test_support()
                        .absolute(),
                )
            });
        // Deafened, the button's label (so its tooltip) is the reason.
        control = control.child(holder);
        Some(control.into_any_element())
    }

    /// The buttons on a shown stream's tile: Stop watching (Hide, on your own) and Fill (or its
    /// way out). Always mounted, so Tab reaches them; seen while the pointer is over the tile, while
    /// it is alone, or while it or one of them has the focus (the web's `isHovered ||
    /// isSpotlighted`). A screen share's speaker is its own control, at the other corner.
    fn tile_buttons(
        &self,
        tile: &Tile,
        place: Place,
        cx: &mut Context<Self>,
    ) -> Option<(Div, bool)> {
        if !tile.is_shown() {
            return None;
        }
        let own_screen = place != Place::Fill && tile.participant.is_self && tile.is_screen();
        let seen = self.focused_key.as_deref() == Some(tile.key.as_str())
            || matches!(place, Place::Alone | Place::Fill)
            || self.hovered.as_deref() == Some(tile.key.as_str());
        let stream = tile.stream()?;
        let key = tile.key.clone();
        let entity = cx.entity().downgrade();
        let mut row = div().flex().items_center().gap(px(SPACE_XS));
        let ghost = |id: String, icon: LoungeIcon, label: &str| {
            IconButton::new(SharedString::from(id), icon, label.to_owned())
                .small()
                .variant(IconButtonVariant::Soft)
        };
        if place != Place::Fill {
            let (label, icon) = if tile.participant.is_self {
                ("Hide", LoungeIcon::EyeOff)
            } else {
                ("Stop watching", LoungeIcon::EyeOff)
            };
            let watch = tile.watch();
            let is_self = tile.participant.is_self;
            let controller = self.controller.clone();
            let stage = entity.clone();
            let mut hide = ghost(format!("tile-{key}-unwatch"), icon, label);
            hide = hide.track_focus(&self.stop(&tile.key, Part::Unwatch, cx));
            row = row.child(hide.on_click(move |_, _, cx| {
                cx.stop_propagation();
                if is_self {
                    stage
                        .update(cx, |stage, cx| {
                            stage.update_view(cx, |view| match stream {
                                StreamKind::Camera => view.hide_camera = true,
                                StreamKind::Screen => view.hide_screen = true,
                            })
                        })
                        .ok();
                } else if let Some(watch) = watch.clone() {
                    controller.set_watching(watch, false);
                }
            }));
        }
        if own_screen {
            let controller = self.controller.clone();
            row = row.child(
                IconButton::new("voice-stop-share", LoungeIcon::ScreenShare, "Stop sharing")
                    .small()
                    .variant(IconButtonVariant::Danger)
                    .track_focus(&self.stop(&tile.key, Part::StopShare, cx))
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        controller.toggle_screen_share();
                    }),
            );
        }
        let (label, icon, id) = if place == Place::Fill {
            (
                "Exit full window",
                LoungeIcon::X,
                "voice-fill-exit".to_owned(),
            )
        } else {
            (
                "Fill window",
                LoungeIcon::Maximize,
                format!("tile-{key}-fill"),
            )
        };
        let stage = entity;
        let fill = ghost(id, icon, label).track_focus(&self.stop(&tile.key, Part::Fill, cx));
        row = row.child(fill.on_click(move |_, window, cx| {
            cx.stop_propagation();
            let key = key.clone();
            stage
                .update(cx, |stage, cx| {
                    if place == Place::Fill {
                        stage.leave_fill(window, cx);
                    } else {
                        stage.enter_fill(key, window, cx);
                    }
                })
                .ok();
        }));
        Some((row, seen))
    }

    fn grid(
        &self,
        tiles: &[Tile],
        narrow: bool,
        portrait: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let columns = grid_columns(tiles.len(), narrow, portrait);
        let capped = !narrow && !tiles.iter().any(Tile::is_screen);
        let count = tiles.len();
        let max_width = capped.then_some(GRID_TILE_MAX_WIDTH);
        let cards: Vec<AnyElement> = tiles
            .iter()
            .map(|tile| self.tile(tile, Place::Grid, narrow, cx).into_any_element())
            .collect();
        // The web's grid is a size container too: every tile takes the biggest 16:9 slot that fits
        // the room, so a short, wide stage shrinks its tiles instead of scrolling.
        container_query(move |room, _, _| {
            // Room for the speaking ring at the grid's edge.
            let width = grid_tile_width(
                f32::from(room.width) - 2. * SPACE_XS,
                f32::from(room.height) - 2. * SPACE_XS,
                columns,
                count,
                max_width,
            );
            let mut grid = div()
                .id("voice-grid")
                .size_full()
                .overflow_hidden()
                .flex()
                .flex_wrap()
                .justify_center()
                .content_center()
                .p(px(SPACE_XS));
            for card in cards {
                grid = grid.child(
                    div()
                        .w(px(width))
                        .h(px(width / TILE_RATIO))
                        .flex_shrink_0()
                        .p(px(SPACE_XS))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(card),
                );
            }
            grid
        })
    }

    /// Phone, big call: a scrolling list that doesn't squeeze anyone. Voice-only people get a small
    /// avatar; video spans the row, because a thumbnail of a face on a phone is worth nobody's data.
    fn compact_grid(
        &self,
        tiles: &[Tile],
        width: f32,
        scroll_to: Option<String>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let columns =
            (((width + COMPACT_GAP) / (COMPACT_TILE_MIN_WIDTH + COMPACT_GAP)) as usize).max(1);
        let sem = cx.sem().clone();
        let mut grid = div()
            .id("voice-compact")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.compact_scroll)
            .flex()
            .flex_wrap()
            .content_start();
        // Once, at this draw: a stream opened from outside may sit below the fold, where no
        // picture is asked for. Later scrolling is the user's.
        if let Some(at) = scroll_to.and_then(|key| tiles.iter().position(|tile| tile.key == key)) {
            self.compact_scroll.scroll_to_item(at);
        }
        for tile in tiles {
            // A stream, watched or not, spans the row: an unwatched one is its Watch tile.
            grid = grid.child(if tile.stream().is_some() {
                div()
                    .w_full()
                    .aspect_ratio(TILE_RATIO)
                    .flex_shrink_0()
                    .p(px(COMPACT_GAP / 2.))
                    .child(self.tile(tile, Place::Grid, true, cx))
                    .into_any_element()
            } else {
                div()
                    .w(relative(1. / columns as f32))
                    .h(px(COMPACT_TILE_HEIGHT + COMPACT_GAP))
                    .flex_shrink_0()
                    .p(px(COMPACT_GAP / 2.))
                    .child(compact_avatar(tile, &sem))
                    .into_any_element()
            });
        }
        grid
    }

    fn sidebar(
        &self,
        tiles: &[Tile],
        main: &str,
        narrow: bool,
        portrait: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let (focused, others): (Vec<&Tile>, Vec<&Tile>) =
            tiles.iter().partition(|tile| tile.key == main);
        let stacked = narrow && portrait;
        let mut strip = div().id("voice-strip").test_support().overflow_y_scroll();
        strip = if stacked {
            // Only a row gap: two half-width slots plus a column gap wouldn't fit on one line.
            strip
                .flex()
                .flex_row()
                .flex_wrap()
                .content_start()
                .flex_1()
                .min_h_0()
                .w_full()
                .gap_y(px(SPACE_SM))
                .px(px(SPACE_XS))
        } else {
            strip
                .flex()
                .flex_col()
                .flex_shrink_0()
                .gap(px(SPACE_SM))
                .w(px(if narrow {
                    NARROW_STRIP_WIDTH
                } else {
                    STRIP_WIDTH
                }))
                .h_full()
                .px(px(SPACE_XS))
        };
        for tile in &others {
            let picture = self.tile(tile, Place::Strip, narrow, cx);
            strip = strip.child(if stacked {
                // Two columns, with the gap shared between them. The tile is exactly its picture,
                // as large as the slot's width and height allow, so its marks and buttons sit on
                // the picture and it never overflows the slot, however wide the window.
                div()
                    .w(relative(0.5))
                    .h(px(PHONE_ROW_HEIGHT))
                    .flex_shrink_0()
                    .child(biggest_box(Some(picture.into_any_element())))
            } else {
                div()
                    .w_full()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(picture)
            });
        }
        let main_tile = focused
            .first()
            .map(|tile| self.tile(tile, Place::Main, narrow, cx).into_any_element());
        let main = biggest_box(main_tile);
        let mut stage = div()
            .size_full()
            .flex()
            .gap(px(SPACE_SM))
            .overflow_hidden()
            .p(px(SPACE_XS));
        if stacked {
            stage = stage.flex_col();
        }
        let main_box = if stacked {
            // The share's own shape, so the strip gets the rest instead of leaving a gap under
            // the picture.
            div().w_full().aspect_ratio(TILE_RATIO).flex_shrink_0()
        } else {
            div().flex_1().min_w_0().h_full()
        };
        stage = stage.child(main_box.child(main));
        if !others.is_empty() {
            stage = stage.child(strip);
        }
        stage
    }

    /// One tile alone, as large as the room allows.
    fn spotlight(
        &self,
        tile: Option<&Tile>,
        narrow: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let tile = tile.map(|tile| self.tile(tile, Place::Alone, narrow, cx).into_any_element());
        div()
            .id("voice-spotlight")
            .size_full()
            .p(px(SPACE_XS))
            .child(biggest_box(tile))
    }

    /// Spotlight shows one tile, so a share that starts out of sight would go unseen: a compact
    /// row over the top of the stage says so, with Watch (the share, alone) and Dismiss. At most
    /// [`MAX_OFFERS`] of them, then "and N more", which opens the grid.
    fn spotlight_offers(
        &self,
        tiles: &[Tile],
        main: &str,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let offers = spotlight_offers(tiles, main, &self.dismissed_offers);
        if offers.shown.is_empty() {
            return None;
        }
        let stage = cx.entity().downgrade();
        let mut card = Card::new("voice-spotlight-offers").padding(Padding::None);
        for tile in &offers.shown {
            let name = display_name(&tile.participant).to_owned();
            let (watch_key, dismiss_key) = (tile.key.clone(), tile.key.clone());
            let Some(watch) = tile.watch() else { continue };
            let (watch_stage, dismiss_stage) = (stage.clone(), stage.clone());
            let main_key = main.to_owned();
            card = card.child(
                OfferRow::new(
                    SharedString::from(format!("voice-offer-{}", tile.key)),
                    format!("{name} is sharing their screen"),
                    LoungeIcon::ScreenShare,
                    SharedString::from(format!("voice-offer-watch-{}", tile.key)),
                    format!("Watch {name}'s screen"),
                    move |window, cx| {
                        let keyboard = window.last_input_was_keyboard();
                        watch_stage
                            .update(cx, |stage, cx| {
                                stage.focus_next = keyboard.then(|| watch_key.clone());
                                stage.watch_in_spotlight(watch.clone(), &watch_key, cx)
                            })
                            .ok();
                    },
                )
                .size(RowSize::Sm)
                .dismiss(
                    SharedString::from(format!("voice-offer-dismiss-{}", tile.key)),
                    format!("Dismiss {name}'s screen share"),
                    move |window, cx| {
                        let keyboard = window.last_input_was_keyboard();
                        dismiss_stage
                            .update(cx, |stage, cx| {
                                // The row goes: the keyboard goes to the tile on stage.
                                stage.focus_next = keyboard.then(|| main_key.clone());
                                stage.dismissed_offers.insert(dismiss_key.clone());
                                cx.notify();
                            })
                            .ok();
                    },
                ),
            );
        }
        if offers.more > 0 {
            let (row_stage, button_stage) = (stage.clone(), stage);
            let first = offers.shown.first().map(|tile| tile.key.clone());
            let show_all = move |stage: &mut Self, keyboard: bool, cx: &mut Context<Self>| {
                stage.focus_next = first.clone().filter(|_| keyboard);
                stage.view.show_all();
                cx.notify();
            };
            let row_all = show_all.clone();
            card = card.child(
                ListRow::new("voice-offers-more", format!("and {} more", offers.more))
                    .size(RowSize::Sm)
                    .label(format!("{} more shares, show them all", offers.more))
                    .on_click(move |window, cx| {
                        let keyboard = window.last_input_was_keyboard();
                        row_stage
                            .update(cx, |stage, cx| row_all(stage, keyboard, cx))
                            .ok();
                    })
                    .trailing(
                        Button::new("voice-offers-all", "Show all")
                            .accessibility_label("Show every share in the grid")
                            .ghost()
                            .size(ControlSize::Sm)
                            .on_click(move |_, window, cx| {
                                let keyboard = window.last_input_was_keyboard();
                                button_stage
                                    .update(cx, |stage, cx| show_all(stage, keyboard, cx))
                                    .ok();
                            }),
                    ),
            );
        }
        Some(
            div()
                .id("voice-spotlight-offers-bar")
                .absolute()
                .top(px(SPACE_SM))
                .left(px(SPACE_SM))
                .right(px(SPACE_SM))
                .flex()
                .justify_center()
                // Occludes: a press on a row is the row's, not the tile's under it (which would
                // toggle Spotlight).
                .child(
                    div()
                        .occlude()
                        .w_full()
                        .max_w(px(OFFERS_MAX_WIDTH))
                        .child(card),
                )
                .into_any_element(),
        )
    }

    /// Watch on a row over Spotlight: that share, alone.
    fn watch_in_spotlight(&mut self, watch: Watch, key: &str, cx: &mut Context<Self>) {
        self.controller.set_watching(watch, true);
        self.view.spotlit = Some(key.to_owned());
        self.view.mode = StageMode::Spotlight;
        self.view.fill = None;
        cx.notify();
    }

    /// The picture filling the whole window, over everything, until Esc or its button.
    fn fill(&self, tile: &Tile, viewport: Size<Pixels>, cx: &mut Context<Self>) -> AnyElement {
        let sem = cx.sem().clone();
        let tile = self.tile(tile, Place::Fill, false, cx).into_any_element();
        let layer = div()
            .id("voice-fill")
            .test_support()
            .track_focus(&self.fill_focus)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    cx.stop_propagation();
                    this.leave_fill(window, cx);
                }
            }))
            .occlude()
            .w(viewport.width)
            .h(viewport.height)
            .bg(sem.role.surface)
            .p(px(SPACE_SM))
            .child(biggest_box(Some(tile)));
        deferred(
            anchored()
                .position(point(px(0.), px(0.)))
                .child(SurfaceScope::new(Surface::Surface, layer)),
        )
        .with_priority(1)
        .into_any_element()
    }

    /// The row over the tiles: the pills that bring back what you hid, the "only show people
    /// sharing" switch and the three layout buttons. It wraps, so a narrow window gets a second
    /// row rather than a cut-off one.
    fn toolbar(
        &self,
        layouts: bool,
        hidden: Hidden,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        if !layouts && !hidden.camera && !hidden.screen {
            return None;
        }
        let entity = cx.entity().downgrade();
        let mut row = div()
            .id("voice-toolbar")
            .flex()
            .flex_wrap()
            .flex_shrink_0()
            .justify_end()
            .items_center()
            .gap(px(SPACE_XS))
            .px(px(SPACE_SM))
            .pt(px(SPACE_SM));
        if hidden.camera {
            row = row.child(self.hidden_pill(StreamKind::Camera, cx));
        }
        if hidden.screen {
            row = row.child(self.hidden_pill(StreamKind::Screen, cx));
        }
        if layouts {
            // One group, so a wrapping bar moves all four buttons together, never one alone.
            let mut group = div()
                .flex()
                .flex_shrink_0()
                .items_center()
                .gap(px(SPACE_XS));
            let stage = entity.clone();
            group = group.child(
                IconButton::new("voice-filter-sharing", LoungeIcon::Users, ONLY_SHOW_SHARING)
                    .small()
                    .selected(self.view.prefs.tiles == TileFilter::Sharing)
                    .on_click(move |_, _, cx| {
                        stage.update(cx, |stage, cx| stage.toggle_filter(cx)).ok();
                    }),
            );
            for (mode, id, icon, label) in [
                (
                    StageMode::Grid,
                    "voice-layout-grid",
                    LoungeIcon::LayoutGrid,
                    "Grid layout",
                ),
                (
                    StageMode::Sidebar,
                    "voice-layout-sidebar",
                    LoungeIcon::PanelRight,
                    "Sidebar layout",
                ),
                (
                    StageMode::Spotlight,
                    "voice-layout-spotlight",
                    LoungeIcon::Monitor,
                    "Spotlight layout",
                ),
            ] {
                let stage = entity.clone();
                group = group.child(
                    IconButton::new(id, icon, label)
                        .small()
                        .selected(self.view.mode == mode)
                        .on_click(move |_, _, cx| {
                            stage
                                .update(cx, |stage, cx| stage.choose_mode(mode, cx))
                                .ok();
                        }),
                );
            }
            row = row.child(group);
        }
        Some(row)
    }

    /// "Camera hidden · Show" or "Screen hidden · Show": hiding only changed your own view (the
    /// camera and the share still send), and Show brings back that one stream alone.
    fn hidden_pill(&self, kind: StreamKind, cx: &mut Context<Self>) -> impl IntoElement {
        let sem = cx.sem().clone();
        let stage = cx.entity().downgrade();
        let (name, label, show_label) = match kind {
            StreamKind::Camera => ("camera", "Camera hidden \u{b7}", "Show your camera"),
            StreamKind::Screen => ("screen", "Screen hidden \u{b7}", "Show your screen"),
        };
        div()
            .id(SharedString::from(format!("voice-self-hidden-{name}")))
            .test_support()
            .flex()
            .items_center()
            .gap(px(SPACE_XS))
            .pl(px(SPACE_SM))
            .rounded(px(RADIUS_FULL))
            .border_1()
            .border_color(sem.role.hairline)
            .child(type_text(TEXT_META, label).text_color(sem.role.text_secondary))
            .child(
                Button::new(
                    SharedString::from(format!("voice-self-show-{name}")),
                    "Show",
                )
                .text()
                .size(ControlSize::Sm)
                .accessibility_label(show_label)
                .on_click(move |_, window, cx| {
                    let keyboard = window.last_input_was_keyboard();
                    stage
                        .update(cx, |stage, cx| {
                            // The pill goes: the keyboard goes to the tile it brought back.
                            let me = stage.model.voice.participants.iter().find(|p| p.is_self);
                            stage.focus_next = me
                                .filter(|_| keyboard)
                                .map(|me| Watch::new(&me.identity, kind).tile_key());
                            stage.update_view(cx, |view| match kind {
                                StreamKind::Camera => view.hide_camera = false,
                                StreamKind::Screen => view.hide_screen = false,
                            })
                        })
                        .ok();
                }),
            )
    }

    fn solo(&self, tile: Option<&Tile>, narrow: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let sem = cx.sem().clone();
        let title = if self.model.is_dm {
            "Waiting for others to join\u{2026}"
        } else {
            "You're the only one here"
        };
        let (w, inset) = if narrow {
            (128., SPACE_SM)
        } else {
            (240., SPACE_MD)
        };
        div()
            .relative()
            .size_full()
            .overflow_hidden()
            .child(
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(if narrow { SPACE_SM } else { SPACE_MD }))
                    .px(px(SPACE_MD))
                    .child(
                        type_text(TEXT_TITLE, title)
                            .text_size(px(if narrow { 20. } else { 24. }))
                            .text_center()
                            .text_color(sem.role.text),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .max_w_full()
                            .gap(px(SPACE_XS))
                            .text_color(sem.role.text_secondary)
                            .child(
                                Icon::new(LoungeIcon::Volume2)
                                    .size(ICON_MD)
                                    .color(sem.role.text_secondary),
                            )
                            .child(
                                type_text(TEXT_META, self.model.channel_name.clone())
                                    .min_w_0()
                                    .truncate(),
                            ),
                    )
                    // A community's voice channel has a link to invite someone with.
                    .children(self.has_channel_link().then(|| {
                        let controller = self.controller.clone();
                        Button::new("voice-copy-link", "Copy link")
                            .accessibility_label("Copy channel link")
                            .soft()
                            .start_icon(LoungeIcon::Link)
                            .on_click(move |_, _, _| controller.copy_channel_link())
                    })),
            )
            .children(tile.map(|tile| {
                div()
                    .absolute()
                    .right(px(inset))
                    .bottom(px(inset))
                    .w(px(w))
                    .child(self.tile(tile, Place::Grid, true, cx))
            }))
    }

    fn has_channel_link(&self) -> bool {
        !self.model.is_dm
            && matches!(
                self.model.voice.room,
                Some(VoiceRoom::Channel {
                    community_id: Some(_),
                    ..
                })
            )
    }

    fn empty(&self, sem: &Sem) -> impl IntoElement {
        let text = match self.model.voice.status {
            VoiceStatus::Connecting => "Connecting\u{2026}",
            VoiceStatus::Reconnecting => "Reconnecting\u{2026}",
            _ if matches!(self.model.voice.local.screen, LocalShare::On) => "Sharing your screen",
            _ => "Not in a voice channel",
        };
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .text_color(sem.role.text_secondary)
            .child(text)
    }
}

/// The web's stage is a size container: the focused picture takes the biggest 16:9 box that fits
/// either way. GPUI has no container queries, so the wrapper measures it.
fn biggest_box(tile: Option<AnyElement>) -> impl IntoElement {
    container_query(move |room, _, _| {
        let width = (f32::from(room.width) - 2. * SPACE_XS)
            .min(((f32::from(room.height) - 2. * SPACE_XS) * TILE_RATIO).max(0.))
            .max(0.);
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .child(div().w(px(width)).h(px(width / TILE_RATIO)).children(tile))
    })
}

/// What a compact avatar draws: one state (server-muted over deafened over muted, as the web's
/// `pickCompactBadge`), and the replay mark in its own corner, so no state hides it.
fn compact_badges(participant: &ParticipantView) -> (Option<VoiceBadge>, Option<VoiceBadge>) {
    let (replay, states): (Vec<_>, Vec<_>) = voice_badges(participant)
        .into_iter()
        .partition(|badge| badge.kind == VoiceBadgeKind::Replay);
    let state = states.into_iter().min_by_key(|badge| match badge.kind {
        VoiceBadgeKind::ServerMuted => 0,
        VoiceBadgeKind::Deafened => 1,
        VoiceBadgeKind::Muted | VoiceBadgeKind::Replay => 2,
    });
    (state, replay.first().copied())
}

fn compact_avatar(tile: &Tile, sem: &Sem) -> impl IntoElement {
    let tint = hsla(tile_hue(&tile.participant.identity) / 360., 0.65, 0.45, 1.0);
    let speaking = tile_speaks(tile);
    let picture = tile.participant.user.avatar_file_id.clone();
    let (state, replay) = compact_badges(&tile.participant);
    let mark = |badge: VoiceBadge, part: &str| {
        let mark = div()
            .absolute()
            .bottom(px(-SPACE_XS))
            .size(px(20.))
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(if badge.danger {
                sem.role.danger
            } else {
                sem.role.surface
            })
            .border(px(BORDER_HAIRLINE))
            .border_color(sem.role.hairline)
            .child(Icon::new(badge.icon()).size(12.).color(if badge.danger {
                sem.role.on_danger
            } else {
                sem.role.text
            }));
        with_tip(
            mark.id(SharedString::from(format!("tile-{}-{part}", tile.key)))
                .test_support(),
            badge.label,
        )
    };
    let mut card = div()
        .id(SharedString::from(format!("compact-{}", tile.key)))
        .test_support()
        .role(Role::Group)
        .aria_label(media_tile_status_label(
            &tile_label(tile),
            speaking,
            &tile_marks(tile),
        ))
        .size_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(SPACE_XS))
        .px(px(SPACE_XS))
        .overflow_hidden()
        .rounded(px(RADIUS_CARD))
        .bg(sem.role.fill)
        .border_2()
        .border_color(if speaking {
            sem.role.positive
        } else {
            gpui_kit::transparent_black()
        })
        .child(
            div()
                .relative()
                .flex_shrink_0()
                .rounded_full()
                .when(picture.is_none(), |face| {
                    face.size(px(COMPACT_AVATAR))
                        .bg(tint)
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_color(sem.role.text)
                        .text_size(px(COMPACT_AVATAR * 0.42))
                        .font_weight(FontWeight::MEDIUM)
                        .child(initial(display_name(&tile.participant)))
                })
                // A profile picture is the kit's avatar, as everywhere: the picture once the app
                // has it, the initials until then.
                .when(picture.is_some(), |face| {
                    face.child(
                        Avatar::new(display_name(&tile.participant).to_owned())
                            .size(AvatarSize::Xl)
                            .file(picture.as_deref())
                            .decorative(true),
                    )
                })
                .children(state.map(|badge| mark(badge, "badge").right(px(-SPACE_XS))))
                .children(replay.map(|badge| mark(badge, "replay").left(px(-SPACE_XS)))),
        )
        .child(
            div()
                .w_full()
                .text_xs()
                .text_center()
                .font_weight(FontWeight::MEDIUM)
                .text_color(sem.role.text)
                .truncate()
                .child(tile_label(tile)),
        );
    if speaking {
        card = card.shadow(vec![BoxShadow {
            color: Hsla {
                a: 0.45,
                ..sem.role.positive
            },
            offset: point(px(0.), px(0.)),
            blur_radius: px(12.),
            spread_radius: px(0.),
            inset: false,
        }]);
    }
    card
}

/// Whether the tile wears the speaking ring: its person is talking, and it is them (an avatar, a
/// camera, watched or not), never a screen share, whose tile is not a person.
pub(crate) fn tile_speaks(tile: &Tile) -> bool {
    tile.participant.speaking && tile.stream() != Some(StreamKind::Screen)
}

/// The sound on this tile: its person's, on their camera or avatar, not their shared screen.
pub(crate) fn tile_sound<'a>(
    tile: &Tile,
    playing: &'a [PlayingSoundView],
) -> Option<&'a PlayingSoundView> {
    if tile.stream() == Some(StreamKind::Screen) {
        return None;
    }
    playing
        .iter()
        .find(|sound| sound.user_id == tile.participant.user.id)
}

fn tile_label(tile: &Tile) -> String {
    if let TileContent::Placeholder(kind) = tile.content {
        let what = match kind {
            StreamKind::Camera => "camera",
            StreamKind::Screen => "screen share",
        };
        return if tile.participant.is_self {
            format!("Show your {what}")
        } else {
            format!("Watch {} {what}", display_name(&tile.participant))
        };
    }
    let mut name = display_name(&tile.participant).to_owned();
    if tile.participant.is_self {
        name.push_str(" (You)");
    }
    if matches!(tile.content, TileContent::Screen(_)) {
        name.push_str(" - Screen");
    }
    name
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VoiceBadgeKind {
    Muted,
    /// A moderator's: red, and it wins over a self-mute, since it's the one they can't undo.
    ServerMuted,
    Deafened,
    /// Their app keeps the call's voices for a replay.
    Replay,
}

/// One of the out-of-the-ordinary voice states worth drawing on a tile or a row (the web's
/// `voiceStatusBadges`). The channel list's voice rows use these too.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VoiceBadge {
    pub kind: VoiceBadgeKind,
    pub label: &'static str,
    /// Imposed by a moderator: drawn red rather than grey.
    pub danger: bool,
}

impl VoiceBadge {
    pub(super) fn icon(self) -> LoungeIcon {
        match self.kind {
            VoiceBadgeKind::Deafened => LoungeIcon::HeadphoneOff,
            VoiceBadgeKind::Muted | VoiceBadgeKind::ServerMuted => LoungeIcon::MicOff,
            VoiceBadgeKind::Replay => LoungeIcon::History,
        }
    }
}

pub fn voice_badges(participant: &ParticipantView) -> Vec<VoiceBadge> {
    let mut badges = Vec::new();
    if participant.server_muted {
        badges.push(VoiceBadge {
            kind: VoiceBadgeKind::ServerMuted,
            label: "Muted by a moderator",
            danger: true,
        });
    } else if participant.muted {
        badges.push(VoiceBadge {
            kind: VoiceBadgeKind::Muted,
            label: "Muted",
            danger: false,
        });
    }
    if participant.deafened {
        badges.push(VoiceBadge {
            kind: VoiceBadgeKind::Deafened,
            label: "Deafened",
            danger: false,
        });
    }
    if participant.replay_label.is_some() {
        badges.push(VoiceBadge {
            kind: VoiceBadgeKind::Replay,
            label: MediaStatus::Replay.label(),
            danger: false,
        });
    }
    badges
}

/// The marks a tile draws in its corner: the badges it carries, as the kit's tile names them.
fn tile_marks(tile: &Tile) -> Vec<MediaStatus> {
    voice_badges(&tile.participant)
        .into_iter()
        .map(|badge| match badge.kind {
            VoiceBadgeKind::Deafened => MediaStatus::Deafened,
            VoiceBadgeKind::Muted => MediaStatus::Muted,
            VoiceBadgeKind::ServerMuted => MediaStatus::ServerMuted,
            VoiceBadgeKind::Replay => MediaStatus::Replay,
        })
        .collect()
}

impl Render for VoiceStage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.visible.borrow_mut().clear();
        // Every remote screen share with sound has a focus for its volume control.
        let sharers: Vec<String> = self
            .model
            .voice
            .participants
            .iter()
            .filter(|p| !p.is_self && p.screen_share.is_some() && p.screen_share_audio)
            .map(|p| p.identity.clone())
            .collect();
        self.volume_focus
            .retain(|identity, _| sharers.contains(identity));
        for identity in sharers {
            self.volume_focus
                .entry(identity)
                .or_insert_with(|| cx.focus_handle());
        }
        let sem = cx.sem().clone();
        let viewport = window.viewport_size();
        let narrow = f32::from(viewport.width) < NARROW_WIDTH;
        let portrait = viewport.height > viewport.width;
        let tiles = filter_tiles(
            build_tiles(&self.model.voice, &self.model.watched, &self.view),
            self.view.prefs.tiles,
        );
        // A tile that went (your screen hidden, a stream unwatched) can't keep its buttons showing
        // for when it comes back with the pointer elsewhere.
        if self
            .hovered
            .as_ref()
            .is_some_and(|key| !tiles.iter().any(|tile| &tile.key == key))
        {
            self.hovered = None;
        }
        let focused = window.focused(cx);
        // A screen share's speaker is its tile's too.
        self.focused_key = self
            .stops
            .borrow()
            .iter()
            .find(|(_, focus)| Some(*focus) == focused.as_ref())
            .map(|((key, _), _)| key.clone())
            .or_else(|| {
                self.volume_focus
                    .iter()
                    .find(|(_, focus)| Some(*focus) == focused.as_ref())
                    .map(|(identity, _)| stream_key(identity, StreamKind::Screen))
            });
        self.drawn.borrow_mut().clear();
        let live: Vec<String> = tiles
            .iter()
            .filter(|tile| {
                tile.is_screen() && !tile.participant.is_self && tile.participant.screen_share_audio
            })
            .map(|tile| tile.participant.identity.clone())
            .collect();
        self.open_volume(&live, window, cx);
        let layout = stage_layout(&self.model.voice, &tiles, &self.view);
        let filling = self.view.fill.as_deref().and_then(|key| {
            tiles
                .iter()
                .find(|tile| tile.key == key && tile.track_sid().is_some())
        });
        let fill = filling.map(|tile| self.fill(tile, viewport, cx));
        // The filled picture went (the share stopped, they left, the call moved on): the fill
        // goes with it, rather than coming back by itself when the same stream is watched again,
        // and the focus it took goes back.
        if fill.is_none() {
            self.view.fill = None;
            if self.focus_before.is_some() {
                cx.defer_in(window, |this, window, cx| this.give_focus_back(window, cx));
            }
        }
        let me = self.model.voice.participants.iter().find(|p| p.is_self);
        let hidden = Hidden {
            camera: self.view.hide_camera && me.is_some_and(|me| me.camera.is_some()),
            screen: self.view.hide_screen && me.is_some_and(|me| me.screen_share.is_some()),
        };
        let toolbar = self.toolbar(
            !matches!(layout, StageLayout::Empty | StageLayout::Solo),
            hidden,
            cx,
        );
        // Only the phone's list scrolls to it, and only at this draw.
        let scroll_to = self.scroll_to.take();
        let offers = match &layout {
            StageLayout::Spotlight { main } if fill.is_none() => {
                self.spotlight_offers(&tiles, main, cx)
            }
            _ => None,
        };
        let body = match layout {
            // The picture filling the window is drawn there alone, not twice.
            _ if fill.is_some() => div().into_any_element(),
            StageLayout::Empty => self.empty(&sem).into_any_element(),
            StageLayout::Solo => self.solo(tiles.first(), narrow, cx).into_any_element(),
            StageLayout::Grid if narrow && tiles.len() > PHONE_COMPACT_THRESHOLD => self
                .compact_grid(&tiles, f32::from(viewport.width) - 8., scroll_to, cx)
                .into_any_element(),
            StageLayout::Grid => self.grid(&tiles, narrow, portrait, cx).into_any_element(),
            StageLayout::Sidebar { main } => self
                .sidebar(&tiles, &main, narrow, portrait, cx)
                .into_any_element(),
            StageLayout::Spotlight { main } => self
                .spotlight(tiles.iter().find(|tile| tile.key == main), narrow, cx)
                .into_any_element(),
        };
        self.keep_focus(focused, window, cx);
        self.stops
            .get_mut()
            .retain(|(key, _), _| tiles.iter().any(|tile| &tile.key == key));
        self.tile_bounds
            .borrow_mut()
            .retain(|key, _| tiles.iter().any(|tile| &tile.key == key));
        let visible = self.visible.clone();
        let demands = self.demands.clone();
        let controller = self.controller.clone();
        // No call, no bar, as on the web. A reconnect keeps it: that's where Cancel lives.
        let in_call = matches!(
            self.model.voice.status,
            VoiceStatus::Connected | VoiceStatus::Reconnecting
        );
        let content = div()
            .size_full()
            .flex()
            .flex_col()
            .track_focus(&self.body_focus)
            .bg(sem.role.surface)
            // A press on the call view keeps the focus where it was (the composer beside a DM's
            // stage, the app's root for push to talk) rather than handing it to the button
            // pressed, so the focus a fill gives back is the app's.
            .capture_any_mouse_down(|_, window, _| window.prevent_default())
            .children(toolbar)
            .child(
                // Toasts sit at the foot of the tiles, above the bar (its Capture and Leave).
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .p(px(if narrow { SPACE_XS } else { SPACE_SM }))
                    .child(body)
                    .children(offers)
                    .child(ToastAnchor::new()),
            )
            .children(fill)
            .children(
                in_call
                    .then(|| {
                        voice_bar(
                            &self.model,
                            &self.soundboard,
                            narrow,
                            self.controller.clone(),
                            cx,
                        )
                    })
                    .flatten(),
            )
            // Last in paint order, so every tile has reported by now.
            .child(
                canvas(
                    |_, _, _| (),
                    move |_, _, _, _| {
                        let changed = demands.borrow_mut().painted(visible.borrow().clone());
                        if let Some(list) = changed {
                            controller.set_video_demands(list);
                        }
                    },
                )
                .absolute()
                .size_0(),
            );
        SurfaceScope::new(Surface::Surface, content)
    }
}

#[cfg(test)]
mod badge_tests {
    use super::*;
    use std::prelude::rust_2024::test;

    #[test]
    fn grid_slots_are_the_biggest_16_9_that_fit_the_room() {
        // Wide and tall: the columns decide (1000 / 2), and the cap holds.
        let near = |got: f32, want: f32| assert!((got - want).abs() <= 0.02, "{got} vs {want}");
        near(grid_tile_width(1000., 800., 2, 4, None), 500.);
        near(grid_tile_width(1000., 800., 2, 4, Some(400.)), 400.);
        // Short and wide: two rows in 300px leave 150px each, so 150 * 16/9 wide.
        let short = grid_tile_width(1600., 300., 2, 4, None);
        near(short, 150. * 16. / 9.);
        // However it fits, every row stacks inside the height and every column inside the width.
        for (w, h, columns, count) in [(1600., 300., 2, 4), (900., 200., 3, 7), (300., 900., 2, 5)]
        {
            let slot = grid_tile_width(w, h, columns, count, None);
            let rows = (count as f32 / columns as f32).ceil();
            assert!(slot * columns as f32 <= w + 1e-3, "{w}x{h}");
            assert!(slot / (16. / 9.) * rows <= h + 1e-3, "{w}x{h}");
        }
        // A one-tile room, and a room with no height, never go negative or divide by zero.
        near(grid_tile_width(800., 450., 1, 1, None), 800.);
        assert_eq!(grid_tile_width(800., -4., 1, 0, None), 0.);
        near(grid_tile_width(800., 450., 0, 0, None), 800.);
    }

    #[test]
    fn grid_columns_never_sum_past_the_row_at_fractional_scales() {
        // The grid's row is the room less its padding; a wrapping row breaks when the columns'
        // sum passes it, so every width at every scale must stay under (as f32, as the engine adds).
        for scale in [1.0_f32, 1.25, 1.5, 1.75, 2.0] {
            for device in 1000..4000u32 {
                let room = device as f32 / scale;
                let row = room - 2. * SPACE_XS;
                for columns in [1usize, 2, 3, 4] {
                    let width = grid_tile_width(row, 10_000., columns, columns * 3, None);
                    let mut sum = 0.0_f32;
                    for _ in 0..columns {
                        sum += width;
                    }
                    assert!(
                        sum <= row,
                        "{columns} cols at {room} px (x{scale}): {sum} > {row}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_drag_near_100_lands_on_it_and_stays_in_range() {
        assert_eq!(snap_volume(94.), 100);
        assert_eq!(snap_volume(106.4), 100);
        assert_eq!(snap_volume(93.4), 93);
        assert_eq!(snap_volume(107.), 107);
        assert_eq!(snap_volume(140.2), 140);
        assert_eq!(snap_volume(-3.), 0);
        assert_eq!(snap_volume(250.), 200);
    }

    #[test]
    fn the_volume_control_shows_what_isnt_the_default() {
        let chrome = |button, percent, slider| VolumeChrome {
            button,
            percent,
            slider,
        };
        // 100%: nothing until the tile is hovered, then only the speaker.
        assert_eq!(
            volume_chrome(100, false, false, true),
            chrome(false, false, false)
        );
        assert_eq!(
            volume_chrome(100, true, false, true),
            chrome(true, false, false)
        );
        // Muted: the speaker always.
        assert_eq!(
            volume_chrome(0, false, false, true),
            chrome(true, false, false)
        );
        // Anything else: the percentage always, the speaker with the tile's buttons.
        assert_eq!(
            volume_chrome(140, false, false, true),
            chrome(false, true, false)
        );
        assert_eq!(
            volume_chrome(140, true, false, true),
            chrome(true, true, false)
        );
        // Open: the slider and its percentage, unless there's no room (the strip).
        assert_eq!(
            volume_chrome(100, true, true, true),
            chrome(true, true, true)
        );
        assert_eq!(volume_chrome(0, true, true, true), chrome(true, true, true));
        assert_eq!(
            volume_chrome(100, true, true, false),
            chrome(true, false, false)
        );
    }

    #[test]
    fn keys_step_the_volume_through_the_snap() {
        assert_eq!(key_volume(140, "right"), Some(150));
        assert_eq!(key_volume(140, "up"), Some(150));
        assert_eq!(key_volume(140, "left"), Some(130));
        assert_eq!(key_volume(140, "down"), Some(130));
        assert_eq!(key_volume(95, "right"), Some(100), "near 100 lands on it");
        assert_eq!(key_volume(5, "left"), Some(0));
        assert_eq!(key_volume(195, "right"), Some(200));
        assert_eq!(key_volume(140, "home"), Some(0));
        assert_eq!(key_volume(40, "end"), Some(200));
        assert_eq!(key_volume(140, "a"), None);
    }

    #[test]
    fn unmuting_gives_back_the_volume_before() {
        assert_eq!(unmuted_volume(Some(140)), 140);
        assert_eq!(unmuted_volume(Some(0)), 100);
        assert_eq!(unmuted_volume(None), 100);
    }

    #[test]
    fn only_a_screen_on_stage_asks_for_the_top_layer() {
        assert!(demand_focused(true, true));
        assert!(
            !demand_focused(true, false),
            "a pinned camera is judged by its size"
        );
        assert!(!demand_focused(false, true));
        assert!(!demand_focused(false, false));
    }

    #[test]
    fn a_server_mute_outranks_a_self_mute_and_deafened_comes_too() {
        let mut person = ParticipantView {
            muted: true,
            ..ParticipantView::default()
        };
        assert_eq!(
            voice_badges(&person)
                .iter()
                .map(|b| b.kind)
                .collect::<Vec<_>>(),
            vec![VoiceBadgeKind::Muted]
        );
        person.server_muted = true;
        person.deafened = true;
        let badges = voice_badges(&person);
        assert_eq!(
            badges.iter().map(|b| b.kind).collect::<Vec<_>>(),
            vec![VoiceBadgeKind::ServerMuted, VoiceBadgeKind::Deafened]
        );
        assert!(badges[0].danger);
        assert_eq!(badges[0].label, "Muted by a moderator");
        // The tile draws the moderator's mute as its own mark, not a self-mute's.
        let tile = Tile {
            key: "p".into(),
            participant: person.clone(),
            content: TileContent::Avatar,
        };
        assert_eq!(
            tile_marks(&tile),
            vec![MediaStatus::ServerMuted, MediaStatus::Deafened]
        );
        let mut selfmuted = tile;
        selfmuted.participant.server_muted = false;
        assert_eq!(
            tile_marks(&selfmuted),
            vec![MediaStatus::Muted, MediaStatus::Deafened]
        );
        assert!(voice_badges(&ParticipantView::default()).is_empty());
    }

    #[test]
    fn a_tile_and_a_compact_avatar_carry_the_replay_mark_beside_a_mute() {
        let mut tile = Tile {
            key: "a-avatar".into(),
            participant: ParticipantView {
                replay_label: Some("Ana's replay includes voices".into()),
                ..ParticipantView::default()
            },
            content: TileContent::Avatar,
        };
        assert_eq!(tile_marks(&tile), vec![MediaStatus::Replay]);
        let kinds = |person: &ParticipantView| {
            let (state, replay) = compact_badges(person);
            (state.map(|b| b.kind), replay.map(|b| b.kind))
        };
        assert_eq!(
            kinds(&tile.participant),
            (None, Some(VoiceBadgeKind::Replay))
        );
        tile.participant.muted = true;
        tile.participant.deafened = true;
        assert_eq!(
            kinds(&tile.participant),
            (Some(VoiceBadgeKind::Deafened), Some(VoiceBadgeKind::Replay))
        );
    }

    #[test]
    fn a_tile_shows_the_marks_its_person_carries() {
        let tile = Tile {
            key: "a-avatar".into(),
            participant: ParticipantView {
                muted: true,
                deafened: true,
                ..ParticipantView::default()
            },
            content: TileContent::Avatar,
        };
        assert_eq!(
            tile_marks(&tile),
            vec![MediaStatus::Muted, MediaStatus::Deafened]
        );
        let quiet = Tile {
            participant: ParticipantView::default(),
            ..tile
        };
        assert!(tile_marks(&quiet).is_empty());
    }
    fn tile_of(content: TileContent, speaking: bool, is_self: bool, key: &str) -> Tile {
        Tile {
            key: key.into(),
            participant: ParticipantView {
                identity: key.trim_end_matches("-screen").into(),
                speaking,
                is_self,
                ..ParticipantView::default()
            },
            content,
        }
    }

    fn track() -> semaphore_core::model::VideoTrackView {
        semaphore_core::model::VideoTrackView {
            track_sid: "TR".into(),
            width: 1,
            height: 1,
        }
    }

    #[test]
    fn a_sound_badges_its_persons_tiles_but_not_their_share() {
        let playing = [PlayingSoundView {
            play_id: "p".into(),
            user_id: "u".into(),
            name: "Airhorn".into(),
            emoji: None,
        }];
        let tile = |content, user: &str| {
            let mut tile = tile_of(content, false, false, "a");
            tile.participant.user.id = user.into();
            tile
        };
        assert!(tile_sound(&tile(TileContent::Avatar, "u"), &playing).is_some());
        assert!(tile_sound(&tile(TileContent::Camera(track()), "u"), &playing).is_some());
        assert!(tile_sound(&tile(TileContent::Screen(track()), "u"), &playing).is_none());
        assert!(tile_sound(&tile(TileContent::Avatar, "other"), &playing).is_none());
    }

    #[test]
    fn a_speaking_person_has_the_ring_on_every_tile_but_a_share() {
        let ring = |content| tile_speaks(&tile_of(content, true, false, "a"));
        assert!(ring(TileContent::Avatar));
        assert!(ring(TileContent::Camera(track())));
        // The camera you haven't opened ("Click to watch") rings too.
        assert!(ring(TileContent::Placeholder(StreamKind::Camera)));
        assert!(!ring(TileContent::Screen(track())));
        assert!(!ring(TileContent::Placeholder(StreamKind::Screen)));
        // Quiet people never do.
        assert!(!tile_speaks(&tile_of(
            TileContent::Avatar,
            false,
            false,
            "a"
        )));
    }

    fn offers_of(tiles: &[Tile], main: &str, dismissed: &[&str]) -> (Vec<String>, usize) {
        let dismissed: HashSet<String> = dismissed.iter().map(|key| (*key).to_owned()).collect();
        let offers = spotlight_offers(tiles, main, &dismissed);
        (
            offers.shown.iter().map(|tile| tile.key.clone()).collect(),
            offers.more,
        )
    }

    #[test]
    fn spotlight_offers_only_shares_out_of_sight_two_at_a_time() {
        let screen = |key: &str| {
            tile_of(
                TileContent::Placeholder(StreamKind::Screen),
                false,
                false,
                key,
            )
        };
        let tiles = vec![
            tile_of(TileContent::Screen(track()), false, false, "pri-screen"),
            screen("a-screen"),
            // A camera nobody opened is not a share.
            tile_of(
                TileContent::Placeholder(StreamKind::Camera),
                false,
                false,
                "cam",
            ),
            // Yours is on your screen already.
            tile_of(
                TileContent::Placeholder(StreamKind::Screen),
                false,
                true,
                "me-screen",
            ),
            screen("b-screen"),
            screen("c-screen"),
            screen("d-screen"),
        ];
        assert_eq!(
            offers_of(&tiles, "pri-screen", &[]),
            (vec!["a-screen".to_owned(), "b-screen".to_owned()], 2)
        );
        // Dismissed ones are left out of the count as well.
        assert_eq!(
            offers_of(&tiles, "pri-screen", &["a-screen", "c-screen"]),
            (vec!["b-screen".to_owned(), "d-screen".to_owned()], 0)
        );
        assert_eq!(
            offers_of(&tiles[..2], "a-screen", &[]),
            (Vec::<String>::new(), 0)
        );
    }
}
