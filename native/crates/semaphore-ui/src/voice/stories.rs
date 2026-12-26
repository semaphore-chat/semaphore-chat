//! Fixtures for rig-shot. Video tiles draw generated NV12 through the same path real frames take;
//! the real thing is in `semaphore-media-livekit`'s voice rig, whose screenshots show live tracks.

use super::frames::VideoFrames;
use super::model::{
    CallViewPrefs, NoController, PttState, QualityLevel, StageMode, StageView, StreamKind,
    TileFilter, VoiceStageModel, Watch, WatchSet,
};
use super::picker::{
    PickerModel, PickerSource, ShareDialogActions, ShareDialogModel, ShareMode, ShareReplay,
    UploadEstimate, thumbnail_image,
};
use super::stage::VoiceStage;
use crate::stories::{Story, StoryEnv};
use crate::theme::{self, DEFAULT_BASE, ThemeInput};
use gpui_kit::*;
use semaphore_core::model::{
    LocalMediaView, LocalShare, ParticipantView, ShareResolution, UserView, VideoTrackView,
    VoiceRoom, VoiceStatus, VoiceView,
};
use semaphore_core::platform::{CaptureKind, Thumbnail};
use semaphore_design::{Intensity, Mode};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

const NAMES: [&str; 12] = [
    "Maya Chen",
    "Tobias Weber",
    "Priya Raman",
    "Lucas Moreau",
    "Ana Souza",
    "Jonas Berg",
    "Fatima Khan",
    "Oliver Grant",
    "Yuki Tanaka",
    "Sofia Rossi",
    "Daniel Okafor",
    "Elena Petrova",
];

pub(super) fn person(index: usize) -> ParticipantView {
    let name = NAMES[index % NAMES.len()];
    let identity = name.to_lowercase().replace(' ', ".");
    ParticipantView {
        identity: identity.clone(),
        user: UserView {
            id: identity.clone(),
            username: identity,
            display_name: Some(name.to_owned()),
            avatar_file_id: None,
        },
        is_self: index == 0,
        ..ParticipantView::default()
    }
}

pub(super) fn camera(index: usize) -> Option<VideoTrackView> {
    Some(VideoTrackView {
        track_sid: format!("TR_cam{index}"),
        width: 1280,
        height: 720,
    })
}

pub(super) fn model(people: Vec<ParticipantView>) -> VoiceStageModel {
    VoiceStageModel {
        voice: VoiceView {
            status: VoiceStatus::Connected,
            rights_known: true,
            channel_id: Some("general-voice".into()),
            muted: false,
            deafened: false,
            participants: people,
            local: LocalMediaView {
                may_camera: true,
                may_share: true,
                may_speak: true,
                ..LocalMediaView::default()
            },
            ..VoiceView::default()
        },
        channel_name: "general-voice".into(),
        is_dm: false,
        quality: HashMap::new(),
        local_quality: QualityLevel::Excellent,
        reconnect_attempt: None,
        ptt: None,
        always_show_overlays: true,
        watched: WatchSet::new(),
        timed_out_until: None,
        mic_failed: false,
        stats: Some(super::CallStats {
            rtt_ms: Some(38),
            loss_tenths: Some(2),
            jitter_ms: Some(3),
            sending: None,
        }),
    }
}

/// Everyone's streams watched, as most stories show them: a picture rather than a Watch tile.
pub(super) fn watch_everyone(model: &mut VoiceStageModel) {
    for person in model.voice.participants.iter().filter(|p| !p.is_self) {
        if person.camera.is_some() {
            model
                .watched
                .insert(Watch::new(&person.identity, StreamKind::Camera));
        }
        if person.screen_share.is_some() {
            model
                .watched
                .insert(Watch::new(&person.identity, StreamKind::Screen));
        }
    }
}

/// A camera's worth of test card: a hue per person and a brightness ramp, so stretching, colour and
/// rounded corners can all be judged by eye. The settings page's camera test uses it too, as a
/// stand-in for a live camera.
pub(crate) fn test_card(frames: &VideoFrames, sid: &str, seed: usize, width: u32, height: u32) {
    let (w, h) = (width as usize, height as usize);
    let mut y = vec![0u8; w * h];
    for row in 0..h {
        for col in 0..w {
            let base = 60 + (col * 120 / w) as u32 + (row * 60 / h) as u32;
            // A diagonal band, so tearing or a wrong stride would be obvious.
            let band = (col + row * 2) / 64 % 2 == 0;
            y[row * w + col] = (base + if band { 12 } else { 0 }) as u8;
        }
    }
    let angle = seed as f32 * 2.399963;
    let (u, v) = (128.0 + 60.0 * angle.cos(), 128.0 + 60.0 * angle.sin());
    let uv_stride = w.div_ceil(2) * 2;
    let mut uv = vec![0u8; uv_stride * h.div_ceil(2)];
    for pair in uv.as_chunks_mut::<2>().0 {
        pair[0] = u as u8;
        pair[1] = v as u8;
    }
    frames.push(
        sid,
        &Nv12Frame {
            width,
            height,
            y: &y,
            y_stride: width,
            uv: &uv,
            uv_stride: uv_stride as u32,
        },
    );
}

/// Test cards for every camera and screen in the model.
pub(super) fn push_cards(frames: &VideoFrames, model: &VoiceStageModel) {
    for participant in &model.voice.participants {
        for (index, track) in [&participant.camera, &participant.screen_share]
            .iter()
            .enumerate()
        {
            if let Some(track) = track {
                let seed = track
                    .track_sid
                    .bytes()
                    .fold(index * 7, |acc, byte| acc + usize::from(byte));
                test_card(frames, &track.track_sid, seed, track.width, track.height);
            }
        }
    }
}

pub(super) fn stage_entity(
    mut model: VoiceStageModel,
    window: &mut Window,
    cx: &mut App,
) -> Entity<VoiceStage> {
    watch_everyone(&mut model);
    stage_entity_as_is(model, window, cx)
}

/// The stage with only what `model` says is watched.
pub(super) fn stage_entity_as_is(
    model: VoiceStageModel,
    window: &mut Window,
    cx: &mut App,
) -> Entity<VoiceStage> {
    let frames = VideoFrames::for_window(window);
    push_cards(&frames, &model);
    let controller = Arc::new(NoController);
    cx.new(|cx| VoiceStage::new(model, frames, controller, window, cx))
}

fn stage(model: VoiceStageModel, window: &mut Window, cx: &mut App) -> AnyView {
    stage_entity(model, window, cx).into()
}

/// `count` people on camera, the first one speaking, the fourth muted.
fn cameras(count: usize) -> Vec<ParticipantView> {
    (0..count)
        .map(|index| {
            let mut p = person(index);
            p.camera = camera(index);
            p.speaking = index == 1;
            p.muted = index == 3;
            p
        })
        .collect()
}

/// A short, wide stage: a call in a window squeezed to a few hundred pixels of height. Four tiles
/// shrink to fit it side by side; nothing scrolls.
struct ShortStage {
    stage: AnyView,
}

impl Render for ShortStage {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .child(div().w_full().h(px(260.)).child(self.stage.clone()))
    }
}

fn grid_short(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    let stage = stage(model(cameras(4)), window, cx);
    cx.new(|_| ShortStage { stage }).into()
}

fn server_muted(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    let mut people = cameras(4);
    // One self-muted (the fourth) and one muted by a moderator: the red mark.
    people[2].server_muted = true;
    stage(model(people), window, cx)
}

/// More people than a phone shows as tiles, some keeping voices while muted or deafened.
fn replay_marks(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    let mut people: Vec<ParticipantView> = (0..8).map(person).collect();
    for (index, someone) in people.iter_mut().enumerate().take(4) {
        someone.replay_label = Some("Replay includes voices".into());
        someone.muted = index == 1;
        someone.deafened = index == 2;
        someone.server_muted = index == 3;
    }
    stage(model(people), window, cx)
}

fn empty(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    let mut m = model(Vec::new());
    m.voice.status = VoiceStatus::Connecting;
    stage(m, window, cx)
}

fn one(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    stage(model(vec![person(0)]), window, cx)
}

fn two(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    stage(model(cameras(2)), window, cx)
}

fn two_light(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    light(cx);
    stage(model(cameras(2)), window, cx)
}

fn four(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    stage(model(cameras(4)), window, cx)
}

fn four_light(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    light(cx);
    stage(model(cameras(4)), window, cx)
}

fn nine(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    stage(model(cameras(9)), window, cx)
}

fn nine_light(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    light(cx);
    stage(model(cameras(9)), window, cx)
}

fn ten(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    stage(model(cameras(10)), window, cx)
}

fn avatars(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    avatars_stage(window, cx)
}

fn avatars_light(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    light(cx);
    avatars_stage(window, cx)
}

fn avatars_stage(window: &mut Window, cx: &mut App) -> AnyView {
    let mut people: Vec<_> = (0..4).map(person).collect();
    people[1].speaking = true;
    people[2].muted = true;
    people[3].muted = true;
    people[3].deafened = true;
    stage(model(people), window, cx)
}

/// Three people with no video, one talking: the speaking ring and the name pills alone.
fn speaking(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    speaking_stage(window, cx)
}

fn speaking_light(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    light(cx);
    speaking_stage(window, cx)
}

fn speaking_stage(window: &mut Window, cx: &mut App) -> AnyView {
    let mut people: Vec<_> = (0..3).map(person).collect();
    people[1].speaking = true;
    stage(model(people), window, cx)
}

/// Our camera is off while the others are on: the self tile is an avatar.
fn camera_off(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    stage(camera_model(4, LocalShare::Off), window, cx)
}

fn camera_off_light(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    light(cx);
    stage(camera_model(4, LocalShare::Off), window, cx)
}

fn muted(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    muted_stage(window, cx)
}

fn muted_light(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    light(cx);
    muted_stage(window, cx)
}

fn muted_stage(window: &mut Window, cx: &mut App) -> AnyView {
    let mut m = model(cameras(4));
    m.voice.muted = true;
    m.voice.mic_off = true;
    m.voice.participants[0].muted = true;
    stage(m, window, cx)
}

fn failed(message: &str) -> LocalShare {
    LocalShare::Failed {
        message: message.into(),
    }
}

/// `count` people on camera, with our own camera on as the engine reports it: a track under our
/// publication's sid, which the preview frames go to.
fn camera_model(count: usize, camera: LocalShare) -> VoiceStageModel {
    let mut people = cameras(count);
    if camera != LocalShare::On {
        people[0].camera = None;
    }
    let mut m = model(people);
    m.voice.local.camera = camera;
    m
}

fn camera_starting(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    stage(camera_model(4, LocalShare::Starting), window, cx)
}

fn camera_on(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    stage(camera_model(4, LocalShare::On), window, cx)
}

fn camera_failed(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    stage(
        camera_model(4, failed("the camera is in use by another application")),
        window,
        cx,
    )
}

/// Our own screen, as the engine reports it: a track on our own participant, on the main stage.
fn own_share(screen_audio: LocalShare) -> VoiceStageModel {
    let mut people = cameras(4);
    people[0].screen_share = Some(VideoTrackView {
        track_sid: "TR_own_screen".into(),
        width: 1920,
        height: 1080,
    });
    let mut m = model(people);
    m.voice.local.screen = LocalShare::On;
    m.voice.local.screen_audio = screen_audio;
    m
}

fn share_starting(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    let mut m = model(cameras(4));
    m.voice.local.screen = LocalShare::Starting;
    m.voice.local.screen_audio = LocalShare::Starting;
    stage(m, window, cx)
}

fn share_on_self(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    stage(own_share(LocalShare::On), window, cx)
}

fn share_audio_failed(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    stage(
        own_share(failed("no PipeWire session to capture from")),
        window,
        cx,
    )
}

fn share_failed(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    let mut m = model(cameras(4));
    m.voice.local.screen = failed("the screen picker was closed");
    stage(m, window, cx)
}

/// A call whose permissions send neither: both buttons stay, greyed.
fn no_permission(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    let mut m = model(cameras(4));
    m.voice.local.may_camera = false;
    m.voice.local.may_share = false;
    stage(m, window, cx)
}

/// Long reasons must truncate in the bar, not push the buttons off it.
fn long_failure(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    let mut m = model(cameras(4));
    m.voice.local.screen = failed(
        "the capture backend refused the request because the compositor does not expose a \
         screencast interface on this session",
    );
    stage(m, window, cx)
}

/// A screen-ish test pattern, BGRA.
fn fake_thumbnail(seed: u32, width: u32, height: u32) -> Thumbnail {
    let mut bgra = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            let bar = y < height / 10;
            let (b, g, r) = if bar {
                (40, 40, 48)
            } else {
                (
                    (60 + (seed * 50) % 150 + x * 40 / width) as u8,
                    (70 + y * 80 / height) as u8,
                    (90 + (seed * 90) % 120) as u8,
                )
            };
            bgra.extend([b, g, r, 255]);
        }
    }
    Thumbnail {
        width,
        height,
        bgra,
    }
}

fn picker_sources() -> Vec<PickerSource> {
    let mut sources = Vec::new();
    for (index, name) in ["Screen 1", "Screen 2"].iter().enumerate() {
        sources.push(PickerSource {
            id: format!("screen-{index}"),
            name: (*name).into(),
            kind: CaptureKind::Screen,
            image: thumbnail_image(&fake_thumbnail(index as u32, 320, 180)),
            size: Some([(2560, 1440), (1920, 1080)][index]),
        });
    }
    let windows = [
        "Semaphore Chat",
        "Terminal",
        "A document with a very long title that needs to be truncated - Editor",
        "Browser",
        "Music",
    ];
    for (index, name) in windows.iter().enumerate() {
        sources.push(PickerSource {
            id: format!("window-{index}"),
            name: (*name).into(),
            kind: CaptureKind::Window,
            // One without a thumbnail: a minimised window has none.
            image: (index != 4)
                .then(|| thumbnail_image(&fake_thumbnail(index as u32 + 3, 320, 200)))
                .flatten(),
            size: (index != 4).then_some((1920, 1080)),
        });
    }
    sources
}

/// The share dialog over a call, as the app shows it.
struct ShareStory {
    stage: AnyView,
    share: ShareDialogModel,
}

impl Render for ShareStory {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let actions = ShareDialogActions {
            on_resolution: Rc::new(|_, _, _| {}),
            on_fps: Rc::new(|_, _, _| {}),
            on_audio: Rc::new(|_, _, _| {}),
            on_tab: Rc::new(|_, _, _| {}),
            on_select: Rc::new(|_, _, _| {}),
            on_portal_again: Rc::new(|_, _, _| {}),
            on_share: Rc::new(|_, _| {}),
            on_cancel: Rc::new(|_, _| {}),
        };
        div()
            .size_full()
            .relative()
            .child(self.stage.clone())
            .child(super::picker::share_dialog(
                &self.share,
                actions,
                window,
                cx,
            ))
    }
}

fn share_story(share: ShareDialogModel, window: &mut Window, cx: &mut App) -> AnyView {
    let mut m = model(cameras(4));
    m.voice.local.screen = LocalShare::Starting;
    let stage = stage(m, window, cx);
    cx.new(|_| ShareStory { stage, share }).into()
}

fn grid_share(tab: Option<CaptureKind>, selected: Option<&str>) -> ShareDialogModel {
    let mut picker = PickerModel::ready(picker_sources());
    if let Some(tab) = tab {
        picker.set_tab(tab);
    }
    if let Some(id) = selected {
        picker.select(id);
    }
    let mut model = ShareDialogModel::new(
        ShareResolution::P1080,
        30,
        true,
        true,
        ShareMode::Listed(picker),
    );
    model.upload = Some(UploadEstimate {
        // Nothing picked yet: the 1080p box is a ceiling.
        at_most: selected.is_none(),
        ..UPLOAD_1080P30
    });
    model
}

/// What the app works out for 1080p at 30 fps (`upload_estimate`, pinned by its test).
const UPLOAD_1080P30: UploadEstimate = UploadEstimate {
    bits_per_second: 7_700_000,
    width: 1920,
    height: 1080,
    at_most: false,
};

fn portal_share(audio_supported: bool) -> ShareDialogModel {
    let mut model = ShareDialogModel::new(
        ShareResolution::P1080,
        30,
        audio_supported,
        audio_supported,
        ShareMode::Portal,
    );
    // The portal picks later: the 1080p box is a ceiling.
    model.upload = Some(UploadEstimate {
        at_most: true,
        ..UPLOAD_1080P30
    });
    model
}

/// Wayland after a share the portal can restore.
fn again_share(again: bool) -> ShareDialogModel {
    let mut model = portal_share(true);
    model.offer_again();
    model.set_portal_again(again);
    model
}

fn share_dialog_again(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    share_story(again_share(true), window, cx)
}

fn share_dialog_something_else(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    share_story(again_share(false), window, cx)
}

/// A 1440p screen picked, at 1440p and 60 fps: 4K is bigger than it, so it's greyed out.
fn share_dialog_presets(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    let mut model = grid_share(None, Some("screen-0"));
    model.set_resolution(super::ShareResolutionChoice::P1440);
    model.set_fps(60);
    model.upload = Some(UploadEstimate {
        bits_per_second: 17_400_000,
        width: 2560,
        height: 1440,
        at_most: false,
    });
    share_story(model, window, cx)
}

/// Wayland at Source: no size to go by until the portal has picked.
fn share_dialog_source(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    let mut model = portal_share(true);
    model.set_resolution(super::ShareResolutionChoice::Source);
    model.upload = None;
    share_story(model, window, cx)
}

fn picker(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    share_story(grid_share(None, Some("screen-1")), window, cx)
}

fn picker_windows(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    share_story(
        grid_share(Some(CaptureKind::Window), Some("window-2")),
        window,
        cx,
    )
}

fn picker_loading(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    share_story(
        ShareDialogModel::new(
            ShareResolution::P1080,
            30,
            true,
            true,
            ShareMode::Listed(PickerModel::loading()),
        ),
        window,
        cx,
    )
}

fn picker_empty(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    share_story(
        ShareDialogModel::new(
            ShareResolution::P1080,
            30,
            true,
            true,
            ShareMode::Listed(PickerModel::ready(Vec::new())),
        ),
        window,
        cx,
    )
}

fn picker_error(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    share_story(
        ShareDialogModel::new(
            ShareResolution::P1080,
            30,
            true,
            true,
            ShareMode::Listed(PickerModel::failed(
                "the X server refused the connection".into(),
            )),
        ),
        window,
        cx,
    )
}

/// Replays recorded on this computer: what a 1080p60 one takes, and how much of it fits.
fn replay_share(minutes: u32, limit_bytes: Option<u64>) -> ShareDialogModel {
    let mut model = portal_share(true);
    model.set_fps(60);
    model.upload = Some(UploadEstimate {
        bits_per_second: 12_100_000,
        at_most: true,
        ..UPLOAD_1080P30
    });
    model.replay = Some(ShareReplay {
        minutes,
        bits_per_second: Some(9_128_000),
        limit_bytes,
    });
    model
}

const GIB: u64 = 1024 * 1024 * 1024;

fn share_dialog_replay_fits(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    share_story(replay_share(10, Some(GIB)), window, cx)
}

fn share_dialog_replay_over(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    share_story(replay_share(20, Some(GIB)), window, cx)
}

fn share_dialog_replay_no_limit(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    share_story(replay_share(20, None), window, cx)
}

fn share_dialog_replay_over_light(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    light(cx);
    share_story(replay_share(20, Some(GIB)), window, cx)
}

fn share_dialog(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    share_story(portal_share(true), window, cx)
}

fn share_dialog_no_audio(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    share_story(portal_share(false), window, cx)
}

fn share_dialog_grid(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    share_story(grid_share(None, None), window, cx)
}

fn share_dialog_grid_selected(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    share_story(
        grid_share(Some(CaptureKind::Window), Some("window-2")),
        window,
        cx,
    )
}

fn light(cx: &mut App) {
    theme::apply(
        ThemeInput::new(DEFAULT_BASE, Mode::Light, Intensity::Minimal),
        cx,
    );
}

fn share_dialog_light(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    light(cx);
    share_story(portal_share(true), window, cx)
}

fn share_dialog_grid_light(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    light(cx);
    share_story(grid_share(None, None), window, cx)
}

fn share_dialog_grid_selected_light(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    light(cx);
    share_story(
        grid_share(Some(CaptureKind::Window), Some("window-2")),
        window,
        cx,
    )
}

fn self_preview(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    stage(own_share(LocalShare::On), window, cx)
}

fn self_preview_light(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    light(cx);
    stage(own_share(LocalShare::On), window, cx)
}

fn deafened(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    let mut m = model(cameras(4));
    m.voice.muted = true;
    m.voice.mic_off = true;
    m.voice.deafened = true;
    m.voice.participants[0].muted = true;
    m.voice.participants[0].deafened = true;
    m.voice.participants[2].deafened = true;
    m.voice.participants[2].muted = true;
    stage(m, window, cx)
}

fn reconnecting(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    let mut m = model(cameras(4));
    m.voice.status = VoiceStatus::Reconnecting;
    m.reconnect_attempt = Some(3);
    m.local_quality = QualityLevel::Lost;
    m.quality.insert("lucas.moreau".into(), QualityLevel::Lost);
    m.quality.insert("priya.raman".into(), QualityLevel::Poor);
    stage(m, window, cx)
}

fn screen_share(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    screen_share_stage(window, cx)
}

fn screen_share_light(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    light(cx);
    screen_share_stage(window, cx)
}

fn screen_share_stage(window: &mut Window, cx: &mut App) -> AnyView {
    let mut people = cameras(9);
    people[2].screen_share = Some(VideoTrackView {
        track_sid: "TR_screen".into(),
        width: 1920,
        height: 1080,
    });
    stage(model(people), window, cx)
}

fn ptt_held(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    let mut m = model(cameras(2));
    m.ptt = Some(PttState {
        held: true,
        key_label: "Space".into(),
    });
    stage(m, window, cx)
}

fn ptt_idle(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    let mut m = model(cameras(2));
    m.ptt = Some(PttState {
        held: false,
        key_label: "Space".into(),
    });
    stage(m, window, cx)
}

/// Nine on camera, Priya sharing her screen with its audio: the call as it opens on the grid.
fn sharing_call() -> VoiceStageModel {
    let mut people = cameras(5);
    people[2].screen_share = Some(VideoTrackView {
        track_sid: "TR_screen".into(),
        width: 1920,
        height: 1080,
    });
    people[2].screen_share_audio = true;
    people[2].screen_share_volume_percent = 100;
    model(people)
}

const SHARE_KEY: &str = "priya.raman-screen";

fn stage_with_view(
    model: VoiceStageModel,
    view: StageView,
    window: &mut Window,
    cx: &mut App,
) -> AnyView {
    let stage = stage_entity(model, window, cx);
    stage.update(cx, |stage, cx| stage.set_view(view, cx));
    stage.into()
}

/// A share doesn't take the stage: the grid stays until the layout buttons say otherwise. The
/// pointer is over the share: Stop watching and Fill, and its audio's speaker bottom-right.
fn share_grid(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    let stage = stage_entity(sharing_call(), window, cx);
    stage.update(cx, |stage, cx| {
        stage.set_hovered(Some(SHARE_KEY.into()), cx)
    });
    stage.into()
}

fn sidebar(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    let mut view = StageView::default();
    view.pin(SHARE_KEY);
    let stage = stage_with_view(sharing_call(), view, window, cx);
    // The pointer over a camera in the strip: Stop watching and Fill.
    let stage: Entity<VoiceStage> = stage.downcast().expect("the stage");
    stage.update(cx, |stage, cx| {
        stage.set_hovered(Some("tobias.weber-camera".into()), cx)
    });
    stage.into()
}

/// A small window (480x360): the share, with sound and a poor connection, sits in the narrow strip
/// with the pointer on it. Its tile has Stop watching, Fill and the quality mark, and no volume
/// control (that stays on the large tile and in the right-click menu).
fn sidebar_strip_hover(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    let mut call = sharing_call();
    call.quality
        .insert("priya.raman".into(), QualityLevel::Poor);
    let mut view = StageView::default();
    view.pin("tobias.weber-camera");
    let stage = stage_with_view(call, view, window, cx);
    let stage: Entity<VoiceStage> = stage.downcast().expect("the stage");
    stage.update(cx, |stage, cx| {
        stage.set_hovered(Some(SHARE_KEY.into()), cx)
    });
    stage.into()
}

/// The share alone, its audio muted from the tile.
fn spotlight(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    let mut call = sharing_call();
    call.voice.participants[2].screen_share_volume_percent = 0;
    let mut view = StageView::default();
    view.toggle_spotlight(SHARE_KEY);
    assert_eq!(view.mode, StageMode::Spotlight);
    stage_with_view(call, view, window, cx)
}

/// Spotlight on a watched camera while shares start out of sight: a row over the stage says so,
/// with Watch and Dismiss. `sharers` of them share, none watched.
fn spotlight_with_new_shares(sharers: usize, window: &mut Window, cx: &mut App) -> AnyView {
    let mut people = cameras(2);
    for index in 0..sharers {
        let mut sharer = person(2 + index);
        sharer.screen_share = Some(VideoTrackView {
            track_sid: format!("TR_new_share_{index}"),
            width: 1920,
            height: 1080,
        });
        people.push(sharer);
    }
    let mut call = model(people);
    // The two cameras are open; the shares are not.
    for person in call
        .voice
        .participants
        .iter()
        .filter(|p| p.camera.is_some())
    {
        call.watched
            .insert(Watch::new(&person.identity, StreamKind::Camera));
    }
    let main = Watch::new(&call.voice.participants[0].identity, StreamKind::Camera).tile_key();
    let view = StageView {
        mode: StageMode::Spotlight,
        spotlit: Some(main),
        ..StageView::default()
    };
    let stage = stage_entity_as_is(call, window, cx);
    stage.update(cx, |stage, cx| stage.set_view(view, cx));
    stage.into()
}

fn spotlight_new_share(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    spotlight_with_new_shares(1, window, cx)
}

/// More shares than rows: two of them, then "and 2 more", which opens the grid.
fn spotlight_new_shares_many(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    spotlight_with_new_shares(4, window, cx)
}

/// Cameras that are on but not opened, one of them talking: the ring on its "Click to watch" tile.
fn speaking_unwatched_camera(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    let call = model(cameras(4));
    stage_entity_as_is(call, window, cx).into()
}

/// Nothing watched yet: every camera and the share are Watch tiles, and nothing is asked for.
fn share_unwatched(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    stage_entity_as_is(sharing_call(), window, cx).into()
}

fn fill(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    let view = StageView {
        fill: Some(SHARE_KEY.into()),
        ..StageView::default()
    };
    stage_with_view(sharing_call(), view, window, cx)
}

/// Your own camera and your screen's preview hidden: no tile for either, and the toolbar's
/// "Camera hidden" and "Screen hidden" pills.
fn self_hidden(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    let mut call = model(cameras(3));
    call.voice.participants[0].screen_share = Some(VideoTrackView {
        track_sid: "TR_own_screen".into(),
        width: 1920,
        height: 1080,
    });
    call.voice.local.screen = LocalShare::On;
    call.voice.local.camera = LocalShare::On;
    let view = StageView {
        hide_camera: true,
        hide_screen: true,
        ..StageView::default()
    };
    stage_with_view(call, view, window, cx)
}

/// Alone with your camera hidden: still "You're the only one here", no corner tile, and the pill
/// (on a phone too, where the layout buttons aren't).
fn self_hidden_solo(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    let mut call = model(cameras(1));
    call.voice.local.camera = LocalShare::On;
    let view = StageView {
        hide_camera: true,
        ..StageView::default()
    };
    stage_with_view(call, view, window, cx)
}

/// The pointer over your own screen's tile: Hide, Stop sharing and Fill, as on every tile.
fn self_preview_hover(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    let stage = stage_entity(own_share(LocalShare::On), window, cx);
    stage.update(cx, |stage, cx| {
        stage.set_hovered(Some(OWN_SCREEN_KEY.into()), cx)
    });
    stage.into()
}

const OWN_SCREEN_KEY: &str = "maya.chen-screen";

/// You on camera and sharing your screen, with a camera, a share and a voice-only person beside
/// you: your share is one tile among the others.
fn own_screen_call() -> VoiceStageModel {
    let mut people = cameras(4);
    people[0].screen_share = Some(VideoTrackView {
        track_sid: "TR_own_screen".into(),
        width: 1920,
        height: 1080,
    });
    people[2].camera = None;
    people[2].screen_share = Some(VideoTrackView {
        track_sid: "TR_screen".into(),
        width: 1920,
        height: 1080,
    });
    people[3].camera = None;
    let mut m = model(people);
    m.voice.local.screen = LocalShare::On;
    m.voice.local.camera = LocalShare::On;
    m
}

fn own_screen_grid(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    stage(own_screen_call(), window, cx)
}

/// Your own share large, the others in the strip.
fn own_screen_sidebar(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    let mut view = StageView::default();
    view.pin(OWN_SCREEN_KEY);
    stage_with_view(own_screen_call(), view, window, cx)
}

/// Your own share alone, with its buttons (it is the focused tile).
fn own_screen_spotlight(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    let mut view = StageView::default();
    view.toggle_spotlight(OWN_SCREEN_KEY);
    stage_with_view(own_screen_call(), view, window, cx)
}

/// Four in the call, three sharing (a camera, a screen, a camera), one with no picture.
fn three_of_four_sharing() -> VoiceStageModel {
    let mut people = cameras(4);
    people[0].camera = None;
    people[2].camera = None;
    people[2].screen_share = Some(VideoTrackView {
        track_sid: "TR_screen".into(),
        width: 1920,
        height: 1080,
    });
    model(people)
}

fn only_sharing() -> StageView {
    StageView::starting(CallViewPrefs {
        tiles: TileFilter::Sharing,
        ..CallViewPrefs::default()
    })
}

/// The switch on: the person with no picture has no tile, and the three that share fill the grid.
fn filter_sharing(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    stage_with_view(three_of_four_sharing(), only_sharing(), window, cx)
}

/// The same call with the switch off: four tiles, one of them an avatar.
fn filter_off(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    stage(three_of_four_sharing(), window, cx)
}

/// The switch on and nobody sharing: everyone still shows, and the switch stays on.
fn filter_nobody_sharing(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    let people: Vec<_> = (0..4).map(person).collect();
    stage_with_view(model(people), only_sharing(), window, cx)
}

/// Your own camera and screen hidden one at a time: each has its own pill.
fn self_hidden_camera(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    let view = StageView {
        hide_camera: true,
        ..StageView::default()
    };
    stage_with_view(own_screen_call(), view, window, cx)
}

fn self_hidden_screen(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    let view = StageView {
        hide_screen: true,
        ..StageView::default()
    };
    stage_with_view(own_screen_call(), view, window, cx)
}

/// The share's sound turned down to 60%, the pointer elsewhere: the percentage stays shown.
fn share_volume_pill(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    let mut call = sharing_call();
    call.voice.participants[2].screen_share_volume_percent = 60;
    stage_entity(call, window, cx).into()
}

/// The share alone at 140%, the pointer on its speaker: the slider open, with its mark at 100%.
fn share_volume_open(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    let mut call = sharing_call();
    call.voice.participants[2].screen_share_volume_percent = 140;
    let mut view = StageView::default();
    view.toggle_spotlight(SHARE_KEY);
    let stage = stage_with_view(call, view, window, cx);
    let stage: Entity<VoiceStage> = stage.downcast().expect("the stage");
    stage.update(cx, |stage, cx| {
        stage.set_volume_hover(Some("priya.raman".into()), cx)
    });
    stage.into()
}

fn share_volume_open_light(env: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    light(cx);
    share_volume_open(env, window, cx)
}

/// Deafened: the share's speaker is off and says why.
fn share_volume_deafened(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    let mut call = sharing_call();
    call.voice.deafened = true;
    call.voice.participants[2].screen_share_volume_percent = 60;
    let mut view = StageView::default();
    view.toggle_spotlight(SHARE_KEY);
    stage_with_view(call, view, window, cx)
}

fn crowd(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    let mut people: Vec<_> = (0..12).map(person).collect();
    people[1].speaking = true;
    people[2].muted = true;
    people[4].deafened = true;
    people[4].muted = true;
    people[5].camera = camera(5);
    stage(model(people), window, cx)
}

fn long_names(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    let mut people = cameras(4);
    for person in &mut people {
        person.user.display_name = Some(
            "A display name far longer than any tile could ever hope to show in one line".into(),
        );
        person.muted = true;
        person.deafened = true;
    }
    let mut m = model(people);
    m.channel_name = "a voice channel with a name that runs right off the end of the bar".into();
    stage(m, window, cx)
}

/// Others' cameras and a share, none watched: each a Watch tile with its person's face. One name
/// runs longer than a tile.
fn watch_model() -> VoiceStageModel {
    let mut people = cameras(4);
    people[1].user.display_name =
        Some("A display name far longer than any tile could hope to show".into());
    people[2].screen_share = Some(VideoTrackView {
        track_sid: "TR_screen".into(),
        width: 1920,
        height: 1080,
    });
    model(people)
}

fn watch_tiles(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    stage_entity_as_is(watch_model(), window, cx).into()
}

fn watch_tiles_light(env: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    light(cx);
    watch_tiles(env, window, cx)
}

/// The keyboard on the stage, `tabs` presses in: its ring, and a focused tile's buttons.
fn tabbed(model: VoiceStageModel, tabs: usize, window: &mut Window, cx: &mut App) -> AnyView {
    let stage = stage_entity_as_is(model, window, cx);
    // After the first draw, which makes the tiles' stops.
    window.defer(cx, move |window, cx| {
        for _ in 0..tabs {
            window.focus_next(cx);
        }
        // A key press, so the ring (keyboard focus only) shows.
        if let Ok(key) = Keystroke::parse("f13") {
            window.dispatch_keystroke(key, cx);
        }
    });
    stage.into()
}

/// The toolbar's stops come first (the switch and the three layouts), then your own camera's tile
/// with its Hide and Fill, then the second person's tile.
const TABS_TO_SECOND_TILE: usize = 8;

fn watch_focused(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    tabbed(watch_model(), TABS_TO_SECOND_TILE, window, cx)
}

fn watch_focused_light(env: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    light(cx);
    watch_focused(env, window, cx)
}

/// A watched picture's tile with the focus while its person talks: the focus ring inside the edge,
/// the speaking ring outside it.
fn speaking_focused(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    let mut call = watch_model();
    watch_everyone(&mut call);
    tabbed(call, TABS_TO_SECOND_TILE, window, cx)
}

/// Stop watching, reached with Tab: the tile's buttons show without a pointer.
fn button_focused(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    let mut call = watch_model();
    watch_everyone(&mut call);
    tabbed(call, TABS_TO_SECOND_TILE + 1, window, cx)
}

/// Alone in a community's voice channel: Copy link.
fn solo_model(channel: &str) -> VoiceStageModel {
    let mut call = model(vec![person(0)]);
    call.voice.room = Some(VoiceRoom::Channel {
        channel_id: "general-voice".into(),
        community_id: Some("lounge".into()),
    });
    call.channel_name = channel.into();
    call
}

fn solo(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    stage(solo_model("general-voice"), window, cx)
}

fn solo_light(env: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    light(cx);
    solo(env, window, cx)
}

fn solo_long_name(_: &StoryEnv, window: &mut Window, cx: &mut App) -> AnyView {
    let name = "a voice channel with a name that runs right off the end of any window there is";
    stage(solo_model(name), window, cx)
}

pub fn stories() -> Vec<Story> {
    vec![
        Story::new("voice-watch-tiles", watch_tiles),
        Story::new("voice-watch-tiles-light", watch_tiles_light),
        Story::new("voice-watch-focused", watch_focused),
        Story::new("voice-watch-focused-light", watch_focused_light),
        Story::new("voice-tile-button-focused", button_focused),
        Story::new("voice-speaking-focused", speaking_focused),
        Story::new("voice-solo", solo),
        Story::new("voice-solo-light", solo_light),
        Story::new("voice-solo-long-name", solo_long_name),
        Story::new("voice-empty", empty),
        Story::new("voice-grid-short", grid_short),
        Story::new("voice-server-muted", server_muted),
        Story::new("voice-one", one),
        Story::new("voice-two", two),
        Story::new("voice-two-light", two_light),
        Story::new("voice-four", four),
        Story::new("voice-four-light", four_light),
        Story::new("voice-nine", nine),
        Story::new("voice-nine-light", nine_light),
        Story::new("voice-ten", ten),
        Story::new("voice-replay-marks", replay_marks),
        Story::new("voice-avatars", avatars),
        Story::new("voice-avatars-light", avatars_light),
        Story::new("voice-speaking", speaking),
        Story::new("voice-speaking-light", speaking_light),
        Story::new("voice-camera-off", camera_off),
        Story::new("voice-camera-off-light", camera_off_light),
        Story::new("voice-muted", muted),
        Story::new("voice-muted-light", muted_light),
        Story::new("voice-deafened", deafened),
        Story::new("voice-camera-starting", camera_starting),
        Story::new("voice-camera-on", camera_on),
        Story::new("voice-camera-failed", camera_failed),
        Story::new("voice-share-starting", share_starting),
        Story::new("voice-share-on-self", share_on_self),
        Story::new("voice-share-audio-failed", share_audio_failed),
        Story::new("voice-share-failed", share_failed),
        Story::new("voice-share-long-failure", long_failure),
        Story::new("voice-no-permission", no_permission),
        Story::new("voice-picker", picker),
        Story::new("voice-picker-windows", picker_windows),
        Story::new("voice-picker-loading", picker_loading),
        Story::new("voice-picker-empty", picker_empty),
        Story::new("voice-picker-error", picker_error),
        Story::new("voice-share-dialog", share_dialog),
        Story::new("voice-share-dialog-replay-fits", share_dialog_replay_fits),
        Story::new("voice-share-dialog-replay-over", share_dialog_replay_over),
        Story::new(
            "voice-share-dialog-replay-no-limit",
            share_dialog_replay_no_limit,
        ),
        Story::new(
            "voice-share-dialog-replay-over-light",
            share_dialog_replay_over_light,
        ),
        Story::new("voice-share-dialog-no-audio", share_dialog_no_audio),
        Story::new("voice-share-dialog-again", share_dialog_again),
        Story::new(
            "voice-share-dialog-something-else",
            share_dialog_something_else,
        ),
        Story::new("voice-share-dialog-presets", share_dialog_presets),
        Story::new("voice-share-dialog-source", share_dialog_source),
        Story::new("voice-share-dialog-grid", share_dialog_grid),
        Story::new(
            "voice-share-dialog-grid-selected",
            share_dialog_grid_selected,
        ),
        Story::new("voice-share-dialog-light", share_dialog_light),
        Story::new("voice-share-dialog-grid-light", share_dialog_grid_light),
        Story::new(
            "voice-share-dialog-grid-selected-light",
            share_dialog_grid_selected_light,
        ),
        Story::new("voice-self-preview", self_preview),
        Story::new("voice-self-preview-light", self_preview_light),
        Story::new("voice-reconnecting", reconnecting),
        Story::new("voice-screen-share", screen_share),
        Story::new("voice-screen-share-light", screen_share_light),
        Story::new("voice-ptt-held", ptt_held),
        Story::new("voice-ptt-idle", ptt_idle),
        Story::new("voice-crowd", crowd),
        Story::new("voice-long-names", long_names),
        Story::new("voice-share-grid", share_grid),
        Story::new("voice-sidebar", sidebar),
        Story::new("voice-sidebar-strip-hover", sidebar_strip_hover),
        Story::new("voice-spotlight", spotlight),
        Story::new("voice-spotlight-new-share", spotlight_new_share),
        Story::new("voice-spotlight-new-shares-many", spotlight_new_shares_many),
        Story::new("voice-speaking-unwatched-camera", speaking_unwatched_camera),
        Story::new("voice-share-unwatched", share_unwatched),
        Story::new("voice-fill", fill),
        Story::new("voice-self-hidden", self_hidden),
        Story::new("voice-self-hidden-solo", self_hidden_solo),
        Story::new("voice-self-hidden-camera", self_hidden_camera),
        Story::new("voice-self-hidden-screen", self_hidden_screen),
        Story::new("voice-own-screen-grid", own_screen_grid),
        Story::new("voice-own-screen-sidebar", own_screen_sidebar),
        Story::new("voice-own-screen-spotlight", own_screen_spotlight),
        Story::new("voice-filter-sharing", filter_sharing),
        Story::new("voice-filter-sharing-off", filter_off),
        Story::new("voice-filter-nobody-sharing", filter_nobody_sharing),
        Story::new("voice-self-preview-hover", self_preview_hover),
        Story::new("voice-share-volume-pill", share_volume_pill),
        Story::new("voice-share-volume-deafened", share_volume_deafened),
        Story::new("voice-share-volume-open", share_volume_open),
        Story::new("voice-share-volume-open-light", share_volume_open_light),
    ]
}
