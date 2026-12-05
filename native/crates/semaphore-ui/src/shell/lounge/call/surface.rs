//! The call surface (design §3.6, §5), the native side of
//! `frontend/src/shell/lounge/call/surface/CallSurface.tsx` and `callSurfaceText.ts`: the video
//! of the call you are in, in the call slot above the call bar, while you are away from the call
//! view. The kit's CallStack bounds it (two fifths of the height) and it scrolls inside itself.
//!
//! Everything here leads to the call view, as Discord's mini stream does: the surface is a way
//! back to the stream, not a place to watch it.
//!
//! - A share or camera you do not watch is a row, the name over what it is, with Watch: Watch
//!   watches it and opens the call view with it alone (Spotlight). Nothing is received until
//!   then. Beyond [`OFFERED_ROWS`] of them a summary row counts them all and offers the call view.
//! - The first watched one (shares first) is a kit MediaTile with its video: a click, or its
//!   Open button, opens the call view with it alone; its X stops watching it. More watched ones
//!   are a row that counts them and opens the call view on the grid, where they all are. On a
//!   phone there is no picture at all, only rows: tapping a watched one (or its Open) opens the
//!   full-screen call view with it alone.
//! - Your own share: a row with Stop sharing.
//! - While the floating call card plays a watched stream ([`CallSurface::beside_card`]), the
//!   surface has no picture: the rows only, and it hides when nothing is left
//!   ([`shows_surface_beside_card`]).

use super::super::Act;
use crate::kit::{
    Button, ButtonSize, Card, Icon, IconButton, IconButtonVariant, ListRow, MediaKind, MediaTile,
    Padding,
};
use crate::theme::SemTheme;
use crate::voice::{Fit, TileDemand, VideoFrames, display_name};
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::model::VoiceView;
use semaphore_design::LoungeIcon;
use semaphore_design::lounge::SPACE_XS;
use std::cell::RefCell;
use std::collections::BTreeSet;
use std::rc::Rc;
use std::sync::Arc;

/// How many unwatched shares and cameras get a row of their own; past that, a summary row first.
pub const OFFERED_ROWS: usize = 3;

/// A share or a camera.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TileKind {
    Screen,
    Camera,
}

/// One remote share or camera of the call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SurfaceTile {
    /// The track's sid: what Watch asks for and the frames are keyed by.
    pub id: String,
    pub name: String,
    pub kind: TileKind,
    pub watched: bool,
    pub speaking: bool,
}

/// Everyone else's shares, then their cameras, in the view's order. Our own aren't offered.
pub fn surface_tiles(voice: &VoiceView, watched: &BTreeSet<String>) -> Vec<SurfaceTile> {
    let others = || voice.participants.iter().filter(|person| !person.is_self);
    let tile = |person: &semaphore_core::model::ParticipantView, sid: &str, kind| SurfaceTile {
        id: sid.to_owned(),
        name: display_name(person).to_owned(),
        kind,
        watched: watched.contains(sid),
        speaking: person.speaking,
    };
    let screens = others().filter_map(|person| {
        let track = person.screen_share.as_ref()?;
        Some(tile(person, &track.track_sid, TileKind::Screen))
    });
    let cameras = others().filter_map(|person| {
        let track = person.camera.as_ref()?;
        Some(tile(person, &track.track_sid, TileKind::Camera))
    });
    screens.chain(cameras).collect()
}

/// "pri's screen", or "pri" for a camera.
pub fn tile_label(tile: &SurfaceTile) -> String {
    match tile.kind {
        TileKind::Screen => format!("{}'s screen", tile.name),
        TileKind::Camera => tile.name.clone(),
    }
}

fn plural(count: usize, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}

/// What a row says under the name: "Sharing screen" or "Camera on".
pub fn offer_status(tile: &SurfaceTile) -> &'static str {
    match tile.kind {
        TileKind::Screen => "Sharing screen",
        TileKind::Camera => "Camera on",
    }
}

/// "Watching 2 more": the watched streams past the one the surface shows.
pub fn watching_more(count: usize) -> String {
    format!("Watching {count} more")
}

/// "2 screens shared · 8 cameras on": what is published, by kind. Empty for none.
pub fn offered_summary(tiles: &[SurfaceTile]) -> String {
    let screens = tiles
        .iter()
        .filter(|tile| tile.kind == TileKind::Screen)
        .count();
    let cameras = tiles.len() - screens;
    let mut parts = Vec::new();
    if screens > 0 {
        parts.push(format!("{} shared", plural(screens, "screen", "screens")));
    }
    if cameras > 0 {
        parts.push(format!("{} on", plural(cameras, "camera", "cameras")));
    }
    parts.join(" \u{b7} ")
}

/// Whether the slot shows a surface: something to offer, or our own share.
pub fn shows_surface(tiles: &[SurfaceTile], sharing_screen: bool) -> bool {
    !tiles.is_empty() || sharing_screen
}

/// Whether the slot shows a surface while the floating call card plays one of the watched
/// streams: the card replaces the surface's picture, so only what is left counts (something
/// offered, more watched streams than the card's, or our own share).
pub fn shows_surface_beside_card(tiles: &[SurfaceTile], sharing_screen: bool) -> bool {
    let watched = tiles.iter().filter(|tile| tile.watched).count();
    watched > 1 || tiles.len() > watched || sharing_screen
}

/// Watch, Open or Stop watching, with the track's sid.
pub type WatchAct = Rc<dyn Fn(&str, &mut Window, &mut App)>;

/// What the surface's buttons do.
#[derive(Clone)]
pub struct SurfaceActions {
    /// Watch on a row: watch it and open the call view with it alone.
    pub watch: WatchAct,
    /// The watched picture (or, on a phone, its row): the call view with it alone.
    pub open_stream: WatchAct,
    /// The watched picture's X: stop watching that one.
    pub stop_watching: WatchAct,
    pub stop_sharing: Act,
    pub open_call_view: Act,
    /// "Watching N more": the call view on the grid, every watched stream on screen.
    pub open_watched: Act,
    /// The watched tiles on screen and their sizes, every frame the surface paints.
    pub demands: Rc<dyn Fn(Vec<TileDemand>)>,
}

#[derive(IntoElement)]
pub struct CallSurface {
    tiles: Vec<SurfaceTile>,
    sharing_screen: bool,
    frames: Option<Arc<VideoFrames>>,
    actions: SurfaceActions,
    /// The floating call card plays a watched stream: no picture here.
    card: bool,
}

impl CallSurface {
    pub fn new(
        tiles: Vec<SurfaceTile>,
        sharing_screen: bool,
        frames: Option<Arc<VideoFrames>>,
        actions: SurfaceActions,
    ) -> Self {
        Self {
            tiles,
            sharing_screen,
            frames,
            actions,
            card: false,
        }
    }

    /// The floating call card plays one of the watched streams: the surface draws no picture
    /// (and asks for none); "Watching N more" counts the others.
    pub fn beside_card(mut self, card: bool) -> Self {
        self.card = card;
        self
    }
}

/// A watched tile: the video once its frames come, the label until then; it reports its size.
fn video_tile(
    tile: &SurfaceTile,
    frames: Option<Arc<VideoFrames>>,
    visible: Rc<RefCell<Vec<TileDemand>>>,
) -> MediaTile {
    let kind = match tile.kind {
        TileKind::Screen => MediaKind::Screen,
        TileKind::Camera => MediaKind::Camera,
    };
    let sid = tile.id.clone();
    let screen = tile.kind == TileKind::Screen;
    MediaTile::new(
        SharedString::from(format!("call-tile-{}", tile.id)),
        tile_label(tile),
        kind,
    )
    .speaking(tile.speaking)
    .video(move |slot| {
        let paint_sid = sid.clone();
        canvas(
            move |bounds, window, _| {
                let scale = window.scale_factor();
                visible.borrow_mut().push(TileDemand {
                    track_sid: sid,
                    width_px: (f32::from(bounds.size.width) * scale) as u32,
                    height_px: (f32::from(bounds.size.height) * scale) as u32,
                    focused: screen,
                });
            },
            move |bounds, _, window, cx| {
                if let Some(frames) = &frames {
                    let fit = if screen {
                        Fit::Contain
                    } else {
                        // The tile paints the layer's colour back over the frame's square corners.
                        Fit::Cover {
                            corners: slot.corners,
                        }
                    };
                    frames.paint(&paint_sid, bounds, slot.radius, fit, window, cx);
                }
            },
        )
        .absolute()
        .size_full()
        .into_any_element()
    })
}

impl RenderOnce for CallSurface {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let sem = cx.sem().clone();
        let phone = crate::kit::WidthRange::current(window).is_phone();
        let (watched, offered): (Vec<_>, Vec<_>) =
            self.tiles.iter().cloned().partition(|tile| tile.watched);
        let visible: Rc<RefCell<Vec<TileDemand>>> = Rc::default();

        // The first watched stream (shares come first): its picture, which opens the call view.
        // On a phone, no picture: the call view is a tap away and fills the screen. Nor beside the
        // floating card, which plays it.
        let picture = !phone && !self.card;
        let shown = picture.then(|| watched.first()).flatten().map(|tile| {
            let sid = tile.id.clone();
            let open = self.actions.open_stream.clone();
            let open_button = self.actions.open_stream.clone();
            let stop = self.actions.stop_watching.clone();
            let (open_sid, stop_sid) = (sid.clone(), sid.clone());
            let label = tile_label(tile);
            div()
                .id("call-surface-open")
                .test_support()
                .role(Role::Button)
                .aria_label(format!("Open {label} in the call view"))
                .relative()
                .cursor(CursorStyle::PointingHand)
                .on_click(move |_, window, cx| open(&sid, window, cx))
                .child(video_tile(tile, self.frames.clone(), visible.clone()))
                .child(
                    div()
                        .absolute()
                        .top(px(SPACE_XS))
                        .right(px(SPACE_XS))
                        .flex()
                        .gap(px(SPACE_XS))
                        .child(
                            IconButton::new(
                                "call-open-stream",
                                LoungeIcon::Maximize,
                                format!("Open {label} in the call view"),
                            )
                            .small()
                            .variant(IconButtonVariant::Soft)
                            .on_click(move |_, window, cx| {
                                cx.stop_propagation();
                                open_button(&open_sid, window, cx);
                            }),
                        )
                        .child(
                            IconButton::new(
                                "call-stop-watching",
                                LoungeIcon::X,
                                format!("Stop watching {label}"),
                            )
                            .small()
                            .variant(IconButtonVariant::Soft)
                            .on_click(move |_, window, cx| {
                                cx.stop_propagation();
                                stop(&stop_sid, window, cx);
                            }),
                        ),
                )
        });
        // A phone's watched streams: a row each, a tap opening the call view, X stopping it.
        let watched_rows = phone.then(|| {
            watched
                .iter()
                .enumerate()
                .map(|(index, tile)| {
                    let (open, stop) = (
                        self.actions.open_stream.clone(),
                        self.actions.stop_watching.clone(),
                    );
                    let row_open = self.actions.open_stream.clone();
                    let (open_sid, stop_sid, row_sid) =
                        (tile.id.clone(), tile.id.clone(), tile.id.clone());
                    let label = tile_label(tile);
                    let stop_id = if index == 0 {
                        SharedString::from("call-stop-watching")
                    } else {
                        SharedString::from(format!("call-stop-watching-{index}"))
                    };
                    ListRow::new(
                        SharedString::from(format!("call-watched-{}", tile.id)),
                        tile.name.clone(),
                    )
                    .secondary(format!("Watching \u{b7} {}", offer_status(tile)))
                    .label(format!("Open {label} in the call view"))
                    .leading(Icon::new(LoungeIcon::Eye).color(sem.role.accent))
                    .on_click(move |window, cx| row_open(&row_sid, window, cx))
                    .trailing(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(SPACE_XS))
                            .child(
                                Button::new(
                                    SharedString::from(format!("call-open-{index}")),
                                    "Open",
                                )
                                .accessibility_label(format!("Open {label} in the call view"))
                                .soft()
                                .size(ButtonSize::Sm)
                                .on_click(move |_, window, cx| open(&open_sid, window, cx)),
                            )
                            .child(
                                IconButton::new(
                                    stop_id,
                                    LoungeIcon::X,
                                    format!("Stop watching {label}"),
                                )
                                .small()
                                .on_click(move |_, window, cx| stop(&stop_sid, window, cx)),
                            ),
                    )
                })
                .collect::<Vec<_>>()
        });
        let more = (!phone && watched.len() > 1).then(|| {
            let open = self.actions.open_watched.clone();
            ListRow::new("call-watching-more", watching_more(watched.len() - 1)).trailing(
                Button::new("call-watching-open", "Open")
                    .accessibility_label("Open every watched stream in the call view")
                    .ghost()
                    .size(ButtonSize::Sm)
                    .on_click(move |_, window, cx| open(window, cx)),
            )
        });
        let many = offered.len() > OFFERED_ROWS;
        let summary = many.then(|| {
            let open = self.actions.open_call_view.clone();
            ListRow::new("call-offered-summary", offered_summary(&offered)).trailing(
                Button::new("call-see-all", "See all")
                    .accessibility_label("See all in the call view")
                    .ghost()
                    .size(ButtonSize::Sm)
                    .on_click(move |_, window, cx| open(window, cx)),
            )
        });
        // Watch buttons by row (`call-watch-0`): the rigs can't know a track's sid.
        let rows = offered
            .iter()
            .take(OFFERED_ROWS)
            .enumerate()
            .map(|(index, tile)| {
                let watch = self.actions.watch.clone();
                let sid = tile.id.clone();
                let icon = match tile.kind {
                    TileKind::Screen => LoungeIcon::ScreenShare,
                    TileKind::Camera => LoungeIcon::Video,
                };
                ListRow::new(
                    SharedString::from(format!("call-offer-{}", tile.id)),
                    tile.name.clone(),
                )
                .secondary(offer_status(tile))
                .leading(Icon::new(icon).color(sem.role.text_secondary))
                .trailing(
                    Button::new(SharedString::from(format!("call-watch-{index}")), "Watch")
                        .accessibility_label(format!("Watch {}", tile_label(tile)))
                        .soft()
                        .size(ButtonSize::Sm)
                        .on_click(move |_, window, cx| watch(&sid, window, cx)),
                )
            });
        let offered_rows = (!offered.is_empty()).then(|| {
            div()
                .flex()
                .flex_col()
                .gap(px(SPACE_XS))
                .children(summary)
                .children(rows)
        });
        let own = self.sharing_screen.then(|| {
            let stop = self.actions.stop_sharing.clone();
            ListRow::new("call-own-share", "You're sharing your screen")
                .leading(Icon::new(LoungeIcon::ScreenShare).color(sem.role.accent))
                .trailing(
                    Button::new("call-stop-sharing", "Stop sharing")
                        .danger()
                        .size(ButtonSize::Sm)
                        .on_click(move |_, window, cx| stop(window, cx)),
                )
        });

        // Last in paint order: the watched picture has said where it is by now. Nothing painted
        // (a phone, or nothing watched) asks for nothing.
        let demands = self.actions.demands.clone();
        let reported = visible.clone();
        let report = canvas(
            |_, _, _| (),
            move |_, _, _, _| {
                let mut list = reported.borrow().clone();
                list.sort_by(|a, b| a.track_sid.cmp(&b.track_sid));
                demands(list);
            },
        )
        .absolute()
        .size_0();

        div()
            .id("call-surface")
            .test_support()
            .role(Role::Region)
            .aria_label("Call video")
            .relative()
            .child(
                Card::new("call-surface-card")
                    .padding(Padding::Md)
                    .children(shown)
                    .children(watched_rows.into_iter().flatten())
                    .children(more)
                    .children(offered_rows)
                    .children(own),
            )
            .child(report)
    }
}
