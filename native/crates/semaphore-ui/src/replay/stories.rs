//! The replay stories: the capture dialog in every buffer state and destination, the trim at
//! its limits, the clip library (loading, failed, empty, mine, another user's, a long name, busy,
//! the delete confirm) and the share dialog's states. Phone widths come from the shot script.

use super::model::PickOption;
use super::{CaptureReplayDialog, CaptureTarget, ClipLibrary, DestinationKind, ShareClipDialog};
use super::{FilmStill, ReplayOverview, SoundChoices, SoundNotes, TrimTimeline};
use crate::dms::stories::dialog_framed;
use crate::messages::TimeFormat;
use crate::panel::common::is_phone;
use crate::player::Players;
use crate::player::fake::{FakeOpener, Script};
use crate::stories::Story;
use crate::theme::SemTheme as _;
use crate::voice::VideoFrames;
use gpui_kit::*;
use semaphore_core::model::{
    Clip, ClipsView, ErrorView, LoadState, ReplaySessionView, ReplaySnapshot, ReplaySnapshotResult,
    ReplayState, ShareVideoFormat,
};
use semaphore_core::player::{PlaybackState, PlayerError, PlayerEvent};
use semaphore_core::trimmer::End;
use semaphore_core::wording;
use std::time::Duration;

/// 2026-11-08 15:04 UTC.
const CAPTURED: i64 = 1_794_150_240_000;

const LONG_NAME: &str = "2026-11-08 ranked finals, overtime round with the comeback and \
                         the whole lobby screaming in voice (keep this one forever)";

fn recording() -> ReplayState {
    ReplayState::Recording {
        session_id: "s1".into(),
    }
}

fn session(seconds: u32) -> ReplaySessionView {
    ReplaySessionView {
        state: LoadState::Ready,
        active: true,
        total_segments: seconds.div_ceil(10),
        total_seconds: seconds,
        start_ms: Some(CAPTURED),
        end_ms: Some(CAPTURED + i64::from(seconds) * 1000),
    }
}

fn snapshot(seconds: u32) -> Option<Result<ReplaySnapshotResult, String>> {
    Some(Ok(ReplaySnapshotResult::Ready {
        snapshot: ReplaySnapshot {
            snapshot_id: "0b5c8f0e-2a63-4f43-9d1b-5e1f6a0c7d11".into(),
            duration_seconds: seconds,
            start_ms: CAPTURED,
        },
    }))
}

fn channels() -> Vec<PickOption> {
    vec![
        PickOption::new("c-general", "#general"),
        PickOption::new("c-clips", "#clips-and-highlights"),
        PickOption::new("c-dev", "#dev-chat"),
    ]
}

fn dms() -> Vec<PickOption> {
    vec![
        PickOption::new("dm-ava", "ava_chen"),
        PickOption::new("dm-crew", "ben_ortiz, cleo, dmitri_k"),
    ]
}

fn error(message: &str) -> ErrorView {
    ErrorView {
        code: "failed".into(),
        message: message.into(),
        retryable: true,
        retry_after_ms: None,
    }
}

/// How a capture story sets the dialog up.
struct Capture {
    state: ReplayState,
    session: ReplaySessionView,
    target: CaptureTarget,
    pick: Option<&'static str>,
    lists: bool,
    trim: Option<(u32, u32)>,
    busy: bool,
    failed: Option<&'static str>,
    preview: Option<Preview>,
    /// The answer to the trim's snapshot request, if it has come.
    snapshot: Option<Result<ReplaySnapshotResult, String>>,
    processing: bool,
    /// The trim's wait has gone on a while.
    slow: bool,
    /// The clip's name as typed.
    name: Option<&'static str>,
    /// The clip was saved; true: and is visible on the profile.
    saved: Option<bool>,
    /// Recorded on this computer: the seconds held, and whether the share has ended.
    local: Option<(u32, bool)>,
    /// Local: the minutes kept.
    length: u32,
    /// The note about this computer's recording.
    note: Option<&'static str>,
    /// The clip on its way: percent sent, and why it stopped.
    upload: Option<(u64, Option<&'static str>)>,
    /// The stopped clip's extra state: (destination refused, maybe saved).
    stopped: (bool, bool),
    /// The server is saving it.
    saving: bool,
    /// Saved, and the message didn't go.
    not_posted: Option<&'static str>,
    /// The server can't take a clip made here.
    old_server: bool,
    /// Local: the largest file the server takes.
    limit: Option<u64>,
    /// The preset picked, in minutes.
    preset: Option<u32>,
    /// What is done in the trimmer once it has its snapshot.
    act: Option<Act>,
    /// The film strip and loudness.
    film: bool,
    /// The sound switches.
    sound: Option<(SoundChoices, SoundNotes)>,
    removed: Option<&'static str>,
    /// On a phone, scrolled to the sound switches.
    scrolled: bool,
    /// The app's zoom, in percent.
    zoom: Option<u16>,
    light: bool,
}

type Act = fn(&mut TrimTimeline, &mut Window, &mut Context<TrimTimeline>);

/// A made-up film: a dusk sky that drifts, and a few bursts of noise.
fn overview() -> ReplayOverview {
    let stills = (0..20u32)
        .map(|index| {
            let (width, height) = (64u32, 36u32);
            let mut bgra = Vec::with_capacity((width * height * 4) as usize);
            for y in 0..height {
                for x in 0..width {
                    let hill = y > 22 + ((x + index * 7) % 24) / 4;
                    let shade = (index * 9) as u8;
                    bgra.extend_from_slice(&match hill {
                        true => [40, 60 + shade / 2, 30, 255],
                        false => [200 - shade, 120 + y as u8, 60 + shade, 255],
                    });
                }
            }
            FilmStill {
                at_ms: u64::from(index) * 12_600,
                width,
                height,
                bgra: bgra.into(),
            }
        })
        .collect();
    let loudness = (0..400)
        .map(|at| {
            let quiet = 0.12 + 0.1 * ((at * 37 % 17) as f32 / 17.);
            let burst = [60, 150, 260, 372]
                .iter()
                .map(|middle| {
                    let off = (at as f32 - *middle as f32) / 7.;
                    0.8 * (-off * off).exp()
                })
                .sum::<f32>();
            (quiet + burst).min(1.)
        })
        .collect();
    ReplayOverview { stills, loudness }
}

/// The trim's preview on a fake player: what opening finds, the state the engine then reports,
/// and Loop.
struct Preview {
    script: Script,
    state: Option<PlaybackState>,
    /// Play was pressed.
    playing: bool,
}

impl Preview {
    /// Opened on the default trim (3:12 to 4:12 of a 4:12 buffer) at `seconds`, then `state`.
    fn at(seconds: u64, state: PlaybackState) -> Self {
        Self {
            script: Script::video().at(Duration::from_secs(seconds), state.clone()),
            playing: state == PlaybackState::Playing,
            state: Some(state),
        }
    }
}

impl Capture {
    fn new() -> Self {
        Self {
            state: recording(),
            session: session(252),
            target: CaptureTarget::Library,
            pick: None,
            lists: true,
            trim: None,
            busy: false,
            failed: None,
            preview: None,
            snapshot: None,
            processing: false,
            slow: false,
            name: None,
            saved: None,
            local: None,
            length: 10,
            note: None,
            upload: None,
            stopped: (false, false),
            saving: false,
            not_posted: None,
            old_server: false,
            limit: None,
            preset: None,
            act: None,
            film: false,
            sound: None,
            removed: None,
            scrolled: false,
            zoom: None,
            light: false,
        }
    }

    fn local(seconds: u32, ended: bool) -> Self {
        Self {
            local: Some((seconds, ended)),
            ..Self::new()
        }
    }

    fn preview(preview: Preview) -> Self {
        Self {
            preview: Some(preview),
            // The trim previews a snapshot: its player opens once the snapshot is in.
            snapshot: snapshot(252),
            ..Self::new()
        }
    }

    fn story(self, window: &mut Window, cx: &mut App) -> AnyView {
        let fake = self
            .preview
            .as_ref()
            .map(|preview| FakeOpener::new(preview.script.clone()));
        let players = fake.clone().map(|fake| {
            Players::new(
                crate::kit::story_server(),
                std::rc::Rc::new(fake),
                VideoFrames::for_window(window),
            )
        });
        let dialog = cx.new(|cx| {
            let mut dialog = CaptureReplayDialog::new(window, cx);
            dialog.set_default_name("Replay, Nov 8, 3:04 PM".to_owned(), cx);
            if let Some(name) = self.name {
                dialog.type_name(name, window, cx);
            }
            dialog.set_players(players, cx);
            match self.local {
                Some((seconds, ended)) => {
                    dialog.set_local(cx);
                    // A 1080p60 share with its sound.
                    dialog.set_local_length(self.length, Some(9_128_000), cx);
                    dialog.set_local_limit(self.limit, cx);
                    dialog.set_local_buffer("local".to_owned(), seconds, ended, cx);
                    if let Some(minutes) = self.preset {
                        dialog.set_preset(minutes, cx);
                    }
                }
                None => {
                    dialog.set_state(self.state, self.session, cx);
                    dialog.set_target(self.target, cx);
                }
            }
            dialog.set_screen_replay_note(self.note.map(str::to_owned), cx);
            if self.lists {
                dialog.set_channels(Some(channels()), window, cx);
                dialog.set_dms(Some(dms()), window, cx);
            }
            if let Some(id) = self.pick {
                dialog.pick(self.target, id, window, cx);
            }
            if self.film {
                dialog.set_overview(Some(overview()), cx);
            }
            if let Some((choices, notes)) = self.sound {
                dialog.set_sound(Some(choices), cx);
                dialog.set_sound_notes(notes, cx);
            }
            dialog.set_voices_removed(self.removed.map(str::to_owned), cx);
            // A phone has the switches under the trimmer.
            if self.scrolled {
                dialog.story_scroll(SOUND_ON_PHONE, cx);
            }
            if let Some(result) = self.snapshot {
                let pending = dialog.trim().read(cx).pending_snapshot();
                if let Some(generation) = pending {
                    dialog.set_snapshot(generation, result, cx);
                }
            }
            if let Some((start, end)) = self.trim {
                dialog.trim().update(cx, |trim, cx| {
                    trim.set_handle(End::Start, f64::from(start), cx);
                    trim.set_handle(End::End, f64::from(end), cx);
                    trim.set_head(f64::from(start), cx);
                });
            }
            dialog.set_clip_server(!self.old_server, cx);
            dialog.set_busy(self.busy, cx);
            dialog.set_failed(self.failed.map(str::to_owned), cx);
            if self.processing {
                dialog.set_processing(true, cx);
            }
            if let Some(public) = self.saved {
                dialog.set_sent_name(self.name.unwrap_or("Replay, Nov 8, 3:04 PM").to_owned());
                dialog.set_saved("c1".to_owned(), cx);
                dialog.set_public_result(public, None, cx);
                dialog.set_saved_note(
                    self.not_posted
                        .map(semaphore_core::model::clip_not_posted_line),
                    cx,
                );
            }
            if let Some((percent, failed)) = self.upload {
                let size_bytes = 84 * 1024 * 1024;
                dialog.set_upload(
                    Some(semaphore_core::model::ClipUploadView {
                        id: 1,
                        title: self.name.unwrap_or("Replay, Nov 8, 3:04 PM").to_owned(),
                        size_bytes,
                        sent_bytes: size_bytes * percent / 100,
                        failed: failed.map(|message| semaphore_core::model::ErrorView {
                            code: "FAILED".into(),
                            message: message.into(),
                            retryable: true,
                            retry_after_ms: None,
                        }),
                        saving: self.saving,
                        destination_refused: self.stopped.0,
                        maybe_saved: self.stopped.1,
                    }),
                    cx,
                );
            }
            dialog
        });
        if let (Some(preview), Some(fake)) = (self.preview, fake) {
            if let Some(state) = preview.state {
                fake.handle().emit(PlayerEvent::State(state));
            }
            let trim = dialog.read(cx).trim().clone();
            if preview.playing {
                trim.update(cx, |trim, cx| trim.toggle_play(cx));
            }
            let entity = trim.read(cx).preview_entity().cloned();
            if let Some(entity) = entity
                && preview.script.seeking
            {
                entity.update(cx, |preview_view, cx| preview_view.elapse_spinner_wait(cx));
            }
        }
        if self.slow {
            let trim = dialog.read(cx).trim().clone();
            trim.update(cx, |trim, cx| trim.elapse_slow_wait(cx));
        }
        if let Some(act) = self.act {
            let trim = dialog.read(cx).trim().clone();
            trim.update(cx, |trim, cx| act(trim, window, cx));
        }
        if self.light {
            crate::theme::apply(
                crate::theme::ThemeInput::new(
                    crate::theme::DEFAULT_BASE,
                    semaphore_design::Mode::Light,
                    semaphore_design::Intensity::Minimal,
                ),
                cx,
            );
        }
        if let Some(percent) = self.zoom {
            window.set_ui_zoom(f32::from(percent) / 100., cx);
        }
        dialog_framed(dialog.into(), cx)
    }
}

/// A 10 minute replay with its snapshot, for the trimmer's stories.
/// How far a phone's dialog is scrolled to have the three switches in view.
const SOUND_ON_PHONE: f32 = 300.;

fn choices(system: bool, microphone: bool, voices: bool) -> SoundChoices {
    SoundChoices {
        system,
        microphone,
        voices,
    }
}

fn heard(voices: &str) -> SoundNotes {
    SoundNotes {
        voices: Some(voices.to_owned()),
        ..SoundNotes::default()
    }
}

/// A replay recorded here, all switches on, with `notes` under them.
fn sounds(window: &Window, notes: SoundNotes, removed: Option<&'static str>) -> Capture {
    Capture {
        sound: Some((choices(true, true, true), notes)),
        removed,
        // The line about a removed voice is at the top, so that story stays there.
        scrolled: removed.is_none() && is_phone(window),
        ..trimmer()
    }
}

fn trimmer() -> Capture {
    Capture {
        session: session(600),
        snapshot: snapshot(600),
        preview: Some(Preview::at(570, PlaybackState::Paused)),
        film: true,
        ..Capture::new()
    }
}

pub(crate) fn clip(id: &str, name: &str, seconds: u32, public: bool, age_hours: i64) -> Clip {
    Clip {
        id: id.into(),
        file_id: format!("f-{id}"),
        channel_id: None,
        duration_seconds: seconds,
        is_public: public,
        captured_at_ms: CAPTURED - age_hours * 3_600_000,
        download_url: format!("/file/f-{id}"),
        size_bytes: u64::from(seconds) * 780_000,
        filename: name.into(),
        mime_type: "video/mp4".into(),
        has_thumbnail: false,
        name: None,
    }
}

/// The clip with the name its owner gave it, and a thumbnail.
fn named(clip: Clip, name: &str) -> Clip {
    Clip {
        name: Some(name.into()),
        has_thumbnail: true,
        ..clip
    }
}

pub(crate) fn clips() -> Vec<Clip> {
    vec![
        clip("c1", "replay-1762614240.mp4", 60, true, 0),
        named(clip("c2", LONG_NAME, 300, false, 5), LONG_NAME),
        named(
            clip("c3", "boss-fight-no-hit.mp4", 134, true, 26),
            "Boss fight, no hit",
        ),
        clip("c4", "replay-1762400000.mp4", 600, false, 60),
    ]
}

/// The page a library sits in: the background, padded and scrolling like the profile page.
struct LibraryFrame {
    library: Entity<ClipLibrary>,
}

impl Render for LibraryFrame {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("library-frame")
            .size_full()
            .overflow_y_scroll()
            .bg(cx.sem().role.ground)
            .p(px(16.))
            .child(self.library.clone())
    }
}

pub(crate) struct Library {
    own: bool,
    view: ClipsView,
    downloading: Vec<String>,
    confirm: Option<(&'static str, bool)>,
    /// The clip the rename dialog is open for.
    renaming: Option<&'static str>,
    /// Why the server refused that rename.
    refused: Option<&'static str>,
    /// The clip that plays.
    playing: Option<&'static str>,
}

impl Library {
    pub(crate) fn new(own: bool, view: ClipsView) -> Self {
        Self {
            own,
            view,
            downloading: Vec::new(),
            confirm: None,
            renaming: None,
            refused: None,
            playing: None,
        }
    }

    pub(crate) fn ready(own: bool, clips: Vec<Clip>) -> Self {
        Self::new(
            own,
            ClipsView {
                state: LoadState::Ready,
                clips,
                ..ClipsView::default()
            },
        )
    }

    fn story(self, window: &mut Window, cx: &mut App) -> AnyView {
        let library = self.entity(window, cx);
        cx.new(|_| LibraryFrame { library }).into()
    }

    /// The library alone, for a profile page's story.
    pub(crate) fn entity(self, window: &mut Window, cx: &mut App) -> Entity<ClipLibrary> {
        let (opener, _) = FakeOpener::rc(Script::video());
        let players = Players::new(
            crate::kit::story_server(),
            opener,
            VideoFrames::for_window(window),
        );
        players.set_posters(std::rc::Rc::new(|attachment| {
            attachment
                .has_thumbnail
                .then(|| crate::player::stories::poster(320, 180))
        }));
        cx.new(|cx| {
            let mut library = ClipLibrary::new(self.own, Some(players), cx);
            library.set_time(TimeFormat::fixed(CAPTURED), cx);
            library.set_view(self.view, cx);
            library.set_downloading(self.downloading, cx);
            if let Some(id) = self.renaming {
                library.ask_rename(id, window, cx);
                if let Some(message) = self.refused {
                    library.confirm_rename(cx);
                    let mut view = library.view().clone();
                    view.error = Some(semaphore_core::model::ErrorView {
                        code: "BAD_REQUEST".into(),
                        message: message.into(),
                        retryable: false,
                        retry_after_ms: None,
                    });
                    library.set_view(view, cx);
                }
            }
            if let Some(id) = self.playing {
                library.play(id, cx);
            }
            if let Some((id, asked)) = self.confirm {
                library.ask_delete(id, cx);
                if asked {
                    library.confirm_delete(cx);
                }
            }
            library
        })
    }
}

struct Share {
    kind: DestinationKind,
    communities: Option<Vec<PickOption>>,
    community: Option<&'static str>,
    channels: Option<Vec<PickOption>>,
    pick: Option<&'static str>,
    busy: bool,
    failed: Option<&'static str>,
}

impl Share {
    fn new() -> Self {
        Self {
            kind: DestinationKind::Channel,
            communities: Some(vec![
                PickOption::new("k-games", "Game Night"),
                PickOption::new("k-work", "Launch Crew"),
            ]),
            community: None,
            channels: None,
            pick: None,
            busy: false,
            failed: None,
        }
    }

    fn story(self, window: &mut Window, cx: &mut App) -> AnyView {
        let dialog = cx.new(|cx| {
            let mut dialog = ShareClipDialog::new("c1", window, cx);
            dialog.set_communities(self.communities, window, cx);
            if let Some(community) = self.community {
                dialog.pick_community(community, window, cx);
                dialog.set_channels(community, self.channels, window, cx);
            }
            dialog.set_kind(self.kind, cx);
            if self.kind == DestinationKind::Dm {
                dialog.set_dms(Some(dms()), window, cx);
            }
            if let Some(id) = self.pick {
                dialog.pick(self.kind, id, window, cx);
            }
            dialog.set_busy(self.busy, cx);
            dialog.set_failed(self.failed.map(str::to_owned), cx);
            dialog
        });
        dialog_framed(dialog.into(), cx)
    }
}

pub fn stories() -> Vec<Story> {
    vec![
        // The capture dialog.
        Story::new("replay-capture", |_, window, cx| {
            Capture::new().story(window, cx)
        }),
        // Recorded on this computer: the same choices, and what sending the clip then says.
        Story::new("replay-capture-local", |_, window, cx| {
            Capture::local(252, false).story(window, cx)
        }),
        Story::new("replay-capture-local-keeps-5", |_, window, cx| {
            Capture {
                length: 5,
                ..Capture::local(252, false)
            }
            .story(window, cx)
        }),
        Story::new("replay-capture-local-keeps-20", |_, window, cx| {
            Capture {
                length: 20,
                ..Capture::local(1180, false)
            }
            .story(window, cx)
        }),
        Story::new("replay-capture-local-may-be-too-large", |_, window, cx| {
            Capture {
                length: 20,
                limit: Some(1024 * 1024 * 1024),
                preset: Some(20),
                ..Capture::local(1180, false)
            }
            .story(window, cx)
        }),
        Story::new("replay-capture-local-uploading", |_, window, cx| {
            Capture {
                upload: Some((40, None)),
                ..Capture::local(252, false)
            }
            .story(window, cx)
        }),
        Story::new("replay-capture-local-saving", |_, window, cx| {
            Capture {
                upload: Some((100, None)),
                saving: true,
                ..Capture::local(252, false)
            }
            .story(window, cx)
        }),
        Story::new("replay-capture-local-upload-failed", |_, window, cx| {
            Capture {
                upload: Some((
                    40,
                    Some("Upload would exceed storage quota. 12 MB remaining"),
                )),
                ..Capture::local(252, false)
            }
            .story(window, cx)
        }),
        Story::new("replay-capture-local-upload-refused", |_, window, cx| {
            Capture {
                upload: Some((
                    100,
                    Some("You don't have permission to post in that channel."),
                )),
                stopped: (true, true),
                ..Capture::local(252, false)
            }
            .story(window, cx)
        }),
        Story::new("replay-capture-local-long-name", |_, window, cx| {
            Capture {
                name: Some(LONG_NAME),
                ..Capture::local(252, false)
            }
            .story(window, cx)
        }),
        Story::new("replay-capture-local-too-large", |_, window, cx| {
            Capture {
                upload: Some((
                    0,
                    Some(
                        "This clip is 612 MB, and this server takes files up to 500 MB. \
                         Download it, or trim it.",
                    ),
                )),
                ..Capture::local(252, false)
            }
            .story(window, cx)
        }),
        Story::new("replay-capture-local-not-posted", |_, window, cx| {
            Capture {
                saved: Some(false),
                not_posted: Some("Slow mode is on. Wait 30 seconds."),
                ..Capture::local(252, false)
            }
            .story(window, cx)
        }),
        Story::new("replay-capture-local-old-server", |_, window, cx| {
            Capture {
                old_server: true,
                ..Capture::local(252, false)
            }
            .story(window, cx)
        }),
        Story::new("replay-capture-local-warming-up", |_, window, cx| {
            Capture::local(0, false).story(window, cx)
        }),
        Story::new("replay-capture-local-share-over", |_, window, cx| {
            Capture {
                name: Some(LONG_NAME),
                ..Capture::local(83, true)
            }
            .story(window, cx)
        }),
        Story::new("replay-capture-local-low-disk", |_, window, cx| {
            Capture {
                note: Some(semaphore_core::model::LOCAL_REPLAY_LOW_DISK),
                ..Capture::local(64, false)
            }
            .story(window, cx)
        }),
        Story::new("replay-capture-local-trim", |_, window, cx| {
            Capture {
                preview: Some(Preview::at(192, PlaybackState::Paused)),
                snapshot: snapshot(252),
                film: true,
                sound: Some((choices(true, true, true), heard("Ana and Ben"))),
                ..Capture::local(252, false)
            }
            .story(window, cx)
        }),
        Story::new("replay-capture-not-recording", |_, window, cx| {
            Capture {
                state: ReplayState::Off,
                session: ReplaySessionView {
                    state: LoadState::Ready,
                    ..ReplaySessionView::default()
                },
                ..Capture::new()
            }
            .story(window, cx)
        }),
        Story::new("replay-capture-starting", |_, window, cx| {
            Capture {
                state: ReplayState::Starting,
                session: ReplaySessionView::default(),
                ..Capture::new()
            }
            .story(window, cx)
        }),
        Story::new("replay-capture-warming-up", |_, window, cx| {
            Capture {
                session: session(0),
                ..Capture::new()
            }
            .story(window, cx)
        }),
        Story::new("replay-capture-failed", |_, window, cx| {
            Capture {
                state: ReplayState::Failed {
                    message: "The recorder stopped unexpectedly".into(),
                },
                ..Capture::new()
            }
            .story(window, cx)
        }),
        Story::new("replay-capture-cant-record", |_, window, cx| {
            Capture {
                state: ReplayState::Unsupported {
                    format: Some(ShareVideoFormat {
                        width: 5120,
                        height: 1440,
                        fps: 60,
                    }),
                },
                session: ReplaySessionView::default(),
                ..Capture::new()
            }
            .story(window, cx)
        }),
        Story::new("replay-capture-channel", |_, window, cx| {
            Capture {
                target: CaptureTarget::Channel,
                pick: Some("c-clips"),
                ..Capture::new()
            }
            .story(window, cx)
        }),
        Story::new("replay-capture-channel-loading", |_, window, cx| {
            Capture {
                target: CaptureTarget::Channel,
                lists: false,
                ..Capture::new()
            }
            .story(window, cx)
        }),
        Story::new("replay-capture-dm-unpicked", |_, window, cx| {
            Capture {
                target: CaptureTarget::Dm,
                failed: Some("Please select a DM conversation"),
                ..Capture::new()
            }
            .story(window, cx)
        }),
        Story::new("replay-capture-busy", |_, window, cx| {
            Capture {
                busy: true,
                ..Capture::new()
            }
            .story(window, cx)
        }),
        Story::new("replay-capture-error", |_, window, cx| {
            Capture {
                failed: Some(
                    "That part of the replay is no longer available. Try a more recent time range.",
                ),
                ..Capture::new()
            }
            .story(window, cx)
        }),
        // The trim.
        Story::new("replay-trim", |_, window, cx| {
            Capture {
                snapshot: snapshot(252),
                ..Capture::new()
            }
            .story(window, cx)
        }),
        Story::new("replay-trim-limits", |_, window, cx| {
            Capture {
                snapshot: snapshot(252),
                trim: Some((0, 252)),
                ..Capture::new()
            }
            .story(window, cx)
        }),
        Story::new("replay-trim-shortest", |_, window, cx| {
            Capture {
                snapshot: snapshot(252),
                trim: Some((251, 252)),
                ..Capture::new()
            }
            .story(window, cx)
        }),
        // 45 seconds recorded: the lengths it doesn't have are disabled.
        Story::new("replay-trim-short-replay", |_, window, cx| {
            Capture {
                snapshot: snapshot(45),
                session: session(45),
                ..Capture::new()
            }
            .story(window, cx)
        }),
        Story::new("replay-trim-long-buffer", |_, window, cx| {
            Capture {
                snapshot: snapshot(1500),
                session: session(1500),
                trim: Some((640, 815)),
                ..Capture::new()
            }
            .story(window, cx)
        }),
        Story::new("replay-trim-loading", |_, window, cx| {
            Capture {
                session: ReplaySessionView::default(),
                ..Capture::new()
            }
            .story(window, cx)
        }),
        Story::new("replay-trim-download", |_, window, cx| {
            Capture {
                snapshot: snapshot(252),
                target: CaptureTarget::Download,
                ..Capture::new()
            }
            .story(window, cx)
        }),
        // The trimmer's own states, a 10 minute replay with its film and loudness.
        Story::new("replay-trim-open", |_, window, cx| {
            trimmer().story(window, cx)
        }),
        Story::new("replay-trim-no-film", |_, window, cx| {
            Capture {
                film: false,
                ..trimmer()
            }
            .story(window, cx)
        }),
        Story::new("replay-trim-zoomed", |_, window, cx| {
            Capture {
                trim: Some((240, 260)),
                act: Some(|trim, window, cx| trim.toggle_zoom(window, cx)),
                ..trimmer()
            }
            .story(window, cx)
        }),
        Story::new("replay-trim-zoomed-long", |_, window, cx| {
            Capture {
                trim: Some((120, 420)),
                act: Some(|trim, window, cx| trim.toggle_zoom(window, cx)),
                ..trimmer()
            }
            .story(window, cx)
        }),
        Story::new("replay-trim-mid-drag", |_, window, cx| {
            Capture {
                trim: Some((240, 320)),
                act: Some(|trim, _, cx| trim.story_drag(End::End, 275., cx)),
                ..trimmer()
            }
            .story(window, cx)
        }),
        Story::new("replay-trim-moved-end", |_, window, cx| {
            Capture {
                trim: Some((100, 130)),
                act: Some(|trim, window, cx| {
                    trim.set_head(360., cx);
                    trim.here(End::Start, window, cx);
                }),
                ..trimmer()
            }
            .story(window, cx)
        }),
        Story::new("replay-trim-sound", |_, window, cx| {
            Capture {
                sound: Some((choices(true, true, false), SoundNotes::default())),
                ..trimmer()
            }
            .story(window, cx)
        }),
        Story::new("replay-sound-names", |_, window, cx| {
            sounds(window, heard("Ana and Ben"), None).story(window, cx)
        }),
        Story::new("replay-sound-long-names", |_, window, cx| {
            sounds(
                window,
                heard(
                    "Bartholomew Featherstonehaugh, Maximiliana of the Northern Reaches and 3 \
                     others\nNot included: Cam and Wolfgang Amadeus Longname",
                ),
                None,
            )
            .story(window, cx)
        }),
        Story::new("replay-sound-left-out", |_, window, cx| {
            sounds(window, heard("Ana and Ben\nNot included: Cam"), None).story(window, cx)
        }),
        Story::new("replay-sound-nobody", |_, window, cx| {
            let notes = SoundNotes {
                system_off: Some(wording::NO_SYSTEM_SOUND),
                microphone_off: Some(wording::NO_MICROPHONE_SOUND),
                voices_off: Some(wording::NOBODY_ELSE_RECORDED),
                voices: None,
            };
            sounds(window, notes, None).story(window, cx)
        }),
        Story::new("replay-sound-not-recorded", |_, window, cx| {
            let notes = SoundNotes {
                microphone_off: Some(wording::VOICES_NOT_RECORDED),
                voices_off: Some(wording::VOICES_NOT_RECORDED),
                ..SoundNotes::default()
            };
            sounds(window, notes, None).story(window, cx)
        }),
        Story::new("replay-sound-old-server", |_, window, cx| {
            let notes = SoundNotes {
                voices_off: Some(wording::VOICES_SERVER_TOO_OLD),
                ..SoundNotes::default()
            };
            sounds(window, notes, None).story(window, cx)
        }),
        Story::new("replay-sound-not-told", |_, window, cx| {
            let notes = SoundNotes {
                voices_off: Some(wording::VOICES_SERVER_NOT_TOLD),
                ..SoundNotes::default()
            };
            sounds(window, notes, None).story(window, cx)
        }),
        Story::new("replay-sound-removed", |_, window, cx| {
            sounds(
                window,
                heard("Ana\nNot included: Ben"),
                Some("Ben's voice was removed from this replay."),
            )
            .story(window, cx)
        }),
        Story::new("replay-trim-light", |_, window, cx| {
            Capture {
                trim: Some((240, 260)),
                act: Some(|trim, window, cx| trim.toggle_zoom(window, cx)),
                sound: Some((choices(true, true, true), heard("Ana and Ben"))),
                light: true,
                ..trimmer()
            }
            .story(window, cx)
        }),
        Story::new("replay-trim-largest-text", |_, window, cx| {
            Capture {
                zoom: Some(200),
                ..trimmer()
            }
            .story(window, cx)
        }),
        // The trim's preview, on a fake player.
        Story::new("replay-preview-loading", |_, window, cx| {
            Capture::preview(Preview {
                script: Script::loading(),
                state: None,
                playing: false,
            })
            .story(window, cx)
        }),
        // Open, the first frame still on its way.
        Story::new("replay-preview-no-frame", |_, window, cx| {
            let mut preview = Preview::at(192, PlaybackState::Paused);
            preview.script = preview.script.no_frame();
            Capture::preview(preview).story(window, cx)
        }),
        // A seek that is taking a while: the spinner over the frame it left.
        Story::new("replay-preview-seeking", |_, window, cx| {
            let mut preview = Preview::at(192, PlaybackState::Paused);
            preview.script = preview.script.seeking();
            Capture::preview(preview).story(window, cx)
        }),
        // The same over a white screen share.
        Story::new("replay-preview-seeking-white", |_, window, cx| {
            let mut preview = Preview::at(192, PlaybackState::Paused);
            preview.script = preview.script.seeking();
            preview.script.colour = Some([255, 255, 255]);
            Capture::preview(preview).story(window, cx)
        }),
        // Ten seconds on, the words say the wait is long.
        Story::new("replay-preview-slow", |_, window, cx| {
            let mut preview = Preview::at(192, PlaybackState::Paused);
            preview.script = preview.script.seeking();
            preview.script.colour = Some([255, 255, 255]);
            Capture {
                slow: true,
                ..Capture::preview(preview)
            }
            .story(window, cx)
        }),
        // The same over a white screen share.
        Story::new("replay-preview-seeking-white", |_, window, cx| {
            let mut preview = Preview::at(192, PlaybackState::Paused);
            preview.script = preview.script.seeking();
            preview.script.colour = Some([255, 255, 255]);
            Capture::preview(preview).story(window, cx)
        }),
        // Ten seconds on, the words say the wait is long.
        Story::new("replay-preview-slow", |_, window, cx| {
            let mut preview = Preview::at(192, PlaybackState::Paused);
            preview.script = preview.script.seeking();
            preview.script.colour = Some([255, 255, 255]);
            Capture {
                slow: true,
                ..Capture::preview(preview)
            }
            .story(window, cx)
        }),
        Story::new("replay-preview-playing", |_, window, cx| {
            Capture::preview(Preview::at(215, PlaybackState::Playing)).story(window, cx)
        }),
        Story::new("replay-preview-paused-at-handle", |_, window, cx| {
            // Opened at the selection's start, for a recording with no sound this player can
            // decode (no audio track, or an unsupported one: only AAC-LC decodes).
            let mut preview = Preview::at(192, PlaybackState::Paused);
            if let Some(Ok(meta)) = &mut preview.script.open {
                meta.has_audio = false;
            }
            Capture::preview(preview).story(window, cx)
        }),
        Story::new("replay-preview-error", |_, window, cx| {
            Capture::preview(Preview {
                script: Script::failing(PlayerError::Network),
                state: None,
                playing: false,
            })
            .story(window, cx)
        }),
        Story::new("replay-preview-no-range", |_, window, cx| {
            Capture::preview(Preview {
                script: Script::failing(PlayerError::NoPartialDownloads),
                state: None,
                playing: false,
            })
            .story(window, cx)
        }),
        // The trim previews a snapshot, and the clip is queued.
        Story::new("replay-snapshot-preview", |_, window, cx| {
            Capture {
                session: session(95),
                snapshot: snapshot(95),
                ..Capture::preview(Preview::at(60, PlaybackState::Playing))
            }
            .story(window, cx)
        }),
        Story::new("replay-snapshot-loading", |_, window, cx| {
            Capture {
                session: session(95),
                ..Capture::new()
            }
            .story(window, cx)
        }),
        Story::new("replay-snapshot-failed", |_, window, cx| {
            Capture {
                session: session(95),
                snapshot: Some(Err(
                    "A replay preview is already being made. Wait for it to \
                                    finish."
                        .into(),
                )),
                ..Capture::new()
            }
            .story(window, cx)
        }),
        Story::new("replay-capture-processing", |_, window, cx| {
            Capture {
                session: session(95),
                processing: true,
                ..Capture::new()
            }
            .story(window, cx)
        }),
        Story::new("replay-capture-named", |_, window, cx| {
            Capture {
                name: Some("Top of the mountain"),
                ..Capture::new()
            }
            .story(window, cx)
        }),
        Story::new("replay-capture-saved", |_, window, cx| {
            Capture {
                saved: Some(false),
                ..Capture::new()
            }
            .story(window, cx)
        }),
        Story::new("replay-capture-saved-public", |_, window, cx| {
            Capture {
                name: Some(LONG_NAME),
                saved: Some(true),
                ..Capture::new()
            }
            .story(window, cx)
        }),
        // The library.
        Story::new("replay-library-loading", |_, window, cx| {
            Library::new(true, ClipsView::default()).story(window, cx)
        }),
        Story::new("replay-library-failed", |_, window, cx| {
            Library::new(
                true,
                ClipsView {
                    state: LoadState::Failed {
                        error: error("Network error"),
                    },
                    ..ClipsView::default()
                },
            )
            .story(window, cx)
        }),
        Story::new("replay-library-empty", |_, window, cx| {
            Library::ready(true, Vec::new()).story(window, cx)
        }),
        Story::new("replay-library-empty-other", |_, window, cx| {
            Library::ready(false, Vec::new()).story(window, cx)
        }),
        Story::new("replay-library-mine", |_, window, cx| {
            Library {
                downloading: vec!["c3".into()],
                ..Library::new(
                    true,
                    ClipsView {
                        state: LoadState::Ready,
                        clips: clips(),
                        busy: vec!["c4".into()],
                        error: Some(error("Couldn't update that clip. Try again.")),
                    },
                )
            }
            .story(window, cx)
        }),
        // A clip playing in its card: Full screen stays in reach at every card width.
        Story::new("replay-library-playing", |_, window, cx| {
            Library {
                playing: Some("c1"),
                ..Library::ready(true, clips())
            }
            .story(window, cx)
        }),
        Story::new("replay-library-other", |_, window, cx| {
            Library::ready(
                false,
                clips().into_iter().filter(|clip| clip.is_public).collect(),
            )
            .story(window, cx)
        }),
        Story::new("replay-library-rename", |_, window, cx| {
            Library {
                renaming: Some("c3"),
                ..Library::ready(true, clips())
            }
            .story(window, cx)
        }),
        Story::new("replay-library-rename-refused", |_, window, cx| {
            Library {
                renaming: Some("c3"),
                refused: Some("The name has a character that isn't allowed"),
                ..Library::ready(true, clips())
            }
            .story(window, cx)
        }),
        Story::new("replay-library-delete", |_, window, cx| {
            Library {
                confirm: Some(("c2", false)),
                ..Library::ready(true, clips())
            }
            .story(window, cx)
        }),
        Story::new("replay-library-deleting", |_, window, cx| {
            Library {
                confirm: Some(("c2", true)),
                ..Library::new(
                    true,
                    ClipsView {
                        state: LoadState::Ready,
                        clips: clips(),
                        busy: vec!["c2".into()],
                        error: None,
                    },
                )
            }
            .story(window, cx)
        }),
        // The share dialog.
        Story::new("replay-share", |_, window, cx| {
            Share::new().story(window, cx)
        }),
        Story::new("replay-share-loading", |_, window, cx| {
            Share {
                communities: None,
                ..Share::new()
            }
            .story(window, cx)
        }),
        Story::new("replay-share-channel", |_, window, cx| {
            Share {
                community: Some("k-games"),
                channels: Some(channels()),
                pick: Some("c-general"),
                ..Share::new()
            }
            .story(window, cx)
        }),
        Story::new("replay-share-no-channels", |_, window, cx| {
            Share {
                community: Some("k-work"),
                channels: Some(Vec::new()),
                ..Share::new()
            }
            .story(window, cx)
        }),
        Story::new("replay-share-dm", |_, window, cx| {
            Share {
                kind: DestinationKind::Dm,
                pick: Some("dm-crew"),
                busy: true,
                ..Share::new()
            }
            .story(window, cx)
        }),
        Story::new("replay-share-failed", |_, window, cx| {
            Share {
                community: Some("k-games"),
                channels: Some(channels()),
                failed: Some("You don't have permission to post in this channel"),
                ..Share::new()
            }
            .story(window, cx)
        }),
    ]
}
