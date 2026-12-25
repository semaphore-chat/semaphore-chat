//! The desktop player: one thread per open attachment, `semaphore-core`'s [`Machine`] deciding,
//! this module doing.
//!
//! - **Threads.** The player's own thread opens the source (which may block on the network),
//!   decodes, and presents video. The output device's callback pulls audio from a lock-free ring
//!   (`rtrb`). The UI only sends commands and receives [`PlayerEvent`]s.
//! - **Bounded queues.** About 300 ms of audio (ring plus what waits for it) and 3 decoded video
//!   frames; decoding stops when both are full, with hard caps of 1 s and 8 frames when one
//!   stream runs ahead of the other in the file.
//! - **Clock.** Audio is the master: samples the device has taken since the last seek or
//!   resume, less its reported delay. Video waits for it, shows, or drops a frame more than one
//!   frame late. Video with no audio runs on the wall clock.
//! - **Audio that isn't where the video is.** With no audio queued, video decodes past its cap
//!   (up to [`STARVED_VIDEO_SPAN`] or [`STARVED_VIDEO_BYTES`]): the audio may sit further on in
//!   the file, or a device's delay may be longer than 8 frames. Only past that bound is the
//!   audio taken as missing, and silence runs the clock to the next frame. With video, audio
//!   that comes later than the queued audio ends (a track starting after the video, a hole)
//!   gets silence before it, and audio that comes earlier (overlapping that silence) loses the
//!   overlap, so the sound always plays at its own timestamps. Audio-only media plays straight
//!   through, as before.
//! - **Speed.** The sound is stretched to it after resampling, keeping its pitch
//!   ([`crate::tempo`]), and the clock maps what the device played back to media time. What is
//!   already queued (under [`AUDIO_CAP`]) plays on at the old speed.
//! - **Seek.** Each seek has a generation. The decoder goes to the keyframe before the target
//!   and frames before it are dropped; the ring is flushed by the audio callback, which
//!   acknowledges the generation, and nothing new is queued until it has. The first frame at the
//!   target shows even when paused, and a [`PlayerEvent::Position`] reports where it landed.
//!   Paused, the keyframe shows at once while the rest decodes, unless the picture already there
//!   is nearer the target; only the target's frame counts as landing. A newer seek replaces one
//!   still decoding, and of several waiting only the last runs.
//! - **Pause.** The pause is given to the output callback as a generation too, and reported only
//!   once a callback has acknowledged it with a buffer of silence: no frame computed while
//!   playing is written by the callback after [`PlayerEvent::State`] says Paused. A resampling
//!   device backend may still play up to one chunk it buffered before acknowledging.
//! - **One active player.** Playing one pauses whichever was playing.
//! - **Unmount.** Dropping a [`Player`] stops its thread, closes the output and removes its
//!   video surface. The device stays open while paused (cheap; reopening costs a glitch).
//! - **Output.** Mono or stereo at 48 kHz (`AudioIo::open_output_channels`); more channels are
//!   cut to the first two. Volume and mute apply in the callback.

use crate::buffered::BufferedReport;
use crate::resample::Resampler;
use crate::segments::SegmentFetch;
use crate::tempo::{Tempo, Timeline};
use crate::{Error, Frame, Kind, Media, Nv12Image, Source};
use rtrb::{Consumer, Producer, RingBuffer};
use semaphore_core::player::{
    AudioClock, Effect, Exclusive, FrameAction, Input, Machine, MediaPlayer, Metadata,
    PlaybackSource, PlayerError, PlayerEvent, PlayerEvents, PlayerFactory, WallClock, frame_action,
};
use semaphore_media_livekit::audio::{
    AudioIo, AudioStream, ErrorCallback, OutputCallback, SAMPLE_RATE,
};
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// One NV12 frame for the surface, as GPUI's `Nv12Frame` has it.
#[derive(Debug, Clone, Copy)]
pub struct Nv12Frame<'a> {
    pub width: u32,
    pub height: u32,
    pub y: &'a [u8],
    pub y_stride: u32,
    pub uv: &'a [u8],
    pub uv_stride: u32,
}

/// Where a player's video goes: the UI adapts it to GPUI's `VideoUploader` and a
/// `VideoSurfaceId` (one surface per player), so this crate needs no GPUI. Called from the
/// player's thread.
pub trait VideoSink: Send + Sync {
    fn upload(&self, frame: &Nv12Frame<'_>);
    /// The player went away: free the surface.
    fn remove(&self);
}

/// Opens what a player plays: an attachment's bytes ([`crate::range::http_opener`] in the app,
/// bytes in tests), or the replay buffer's segments. Runs on the player's thread, so it may
/// block; the [`Cancel`] is set when the player goes away, and a source should give up its reads
/// then.
///
/// The [`BufferedReport`] is where a byte source says which parts of the file it holds: a range
/// source after each block lands or is evicted ([`crate::range::RangeSource::with_buffered`]),
/// a source in memory once with [`BufferedReport::full`]. Segments report themselves.
pub type Opener = Arc<
    dyn Fn(&PlaybackSource, &Cancel, &BufferedReport) -> Result<Opened, PlayerError> + Send + Sync,
>;

/// What an [`Opener`] opened.
pub enum Opened {
    /// A file's bytes, demuxed by FFmpeg.
    Bytes(Box<dyn Source>),
    /// MPEG-TS segments: one per entry of `durations` (in order), fetched through `fetch` by
    /// index, opened at `start` on that timeline (the first segment fetched is the one holding
    /// it). See [`crate::segments`].
    Segments {
        fetch: Arc<dyn SegmentFetch>,
        durations: Vec<Duration>,
        start: Duration,
    },
}

/// Set when a player is dropped: its source stops waiting for the network.
#[derive(Debug, Clone, Default)]
pub struct Cancel(Arc<AtomicBool>);

impl Cancel {
    pub fn cancel(&self) {
        self.0.store(true, Ordering::SeqCst);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

const AUDIO_TARGET: Duration = Duration::from_millis(300);
const AUDIO_CAP: Duration = Duration::from_secs(1);
/// The most audio queued while no video frame is, or while a seek hasn't landed: a memory bound
/// (about 6 MB of stereo). A decoder on several threads gives a frame only some packets after it,
/// and the audio between them has to be read to get there (10 s at a frame every 2 s).
const AUDIO_CAP_NO_VIDEO: Duration = Duration::from_secs(30);
/// A frame skipped on the way to a seek's target is kept when it is this close to where the
/// picture ends (or to the target): should the file end first, it is what shows.
const TAIL: Duration = Duration::from_secs(3);
const VIDEO_TARGET: usize = 3;
const VIDEO_CAP: usize = 8;
const POSITION_EVERY: Duration = Duration::from_millis(250);
const DEFAULT_FRAME: Duration = Duration::from_millis(40);
/// Audio this much later than expected gets silence before it; less is jitter (an AAC frame is
/// about 21 to 23 ms).
const AUDIO_GAP: Duration = Duration::from_millis(50);
/// The most silence one gap gets (60 s of 48 kHz stereo is 11 MB).
const MAX_SILENCE: Duration = Duration::from_secs(60);
/// Audio overlapping what is queued by up to this much loses the overlap; a bigger step back is a
/// discontinuity (a timeline that restarts), played as it comes.
const MAX_OVERLAP: Duration = Duration::from_secs(2);
/// With no audio queued, video decodes past [`VIDEO_CAP`] until its queue spans this long...
const STARVED_VIDEO_SPAN: Duration = Duration::from_secs(2);
/// ...or holds this many bytes (17 frames of 3440x1440, 42 of 1080p).
const STARVED_VIDEO_BYTES: usize = 128 << 20;
/// How long a pause waits for the output to confirm it is silent. A device chunk is 10 to 20 ms;
/// 500 ms leaves room for a descheduled audio thread on a loaded machine. Past it the pause is
/// reported anyway (a device that never calls back gets no sample out either).
const PAUSE_ACK: Duration = Duration::from_millis(500);

enum Command {
    Play,
    Pause,
    Seek(Duration),
    Speed(f32),
    Stop,
}

#[derive(Default)]
struct Registry {
    exclusive: Exclusive,
    players: HashMap<u64, mpsc::Sender<Command>>,
}

struct Shared {
    audio: Arc<dyn AudioIo>,
    device: Mutex<Option<String>>,
    opener: Opener,
    registry: Mutex<Registry>,
    next: AtomicU64,
}

impl Shared {
    fn registry(&self) -> MutexGuard<'_, Registry> {
        self.registry.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// `player` starts: it becomes the one playing, and whoever held it is told to pause. Called
    /// when a view asks to play, and again when the engine handles that play: a pause queued
    /// ahead of it may have released the registration after the view made it, and the play must
    /// put it back.
    fn activate(&self, player: u64) {
        let mut registry = self.registry();
        if let Some(previous) = registry.exclusive.activate(player)
            && let Some(other) = registry.players.get(&previous)
        {
            let _ = other.send(Command::Pause);
        }
    }
}

/// Opens players that share an output device, a source opener and the one-active rule.
#[derive(Clone)]
pub struct DesktopPlayers {
    shared: Arc<Shared>,
}

impl DesktopPlayers {
    pub fn new(audio: Arc<dyn AudioIo>, opener: Opener) -> Self {
        Self {
            shared: Arc::new(Shared {
                audio,
                device: Mutex::new(None),
                opener,
                registry: Mutex::new(Registry::default()),
                next: AtomicU64::new(1),
            }),
        }
    }

    /// The output the voice settings chose (`None`: the default). Applies to players opened
    /// after.
    pub fn set_output_device(&self, device: Option<String>) {
        *self.shared.device.lock().unwrap_or_else(|p| p.into_inner()) = device;
    }

    /// The player currently playing, if any.
    pub fn active(&self) -> Option<u64> {
        self.shared.registry().exclusive.active()
    }

    /// A player whose video goes to `sink` (`None`: audio only).
    pub fn open_with_sink(
        &self,
        source: PlaybackSource,
        events: PlayerEvents,
        sink: Option<Arc<dyn VideoSink>>,
    ) -> Player {
        let id = self.shared.next.fetch_add(1, Ordering::Relaxed);
        let (commands, receiver) = mpsc::channel();
        let controls = Arc::new(Controls {
            volume: AtomicU32::new(1.0f32.to_bits()),
            muted: AtomicBool::new(false),
        });
        self.shared.registry().players.insert(id, commands.clone());
        let device = self
            .shared
            .device
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone();
        let cancel = Cancel::default();
        let context = Context {
            cancel: cancel.clone(),
            id,
            shared: self.shared.clone(),
            source,
            events,
            sink,
            controls: controls.clone(),
            device,
        };
        let spawned = std::thread::Builder::new()
            .name(format!("player-{id}"))
            .spawn(move || run(context, receiver));
        if let Err(error) = spawned {
            log::warn!("player: cannot start its thread: {error}");
        }
        Player {
            id,
            commands,
            controls,
            cancel,
            shared: self.shared.clone(),
        }
    }
}

impl PlayerFactory for DesktopPlayers {
    /// Audio only: a video surface needs [`DesktopPlayers::open_with_sink`].
    fn open(&self, source: PlaybackSource, events: PlayerEvents) -> Box<dyn MediaPlayer> {
        Box::new(self.open_with_sink(source, events, None))
    }
}

struct Controls {
    volume: AtomicU32,
    muted: AtomicBool,
}

impl Controls {
    fn gain(&self) -> f32 {
        if self.muted.load(Ordering::Relaxed) {
            0.0
        } else {
            f32::from_bits(self.volume.load(Ordering::Relaxed))
        }
    }
}

/// The handle a view holds. Dropping it stops the player.
pub struct Player {
    id: u64,
    commands: mpsc::Sender<Command>,
    controls: Arc<Controls>,
    cancel: Cancel,
    shared: Arc<Shared>,
}

impl Player {
    pub fn id(&self) -> u64 {
        self.id
    }
}

impl MediaPlayer for Player {
    fn play(&self) {
        self.shared.activate(self.id);
        let _ = self.commands.send(Command::Play);
    }

    fn pause(&self) {
        let _ = self.commands.send(Command::Pause);
    }

    fn seek(&self, to: Duration) {
        let _ = self.commands.send(Command::Seek(to));
    }

    fn set_volume(&self, volume: f32) {
        let volume = if volume.is_finite() {
            volume.clamp(0.0, 1.0)
        } else {
            1.0
        };
        self.controls
            .volume
            .store(volume.to_bits(), Ordering::Relaxed);
    }

    fn set_muted(&self, muted: bool) {
        self.controls.muted.store(muted, Ordering::Relaxed);
    }

    fn set_speed(&self, speed: f32) {
        let _ = self.commands.send(Command::Speed(speed));
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.cancel.cancel();
        let _ = self.commands.send(Command::Stop);
        let mut registry = self.shared.registry();
        registry.players.remove(&self.id);
        registry.exclusive.release(self.id);
    }
}

struct Context {
    cancel: Cancel,
    id: u64,
    shared: Arc<Shared>,
    source: PlaybackSource,
    events: PlayerEvents,
    sink: Option<Arc<dyn VideoSink>>,
    controls: Arc<Controls>,
    device: Option<String>,
}

fn player_error(error: Error, source: &BufferedReport, cancel: &Cancel) -> PlayerError {
    // Closing the player cancels its reads: that is not a failure worth a line.
    if !cancel.is_cancelled() {
        log::warn!("player: decoding stopped: {error:?}");
    }
    // A refused source reads as whatever the demuxer makes of a failed read.
    if source.is_refused() {
        return PlayerError::NoPartialDownloads;
    }
    match error {
        Error::UnsupportedContainer | Error::UnsupportedCodec | Error::PixelFormat => {
            PlayerError::Unsupported
        }
        Error::Io => PlayerError::Network,
        Error::Invalid | Error::Decode | Error::OutOfMemory | Error::BadStream => {
            PlayerError::Corrupt
        }
    }
}

/// A seek or first frame slower than this is logged.
const SLOW_SEEK: Duration = Duration::from_secs(1);

fn run(context: Context, commands: mpsc::Receiver<Command>) {
    let started = Instant::now();
    let id = context.id;
    let sink = context.sink.clone();
    let buffered = BufferedReport::new(context.events.clone());
    let opened =
        (context.shared.opener)(&context.source, &context.cancel, &buffered).and_then(|opened| {
            match opened {
                Opened::Bytes(source) => Media::open(source),
                Opened::Segments {
                    fetch,
                    durations,
                    start,
                } => Media::open_segments(
                    fetch,
                    durations,
                    start,
                    context.cancel.clone(),
                    Some(buffered.clone()),
                ),
            }
            .map_err(|error| player_error(error, &buffered, &context.cancel))
        });
    match opened {
        Ok(media) => Engine::new(context, media, buffered, started).run(&commands),
        Err(error) => {
            if !context.cancel.is_cancelled() {
                log::warn!(
                    "player {id}: cannot open after {:?}: {error:?}",
                    started.elapsed()
                );
            }
            let mut machine = Machine::new();
            for effect in machine.handle(Input::Failed(error)) {
                if let Effect::Emit(event) = effect {
                    (context.events)(event);
                }
            }
            // Stay until the view lets go, so a late command has somewhere to land.
            while let Ok(command) = commands.recv() {
                if matches!(command, Command::Stop) {
                    break;
                }
            }
        }
    }
    if let Some(sink) = sink {
        sink.remove();
    }
}

/// Shared with the output callback.
struct OutState {
    /// 0 while playing; otherwise the pause generation the output must be silent for.
    pause: AtomicU64,
    /// The pause generation a callback has filled its buffer with silence for.
    pause_ack: AtomicU64,
    /// Sample frames taken from the ring since the last flush.
    played: AtomicU64,
    delay_ms: AtomicU32,
    flush_request: AtomicU64,
    flush_ack: AtomicU64,
}

struct Output {
    _stream: AudioStream,
    producer: Producer<i16>,
    capacity: usize,
    state: Arc<OutState>,
}

struct SeekPending {
    target: Duration,
    generation: u64,
    landed: bool,
    /// When it was asked for; for the first, when the open started.
    asked: Instant,
    /// The seek's first frame, the keyframe it decodes from, has come.
    started: bool,
}

struct Engine {
    /// The open source's report: says whether it was refused.
    buffered: BufferedReport,
    context: Context,
    media: Media,
    machine: Machine,
    /// What the player told the UI at open, kept to update it if the sound has to stop.
    metadata: Metadata,
    video: Option<usize>,
    audio: Option<usize>,
    /// What the output is opened with: 1 or 2.
    channels: usize,
    output: Option<Output>,
    output_failed: bool,
    resampler: Option<(u32, Resampler)>,
    converted: Vec<f32>,
    pending: VecDeque<i16>,
    speed: f32,
    /// Stretches the 48 kHz sound to `speed`, keeping its pitch.
    tempo: Tempo,
    stretched: Vec<f32>,
    /// Sample frames put in `pending` since the last flush: what `timeline` counts in.
    queued: u64,
    timeline: Timeline,
    queue: VecDeque<Nv12Image>,
    spare: Vec<Nv12Image>,
    frame_duration: Duration,
    frame_measured: bool,
    last_video_pts: Option<Duration>,
    /// Where the picture ends, as the container says: the video stream's length, else the file's.
    video_end: Option<Duration>,
    /// The latest frame skipped close to the end, while a seek is on its way.
    tail: Option<Nv12Image>,
    /// The time of the frame the surface has now.
    shown: Option<Duration>,
    /// Where the audio queued so far ends on the media's timeline: the next audio frame is
    /// expected there (at `base` when nothing is queued since the last seek).
    audio_next: Option<Duration>,
    base: Duration,
    wall: WallClock,
    playing: bool,
    eof: bool,
    seek: Option<SeekPending>,
    last_position: Option<Instant>,
    flush_generation: u64,
    /// Bumped on every stop, so the output can acknowledge this one and not an earlier one.
    pause_generation: u64,
    stopped: bool,
}

fn pts(us: Option<i64>) -> Option<Duration> {
    us.map(|us| Duration::from_micros(u64::try_from(us).unwrap_or(0)))
}

impl Engine {
    fn new(context: Context, mut media: Media, buffered: BufferedReport, started: Instant) -> Self {
        let streams = media.streams();
        let mut video = None;
        let mut audio = None;
        let mut channels = 1;
        let mut size = (0, 0);
        for (index, stream) in streams.iter().enumerate() {
            match stream.kind {
                Kind::Video if video.is_none() && media.enable(index).is_ok() => {
                    video = Some(index);
                    size = (stream.width, stream.height);
                }
                Kind::Audio if audio.is_none() && media.enable(index).is_ok() => {
                    audio = Some(index);
                    channels = stream.channels.clamp(1, 2) as usize;
                }
                _ => {}
            }
        }
        let duration = media.duration();
        let video_end = video.and_then(|index| streams[index].duration).or(duration);
        // Zero for a file; segments open where they were asked to.
        let initial = media.initial_position();
        let metadata = Metadata {
            duration,
            has_video: video.is_some(),
            has_audio: audio.is_some(),
            width: size.0,
            height: size.1,
        };
        log::info!(
            "player {}: metadata after {:?}: {duration:?} long, {}x{}",
            context.id,
            started.elapsed(),
            size.0,
            size.1
        );
        let mut engine = Self {
            buffered,
            context,
            media,
            machine: Machine::new(),
            metadata,
            video,
            audio,
            channels,
            output: None,
            output_failed: false,
            resampler: None,
            converted: Vec::new(),
            pending: VecDeque::new(),
            speed: 1.0,
            tempo: Tempo::new(channels, 1.0),
            stretched: Vec::new(),
            queued: 0,
            timeline: Timeline::new(1.0),
            queue: VecDeque::new(),
            spare: Vec::new(),
            frame_duration: DEFAULT_FRAME,
            frame_measured: false,
            last_video_pts: None,
            video_end,
            tail: None,
            shown: None,
            audio_next: None,
            base: initial,
            wall: WallClock::new(initial),
            playing: false,
            eof: false,
            seek: None,
            last_position: None,
            flush_generation: 0,
            pause_generation: 0,
            stopped: false,
        };
        let input = if video.is_none() && audio.is_none() {
            Input::Failed(PlayerError::Unsupported)
        } else {
            Input::Opened(engine.metadata.clone())
        };
        // Show the first frame as the poster once opened, as a paused seek to the start would.
        let opened = matches!(input, Input::Opened(_));
        engine.input(input);
        if opened && video.is_some() {
            engine.seek = Some(SeekPending {
                target: initial,
                generation: 0,
                landed: false,
                asked: started,
                started: false,
            });
            (engine.context.events)(PlayerEvent::Seeking(true));
        }
        engine
    }

    fn run(mut self, commands: &mpsc::Receiver<Command>) {
        while !self.stopped {
            let wait = self.wait();
            match commands.recv_timeout(wait) {
                Ok(command) => self.take_commands(Some(command), commands),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
            if self.stopped {
                break;
            }
            self.pump(commands);
        }
        self.release();
    }

    /// Runs `first` and whatever else is waiting. Of the seeks only the last: the others are
    /// outdated, and each would cost a read and a decode.
    fn take_commands(&mut self, first: Option<Command>, commands: &mpsc::Receiver<Command>) {
        let waiting: Vec<Command> = first.into_iter().chain(commands.try_iter()).collect();
        let last_seek = waiting.iter().rposition(|c| matches!(c, Command::Seek(_)));
        for (index, command) in waiting.into_iter().enumerate() {
            if !matches!(command, Command::Seek(_)) || Some(index) == last_seek {
                self.command(command);
            }
        }
    }

    fn command(&mut self, command: Command) {
        match command {
            Command::Play => self.input(Input::Play),
            Command::Pause => self.input(Input::Pause),
            Command::Seek(to) => self.input(Input::Seek(to)),
            Command::Speed(speed) => self.set_speed(speed),
            Command::Stop => self.stopped = true,
        }
    }

    /// What is already queued plays on at the old speed (a few hundred ms); what is decoded from
    /// now on plays at the new one.
    fn set_speed(&mut self, speed: f32) {
        let speed = if speed.is_finite() {
            speed.clamp(0.5, 2.0)
        } else {
            1.0
        };
        if speed == self.speed {
            return;
        }
        self.speed = speed;
        self.stretched.clear();
        self.tempo.set_speed(speed, &mut self.stretched);
        // What that handed over is already at the new speed, so it counts after the change.
        self.timeline.change(self.queued, speed);
        self.queue_stretched();
        self.wall.set_speed(speed, Instant::now());
    }

    /// Queues 48 kHz sound at the speed it plays at.
    fn queue_audio(&mut self, samples: &[f32]) {
        self.stretched.clear();
        self.tempo.process(samples, &mut self.stretched);
        self.queue_stretched();
    }

    /// What the stretcher still holds.
    fn finish_tempo(&mut self) {
        self.stretched.clear();
        self.tempo.finish(&mut self.stretched);
        self.queue_stretched();
    }

    fn queue_stretched(&mut self) {
        self.queued += (self.stretched.len() / self.channels) as u64;
        self.pending.extend(
            self.stretched
                .iter()
                .map(|s| (s * 32767.0).clamp(-32768.0, 32767.0) as i16),
        );
    }

    fn queue_silence(&mut self, duration: Duration) {
        let silence = vec![0.0; Self::frames_for(duration) * self.channels];
        self.queue_audio(&silence);
    }

    /// A clock at `position`, at the current speed.
    fn wall_at(&self, position: Duration) -> WallClock {
        let mut wall = WallClock::new(position);
        wall.set_speed(self.speed, Instant::now());
        wall
    }

    fn input(&mut self, input: Input) {
        let effects = self.machine.handle(input);
        for effect in effects {
            self.effect(effect);
        }
    }

    fn effect(&mut self, effect: Effect) {
        match effect {
            Effect::Emit(event) => {
                if let PlayerEvent::State(semaphore_core::player::PlaybackState::Failed(error)) =
                    &event
                    && !self.context.cancel.is_cancelled()
                {
                    log::warn!("player {}: failed: {error:?}", self.context.id);
                }
                (self.context.events)(event)
            }
            Effect::StartOutput => self.start(),
            Effect::StopOutput => self.stop(),
            Effect::SeekTo {
                position,
                generation,
            } => self.seek_to(position, generation),
        }
    }

    fn release(&self) {
        self.context
            .shared
            .registry()
            .exclusive
            .release(self.context.id);
    }

    fn start(&mut self) {
        // `play()` registered this player from the view's thread; a `Pause` queued ahead of that
        // `Play` may have released it since, so register it again here, in command order.
        self.context.shared.activate(self.context.id);
        self.playing = true;
        self.wall.start(Instant::now());
        if self.audio.is_some() && self.output.is_none() && !self.output_failed {
            match self.open_output() {
                Ok(output) => self.output = Some(output),
                Err(error) => {
                    log::warn!("player: cannot open the audio output: {error}");
                    self.output_failed = true;
                    self.input(Input::Failed(PlayerError::AudioDevice));
                    return;
                }
            }
        }
        if let Some(output) = &self.output {
            output.state.pause.store(0, Ordering::Release);
        }
    }

    /// Stops the sound, and waits (bounded) for the output callback to confirm it plays
    /// silence. Only then does the state machine report Paused, so no frame computed while
    /// playing is written by the callback after that report; a resampling device backend may
    /// still play up to one chunk it buffered before acknowledging.
    fn stop(&mut self) {
        self.playing = false;
        self.wall.stop(Instant::now());
        self.pause_output();
        self.release();
    }

    fn pause_output(&mut self) {
        self.pause_generation += 1;
        let request = self.pause_generation;
        let Some(output) = &self.output else {
            return;
        };
        output.state.pause.store(request, Ordering::Release);
        let deadline = Instant::now() + PAUSE_ACK;
        while output.state.pause_ack.load(Ordering::Acquire) != request {
            if Instant::now() >= deadline {
                log::warn!("player: the audio output did not confirm the pause in {PAUSE_ACK:?}");
                return;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn open_output(&self) -> Result<Output, String> {
        let capacity = SAMPLE_RATE as usize * self.channels / 2;
        let (producer, consumer) = RingBuffer::<i16>::new(capacity);
        let state = Arc::new(OutState {
            pause: AtomicU64::new(0),
            pause_ack: AtomicU64::new(0),
            played: AtomicU64::new(0),
            delay_ms: AtomicU32::new(0),
            flush_request: AtomicU64::new(self.flush_generation),
            flush_ack: AtomicU64::new(self.flush_generation),
        });
        let callback = output_callback(
            consumer,
            state.clone(),
            self.context.controls.clone(),
            self.channels,
        );
        let quiet: ErrorCallback = Arc::new(|error| log::warn!("player: audio output: {error}"));
        let stream = self.context.shared.audio.open_output_channels(
            self.context.device.as_deref(),
            self.channels as u16,
            callback,
            quiet,
        )?;
        Ok(Output {
            _stream: stream,
            producer,
            capacity,
            state,
        })
    }

    fn seek_to(&mut self, position: Duration, generation: u64) {
        // Before the demuxer's own seek, which may wait for the network.
        (self.context.events)(PlayerEvent::Seeking(true));
        if let Err(error) = self.media.seek(position) {
            self.input(Input::Failed(player_error(
                error,
                &self.buffered,
                &self.context.cancel,
            )));
            return;
        }
        while let Some(frame) = self.queue.pop_front() {
            self.spare.push(frame);
        }
        self.pending.clear();
        self.resampler = None;
        self.tempo = Tempo::new(self.channels, self.speed);
        self.timeline = Timeline::new(self.speed);
        self.queued = 0;
        self.flush_generation = generation;
        if let Some(output) = &self.output {
            output
                .state
                .flush_request
                .store(generation, Ordering::Release);
        }
        self.base = position;
        self.wall = self.wall_at(position);
        if self.playing {
            self.wall.start(Instant::now());
        }
        self.eof = false;
        self.last_video_pts = None;
        self.audio_next = None;
        self.spare.extend(self.tail.take());
        self.seek = Some(SeekPending {
            target: position,
            generation,
            landed: false,
            asked: Instant::now(),
            started: false,
        });
    }

    fn flushed(&self) -> bool {
        self.output.as_ref().is_none_or(|output| {
            output.state.flush_ack.load(Ordering::Acquire) == self.flush_generation
        })
    }

    /// Audio queued, in sample frames.
    fn audio_queued(&self) -> usize {
        let ring = self
            .output
            .as_ref()
            .map_or(0, |o| o.capacity - o.producer.slots());
        (ring + self.pending.len()) / self.channels
    }

    fn frames_for(duration: Duration) -> usize {
        (duration.as_secs_f64() * f64::from(SAMPLE_RATE)) as usize
    }

    /// Decoding is wanted now.
    fn active(&self) -> bool {
        self.playing || self.seek.as_ref().is_some_and(|s| !s.landed)
    }

    fn wants_more(&self) -> bool {
        if self.eof || !self.active() {
            return false;
        }
        let audio_queued = self.audio_queued();
        let audio_short = self.audio.is_some() && audio_queued < Self::frames_for(AUDIO_TARGET);
        let video_short = self.video.is_some() && self.queue.len() < VIDEO_TARGET;
        let landing = self.seek.as_ref().is_some_and(|s| !s.landed);
        let cap = match self.video {
            Some(_) if landing || self.queue.is_empty() => AUDIO_CAP_NO_VIDEO,
            _ => AUDIO_CAP,
        };
        let audio_full = audio_queued >= Self::frames_for(cap);
        (audio_short || video_short) && !audio_full && !self.video_full()
    }

    /// No more video is decoded until some is shown: [`VIDEO_CAP`] frames, or while the audio
    /// queued is short of its target, the starved bound (the audio may be further on in the
    /// file, or the device's delay longer than the queue).
    fn video_full(&self) -> bool {
        if self.queue.len() < VIDEO_CAP {
            return false;
        }
        let audio_short =
            self.audio.is_some() && self.audio_queued() < Self::frames_for(AUDIO_TARGET);
        !audio_short || self.video_past_starved_bound()
    }

    fn video_past_starved_bound(&self) -> bool {
        let span = match (self.queue.front(), self.queue.back()) {
            (Some(front), Some(back)) => pts(back.pts_us)
                .unwrap_or_default()
                .saturating_sub(pts(front.pts_us).unwrap_or_default()),
            _ => Duration::ZERO,
        };
        let bytes: usize = self.queue.iter().map(|f| f.y.len() + f.uv.len()).sum();
        span >= STARVED_VIDEO_SPAN || bytes >= STARVED_VIDEO_BYTES
    }

    fn wait(&self) -> Duration {
        if self.wants_more() {
            return Duration::ZERO;
        }
        if !self.active() {
            return Duration::from_secs(1);
        }
        // Playing: the next frame's due time, or a short tick for the ring and the position.
        let tick = Duration::from_millis(10);
        match (self.queue.front(), self.clock()) {
            (Some(front), Some(clock)) => match pts(front.pts_us) {
                Some(due) if due > clock => (due - clock).div_f32(self.speed).min(tick),
                _ => Duration::ZERO,
            },
            _ => tick,
        }
    }

    fn clock(&self) -> Option<Duration> {
        if self.audio.is_some() && !self.output_failed {
            let Some(output) = &self.output else {
                return Some(self.base);
            };
            if !self.flushed() {
                return None;
            }
            let played = output.state.played.load(Ordering::Acquire);
            let delay =
                Duration::from_millis(u64::from(output.state.delay_ms.load(Ordering::Relaxed)));
            // The delay is in the device's time: so many output frames ahead of the speaker.
            let heard = played.saturating_sub(Self::frames_for(delay) as u64);
            let media = self.timeline.media(heard).round() as u64;
            return Some(AudioClock::new(self.base, SAMPLE_RATE).position(media, Duration::ZERO));
        }
        Some(self.wall.position(Instant::now()))
    }

    fn pump(&mut self, commands: &mpsc::Receiver<Command>) {
        loop {
            // Between frames, so a newer seek interrupts the one being decoded.
            self.take_commands(None, commands);
            if self.stopped
                || matches!(
                    self.machine.state(),
                    semaphore_core::player::PlaybackState::Failed(_)
                )
            {
                return;
            }
            if !self.wants_more() {
                break;
            }
            match self.media.next_frame() {
                Ok(Some(Frame::Video(frame))) => {
                    let at = pts(frame.pts_us).unwrap_or(Duration::ZERO);
                    // The shortest gap seen between frames: the frame duration, for dropping
                    // late ones.
                    if let Some(previous) = self.last_video_pts
                        && at > previous
                    {
                        let delta = (at - previous)
                            .clamp(Duration::from_millis(5), Duration::from_millis(200));
                        if !self.frame_measured || delta < self.frame_duration {
                            self.frame_duration = delta;
                            self.frame_measured = true;
                        }
                    }
                    self.last_video_pts = Some(at);
                    // Before the seek's target: decoded only to reach it, and not converted.
                    // The first of them is the keyframe, which paused stands in until the
                    // target's frame is decoded.
                    let mut stand_in = false;
                    if let Some(seek) = &mut self.seek
                        && at + self.frame_duration / 2 < seek.target
                    {
                        let first = !std::mem::replace(&mut seek.started, true);
                        let nearer = self
                            .shown
                            .is_some_and(|shown| shown >= at && shown <= seek.target);
                        stand_in = first && !self.playing && !nearer;
                        if !stand_in {
                            let target = seek.target;
                            let end = self.video_end.map_or(target, |end| end.min(target));
                            if at + TAIL >= end {
                                let mut image = self
                                    .tail
                                    .take()
                                    .or_else(|| self.spare.pop())
                                    .unwrap_or_default();
                                if let Err(error) = frame.to_nv12(&mut image) {
                                    self.input(Input::Failed(player_error(
                                        error,
                                        &self.buffered,
                                        &self.context.cancel,
                                    )));
                                    return;
                                }
                                self.tail = Some(image);
                            }
                            continue;
                        }
                    }
                    let mut image = self.spare.pop().unwrap_or_default();
                    if let Err(error) = frame.to_nv12(&mut image) {
                        self.input(Input::Failed(player_error(
                            error,
                            &self.buffered,
                            &self.context.cancel,
                        )));
                        return;
                    }
                    if stand_in {
                        if let Some(sink) = &self.context.sink {
                            sink.upload(&nv12(&image));
                        }
                        self.shown = Some(at);
                        self.spare.push(image);
                    } else {
                        self.take_video(image);
                    }
                }
                Ok(Some(Frame::Audio(frame))) => {
                    let (rate, channels, pts) = (
                        frame.sample_rate,
                        frame.channels as usize,
                        pts(frame.pts_us),
                    );
                    let samples = frame.samples.to_vec();
                    self.take_audio(&samples, rate, channels, pts);
                }
                Ok(None) => {
                    self.eof = true;
                    self.finish_audio();
                    self.land_if_nothing_comes();
                }
                Err(error) => {
                    self.input(Input::Failed(player_error(
                        error,
                        &self.buffered,
                        &self.context.cancel,
                    )));
                    return;
                }
            }
            // An AAC stream the decoder refused as more than LC: its sound stops here.
            self.stop_refused_audio();
        }
        // Paused, with all the sound that is held read past the target and no picture: none is
        // coming (the video ends long before the sound), and nothing would drain the sound.
        if !self.playing && self.audio_queued() >= Self::frames_for(AUDIO_CAP_NO_VIDEO) {
            self.land_if_nothing_comes();
        }
        self.fill_blocked_audio();
        self.push_audio();
        self.watch_supply();
        if self.playing {
            self.present();
            self.report_position(false);
            self.check_end();
        }
    }

    /// The media stopped an AAC stream because the decoder reported it as anything but AAC-LC
    /// (implicit SBR, say). Its sound is gone: continue with the video on the wall clock and tell
    /// the UI, whose one Metadata event at open is core's machine's only update (`docs/player.md`).
    fn stop_refused_audio(&mut self) {
        let Some(stream) = self.media.refused_audio() else {
            return;
        };
        if self.audio != Some(stream) {
            return;
        }
        let at = self.clock().unwrap_or(self.base);
        log::warn!("player: audio stream {stream} is not AAC-LC; continuing without sound");
        self.audio = None;
        self.output = None;
        self.pending.clear();
        self.converted.clear();
        self.resampler = None;
        self.tempo = Tempo::new(self.channels, self.speed);
        self.base = at;
        self.wall = self.wall_at(at);
        if self.playing {
            self.wall.start(Instant::now());
        }
        self.metadata.has_audio = false;
        (self.context.events)(PlayerEvent::Metadata(self.metadata.clone()));
    }

    fn take_video(&mut self, image: Nv12Image) {
        let at = pts(image.pts_us).unwrap_or(Duration::ZERO);
        let landing = self.seek.as_ref().is_some_and(|s| !s.landed);
        if landing {
            self.spare.extend(self.tail.take());
            if !self.playing {
                // Paused: show the frame the seek landed on at once.
                if let Some(sink) = &self.context.sink {
                    sink.upload(&nv12(&image));
                }
                self.shown = Some(at);
                self.spare.push(image);
            } else {
                self.queue.push_back(image);
            }
            self.land(at);
            return;
        }
        self.queue.push_back(image);
    }

    fn land(&mut self, at: Duration) {
        let Some(seek) = self.seek.as_mut() else {
            return;
        };
        seek.landed = true;
        let generation = seek.generation;
        let took = seek.asked.elapsed();
        if generation == 0 {
            log::info!("player {}: first frame after {took:?}", self.context.id);
        } else if took >= SLOW_SEEK {
            log::warn!("player {}: a seek took {took:?}", self.context.id);
        }
        if generation > 0 {
            self.input(Input::SeekLanded(generation));
        }
        (self.context.events)(PlayerEvent::Position(at));
        self.last_position = Some(Instant::now());
        (self.context.events)(PlayerEvent::Seeking(false));
    }

    /// A seek past the last frame, or audio only: land where it was asked.
    fn land_if_nothing_comes(&mut self) {
        if let Some(seek) = &self.seek
            && !seek.landed
        {
            let target = seek.target;
            // The frame nearest the target that there is, over the keyframe standing in.
            if let Some(image) = self.tail.take() {
                if let Some(sink) = &self.context.sink {
                    sink.upload(&nv12(&image));
                }
                self.shown = pts(image.pts_us);
                self.spare.push(image);
            }
            self.land(target);
        }
    }

    fn take_audio(&mut self, samples: &[f32], rate: u32, channels: usize, at: Option<Duration>) {
        if channels == 0 || rate == 0 {
            return;
        }
        let total = samples.len() / channels;
        let skip_to = |from: Duration, to: Duration| {
            (((to - from).as_secs_f64() * f64::from(rate)) as usize).min(total)
        };
        let expected = self.audio_next.unwrap_or(self.base);
        let mut start = 0;
        if let (Some(seek), Some(at)) = (&self.seek, at)
            && at < seek.target
        {
            start = skip_to(at, seek.target);
        }
        // Audio that overlaps what is queued (silence filled for it while it was missing): the
        // overlap goes, so it plays at its own time. A step back beyond MAX_OVERLAP is a
        // discontinuity and plays as it comes.
        if let Some(at) = at
            && self.video.is_some()
            && at + AUDIO_GAP < expected
            && expected - at <= MAX_OVERLAP
        {
            start = start.max(skip_to(at, expected));
        }
        let out = self.channels;
        // Where this frame's first kept sample belongs.
        let first = at.map(|at| at + Duration::from_secs_f64(start as f64 / f64::from(rate)));
        // Audio later than what is queued, with video to keep in step with: silence first.
        // Audio-only media has nothing to keep in step with and plays straight through.
        if let Some(first) = first
            && self.video.is_some()
            && first > expected + AUDIO_GAP
        {
            let gap = first - expected;
            if gap > MAX_SILENCE {
                log::warn!("player: a {gap:?} gap in the audio; filling {MAX_SILENCE:?} of it");
            }
            // What the resampler still holds plays before the gap, and the next frame starts a
            // fresh one.
            self.finish_audio();
            self.resampler = None;
            self.queue_silence(gap.min(MAX_SILENCE));
        }
        let kept = total - start;
        // A frame dropped whole (before a seek's target, or inside the overlap) moves nothing:
        // what is queued still ends where it did, and the next frame is trimmed against that.
        if kept > 0 {
            self.audio_next = Some(
                first.unwrap_or(expected) + Duration::from_secs_f64(kept as f64 / f64::from(rate)),
            );
        }
        let mut picked = Vec::with_capacity(kept * out);
        for frame in samples.chunks_exact(channels).skip(start) {
            if out == 1 {
                picked.push(frame.iter().sum::<f32>() / channels as f32);
            } else {
                picked.push(frame[0]);
                picked.push(*frame.get(1).unwrap_or(&frame[0]));
            }
        }
        let resampler = match &mut self.resampler {
            Some((from, resampler)) if *from == rate => resampler,
            slot => {
                *slot = Some((rate, Resampler::new(rate, SAMPLE_RATE, out)));
                &mut slot.as_mut().expect("just set").1
            }
        };
        self.converted.clear();
        resampler.process(&picked, &mut self.converted);
        let converted = std::mem::take(&mut self.converted);
        self.queue_audio(&converted);
        self.converted = converted;
        if self.video.is_none() && self.seek.as_ref().is_some_and(|s| !s.landed) {
            let target = self.seek.as_ref().map_or(Duration::ZERO, |s| s.target);
            self.land(target);
        }
    }

    /// Playing, no audio left to play, and the video queue past its starved bound (so nothing
    /// more is decoded): the audio isn't there, as in a track that starts after the video. The
    /// clock is the audio's, so it would stop short of the next frame for good; silence up to a
    /// frame past that frame keeps it running (repeated, a frame at a time, while the gap
    /// lasts). Audio that turns up inside that silence loses the overlap ([`Self::take_audio`]).
    fn fill_blocked_audio(&mut self) {
        if !self.playing
            || self.eof
            || self.audio.is_none()
            || self.output.is_none()
            || !self.flushed()
            || self.audio_queued() > 0
            || self.queue.len() < VIDEO_CAP
            || !self.video_past_starved_bound()
        {
            return;
        }
        let Some(front) = self.queue.front().and_then(|f| pts(f.pts_us)) else {
            return;
        };
        let expected = self.audio_next.unwrap_or(self.base);
        let fill = (front.saturating_sub(expected) + self.frame_duration).min(MAX_SILENCE);
        // What the resampler still holds plays first; the next audio starts a fresh one.
        self.finish_audio();
        self.resampler = None;
        self.queue_silence(fill);
        // Nothing more is coming: the stretcher mustn't hold the silence back.
        self.finish_tempo();
        self.audio_next = Some(expected + fill);
    }

    fn finish_audio(&mut self) {
        if let Some((_, resampler)) = &mut self.resampler {
            self.converted.clear();
            resampler.finish(&mut self.converted);
            let converted = std::mem::take(&mut self.converted);
            self.queue_audio(&converted);
            self.converted = converted;
        }
        self.finish_tempo();
    }

    fn push_audio(&mut self) {
        if !self.flushed() {
            return;
        }
        let Some(output) = &mut self.output else {
            return;
        };
        while let Some(&sample) = self.pending.front() {
            if output.producer.push(sample).is_err() {
                break;
            }
            self.pending.pop_front();
        }
    }

    /// Playing audio ran dry before the end (the source is slow): buffering until it refills.
    fn watch_supply(&mut self) {
        use semaphore_core::player::PlaybackState as S;
        if self.audio.is_none() || self.output.is_none() || !self.flushed() {
            return;
        }
        let queued = self.audio_queued();
        match self.machine.state() {
            S::Playing if queued == 0 && !self.eof => self.input(Input::Starved),
            S::Buffering if queued > 0 || self.eof => self.input(Input::Fed),
            _ => {}
        }
    }

    fn present(&mut self) {
        let Some(clock) = self.clock() else {
            return;
        };
        while let Some(front) = self.queue.front() {
            let at = pts(front.pts_us).unwrap_or(Duration::ZERO);
            match frame_action(at, clock, self.frame_duration) {
                FrameAction::Wait(_) => break,
                FrameAction::Show => {
                    if let Some(sink) = &self.context.sink {
                        sink.upload(&nv12(front));
                        self.shown = Some(at);
                    }
                    if let Some(image) = self.queue.pop_front() {
                        self.spare.push(image);
                    }
                }
                FrameAction::Drop => {
                    if let Some(image) = self.queue.pop_front() {
                        self.spare.push(image);
                    }
                }
            }
        }
        self.spare.truncate(VIDEO_CAP);
    }

    fn report_position(&mut self, force: bool) {
        let due = self
            .last_position
            .is_none_or(|last| last.elapsed() >= POSITION_EVERY);
        if (force || due)
            && let Some(clock) = self.clock()
        {
            (self.context.events)(PlayerEvent::Position(clock));
            self.last_position = Some(Instant::now());
        }
    }

    fn check_end(&mut self) {
        let audio_done = self.audio.is_none()
            || self.output_failed
            || (self.pending.is_empty()
                && self
                    .output
                    .as_ref()
                    .is_none_or(|o| o.producer.slots() == o.capacity));
        if self.eof && self.queue.is_empty() && audio_done {
            self.report_position(true);
            self.input(Input::Finished);
        }
    }
}

fn nv12(image: &Nv12Image) -> Nv12Frame<'_> {
    Nv12Frame {
        width: image.width,
        height: image.height,
        y: &image.y,
        y_stride: image.y_stride,
        uv: &image.uv,
        uv_stride: image.uv_stride,
    }
}

/// Runs on the device's thread: flushes on a new seek generation, plays silence while paused and
/// acknowledges the pause, applies the gain, counts what it took.
fn output_callback(
    mut consumer: Consumer<i16>,
    state: Arc<OutState>,
    controls: Arc<Controls>,
    channels: usize,
) -> OutputCallback {
    let mut seen = state.flush_ack.load(Ordering::Acquire);
    Box::new(move |buffer: &mut [i16], delay_ms| {
        state.delay_ms.store(delay_ms, Ordering::Relaxed);
        let wanted = state.flush_request.load(Ordering::Acquire);
        if wanted != seen {
            while consumer.pop().is_ok() {}
            state.played.store(0, Ordering::Release);
            seen = wanted;
            state.flush_ack.store(wanted, Ordering::Release);
        }
        let pause = state.pause.load(Ordering::Acquire);
        if pause != 0 {
            buffer.fill(0);
            state.pause_ack.store(pause, Ordering::Release);
            return;
        }
        let gain = controls.gain();
        let available = consumer.slots().min(buffer.len());
        let available = available - available % channels;
        for out in buffer[..available].iter_mut() {
            let sample = consumer.pop().unwrap_or(0);
            *out = (f32::from(sample) * gain) as i16;
        }
        buffer[available..].fill(0);
        state
            .played
            .fetch_add((available / channels) as u64, Ordering::Release);
    })
}
