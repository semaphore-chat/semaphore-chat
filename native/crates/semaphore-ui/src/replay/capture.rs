//! The capture dialog: the trimmer ([`TrimTimeline`]), what of the sound goes in (when the
//! caller gives the choices), the clip's name, where it goes (library, a channel, a DM, or a
//! download only), and the buffer's state. A window 900 px wide has two columns: the trimmer
//! left, the rest right.
//!
//! A clip is made after the request returns (`capture-async`): the dialog then says so
//! ([`CaptureReplayDialog::set_processing`]) until the clip's ready or failed event, and Cancel
//! closes it while the clip is still made (the owner says when it's saved). Saved with the
//! dialog open, it offers "Visible on profile" ([`CaptureReplayDialog::set_saved`]).

use super::model::{self, BufferStatus, Choices, DEFAULT_PRESET};
use super::picker::{Picker, confirmed};
use super::trim::sound::{SoundChoices, SoundNotes, SoundRows, SoundSource};
use super::trim::{ReplayOverview, TrimEvent, TrimTimeline, WIDE};
use super::{CaptureEvent, CaptureTarget, DestinationKind};
use crate::downloads as words;
use crate::format::file_size;
use crate::kit::{
    Alert, AttachmentKind, AttachmentTile, Button, Dialog, Radio, Severity, Spinner, Switch,
    TextField, Variant, text, text_state,
};
use crate::panel::common::is_phone;
use crate::theme::SemTheme as _;
use gpui_kit::component::input::InputState;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::model::{
    CLIP_MAYBE_SAVED, CLIP_NAME_MAX_LENGTH, CLIP_SAVING, CaptureRequest, ClipDestination,
    ClipUploadView, LOCAL_REPLAY_DEFAULT_MINUTES, LOCAL_REPLAY_LOW_DISK, LoadState, ReplayMinutes,
    ReplaySessionView, ReplayState, ReplayTrim, clip_may_be_too_large_line, local_replay_presets,
};
use semaphore_core::trimmer::words as trim_words;
use semaphore_design::LoungeIcon;
use semaphore_design::lounge::SPACE_SM;
use std::time::{Duration, Instant};

/// The server's recorder: bytes a second, as its size estimates have it (45 MB a minute).
const SERVER_BYTES_PER_SECOND: u64 = 750_000;

/// After a capture found its snapshot expired or of an earlier share, and a fresh one was asked.
pub const SNAPSHOT_RENEWED: &str =
    "The replay preview was out of date, so it was made again. Check the trim and capture again.";

/// While a queued clip is made, as the web's snackbar says it.
pub const PROCESSING: &str = "Making your clip. We'll let you know when it's saved.";

/// Said when the dialog closes on a clip that is still being sent.
pub const CLIP_UPLOADING: &str = "Uploading your clip. We'll let you know when it's saved.";

/// What the name field says when the name is too long.
pub(super) const NAME_TOO_LONG: &str = "A clip name is at most 100 characters.";

/// The saved clip the dialog offers to show on the profile.
struct Saved {
    clip_id: String,
    public: bool,
    /// The switch's change is on its way.
    busy: bool,
    failed: Option<String>,
    /// The clip is saved, and this says what didn't go: its message.
    note: Option<String>,
}

pub struct CaptureReplayDialog {
    /// The clip's name, as typed; empty takes the default.
    name: Entity<InputState>,
    /// The default name now, shown in the empty field.
    default_name: String,
    /// The name the queued capture was sent with.
    sent_name: String,
    saved: Option<Saved>,
    state: ReplayState,
    session: ReplaySessionView,
    /// The last this many minutes, for a capture with no preview to take a part of.
    minutes: u32,
    /// Local: the length kept, which the presets follow.
    local_length: u32,
    /// Local: what the recording takes, in bits a second, when the share's size is known.
    local_bits: Option<u64>,
    /// Local: the largest file the server takes, when it has said.
    local_limit: Option<u64>,
    /// What of the sound goes in, when the caller offers the choice.
    sound: Option<SoundChoices>,
    /// Why a sound can't go in, and whose voices would.
    sound_notes: SoundNotes,
    /// Voices that went while the dialog was open, said.
    removed: Option<String>,
    /// Where the dialog's body is scrolled to.
    scroll: ScrollHandle,
    /// The picker just chosen is still to be scrolled into view.
    reveal_picker: bool,
    trim: Entity<TrimTimeline>,
    target: CaptureTarget,
    channels: Picker,
    dms: Picker,
    busy: bool,
    /// A queued clip is being made: the dialog waits for its event.
    processing: bool,
    failed: Option<String>,
    /// Said, not failed: the snapshot was made again ([`SNAPSHOT_RENEWED`]).
    notice: Option<String>,
    /// The share is VP8, so the server can't replay it without an encode: why it wasn't H.264.
    screen_note: Option<String>,
    /// A replay request got a busy (503) answer: the server's words while core waits to retry.
    busy_note: Option<String>,
    /// The replay is recorded on this computer: the owner keeps the buffer's length up to date
    /// and sends the clip itself.
    local: bool,
    /// Local, and the server can't take a clip made here: it can be downloaded only.
    download_only: bool,
    /// Local: the clip on its way to the server.
    upload: Option<ClipUploadView>,
    /// Local, and the share has ended.
    ended: bool,
    /// The buffered seconds the session view last gave and when: the status line counts from them.
    buffered: Option<(u32, Instant)>,
    /// Ticks the status line once a second while recording.
    ticker: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<CaptureEvent> for CaptureReplayDialog {}

impl CaptureReplayDialog {
    /// A fresh dialog: 5 minutes to the library, as the web opens it. Make one per opening.
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let trim = cx.new(|cx| {
            let mut trim = TrimTimeline::new(cx);
            trim.set_rate(Some(SERVER_BYTES_PER_SECOND), cx);
            trim.set_shown(true, cx);
            trim
        });
        let channels = Picker::new(window, cx);
        let dms = Picker::new(window, cx);
        let subscriptions = vec![
            cx.subscribe(&trim, |dialog, _, event: &TrimEvent, cx| match event {
                TrimEvent::Changed(_) => {
                    // Only the sound switches follow the range.
                    if dialog.sound.is_some() {
                        cx.emit(CaptureEvent::RangeChanged);
                    }
                    cx.notify();
                }
                TrimEvent::Retry => cx.emit(CaptureEvent::Retry),
                TrimEvent::NeedSnapshot(generation) => {
                    cx.emit(CaptureEvent::NeedSnapshot(*generation))
                }
            }),
            cx.subscribe(&channels.state, |dialog, _, event, cx| {
                if confirmed(&mut dialog.channels, event, cx) {
                    dialog.failed = None;
                    cx.notify();
                }
            }),
            cx.subscribe(&dms.state, |dialog, _, event, cx| {
                if confirmed(&mut dialog.dms, event, cx) {
                    dialog.failed = None;
                    cx.notify();
                }
            }),
        ];
        Self {
            name: text_state(window, cx, false),
            default_name: String::new(),
            sent_name: String::new(),
            saved: None,
            state: ReplayState::Off,
            session: ReplaySessionView::default(),
            minutes: DEFAULT_PRESET.minutes(),
            local_length: LOCAL_REPLAY_DEFAULT_MINUTES,
            local_bits: None,
            local_limit: None,
            sound: None,
            sound_notes: SoundNotes::default(),
            removed: None,
            scroll: ScrollHandle::new(),
            reveal_picker: false,
            trim,
            target: CaptureTarget::Library,
            channels,
            dms,
            busy: false,
            processing: false,
            failed: None,
            notice: None,
            screen_note: None,
            busy_note: None,
            local: false,
            download_only: false,
            upload: None,
            ended: false,
            buffered: None,
            ticker: None,
            _subscriptions: subscriptions,
        }
    }

    /// `VoiceView::replay` and `Core::replay_session()`, whenever either changes.
    pub fn set_state(
        &mut self,
        state: ReplayState,
        session: ReplaySessionView,
        cx: &mut Context<Self>,
    ) {
        let session_id = match &state {
            ReplayState::Recording { session_id } => Some(session_id.clone()),
            _ => None,
        };
        let now = cx.background_executor().now();
        self.state = state;
        self.session = session.clone();
        self.ended = false;
        self.buffered = match &self.state {
            ReplayState::Recording { .. }
                if !self.local
                    && self.session.state == LoadState::Ready
                    && self.session.total_seconds > 0 =>
            {
                match self.buffered {
                    Some((seconds, at)) if seconds == self.session.total_seconds => {
                        Some((seconds, at))
                    }
                    _ => Some((self.session.total_seconds, now)),
                }
            }
            _ => None,
        };
        self.trim.update(cx, |trim, cx| {
            trim.set_session(session, cx);
            trim.set_session_id(session_id, cx);
        });
        self.tick(cx);
        cx.notify();
    }

    /// The replay is recorded on this computer. Say it before the dialog is first drawn.
    pub fn set_local(&mut self, cx: &mut Context<Self>) {
        self.local = true;
        self.trim.update(cx, |trim, cx| {
            trim.set_local(cx);
            trim.set_rate(None, cx);
        });
        cx.notify();
    }

    /// Local: how long the recording keeps, and what it takes a second
    /// (`semaphore_core::model::LOCAL_REPLAY_LENGTHS`). A preset that is no longer offered
    /// becomes the longest one that isn't longer.
    pub fn set_local_length(
        &mut self,
        length: u32,
        bits_per_second: Option<u64>,
        cx: &mut Context<Self>,
    ) {
        if (self.local_length, self.local_bits) == (length, bits_per_second) {
            return;
        }
        self.local_length = length;
        self.local_bits = bits_per_second;
        self.minutes = local_replay_presets(length)
            .into_iter()
            .rfind(|&minutes| minutes <= self.minutes)
            .unwrap_or(length);
        let rate = bits_per_second.map(|bits| bits / 8);
        self.trim.update(cx, |trim, cx| trim.set_rate(rate, cx));
        cx.notify();
    }

    /// The last this many minutes, as a capture with no preview asks the server.
    pub fn minutes(&self) -> u32 {
        self.minutes
    }

    /// The "Last" length chosen, in seconds: what a recording on this computer is cut to with no
    /// preview.
    pub fn last_seconds(&self, cx: &App) -> u32 {
        self.trim.read(cx).last_picked()
    }

    /// The server's recorder, asked for less than a minute of a replay it hasn't shown, sends the
    /// last minute: it cuts such a capture by whole minutes.
    fn sends_a_minute(&self, cx: &App) -> bool {
        let trim = self.trim.read(cx);
        !self.local && trim.clip().is_none() && trim.last_picked() < 60
    }

    /// The preset as the server takes it. A longer local one is only read from [`Self::minutes`].
    fn server_minutes(&self) -> ReplayMinutes {
        match self.minutes {
            1 => ReplayMinutes::One,
            2 => ReplayMinutes::Two,
            5 => ReplayMinutes::Five,
            _ => ReplayMinutes::Ten,
        }
    }

    /// The minutes a capture asks for: the server reads them only with no `trim`, and then they
    /// are the "Last" length in whole minutes (30 s becomes 1).
    fn asked_minutes(&self, trim: Option<ReplayTrim>, cx: &App) -> ReplayMinutes {
        if trim.is_some() {
            return self.server_minutes();
        }
        match self.last_seconds(cx) {
            0..=60 => ReplayMinutes::One,
            61..=120 => ReplayMinutes::Two,
            121..=300 => ReplayMinutes::Five,
            _ => ReplayMinutes::Ten,
        }
    }

    /// Local: the largest file the server takes, to say before a clip is made that it will be
    /// over.
    pub fn set_local_limit(&mut self, bytes: Option<u64>, cx: &mut Context<Self>) {
        if self.local_limit != bytes {
            self.local_limit = bytes;
            cx.notify();
        }
    }

    /// The line for a clip that will clearly be over the server's limit. "Download only" still
    /// takes it.
    fn too_large_note(&self, cx: &App) -> Option<String> {
        if !self.local || self.download_only {
            return None;
        }
        let seconds = match self.trim.read(cx).clip() {
            Some(clip) => clip.length(),
            // No preview yet: the last that many minutes, of what is recorded.
            None => match self.status(cx) {
                BufferStatus::Recording {
                    seconds: Some(held),
                }
                | BufferStatus::Stopped { seconds: held } => {
                    f64::from(held.min(self.last_seconds(cx)))
                }
                _ => return None,
            },
        };
        let estimate = (seconds * (self.local_bits? / 8) as f64) as u64;
        clip_may_be_too_large_line(estimate, self.local_limit?)
    }

    /// Local: whether the server takes a clip made here. While it doesn't, only "Download only"
    /// is left, with a line that says why.
    pub fn set_clip_server(&mut self, takes: bool, cx: &mut Context<Self>) {
        self.download_only = !takes;
        if self.download_only {
            self.target = CaptureTarget::Download;
        }
        cx.notify();
    }

    /// Local: the clip on its way or stopped, `None` once it is over. The controls wait for
    /// one on its way.
    pub fn set_upload(&mut self, upload: Option<ClipUploadView>, cx: &mut Context<Self>) {
        if upload
            .as_ref()
            .is_some_and(|upload| upload.failed.is_none())
        {
            self.busy = false;
            self.failed = None;
        }
        self.upload = upload;
        cx.notify();
    }

    fn sending(&self) -> bool {
        self.upload
            .as_ref()
            .is_some_and(|upload| upload.failed.is_none())
    }

    /// The clip on its way, for rigs and the owner.
    pub fn upload(&self) -> Option<&ClipUploadView> {
        self.upload.as_ref()
    }

    /// The local recording's buffer: `seconds` of it, of the recording `recording` names (another
    /// name is another share). `ended`: the share is over and this is what is held of it.
    pub fn set_local_buffer(
        &mut self,
        recording: String,
        seconds: u32,
        ended: bool,
        cx: &mut Context<Self>,
    ) {
        let session = ReplaySessionView {
            state: LoadState::Ready,
            active: true,
            total_seconds: seconds,
            ..ReplaySessionView::default()
        };
        self.set_state(
            ReplayState::Recording {
                session_id: recording,
            },
            session,
            cx,
        );
        self.ended = ended;
        cx.notify();
    }

    /// The default name, for the empty field.
    pub fn set_default_name(&mut self, name: String, cx: &mut Context<Self>) {
        self.default_name = name;
        cx.notify();
    }

    /// What the capture was sent to be called.
    pub fn set_sent_name(&mut self, name: String) {
        self.sent_name = name;
    }

    /// Types a name (stories and tests).
    pub fn type_name(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let name = name.to_owned();
        self.name
            .update(cx, |field, cx| field.set_value(name, window, cx));
        cx.notify();
    }

    /// The clip this dialog waited for was saved.
    pub fn set_saved(&mut self, clip_id: String, cx: &mut Context<Self>) {
        self.processing = false;
        // The trimmer leaves with the form: its preview stops.
        self.trim.update(cx, |trim, cx| trim.set_shown(false, cx));
        self.saved = Some(Saved {
            clip_id,
            public: false,
            busy: false,
            failed: None,
            note: None,
        });
        cx.notify();
    }

    /// What didn't go with the saved clip.
    pub fn set_saved_note(&mut self, note: Option<String>, cx: &mut Context<Self>) {
        if let Some(saved) = &mut self.saved {
            saved.note = note;
            cx.notify();
        }
    }

    /// The switch's change ended: the clip is `public` now, or `error` says why it didn't change.
    pub fn set_public_result(
        &mut self,
        public: bool,
        error: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if let Some(saved) = &mut self.saved {
            saved.busy = false;
            match error {
                Some(error) => saved.failed = Some(error),
                None => saved.public = public,
            }
            cx.notify();
        }
    }

    pub(super) fn set_public(&mut self, public: bool, cx: &mut Context<Self>) {
        let Some(saved) = self.saved.as_mut().filter(|saved| !saved.busy) else {
            return;
        };
        saved.busy = true;
        saved.failed = None;
        let clip_id = saved.clip_id.clone();
        cx.emit(CaptureEvent::SetPublic { clip_id, public });
        cx.notify();
    }

    /// The clip's name, when one is typed.
    pub fn typed_name(&self, cx: &App) -> Option<String> {
        let name = self.name.read(cx).value().trim().to_owned();
        (!name.is_empty()).then_some(name)
    }

    /// The current community's text channels, as `#name`; `None` while they load.
    pub fn set_channels(&mut self, choices: Choices, window: &mut Window, cx: &mut Context<Self>) {
        self.channels.set(choices, window, cx);
        cx.notify();
    }

    /// My DM conversations, named by their members; `None` while they load.
    pub fn set_dms(&mut self, choices: Choices, window: &mut Window, cx: &mut Context<Self>) {
        self.dms.set(choices, window, cx);
        cx.notify();
    }

    /// A capture or download is on its way: the controls wait.
    pub fn set_busy(&mut self, busy: bool, cx: &mut Context<Self>) {
        self.busy = busy;
        cx.notify();
    }

    /// Why the last capture failed, shown above the actions; `None` clears it.
    pub fn set_failed(&mut self, message: Option<String>, cx: &mut Context<Self>) {
        self.failed = message;
        cx.notify();
    }

    /// The share went out as VP8 rather than H.264, so replay can't copy it: the reason from
    /// `ShareVp8Reason::replay_note`, or `None` when it is H.264 or no share is running.
    pub fn set_screen_replay_note(&mut self, note: Option<String>, cx: &mut Context<Self>) {
        self.screen_note = note;
        cx.notify();
    }

    /// Core got the server's busy (503) answer and is waiting to try once more.
    pub fn set_replay_busy(&mut self, busy: bool, cx: &mut Context<Self>) {
        self.busy_note = busy.then(|| semaphore_core::model::REPLAY_BUSY_MESSAGE.to_owned());
        cx.notify();
    }

    /// A queued clip (`Core::queue_replay_capture`) is being made: the dialog says so and waits;
    /// `false` when its failure came back (with `set_failed`).
    pub fn set_processing(&mut self, processing: bool, cx: &mut Context<Self>) {
        self.processing = processing;
        if processing {
            self.busy = false;
            self.failed = None;
        }
        cx.notify();
    }

    pub fn processing(&self) -> bool {
        self.processing
    }

    /// The trim's snapshot came, or failed (`CaptureEvent::NeedSnapshot` of `generation`).
    pub fn set_snapshot(
        &mut self,
        generation: u64,
        result: Result<semaphore_core::model::ReplaySnapshotResult, String>,
        cx: &mut Context<Self>,
    ) {
        self.trim
            .update(cx, |trim, cx| trim.set_snapshot(generation, result, cx));
    }

    /// The capture found its snapshot gone (`QueuedCapture::SnapshotGone`): the trim takes a fresh
    /// one, and the dialog says to capture again.
    pub fn snapshot_gone(&mut self, cx: &mut Context<Self>) {
        self.busy = false;
        self.failed = None;
        self.notice = Some(SNAPSHOT_RENEWED.to_owned());
        self.trim.update(cx, |trim, cx| trim.renew_snapshot(cx));
        cx.notify();
    }

    /// The controls wait: a capture on its way or a clip being made.
    fn waiting(&self) -> bool {
        self.busy || self.processing || self.sending()
    }

    pub fn trim(&self) -> &Entity<TrimTimeline> {
        &self.trim
    }

    pub fn status(&self, cx: &App) -> BufferStatus {
        let elapsed = self.buffered.map_or(Duration::ZERO, |(_, at)| {
            cx.background_executor().now().saturating_duration_since(at)
        });
        let cap = if self.local {
            self.local_length * 60
        } else {
            model::BUFFER_CAP
        };
        match model::buffer_status_up_to(&self.state, &self.session, elapsed, cap) {
            BufferStatus::Recording {
                seconds: Some(seconds),
            } if self.ended => BufferStatus::Stopped { seconds },
            status => status,
        }
    }

    /// Whether the status line counts up: recording, with a known buffer length above zero.
    fn counting(&self) -> bool {
        !self.local
            && matches!(self.state, ReplayState::Recording { .. })
            && self.session.state == LoadState::Ready
            && self.session.total_seconds > 0
    }

    /// Re-renders once a second while the line counts: a new server value resets the base.
    fn tick(&mut self, cx: &mut Context<Self>) {
        if self.ticker.is_some() || !self.counting() {
            return;
        }
        self.ticker = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let going = this.update(cx, |dialog, cx| {
                    cx.notify();
                    dialog.counting()
                });
                if !matches!(going, Ok(true)) {
                    this.update(cx, |dialog, _| dialog.ticker = None).ok();
                    break;
                }
            }
        }));
    }

    pub fn set_minutes(&mut self, minutes: ReplayMinutes, cx: &mut Context<Self>) {
        self.set_preset(minutes.minutes(), cx);
    }

    /// As [`Self::set_minutes`], for any length: chooses the last that many minutes.
    pub fn set_preset(&mut self, minutes: u32, cx: &mut Context<Self>) {
        self.minutes = minutes;
        self.trim
            .update(cx, |trim, cx| trim.choose_last(minutes * 60, cx));
        cx.notify();
    }

    /// The film strip and loudness of the replay, for the timeline.
    pub fn set_overview(&mut self, overview: Option<ReplayOverview>, cx: &mut Context<Self>) {
        self.trim
            .update(cx, |trim, cx| trim.set_overview(overview, cx));
    }

    /// Offers the sound switches, as `choices` has them; `None` shows none.
    pub fn set_sound(&mut self, choices: Option<SoundChoices>, cx: &mut Context<Self>) {
        self.sound = choices;
        cx.notify();
    }

    /// What of the sound goes in, when the choice is offered.
    pub fn sound(&self) -> Option<SoundChoices> {
        self.sound
    }

    fn switch_sound(&mut self, source: SoundSource, on: bool, cx: &mut Context<Self>) {
        let Some(sound) = &mut self.sound else {
            return;
        };
        match source {
            SoundSource::System => sound.system = on,
            SoundSource::Microphone => sound.microphone = on,
            SoundSource::Voices => sound.voices = on,
        }
        cx.emit(CaptureEvent::SoundChanged(*sound));
        cx.notify();
    }

    /// What is said under the sound switches: a note on one disables it.
    pub fn set_sound_notes(&mut self, notes: SoundNotes, cx: &mut Context<Self>) {
        if self.sound_notes != notes {
            self.sound_notes = notes;
            cx.notify();
        }
    }

    pub fn sound_notes(&self) -> &SoundNotes {
        &self.sound_notes
    }

    /// The line saying that voices went while the dialog was open.
    pub fn set_voices_removed(&mut self, line: Option<String>, cx: &mut Context<Self>) {
        if self.removed != line {
            self.removed = line;
            cx.notify();
        }
    }

    pub fn voices_removed(&self) -> Option<&str> {
        self.removed.as_deref()
    }

    /// The trim's preview has another sound under `snapshot_id`: opened again where it is.
    pub fn reload_preview(&mut self, snapshot_id: String, cx: &mut Context<Self>) {
        self.trim
            .update(cx, |trim, cx| trim.reload_preview(snapshot_id, cx));
    }

    /// A story's way in: the body scrolled down by `by`, where there is that much to scroll.
    #[cfg(feature = "stories")]
    pub(super) fn story_scroll(&mut self, by: f32, cx: &mut Context<Self>) {
        self.scroll.set_offset(point(px(0.), px(-by)));
        cx.notify();
    }

    /// The window's players, for the trim's preview (`None`: a build without them).
    pub fn set_players(&mut self, players: Option<crate::player::Players>, cx: &mut Context<Self>) {
        self.trim
            .update(cx, |trim, cx| trim.set_players(players, cx));
    }

    /// Picks where the clip goes. The first pick of a channel or DM asks the owner for the list.
    pub fn set_target(&mut self, target: CaptureTarget, cx: &mut Context<Self>) {
        if self.target == target {
            return;
        }
        self.target = target;
        self.failed = None;
        self.reveal_picker = matches!(target, CaptureTarget::Channel | CaptureTarget::Dm);
        match target {
            CaptureTarget::Channel if self.channels.choices.is_none() => {
                cx.emit(CaptureEvent::NeedDestinations(DestinationKind::Channel))
            }
            CaptureTarget::Dm if self.dms.choices.is_none() => {
                cx.emit(CaptureEvent::NeedDestinations(DestinationKind::Dm))
            }
            _ => {}
        }
        cx.notify();
    }

    /// Picks a channel or DM by id (stories and tests).
    pub fn pick(&mut self, target: CaptureTarget, id: &str, window: &mut Window, cx: &mut App) {
        match target {
            CaptureTarget::Channel => self.channels.pick(id, window, cx),
            CaptureTarget::Dm => self.dms.pick(id, window, cx),
            _ => {}
        }
    }

    /// Capture: what the choices ask for, or why not.
    pub fn capture(&mut self, cx: &mut Context<Self>) {
        if self.waiting() || !self.status(cx).can_capture() {
            return;
        }
        self.notice = None;
        let name = self.typed_name(cx);
        if (self.local || self.target != CaptureTarget::Download)
            && name
                .as_ref()
                .is_some_and(|name| name.chars().count() > CLIP_NAME_MAX_LENGTH)
        {
            return self.refuse(NAME_TOO_LONG, cx);
        }
        let destination = match self.target {
            CaptureTarget::Download => {
                let (trim, snapshot_id) = match self.chosen(cx) {
                    Ok(chosen) => chosen,
                    Err(line) => return self.refuse(line, cx),
                };
                cx.emit(CaptureEvent::DownloadOnly {
                    minutes: self.asked_minutes(trim, cx),
                    trim,
                    snapshot_id,
                });
                return;
            }
            CaptureTarget::Library => ClipDestination::Library,
            CaptureTarget::Channel => match &self.channels.picked {
                Some(channel_id) => ClipDestination::Channel {
                    channel_id: channel_id.clone(),
                },
                None => return self.refuse("Please select a channel", cx),
            },
            CaptureTarget::Dm => match &self.dms.picked {
                Some(dm_group_id) => ClipDestination::Dm {
                    dm_group_id: dm_group_id.clone(),
                },
                None => return self.refuse("Please select a DM conversation", cx),
            },
        };
        let (trim, snapshot_id) = match self.chosen(cx) {
            Ok(chosen) => chosen,
            Err(line) => return self.refuse(line, cx),
        };
        cx.emit(CaptureEvent::Capture(CaptureRequest {
            minutes: self.asked_minutes(trim, cx),
            trim,
            destination,
            snapshot_id,
            name,
        }));
    }

    /// The part to take: the trimmer's clip and its snapshot, and nothing else while a clip is on
    /// screen. With no clip, the "Last" length, in whole minutes for the server (30 s becomes 1).
    fn chosen(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Result<(Option<ReplayTrim>, Option<String>), &'static str> {
        let trimmer = self.trim.read(cx);
        if let Some(trim) = trimmer.trim() {
            if let Some(snapshot_id) = trimmer.snapshot_id() {
                return Ok((Some(trim), Some(snapshot_id.to_owned())));
            }
            // Its snapshot is gone and no other has come: ask again, unless one is on its way.
            self.trim.update(cx, |trim, cx| trim.refresh(cx));
            return Err("The replay preview is still loading");
        }
        Ok((None, None))
    }

    fn refuse(&mut self, message: &str, cx: &mut Context<Self>) {
        self.failed = Some(message.to_owned());
        // The line stands at the top of the body.
        self.reveal_picker = false;
        self.scroll.set_offset(point(px(0.), px(0.)));
        cx.notify();
    }

    fn target_row(
        &self,
        target: CaptureTarget,
        title: &'static str,
        caption: &'static str,
        cx: &mut Context<Self>,
    ) -> Div {
        div().flex().flex_col().child(
            Radio::new(
                SharedString::from(format!("capture-target-{}", target.key())),
                title,
                self.target == target,
            )
            .description(caption)
            .disabled(self.waiting() || (self.download_only && target != CaptureTarget::Download))
            .on_select({
                let view = cx.weak_entity();
                move |_, cx| {
                    view.update(cx, |dialog, cx| dialog.set_target(target, cx))
                        .ok();
                }
            }),
        )
    }

    /// The clip on its way, drawn as an attachment on its way is: the bar, or why it stopped
    /// and what is left to do with it.
    fn upload_tile(&self, cx: &mut Context<Self>) -> Option<Div> {
        let upload = self.upload.as_ref()?;
        let id = upload.id;
        let detail = if upload.saving {
            CLIP_SAVING.to_owned()
        } else {
            file_size(upload.size_bytes)
        };
        let mut tile =
            AttachmentTile::new("capture-upload", AttachmentKind::File, upload.title.clone())
                .detail(detail);
        let mut below = None;
        tile = match &upload.failed {
            Some(error) => {
                let view = cx.weak_entity();
                let tile = tile.error(error.line().to_owned());
                let tile = if error.retryable {
                    tile.on_retry(move |_, cx| {
                        view.update(cx, |_, cx| cx.emit(CaptureEvent::RetryUpload(id)))
                            .ok();
                    })
                } else {
                    tile
                };
                let download = Button::new("capture-download-instead", words::DOWNLOAD_INSTEAD)
                    .soft()
                    .start_icon(LoungeIcon::Download)
                    .on_click(
                        cx.listener(move |_, _, _, cx| cx.emit(CaptureEvent::DownloadUpload(id))),
                    );
                let library = upload.destination_refused.then(|| {
                    Button::new("capture-upload-library", words::SAVE_TO_LIBRARY)
                        .soft()
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.emit(CaptureEvent::UploadToLibrary(id))
                        }))
                });
                let maybe = upload.maybe_saved.then(|| {
                    let color = cx.sem().role.text_secondary;
                    div()
                        .id("capture-maybe-saved")
                        .test_support()
                        .child(text(Variant::Body2, CLIP_MAYBE_SAVED).text_color(color))
                });
                below = Some(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(SPACE_SM))
                        .mt(px(SPACE_SM))
                        .children(maybe)
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap(px(SPACE_SM))
                                .child(download)
                                .children(library),
                        ),
                );
                tile
            }
            None => {
                let fraction = upload.sent_bytes as f32 / upload.size_bytes.max(1) as f32;
                tile.progress((fraction * 100.).clamp(0., 100.))
            }
        };
        Some(div().mb(px(SPACE_SM)).child(tile).children(below))
    }

    fn status_line(&self, cx: &App) -> Option<AnyElement> {
        let status = self.status(cx);
        let line = status.line();
        Some(match status {
            BufferStatus::Recording { .. } | BufferStatus::Stopped { .. } => {
                let sem = cx.sem();
                let dot = match status {
                    BufferStatus::Recording { .. } => sem.role.positive,
                    _ => sem.role.text_secondary,
                };
                div()
                    .id("capture-status")
                    .test_support()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(div().size(px(8.)).rounded_full().bg(dot))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(text(Variant::Body2, line).text_color(sem.role.text_secondary)),
                    )
                    .into_any_element()
            }
            BufferStatus::Failed { .. } | BufferStatus::CantRecord { .. } => {
                Alert::new("replay-capture-alert-1", Severity::Danger, line).into_any_element()
            }
            BufferStatus::WarmingUp | BufferStatus::Starting => {
                Alert::new("replay-capture-alert-2", Severity::Info, line).into_any_element()
            }
            BufferStatus::NotRecording => {
                Alert::new("replay-capture-alert-3", Severity::Warning, line).into_any_element()
            }
        })
    }
}

/// Over an element of the scrolled body: scrolls until its bottom is in sight, once.
fn reveal_in(scroll: ScrollHandle) -> impl IntoElement {
    canvas(
        move |bounds, window, _| {
            let under = bounds.bottom() - scroll.bounds().bottom();
            if under > px(0.) {
                let offset = scroll.offset();
                scroll.set_offset(point(offset.x, offset.y - under));
                window.refresh();
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

impl CaptureTarget {
    fn key(self) -> &'static str {
        match self {
            Self::Library => "library",
            Self::Channel => "channel",
            Self::Dm => "dm",
            Self::Download => "download",
        }
    }
}

impl CaptureReplayDialog {
    /// The dialog once its clip is saved: its name, "Visible on profile" and Done.
    fn saved_dialog(&self, saved: &Saved, cx: &mut Context<Self>) -> Dialog {
        let sem = cx.sem().clone();
        let view = cx.weak_entity();
        let close = {
            let view = view.clone();
            move |cx: &mut App| {
                view.update(cx, |_, cx| cx.emit(CaptureEvent::Close)).ok();
            }
        };
        let done = close.clone();
        let body = div()
            .id("capture-saved")
            .test_support()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(text(Variant::Subtitle1, "Recording saved").text_color(sem.role.text))
            .child(text(Variant::Body2, self.sent_name.clone()).text_color(sem.role.text_secondary))
            .children(saved.note.clone().map(|note| {
                div()
                    .id("capture-not-posted")
                    .test_support()
                    .child(Alert::new(
                        "replay-capture-not-posted",
                        Severity::Warning,
                        note,
                    ))
            }))
            .child(
                Switch::new("capture-public", "Visible on profile", saved.public)
                    .disabled(saved.busy)
                    .on_change(move |on, _, cx| {
                        view.update(cx, |dialog, cx| dialog.set_public(on, cx)).ok();
                    }),
            )
            .children(
                saved
                    .failed
                    .clone()
                    .map(|message| Alert::new("replay-capture-public", Severity::Danger, message)),
            );
        Dialog::new("capture-replay-dialog", "Capture replay")
            .width(600.)
            .on_close(move |_, cx| close(cx))
            .body(body)
            .action(
                Button::new("capture-done", "Done")
                    .primary()
                    .on_click(move |_, _, cx| done(cx)),
            )
    }
}

impl Render for CaptureReplayDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(saved) = &self.saved {
            return self.saved_dialog(saved, cx);
        }
        let phone = is_phone(window);
        let viewport = window.viewport_size();
        let columns = f32::from(viewport.width) >= WIDE;
        let width = if phone {
            f32::from(viewport.width)
        } else {
            (f32::from(viewport.width) * 0.9).min(if columns { 1000. } else { 640. })
        };
        // A phone's footer stacks its buttons, so it needs more of the height, and more again
        // with the clip's own Cancel or Discard.
        let third = self.upload.as_ref().is_some_and(|upload| !upload.saving);
        let chrome = match (phone, third) {
            (true, true) => 248.,
            (true, false) => 200.,
            (false, _) => 168.,
        };
        let body_max = (f32::from(viewport.height) - chrome).max(240.);
        let sem = cx.sem().clone();
        let can_capture = self.status(cx).can_capture();
        let view = cx.weak_entity();
        let close = {
            let view = view.clone();
            move |cx: &mut App| {
                view.update(cx, |_, cx| cx.emit(CaptureEvent::Close)).ok();
            }
        };
        let heading = |line: &'static str| text(Variant::Subtitle2, line).text_color(sem.role.text);
        let picker = match self.target {
            CaptureTarget::Channel => Some(self.channels.field(
                "capture-channel",
                "Select Channel",
                "This community has no text channels.",
                self.waiting(),
                cx,
            )),
            CaptureTarget::Dm => Some(self.dms.field(
                "capture-dm",
                "Select DM",
                "You have no conversations yet.",
                self.waiting(),
                cx,
            )),
            _ => None,
        };
        // Seen without scrolling, also on a phone: under the status line. A status line that
        // says the same stands alone.
        let low_disk = [&self.screen_note, &self.failed]
            .into_iter()
            .any(|line| line.as_deref() == Some(LOCAL_REPLAY_LOW_DISK));
        let low_disk =
            (low_disk && !matches!(self.status(cx), BufferStatus::Failed { .. })).then(|| {
                div()
                    .id("capture-low-disk")
                    .test_support()
                    .child(Alert::new(
                        "replay-capture-low-disk",
                        Severity::Warning,
                        LOCAL_REPLAY_LOW_DISK,
                    ))
            });
        let other =
            |line: &Option<String>| line.clone().filter(|line| line != LOCAL_REPLAY_LOW_DISK);
        let name = (self.local || self.target != CaptureTarget::Download).then(|| {
            let mut field =
                TextField::new("capture-name", &self.name, "Clip name").disabled(self.waiting());
            if !self.default_name.is_empty() {
                field = field.placeholder(self.default_name.clone());
            }
            if self.name.read(cx).value().trim().chars().count() > CLIP_NAME_MAX_LENGTH {
                field = field.helper(NAME_TOO_LONG).error(true);
            }
            field
        });
        let sound = self.sound.map(|choices| {
            let view = view.clone();
            let notes = self.sound_notes.clone();
            SoundRows::new(choices, self.waiting(), move |source, on, _, cx| {
                view.update(cx, |dialog, cx| dialog.switch_sound(source, on, cx))
                    .ok();
            })
            .notes(notes)
            .removed(self.removed.clone())
        });
        // What is said about the capture, over both columns.
        let above = div()
            .flex()
            .flex_col()
            .gap(px(SPACE_SM))
            .children(self.status_line(cx))
            .children(low_disk)
            .children(self.upload_tile(cx))
            .when(self.processing, |above| {
                above.child(
                    div()
                        .id("capture-processing")
                        .test_support()
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .child(Spinner::new("capture-processing-spinner"))
                        .child(div().flex_1().min_w_0().child(
                            text(Variant::Body2, PROCESSING).text_color(sem.role.text_secondary),
                        )),
                )
            })
            .children(self.notice.clone().map(|message| {
                div().id("capture-notice").test_support().child(Alert::new(
                    "replay-capture-alert-5",
                    Severity::Info,
                    message,
                ))
            }))
            .children(other(&self.screen_note).map(|message| {
                div()
                    .id("capture-screen-note")
                    .test_support()
                    .child(Alert::new("replay-capture-vp8", Severity::Info, message))
            }))
            .children(self.busy_note.clone().map(|message| {
                div()
                    .id("capture-busy-note")
                    .test_support()
                    .child(Alert::new("replay-capture-busy", Severity::Info, message))
            }))
            .children(self.too_large_note(cx).map(|line| {
                div()
                    .id("capture-may-be-too-large")
                    .test_support()
                    .child(Alert::new(
                        "replay-capture-may-be-too-large",
                        Severity::Warning,
                        line,
                    ))
            }))
            .children(
                other(&self.failed)
                    .map(|message| Alert::new("replay-capture-alert-4", Severity::Danger, message)),
            );
        let side = div()
            .id("capture-side")
            .test_support()
            .flex()
            .flex_col()
            .gap(px(20.))
            .map(|side| match columns {
                true => side.w(px(300.)).flex_none(),
                false => side.w_full(),
            })
            .children(sound)
            .children(name)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(heading("Where it goes"))
                    .children(self.download_only.then(|| {
                        div()
                            .id("capture-download-only")
                            .test_support()
                            .mt(px(SPACE_SM))
                            .child(
                                text(Variant::Body2, semaphore_core::model::CLIP_SERVER_TOO_OLD)
                                    .text_color(sem.role.text_secondary),
                            )
                    }))
                    .child(self.target_row(
                        CaptureTarget::Library,
                        "Save to my library",
                        "Find it later on your profile",
                        cx,
                    ))
                    .child(self.target_row(
                        CaptureTarget::Channel,
                        "Share to a channel",
                        "Also saved to your library",
                        cx,
                    ))
                    .child(self.target_row(
                        CaptureTarget::Dm,
                        "Share to a DM",
                        "Also saved to your library",
                        cx,
                    ))
                    .child(self.target_row(
                        CaptureTarget::Download,
                        "Download only",
                        "Nothing goes to the server",
                        cx,
                    ))
                    .children(picker.map(|picker| {
                        // Until its list is in: a "Loading..." line is shorter than the field.
                        let reveal = self.reveal_picker;
                        let listed = match self.target {
                            CaptureTarget::Channel => self.channels.choices.is_some(),
                            _ => self.dms.choices.is_some(),
                        };
                        self.reveal_picker = reveal && !listed;
                        let scroll = self.scroll.clone();
                        div()
                            .mt(px(12.))
                            .relative()
                            .child(picker)
                            .when(reveal, |field| field.child(reveal_in(scroll)))
                    })),
            );
        let body = div()
            .id("capture-body")
            .test_support()
            .flex()
            .flex_col()
            .gap(px(SPACE_SM))
            .max_h(px(body_max))
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            // I and O anywhere in the dialog but the name field; Space and the sliders' keys while
            // a slider has the focus, which a click on a trimmer button leaves it with.
            .on_key_down(cx.listener(|dialog, event: &KeyDownEvent, window, cx| {
                let typing = dialog.name.read(cx).focus_handle(cx).is_focused(window);
                if !typing
                    && dialog
                        .trim
                        .update(cx, |trim, cx| trim.key(&event.keystroke, window, cx))
                {
                    cx.stop_propagation();
                }
            }))
            .child(above)
            .child(
                div()
                    .flex()
                    .gap(px(24.))
                    .map(|row| match columns {
                        true => row.flex_row().items_start(),
                        false => row.flex_col(),
                    })
                    .child(
                        div()
                            .map(|trimmer| match columns {
                                true => trimmer.flex_1().min_w_0(),
                                false => trimmer.w_full(),
                            })
                            // The timeline reaches past its column.
                            .px(px(if columns { 0. } else { 4. }))
                            .child(self.trim.clone()),
                    )
                    .child(side),
            );
        let uploading = self.upload.as_ref().map(|upload| upload.id);
        // A stopped upload waits: nothing is on its way, and another clip may be captured.
        let sending = self.sending();
        // While the server saves it, it's too late to cancel.
        let discard = self
            .upload
            .as_ref()
            .filter(|upload| !upload.saving)
            .map(|upload| {
                let label = if upload.failed.is_some() {
                    words::DISCARD_CLIP
                } else {
                    "Cancel upload"
                };
                (upload.id, label)
            });
        let label = match (self.busy, self.target) {
            _ if self.processing => "Making clip...",
            _ if sending => "Uploading...",
            (true, CaptureTarget::Download) => "Downloading...",
            (true, _) => "Capturing...",
            _ => "Capture",
        };
        let label = match self.trim.read(cx).clip() {
            Some(clip) if label == "Capture" => {
                format!("Capture {}", trim_words::span(clip.length()))
            }
            None if label == "Capture" && can_capture && self.sends_a_minute(cx) => {
                format!("Capture {}", trim_words::span(60.))
            }
            _ => label.to_owned(),
        };
        Dialog::new("capture-replay-dialog", "Capture replay")
            .width(width)
            .on_close({
                let close = close.clone();
                move |_, cx| close(cx)
            })
            .body(body)
            .action(
                // With a clip on its way, closing leaves it going: stopping it has its own button.
                Button::new(
                    "capture-cancel",
                    if uploading.is_some() {
                        "Close"
                    } else {
                        "Cancel"
                    },
                )
                .ghost()
                .disabled(self.busy)
                .on_click(move |_, _, cx| close(cx)),
            )
            .when_some(discard, |dialog, (id, label)| {
                dialog.action(
                    Button::new("capture-cancel-upload", label)
                        .ghost()
                        .on_click(
                            cx.listener(move |_, _, _, cx| cx.emit(CaptureEvent::CancelUpload(id))),
                        ),
                )
            })
            .action(
                // The actions row is padded 8 px, the body 24: on desktop the button ends where
                // the body does instead of past it (a phone keeps the row's own edge).
                div().when(!phone, |end| end.mr(px(16.))).child(
                    Button::new("capture-go", label)
                        .primary()
                        .start_icon(LoungeIcon::Video)
                        .disabled(!can_capture || sending)
                        .loading(self.busy || self.processing || sending)
                        .on_click(move |_, _, cx| {
                            view.update(cx, |dialog, cx| dialog.capture(cx)).ok();
                        }),
                ),
            )
    }
}
