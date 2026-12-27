//! The call slot in the real template (AppFrame and ThreeIslands), as the web's
//! `CallBar.stories.tsx`, `CallSurface.stories.tsx` and the voice notice show it, under their
//! names (`shell-call-bar--muted` is `shell-call-bar-muted` here). Each fills the window, so the
//! UI review's phone, tablet and desktop sizes show the slot under the left island and above the
//! dock bar. Watched tiles show test cards.
//!
//! `shell-call-card-*`: the floating call card over the same frame, as the shell draws it away
//! from the call view (no card at phone width: those shots show the surface instead).

use super::super::stories::sample_centre;
use super::super::{Act, column, text_line};
use super::*;
use crate::kit::{AppFrame, CallStack, PhonePane, ThreeIslands};
use crate::stories::Story;
use crate::theme::{self, DEFAULT_BASE, SemTheme, ThemeInput};
use crate::voice::{
    CallStats, NoController, PttState, QualityLevel, SoundboardBar, VideoFrames, VoiceStageModel,
    test_card,
};
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::model::{
    CallNotice, JoinFailureClass, LocalMediaView, LocalShare, ReplayNotice, SendingVideo,
    VoiceEndReason, VoiceRoom, VoiceStatus, VoiceView, call_ended_notice, join_failed_notice,
};
use semaphore_design::lounge::{self as t, SPACE_SM};
use semaphore_design::{Intensity, Mode};
use std::rc::Rc;
use std::sync::Arc;

#[derive(Clone)]
struct Scene {
    mode: Mode,
    bar: Option<CallBarModel>,
    tiles: Vec<SurfaceTile>,
    sharing: bool,
    /// Watched tiles have frames (otherwise they wait for their first).
    frames: bool,
    notice: Option<CallNotice>,
    extras: BarExtras,
    card: Option<CardScene>,
}

/// The floating card over the frame: what it shows, where, and a drag held mid-way.
#[derive(Clone)]
struct CardScene {
    model: CallCardModel,
    place: CardPlace,
    drag: Option<(f32, f32)>,
}

/// The call bar's open menus and forced width, for its stories.
#[derive(Clone, Copy, Default)]
struct BarExtras {
    soundboard: bool,
    soundboard_open: bool,
    more_open: bool,
    connection_open: bool,
    inner_width: Option<f32>,
}

/// A connected call with everything allowed: what the bar's stories edit.
fn call() -> VoiceStageModel {
    VoiceStageModel {
        voice: VoiceView {
            status: VoiceStatus::Connected,
            rights_known: true,
            room: Some(VoiceRoom::Channel {
                channel_id: "vc".into(),
                community_id: Some("c".into()),
            }),
            local: LocalMediaView {
                may_speak: true,
                may_camera: true,
                may_share: true,
                ..LocalMediaView::default()
            },
            ..VoiceView::default()
        },
        channel_name: "Squad Up".into(),
        local_quality: QualityLevel::Good,
        stats: Some(CallStats {
            rtt_ms: Some(38),
            loss_tenths: Some(2),
            jitter_ms: Some(3),
            sending: None,
        }),
        ..VoiceStageModel::default()
    }
}

fn connected() -> CallBarModel {
    CallBarModel::from_stage(&call()).expect("a call")
}

/// The bar of an edited call.
fn staged(edit: impl FnOnce(&mut VoiceStageModel)) -> Scene {
    let mut stage = call();
    edit(&mut stage);
    let mut scene = scene(|_| {});
    scene.bar = CallBarModel::from_stage(&stage);
    scene
}

fn muted(stage: &mut VoiceStageModel) {
    stage.voice.muted = true;
    stage.voice.mic_off = true;
}

fn timed_out(stage: &mut VoiceStageModel) {
    stage.voice.local.may_speak = false;
    stage.voice.local.may_camera = false;
    stage.voice.local.may_share = false;
    stage.timed_out_until = Some("3:40 PM".into());
}

fn push_to_talk(stage: &mut VoiceStageModel, held: bool) {
    stage.ptt = Some(PttState {
        held,
        key_label: "V".into(),
    });
}

fn with_extras(mut scene: Scene, extras: BarExtras) -> Scene {
    scene.extras = extras;
    scene
}

/// A connected bar with `extras`.
fn extra(bar: impl FnOnce(&mut CallBarModel), extras: BarExtras) -> Scene {
    let mut scene = scene(bar);
    scene.extras = extras;
    scene
}

fn scene(bar: impl FnOnce(&mut CallBarModel)) -> Scene {
    let mut model = connected();
    bar(&mut model);
    Scene {
        mode: Mode::Dark,
        bar: Some(model),
        tiles: Vec::new(),
        sharing: false,
        frames: true,
        notice: None,
        extras: BarExtras::default(),
        card: None,
    }
}

fn light(mut scene: Scene) -> Scene {
    scene.mode = Mode::Light;
    scene
}

fn tile(id: &str, name: &str, kind: TileKind, watched: bool) -> SurfaceTile {
    SurfaceTile {
        id: id.into(),
        name: name.into(),
        kind,
        watched,
        speaking: false,
    }
}

fn screen(watched: bool) -> SurfaceTile {
    tile("dropbear-screen", "dropbear", TileKind::Screen, watched)
}

fn camera(watched: bool) -> SurfaceTile {
    tile("pri-camera", "pri", TileKind::Camera, watched)
}

fn with_tiles(tiles: Vec<SurfaceTile>, sharing: bool) -> Scene {
    let mut scene = scene(|bar| bar.sharing_screen = sharing);
    scene.tiles = tiles;
    scene.sharing = sharing;
    scene
}

fn notice(model: CallNotice) -> Scene {
    Scene {
        mode: Mode::Dark,
        bar: None,
        tiles: Vec::new(),
        sharing: false,
        frames: false,
        notice: Some(model),
        extras: BarExtras::default(),
        card: None,
    }
}

struct Demo {
    scene: Scene,
    frames: Arc<VideoFrames>,
    card: Option<Entity<CallCard>>,
    /// The call slot's top, as the app measures it: the card's bottom-left corner clears it.
    slot_top: Rc<std::cell::Cell<Option<f32>>>,
}

impl Render for Demo {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // As the app: no card on a phone, where the surface keeps its own picture.
        let card = self
            .card
            .clone()
            .filter(|_| !crate::kit::WidthRange::current(window).is_phone());
        if let (Some(card), Some(top)) = (&card, self.slot_top.get()) {
            let foot = f32::from(window.viewport_size().height);
            card.update(cx, |card, cx| {
                card.set_bottom_clear(BottomClear::over_call_slot(foot - top), cx)
            });
        }
        div()
            .size_full()
            .relative()
            .child(self.frame(card.is_some(), cx))
            .children(card)
    }
}

impl Demo {
    fn frame(&self, beside_card: bool, cx: &mut Context<Self>) -> AppFrame {
        let s = &self.scene;
        let secondary = cx.sem().role.text_secondary;
        let left = column().gap(px(SPACE_SM)).children(
            ["general", "clips", "lfg", "memes"]
                .into_iter()
                .map(|name| text_line(t::TEXT_BODY, format!("# {name}")).text_color(secondary)),
        );
        let mut islands = ThreeIslands::new(left, "Couch Co-op", sample_centre(cx), "general")
            .phone_pane(PhonePane::Centre);
        if let Some(bar) = &s.bar {
            let controller = Arc::new(NoController);
            let x = s.extras;
            let mut call_bar = CallBar::new(bar.clone(), controller)
                .soundboard(SoundboardBar {
                    view: x.soundboard.then(crate::voice::sample_soundboard),
                    open: x.soundboard_open,
                    entrance: true,
                })
                .more_open(x.more_open)
                .connection_open(x.connection_open);
            if let Some(width) = x.inner_width {
                call_bar = call_bar.inner_width(width);
            }
            let mut stack = CallStack::new(call_bar).measure_top(self.slot_top.clone());
            let shows = if beside_card {
                shows_surface_beside_card(&s.tiles, s.sharing)
            } else {
                shows_surface(&s.tiles, s.sharing)
            };
            if shows && bar.phase != CallPhase::Connecting {
                let nothing: Act = Rc::new(|_, _| {});
                stack = stack.surface(
                    CallSurface::new(
                        s.tiles.clone(),
                        s.sharing,
                        Some(self.frames.clone()),
                        SurfaceActions {
                            watch: Rc::new(|_, _, _| {}),
                            open_stream: Rc::new(|_, _, _| {}),
                            stop_watching: Rc::new(|_, _, _| {}),
                            stop_sharing: nothing.clone(),
                            open_call_view: nothing.clone(),
                            open_watched: nothing,
                            demands: Rc::new(|_| {}),
                        },
                    )
                    .beside_card(beside_card),
                );
            }
            islands = islands.call_bar(stack);
        } else if let Some(model) = &s.notice {
            islands = islands.call_bar(VoiceNoticeBar::new(
                model.clone(),
                Some(Rc::new(|_, _| {})),
                Rc::new(|_, _| {}),
            ));
        }
        AppFrame::new(islands)
    }
}

fn demo(scene: fn() -> Scene, window: &mut Window, cx: &mut App) -> AnyView {
    let scene = scene();
    theme::apply(
        ThemeInput::new(DEFAULT_BASE, scene.mode, Intensity::Minimal),
        cx,
    );
    let frames = VideoFrames::for_window(window);
    if scene.frames {
        for (index, tile) in scene.tiles.iter().enumerate() {
            let (width, height) = match tile.kind {
                TileKind::Screen => (1280, 720),
                TileKind::Camera => (640, 480),
            };
            test_card(&frames, &tile.id, index * 37 + 11, width, height);
        }
    }
    let card = scene.card.clone().map(|card| {
        let frames = frames.clone();
        cx.new(|cx| {
            let mut view = CallCard::new(card.model, card.place, Some(frames), Rc::new(|_| {}), cx);
            if let Some(by) = card.drag {
                view.preview_move(by, cx);
            }
            view
        })
    });
    cx.new(|_| Demo {
        scene,
        frames,
        card,
        slot_top: Rc::default(),
    })
    .into()
}

/// A call with `tiles`, the first watched one on the card.
fn with_card(tiles: Vec<SurfaceTile>, card: impl FnOnce(&mut CardScene)) -> Scene {
    let mut scene = with_tiles(tiles, false);
    let first = scene
        .tiles
        .iter()
        .find(|tile| tile.watched)
        .expect("a watched tile")
        .clone();
    let mut shown = CardScene {
        model: CallCardModel {
            stream: CardStream {
                sid: first.id,
                name: first.name,
                kind: first.kind,
                speaking: false,
                audio_muted: None,
            },
            room: "Squad Up".into(),
            count: 4,
            reconnecting: false,
            always_show_controls: false,
        },
        place: CardPlace::default(),
        drag: None,
    };
    card(&mut shown);
    scene.card = Some(shown);
    scene
}

fn cameras(count: usize, watched: usize) -> Vec<SurfaceTile> {
    (0..count)
        .map(|n| {
            tile(
                &format!("camera-{n}"),
                &format!("friend{n}"),
                TileKind::Camera,
                n < watched,
            )
        })
        .collect()
}

/// The frame's notice that someone keeps voices, on its own, naming `names`.
fn replay_notice(
    names: &[&str],
    light: bool,
    zoom: f32,
    window: &mut Window,
    cx: &mut App,
) -> AnyView {
    theme::apply(
        ThemeInput::new(
            DEFAULT_BASE,
            if light { Mode::Light } else { Mode::Dark },
            Intensity::Minimal,
        ),
        cx,
    );
    window.set_ui_zoom(zoom, cx);
    let notices = names
        .iter()
        .map(|name| ReplayNotice {
            user_id: (*name).into(),
            name: (*name).into(),
            text: semaphore_core::wording::replay_includes_voices(name, false),
        })
        .collect();
    cx.new(|_| NoticeDemo(notices)).into()
}

struct NoticeDemo(Vec<ReplayNotice>);

impl Render for NoticeDemo {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().p(px(SPACE_SM)).child(ReplayNoticeBar::new(
            self.0.clone(),
            Rc::new(|_, _| {}),
            Rc::new(|_, _, _| {}),
        ))
    }
}

const LONG_NAME: &str = "Bartholomew Featherstonehaugh-Worthington the Third";

pub fn stories() -> Vec<Story> {
    macro_rules! story {
        ($name:literal, $scene:expr) => {
            Story::new($name, |_, window, cx| demo($scene, window, cx))
        };
    }
    vec![
        Story::new("shell-replay-notice", |_, window, cx| {
            replay_notice(&["Mike"], false, 1., window, cx)
        }),
        Story::new("shell-replay-notice-light", |_, window, cx| {
            replay_notice(&["Mike"], true, 1., window, cx)
        }),
        Story::new("shell-replay-notice-several", |_, window, cx| {
            replay_notice(&["Mike", "Ana", LONG_NAME], false, 1., window, cx)
        }),
        Story::new("shell-replay-notice-long-largest-text", |_, window, cx| {
            replay_notice(&[LONG_NAME], false, 2., window, cx)
        }),
        // The bar (`CallBar.stories.tsx`).
        story!("shell-call-bar-connected", || scene(|_| {})),
        story!("shell-call-bar-other-server", || scene(|bar| {
            bar.server = Some("Harbor".into())
        })),
        story!("shell-call-bar-other-server-light", || light(scene(
            |bar| { bar.server = Some("The server with a name far longer than the bar".into()) }
        ))),
        story!("shell-call-bar-connected-light", || light(scene(|_| {}))),
        story!("shell-call-bar-talking", || scene(
            |bar| bar.talking = Some("dropbear".into())
        )),
        story!("shell-call-bar-speaking", || scene(
            |bar| bar.speaking = true
        )),
        story!("shell-call-bar-recording", || {
            let mut scene = staged(|stage| stage.voice.local.screen = LocalShare::On);
            if let Some(bar) = &mut scene.bar {
                bar.replay_recording = true;
            }
            scene
        }),
        story!("shell-call-bar-muted", || staged(muted)),
        story!("shell-call-bar-muted-light", || light(staged(muted))),
        story!("shell-call-bar-server-muted", || staged(|stage| {
            stage.voice.server_muted = true;
            stage.voice.muted = true;
        })),
        story!("shell-call-bar-cannot-speak", || staged(|stage| {
            stage.voice.local.may_speak = false;
        })),
        story!("shell-call-bar-timed-out", || staged(timed_out)),
        story!("shell-call-bar-timed-out-light", || light(staged(
            timed_out
        ))),
        story!("shell-call-bar-mic-failed", || staged(|stage| stage
            .mic_failed =
            true)),
        story!("shell-call-bar-deafened", || staged(|stage| {
            stage.voice.muted = true;
            stage.voice.deafened = true;
        })),
        story!("shell-call-bar-deafened-mic-on", || staged(|stage| stage
            .voice
            .deafened =
            true)),
        story!("shell-call-bar-ptt-key", || staged(|stage| push_to_talk(
            stage, false
        ))),
        story!("shell-call-bar-ptt-key-held", || staged(|stage| {
            push_to_talk(stage, true);
        })),
        story!("shell-call-bar-ptt-muted", || staged(|stage| {
            push_to_talk(stage, false);
            muted(stage);
        })),
        story!("shell-call-bar-joining", || scene(
            |bar| bar.phase = CallPhase::Connecting
        )),
        story!("shell-call-bar-reconnecting", || staged(|stage| {
            stage.voice.status = VoiceStatus::Reconnecting;
            stage.voice.rights_known = false;
            stage.voice.local = LocalMediaView::default();
            stage.reconnect_attempt = Some(2);
        })),
        // Rejoining with push to talk: still the hold button, and nothing to hold yet.
        story!("shell-call-bar-ptt-reconnecting", || staged(|stage| {
            stage.voice.status = VoiceStatus::Reconnecting;
            stage.voice.rights_known = false;
            stage.voice.local = LocalMediaView::default();
            stage.reconnect_attempt = Some(2);
            push_to_talk(stage, false);
        })),
        story!("shell-call-bar-long-name", || scene(|bar| {
            bar.room = "The extremely long voice room name for the Friday night raid".into();
            bar.talking = Some("a-person-with-a-very-long-display-name".into());
        })),
        story!("shell-call-bar-dm", || scene(|bar| {
            bar.room = "pri".into();
            bar.is_dm = true;
        })),
        // Row two's Camera and Share, More, and the connection's bars.
        story!("shell-call-bar-camera-on", || staged(|stage| stage
            .voice
            .local
            .camera =
            LocalShare::On)),
        story!("shell-call-bar-sharing", || staged(|stage| stage
            .voice
            .local
            .screen =
            LocalShare::On)),
        story!("shell-call-bar-share-failed", || staged(|stage| {
            stage.voice.local.screen = LocalShare::Failed {
                message: "the picker was closed".into(),
            };
        })),
        story!("shell-call-bar-shares-not-allowed", || staged(|stage| {
            stage.voice.local.may_camera = false;
            stage.voice.local.may_share = false;
        })),
        story!("shell-call-bar-more-open", || extra(
            |_| {},
            BarExtras {
                soundboard: true,
                more_open: true,
                ..BarExtras::default()
            }
        )),
        story!("shell-call-bar-more-open-light", || light(extra(
            |_| {},
            BarExtras {
                soundboard: true,
                more_open: true,
                ..BarExtras::default()
            }
        ))),
        story!("shell-call-bar-more-open-replay", || extra(
            |bar| bar.replay_recording = true,
            BarExtras {
                soundboard: true,
                more_open: true,
                ..BarExtras::default()
            }
        )),
        story!("shell-call-bar-more-open-dm", || extra(
            |bar| {
                bar.room = "pri".into();
                bar.is_dm = true;
            },
            BarExtras {
                more_open: true,
                ..BarExtras::default()
            }
        )),
        story!("shell-call-bar-soundboard", || extra(
            |_| {},
            BarExtras {
                soundboard: true,
                soundboard_open: true,
                ..BarExtras::default()
            }
        )),
        story!("shell-call-bar-narrow-folded", || with_extras(
            staged(|stage| stage.voice.local.camera = LocalShare::On),
            BarExtras {
                more_open: true,
                inner_width: Some(180.),
                ..BarExtras::default()
            }
        )),
        story!("shell-call-bar-no-stats-yet", || scene(|bar| {
            bar.quality = QualityLevel::Unknown;
            bar.stats = None;
        })),
        story!("shell-call-bar-poor", || extra(
            |bar| {
                bar.quality = QualityLevel::Poor;
                bar.stats = Some(CallStats {
                    rtt_ms: Some(240),
                    loss_tenths: Some(48),
                    jitter_ms: Some(31),
                    sending: None,
                });
            },
            BarExtras {
                connection_open: true,
                ..BarExtras::default()
            }
        )),
        story!("shell-call-bar-bad", || scene(|bar| {
            bar.quality = QualityLevel::Lost;
            bar.stats = Some(CallStats {
                rtt_ms: Some(900),
                loss_tenths: Some(214),
                jitter_ms: Some(120),
                sending: None,
            });
        })),
        story!("shell-call-bar-connection", || extra(
            |_| {},
            BarExtras {
                connection_open: true,
                ..BarExtras::default()
            }
        )),
        story!("shell-call-bar-connection-light", || light(extra(
            |_| {},
            BarExtras {
                connection_open: true,
                ..BarExtras::default()
            }
        ))),
        story!("shell-call-bar-connection-sending", || with_extras(
            staged(|stage| {
                stage.voice.local.camera = LocalShare::On;
                if let Some(stats) = &mut stage.stats {
                    stats.sending = Some(SendingVideo {
                        width: 1920,
                        height: 1080,
                        fps: 30,
                    });
                }
            }),
            BarExtras {
                connection_open: true,
                ..BarExtras::default()
            }
        )),
        // The surface (`CallSurface.stories.tsx`).
        story!("shell-call-surface-screen", || with_tiles(
            vec![screen(true)],
            false
        )),
        story!("shell-call-surface-screen-light", || light(with_tiles(
            vec![screen(true)],
            false
        ))),
        story!("shell-call-surface-camera", || with_tiles(
            vec![camera(true)],
            false
        )),
        story!("shell-call-surface-two-tiles", || with_tiles(
            vec![screen(true), camera(true)],
            false
        )),
        story!("shell-call-surface-four-tiles", || with_tiles(
            cameras(4, 4),
            false
        )),
        story!("shell-call-surface-subscribing", || {
            let mut scene = with_tiles(vec![screen(true)], false);
            scene.frames = false;
            scene
        }),
        story!("shell-call-surface-own-share", || with_tiles(
            Vec::new(),
            true
        )),
        story!("shell-call-surface-own-share-light", || light(with_tiles(
            Vec::new(),
            true
        ))),
        story!("shell-call-surface-not-watched", || with_tiles(
            vec![screen(false), camera(false)],
            false
        )),
        story!("shell-call-surface-not-watched-light", || light(
            with_tiles(vec![screen(false), camera(false)], false)
        )),
        // The reported case: one share watched, two more offered, one with a long name. The
        // column shows the picture (Open and X on it) and two-line rows; the phone, rows only.
        story!("shell-call-surface-away-watching", || with_tiles(
            vec![
                tile("dropbear-screen", "dropbear", TileKind::Screen, true),
                tile("aiko-screen", "aiko", TileKind::Screen, false),
                tile(
                    "wombat-screen",
                    "wombat_of_the_eternal_couch",
                    TileKind::Screen,
                    false
                ),
            ],
            false
        )),
        story!("shell-call-surface-ten-cameras", || with_tiles(
            cameras(10, 0),
            false
        )),
        story!("shell-call-surface-mixed", || with_tiles(
            vec![screen(true), camera(false)],
            true
        )),
        story!("shell-call-surface-long-name-everything", || {
            let mut scene = with_tiles(
                vec![
                    tile(
                        "long-screen",
                        "a-person-with-a-very-long-display-name",
                        TileKind::Screen,
                        true,
                    ),
                    tile(
                        "long-camera",
                        "another-person-with-a-long-name",
                        TileKind::Camera,
                        false,
                    ),
                ],
                true,
            );
            if let Some(bar) = &mut scene.bar {
                bar.room = "The extremely long voice room name for the Friday night raid".into();
            }
            scene
        }),
        // The floating call card, away from the call view while watching.
        story!("shell-call-card-screen", || with_card(
            vec![screen(true)],
            |_| {}
        )),
        story!("shell-call-card-screen-light", || light(with_card(
            vec![screen(true)],
            |_| {}
        ))),
        story!("shell-call-card-camera", || with_card(
            vec![camera(true)],
            |_| {}
        )),
        story!("shell-call-card-controls", || with_card(
            vec![screen(true)],
            |card| {
                card.model.always_show_controls = true;
                card.model.stream.audio_muted = Some(false);
            }
        )),
        story!("shell-call-card-controls-light", || light(with_card(
            vec![screen(true)],
            |card| {
                card.model.always_show_controls = true;
                card.model.stream.audio_muted = Some(false);
            }
        ))),
        story!("shell-call-card-stream-muted", || with_card(
            vec![screen(true)],
            |card| {
                card.model.always_show_controls = true;
                card.model.stream.audio_muted = Some(true);
            }
        )),
        story!("shell-call-card-dragging", || with_card(
            vec![screen(true)],
            |card| card.drag = Some((-420., -260.))
        )),
        story!("shell-call-card-top-left-min", || with_card(
            vec![camera(true)],
            |card| card.place = CardPlace {
                corner: CardCorner::TopLeft,
                width: CARD_MIN_WIDTH,
                ..CardPlace::default()
            }
        )),
        story!("shell-call-card-max", || with_card(
            vec![screen(true)],
            |card| { card.place.width = CARD_MAX_WIDTH }
        )),
        story!("shell-call-card-reconnecting", || {
            let mut scene = with_card(vec![screen(true)], |card| card.model.reconnecting = true);
            if let Some(bar) = &mut scene.bar {
                bar.phase = CallPhase::Reconnecting(2);
            }
            scene
        }),
        // The card plays one; the surface keeps the rest: one more watched, one offered.
        story!("shell-call-card-with-surface", || with_card(
            vec![
                screen(true),
                camera(true),
                tile("aiko-screen", "aiko", TileKind::Screen, false),
            ],
            |_| {}
        )),
        // Bottom left over the two-row bar (soundboard on) and the surface's rows: it sits above.
        story!("shell-call-card-bottom-left-surface", || {
            let mut scene = with_card(
                vec![
                    screen(true),
                    camera(true),
                    tile("aiko-screen", "aiko", TileKind::Screen, false),
                ],
                |card| card.place.corner = CardCorner::BottomLeft,
            );
            scene.extras.soundboard = true;
            scene
        }),
        // Minimised to a pill: the stream goes on, with no picture.
        story!("shell-call-card-minimised", || with_card(
            vec![screen(true)],
            |card| card.place.minimised = true
        )),
        story!("shell-call-card-minimised-light", || light(with_card(
            vec![screen(true)],
            |card| card.place.minimised = true
        ))),
        story!("shell-call-card-minimised-long-name", || with_card(
            vec![tile(
                "long-screen",
                "a-person-with-a-very-long-display-name",
                TileKind::Screen,
                true,
            )],
            |card| {
                card.place.minimised = true;
                card.model.stream.audio_muted = Some(true);
            }
        )),
        story!("shell-call-card-long-name", || with_card(
            vec![tile(
                "long-screen",
                "a-person-with-a-very-long-display-name",
                TileKind::Screen,
                true,
            )],
            |card| card.model.room =
                "The extremely long voice room name for the Friday night raid".into()
        )),
        // The voice notice.
        story!("shell-voice-notice-join-failed", || notice(
            join_failed_notice(JoinFailureClass::Unknown)
        )),
        story!("shell-voice-notice-join-failed-light", || light(notice(
            join_failed_notice(JoinFailureClass::Unknown)
        ))),
        story!("shell-voice-notice-join-media-unreachable", || notice(
            join_failed_notice(JoinFailureClass::MediaUnreachable)
        )),
        story!("shell-voice-notice-join-permission", || notice(
            join_failed_notice(JoinFailureClass::Permission)
        )),
        story!("shell-voice-notice-join-not-found", || notice(
            join_failed_notice(JoinFailureClass::NotFound)
        )),
        story!("shell-voice-notice-lost-connection", || notice(ended(
            VoiceEndReason::ReconnectFailed
        ))),
        story!("shell-voice-notice-ended", || notice(ended(
            VoiceEndReason::Other
        ))),
        story!("shell-voice-notice-ended-elsewhere", || notice(ended(
            VoiceEndReason::DuplicateIdentity
        ))),
        story!("shell-voice-notice-ended-removed", || notice(ended(
            VoiceEndReason::ParticipantRemoved
        ))),
        story!("shell-voice-notice-ended-declined", || notice(ended(
            VoiceEndReason::CallDeclined
        ))),
        story!("shell-voice-notice-ended-declined-light", || light(notice(
            ended(VoiceEndReason::CallDeclined)
        ))),
    ]
}

/// A call that ended for `reason`.
fn ended(reason: VoiceEndReason) -> CallNotice {
    call_ended_notice(reason)
}
