//! The real pipeline on the committed fixtures: decode thread, audio ring into the virtual audio
//! device (a clock, no sound card), video into a fake surface that records each upload. Nothing
//! reaches the host's speakers or display. Waits are on events, each with a deadline.

use semaphore_core::player::{
    AttachmentSource, MediaPlayer, PlaybackSource, PlaybackState, PlayerError, PlayerEvent,
    PlayerFactory,
};
use semaphore_media_livekit::audio::virtual_io::VirtualIo;
use semaphore_media_livekit::audio::{
    AudioDevices, AudioIo, AudioStream, ErrorCallback, InputCallback, OutputCallback,
};
use semaphore_player::{DesktopPlayers, Nv12Frame, Opener, Player, VideoSink};
use std::io::Cursor;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const DEADLINE: Duration = Duration::from_secs(15);

fn fixture(name: &str) -> Vec<u8> {
    let path = format!("{}/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read(&path).unwrap_or_else(|error| panic!("{path}: {error}"))
}

/// Each upload's centre colour (Y, Cb, Cr).
#[derive(Default)]
struct Surface {
    uploads: Mutex<Vec<[f64; 3]>>,
    removed: AtomicBool,
}

impl VideoSink for Surface {
    fn upload(&self, frame: &Nv12Frame<'_>) {
        let (x, y) = (frame.width as usize / 2, frame.height as usize / 2);
        let luma = frame.y[y * frame.y_stride as usize + x];
        let at = (y / 2) * frame.uv_stride as usize + (x / 2) * 2;
        let colour = [
            f64::from(luma),
            f64::from(frame.uv[at]),
            f64::from(frame.uv[at + 1]),
        ];
        self.uploads.lock().unwrap().push(colour);
    }

    fn remove(&self) {
        self.removed.store(true, Ordering::SeqCst);
    }
}

impl Surface {
    fn count(&self) -> usize {
        self.uploads.lock().unwrap().len()
    }

    fn last(&self) -> [f64; 3] {
        *self.uploads.lock().unwrap().last().expect("an upload")
    }
}

const RED: [f64; 3] = [81.0, 90.0, 240.0];
const BLUE: [f64; 3] = [41.0, 240.0, 110.0];

fn assert_colour(what: &str, got: [f64; 3], want: [f64; 3]) {
    assert!(
        got.iter().zip(want).all(|(g, w)| (g - w).abs() <= 14.0),
        "{what}: {got:?}, want about {want:?}"
    );
}

struct Rig {
    players: DesktopPlayers,
    speaker: Arc<Mutex<Vec<i16>>>,
}

/// An output stream that is open but never calls its callback: a headset pulled out, or a
/// driver that stopped. Everything else is the virtual device's.
struct DeadOutput(VirtualIo);

impl AudioIo for DeadOutput {
    fn devices(&self) -> Result<AudioDevices, String> {
        self.0.devices()
    }

    fn open_input(
        &self,
        device: Option<&str>,
        on_audio: InputCallback,
        on_error: ErrorCallback,
    ) -> Result<AudioStream, String> {
        self.0.open_input(device, on_audio, on_error)
    }

    fn open_output(
        &self,
        _: Option<&str>,
        _: OutputCallback,
        _: ErrorCallback,
    ) -> Result<AudioStream, String> {
        Ok(AudioStream::new(()))
    }

    fn open_output_channels(
        &self,
        _: Option<&str>,
        _: u16,
        _: OutputCallback,
        _: ErrorCallback,
    ) -> Result<AudioStream, String> {
        Ok(AudioStream::new(()))
    }
}

/// The virtual device, reporting a fixed output delay (a Bluetooth sink's, say): the clock is
/// the samples played less that delay.
struct Delayed(VirtualIo, u32);

impl AudioIo for Delayed {
    fn devices(&self) -> Result<AudioDevices, String> {
        self.0.devices()
    }

    fn open_input(
        &self,
        device: Option<&str>,
        on_audio: InputCallback,
        on_error: ErrorCallback,
    ) -> Result<AudioStream, String> {
        self.0.open_input(device, on_audio, on_error)
    }

    fn open_output(
        &self,
        device: Option<&str>,
        mut on_audio: OutputCallback,
        on_error: ErrorCallback,
    ) -> Result<AudioStream, String> {
        let delay = self.1;
        self.0.open_output(
            device,
            Box::new(move |buffer, _| on_audio(buffer, delay)),
            on_error,
        )
    }

    fn open_output_channels(
        &self,
        device: Option<&str>,
        channels: u16,
        mut on_audio: OutputCallback,
        on_error: ErrorCallback,
    ) -> Result<AudioStream, String> {
        let delay = self.1;
        self.0.open_output_channels(
            device,
            channels,
            Box::new(move |buffer, _| on_audio(buffer, delay)),
            on_error,
        )
    }
}

/// The sound from the first to the last non-silent sample has no silence inside it (5 ms of
/// zeros in a 440 Hz tone is silence put there), and starts within `lead` of the device opening.
fn assert_sound_in_step(what: &str, played: &[i16], channels: usize, lead: Duration) {
    let first = played.iter().position(|s| *s != 0).expect("a sound");
    let at = Duration::from_secs_f64((first / channels) as f64 / 48_000.0);
    assert!(at <= lead, "{what}: the sound starts {at:?} in");
    let last = played.iter().rposition(|s| *s != 0).unwrap_or(first);
    let mut run = 0;
    let mut longest = 0;
    for sample in &played[first..=last] {
        run = if *sample == 0 { run + 1 } else { 0 };
        longest = longest.max(run);
    }
    let longest = Duration::from_secs_f64((longest / channels) as f64 / 48_000.0);
    assert!(
        longest < Duration::from_millis(5),
        "{what}: {longest:?} of silence inside the sound"
    );
}

impl Rig {
    fn new() -> Self {
        let io = VirtualIo::new();
        let speaker = Arc::new(Mutex::new(Vec::new()));
        let heard = speaker.clone();
        io.set_speaker(Box::new(move |frame| {
            heard.lock().unwrap().extend_from_slice(frame);
        }));
        Self::with_audio(Arc::new(io), speaker)
    }

    /// A rig on any output device; `speaker` records what the virtual one plays.
    fn with_audio(audio: Arc<dyn AudioIo>, speaker: Arc<Mutex<Vec<i16>>>) -> Self {
        let opener: Opener = Arc::new(
            |source: &PlaybackSource,
             _: &semaphore_player::Cancel,
             buffered: &semaphore_player::BufferedReport| {
                let id = source.id();
                if id == "missing" {
                    return Err(PlayerError::Network);
                }
                buffered.full();
                Ok(semaphore_player::Opened::Bytes(Box::new(Cursor::new(
                    fixture(&id),
                ))))
            },
        );
        Self {
            players: DesktopPlayers::new(audio, opener),
            speaker,
        }
    }

    fn open(&self, file: &str, sink: Option<Arc<Surface>>) -> (Player, Receiver<PlayerEvent>) {
        let (tx, rx) = mpsc::channel();
        let tx = Mutex::new(tx);
        let events = Arc::new(move |event: PlayerEvent| {
            let _ = tx.lock().unwrap().send(event);
        });
        let sink = sink.map(|s| s as Arc<dyn VideoSink>);
        (self.players.open_with_sink(source(file), events, sink), rx)
    }

    /// What the speaker played, from the first to the last non-silent sample.
    fn heard(&self) -> Vec<i16> {
        let all = self.speaker.lock().unwrap().clone();
        let first = all.iter().position(|s| *s != 0).unwrap_or(0);
        let last = all.iter().rposition(|s| *s != 0).map_or(0, |i| i + 1);
        all[first..last.max(first)].to_vec()
    }
}

fn source(file: &str) -> PlaybackSource {
    PlaybackSource::Attachment(AttachmentSource {
        file_id: file.into(),
        filename: file.into(),
        mime_type: "video/webm".into(),
        size: 0,
        has_thumbnail: false,
    })
}

/// Events until one matches, or panics at the deadline.
fn until(
    rx: &Receiver<PlayerEvent>,
    what: &str,
    mut done: impl FnMut(&PlayerEvent) -> bool,
) -> Vec<PlayerEvent> {
    let deadline = Instant::now() + DEADLINE;
    let mut seen = Vec::new();
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match rx.recv_timeout(left) {
            Ok(event) => {
                let matched = done(&event);
                seen.push(event);
                if matched {
                    return seen;
                }
            }
            Err(_) => panic!("timed out waiting for {what}; saw {seen:?}"),
        }
    }
}

fn state(want: PlaybackState) -> impl FnMut(&PlayerEvent) -> bool {
    move |event| matches!(event, PlayerEvent::State(s) if *s == want)
}

fn crossings_per_second(samples: &[i16], rate: f64) -> f64 {
    let c = samples
        .windows(2)
        .filter(|w| (w[0] < 0) != (w[1] < 0))
        .count();
    c as f64 / (samples.len() as f64 / rate)
}

/// Plays `file` to the end and checks it; returns the duration it reported and where it ended.
fn plays_to_the_end(file: &str) -> (Option<Duration>, Duration) {
    plays_to_the_end_on(&Rig::new(), file)
}

fn plays_to_the_end_on(rig: &Rig, file: &str) -> (Option<Duration>, Duration) {
    let surface = Arc::new(Surface::default());
    let (player, rx) = rig.open(file, Some(surface.clone()));
    let opening = until(&rx, "paused with the poster", state(PlaybackState::Paused));
    let duration = opening.iter().find_map(|e| match e {
        PlayerEvent::Metadata(m) => Some(m.duration),
        _ => None,
    });
    assert_eq!(
        opening
            .iter()
            .filter(|e| matches!(e, PlayerEvent::Buffered(_)))
            .collect::<Vec<_>>(),
        [&PlayerEvent::Buffered(vec![0.0..1.0])]
    );
    player.play();
    let events = until(&rx, "the end", state(PlaybackState::Ended));
    let buffered: Vec<_> = events
        .iter()
        .filter(|e| matches!(e, PlayerEvent::Buffered(_)))
        .collect();
    assert!(
        buffered.is_empty(),
        "a file in memory reports [0.0..1.0] once, on open: {buffered:?}"
    );

    let positions: Vec<Duration> = events
        .iter()
        .filter_map(|e| match e {
            PlayerEvent::Position(p) => Some(*p),
            _ => None,
        })
        .collect();
    assert!(
        positions.windows(2).all(|w| w[0] <= w[1]),
        "{file}: positions {positions:?}"
    );
    let end = *positions.last().expect("positions");
    assert!(
        end >= Duration::from_millis(1800),
        "{file}: ended at {end:?}"
    );

    // The poster, then the 20 frames, less any dropped as late (none should be at 10 fps).
    let uploads = surface.count();
    assert!((19..=21).contains(&uploads), "{file}: {uploads} uploads");
    assert_colour(file, surface.uploads.lock().unwrap()[0], RED);
    assert_colour(file, surface.last(), BLUE);

    let heard = rig.heard();
    let seconds = heard.len() as f64 / 48_000.0;
    assert!((seconds - 2.0).abs() <= 0.1, "{file}: heard {seconds} s");
    let rate = crossings_per_second(&heard, 48_000.0);
    assert!(
        (rate - 880.0).abs() <= 44.0,
        "{file}: {rate} crossings a second"
    );
    drop(player);
    (duration.flatten(), end)
}

#[test]
fn vp9_and_opus_play_through_the_real_pipeline() {
    let _ = plays_to_the_end("vp9-opus.webm");
}

#[test]
fn av1_and_opus_play_through_the_real_pipeline() {
    let _ = plays_to_the_end("av1-opus.mkv");
}

#[cfg(feature = "aac")]
#[test]
fn h264_and_aac_play_through_the_real_pipeline() {
    let _ = plays_to_the_end("h264-aac.mp4");
}

/// A replay clip's timeline starts at 1.66 s: counted from zero, it plays (it used to buffer
/// forever, the clock waiting at 0.3 s for a frame due at 1.66 s).
#[cfg(feature = "aac")]
#[test]
fn a_file_whose_timeline_starts_late_plays_through_the_real_pipeline() {
    let _ = plays_to_the_end("h264-aac-late-start.mp4");
}

/// Matroska's duration is the end of its timeline: a late start is subtracted, so the position
/// bar ends at the end (it stopped at 55% when the frames counted from zero and it didn't).
#[test]
fn a_late_start_webm_reports_its_own_length_and_ends_there() {
    let (duration, end) = plays_to_the_end("vp9-opus-late-start.webm");
    let duration = duration.expect("a duration");
    assert!(
        duration.as_millis().abs_diff(2008) <= 20,
        "duration {duration:?}"
    );
    assert!(
        end <= duration + Duration::from_millis(50)
            && duration.saturating_sub(end) <= Duration::from_millis(250),
        "ended at {end:?} of {duration:?}"
    );
}

/// Each second's audio stored after its 10 video frames, more than the 8-frame video cap: with no
/// audio queued, video decodes on until the audio comes, so nothing is filled in and the sound
/// plays on its own timestamps from the start.
#[cfg(feature = "aac")]
#[test]
fn audio_stored_more_than_eight_frames_behind_the_video_stays_in_step() {
    let rig = Rig::new();
    let _ = plays_to_the_end_on(&rig, "h264-aac-audio-behind.mp4");
    let played = rig.speaker.lock().unwrap().clone();
    assert_sound_in_step("audio behind", &played, 1, Duration::from_millis(60));
}

/// A device whose delay (900 ms) is longer than the 8-frame video queue (800 ms at 10 fps): the
/// clock is 900 ms behind the samples taken, so with only 8 frames decoded the ring would run dry
/// while the clock waits. Video decodes on while no audio is queued, so the sound neither stops
/// nor gets silence put in.
#[cfg(feature = "aac")]
#[test]
fn a_long_device_delay_neither_starves_nor_shifts_the_sound() {
    let io = VirtualIo::new();
    let speaker = Arc::new(Mutex::new(Vec::new()));
    let heard = speaker.clone();
    io.set_speaker(Box::new(move |frame| {
        heard.lock().unwrap().extend_from_slice(frame);
    }));
    let rig = Rig::with_audio(Arc::new(Delayed(io, 900)), speaker);
    let (player, rx) = rig.open("h264-aac.mp4", Some(Arc::new(Surface::default())));
    until(&rx, "paused with the poster", state(PlaybackState::Paused));
    player.play();
    // The clock reaches 1 s once 1.9 s of the 2 s of sound has been taken.
    let events = until(
        &rx,
        "a second played",
        |e| matches!(e, PlayerEvent::Position(p) if *p >= Duration::from_secs(1)),
    );
    assert!(
        !events.contains(&PlayerEvent::State(PlaybackState::Buffering)),
        "{events:?}"
    );
    player.pause();
    until(&rx, "paused", state(PlaybackState::Paused));
    let played = rig.speaker.lock().unwrap().clone();
    assert_sound_in_step("900 ms delay", &played, 1, Duration::from_millis(60));
    let seconds = rig.heard().len() as f64 / 48_000.0;
    assert!(seconds >= 1.8, "heard {seconds} s");
}

/// Audio starting a second after the video gets silence before it, so the clock runs from zero
/// (it used to stop at the first frame) and the sound is heard where it belongs.
#[cfg(feature = "aac")]
#[test]
fn audio_that_starts_late_plays_after_silence_through_the_real_pipeline() {
    let file = "h264-aac-audio-late.mp4";
    let rig = Rig::new();
    let surface = Arc::new(Surface::default());
    let (player, rx) = rig.open(file, Some(surface.clone()));
    until(&rx, "paused with the poster", state(PlaybackState::Paused));
    player.play();
    let events = until(&rx, "the end", state(PlaybackState::Ended));
    let end = events
        .iter()
        .filter_map(|e| match e {
            PlayerEvent::Position(p) => Some(*p),
            _ => None,
        })
        .next_back()
        .expect("positions");
    assert!(end >= Duration::from_millis(1800), "ended at {end:?}");
    let uploads = surface.count();
    assert!((19..=21).contains(&uploads), "{uploads} uploads");
    assert_colour(file, surface.last(), BLUE);

    // Silence for the first second (less the encoder's 21 ms of priming), then the tone.
    let all = rig.speaker.lock().unwrap().clone();
    let first = all.iter().position(|s| *s != 0).expect("a sound") as f64 / 48_000.0;
    assert!(
        (0.95..=1.05).contains(&first),
        "the sound starts at {first} s"
    );
    let heard = rig.heard();
    let seconds = heard.len() as f64 / 48_000.0;
    assert!((seconds - 1.0).abs() <= 0.1, "heard {seconds} s");
    drop(player);
}

#[test]
fn audio_only_plays_without_a_surface_and_resamples_to_48k() {
    let rig = Rig::new();
    let (tx, rx) = mpsc::channel();
    let tx = Mutex::new(tx);
    let player = rig.players.open(
        source("sine.wav"),
        Arc::new(move |e| {
            let _ = tx.lock().unwrap().send(e);
        }),
    );
    player.play();
    until(&rx, "the end", state(PlaybackState::Ended));
    // 16 kHz in, 48 kHz out: a second of tone is 48 000 samples at 880 crossings a second.
    let heard = rig.heard();
    assert!(
        heard.len().abs_diff(48_000) <= 2400,
        "{} samples",
        heard.len()
    );
    let rate = crossings_per_second(&heard, 48_000.0);
    assert!((rate - 880.0).abs() <= 44.0, "{rate} crossings a second");
}

#[test]
fn a_faster_player_takes_less_time_and_keeps_the_pitch_across_pause_and_seek() {
    let rig = Rig::new();
    let surface = Arc::new(Surface::default());
    let (player, rx) = rig.open("vp9-opus.webm", Some(surface.clone()));
    until(&rx, "paused", state(PlaybackState::Paused));
    player.set_speed(2.0);
    player.play();
    until(
        &rx,
        "a while",
        |e| matches!(e, PlayerEvent::Position(p) if *p >= Duration::from_millis(400)),
    );
    player.pause();
    until(&rx, "paused", state(PlaybackState::Paused));
    player.seek(Duration::ZERO);
    until(&rx, "the landing", |e| {
        *e == PlayerEvent::Position(Duration::ZERO)
    });
    let before = rig.speaker.lock().unwrap().len();
    player.play();
    let events = until(&rx, "the end", state(PlaybackState::Ended));
    let positions: Vec<Duration> = events
        .iter()
        .filter_map(|e| match e {
            PlayerEvent::Position(p) => Some(*p),
            _ => None,
        })
        .collect();
    assert!(positions.windows(2).all(|w| w[0] <= w[1]), "{positions:?}");
    // Media time, not the device's: the whole two seconds.
    let end = *positions.last().expect("positions");
    assert!(end >= Duration::from_millis(1800), "ended at {end:?}");
    assert_colour("the end", surface.last(), BLUE);
    let all = rig.speaker.lock().unwrap()[before..].to_vec();
    let first = all.iter().position(|s| *s != 0).expect("sound");
    let last = all.iter().rposition(|s| *s != 0).expect("sound") + 1;
    let seconds = (last - first) as f64 / 48_000.0;
    assert!((seconds - 1.0).abs() <= 0.1, "heard {seconds} s at 2x");
    let rate = crossings_per_second(&all[first..last], 48_000.0);
    assert!((rate - 880.0).abs() <= 44.0, "{rate} crossings a second");
}

#[test]
fn audio_at_half_speed_takes_twice_as_long_at_the_same_pitch() {
    let rig = Rig::new();
    let (player, rx) = rig.open("sine.wav", None);
    player.set_speed(0.5);
    player.play();
    let events = until(&rx, "the end", state(PlaybackState::Ended));
    let heard = rig.heard();
    assert!(
        heard.len().abs_diff(96_000) <= 2400,
        "{} samples",
        heard.len()
    );
    let rate = crossings_per_second(&heard, 48_000.0);
    assert!((rate - 880.0).abs() <= 44.0, "{rate} crossings a second");
    let end = events
        .iter()
        .filter_map(|e| match e {
            PlayerEvent::Position(p) => Some(*p),
            _ => None,
        })
        .next_back()
        .expect("positions");
    assert!(end.as_millis().abs_diff(1000) <= 100, "ended at {end:?}");
}

#[test]
fn a_paused_seek_lands_within_a_frame_on_the_right_colour() {
    let rig = Rig::new();
    let surface = Arc::new(Surface::default());
    let (player, rx) = rig.open("vp9-opus.webm", Some(surface.clone()));
    until(&rx, "paused", state(PlaybackState::Paused));
    // The poster: the first frame, shown on open, reported as a landing at zero.
    until(&rx, "the poster", |e| {
        *e == PlayerEvent::Position(Duration::ZERO)
    });
    assert_eq!(surface.count(), 1);
    assert_colour("poster", surface.last(), RED);
    for (target, colour) in [(1500, BLUE), (500, RED), (1900, BLUE), (0, RED)] {
        let before = surface.count();
        player.seek(Duration::from_millis(target));
        let events = until(&rx, "the landing", |e| {
            matches!(e, PlayerEvent::Position(_))
        });
        let PlayerEvent::Position(landed) = events.last().unwrap() else {
            unreachable!()
        };
        let off = landed.as_millis().abs_diff(u128::from(target));
        assert!(off <= 100, "seek to {target} ms landed at {landed:?}");
        // The frame at the target, after the keyframe standing in for it at most.
        assert!(
            (before + 1..=before + 2).contains(&surface.count()),
            "frames shown for the seek to {target}: {}",
            surface.count() - before
        );
        assert_colour(&format!("seek to {target} ms"), surface.last(), colour);
    }
    assert!(rig.heard().is_empty(), "nothing plays while paused");
}

#[test]
fn looking_for_a_picture_is_said_from_the_open_and_each_seek_until_it_is_shown() {
    let rig = Rig::new();
    let surface = Arc::new(Surface::default());
    let (player, rx) = rig.open("vp9-opus.webm", Some(surface.clone()));
    let looking = |events: &[PlayerEvent]| -> Vec<bool> {
        events
            .iter()
            .filter_map(|e| match e {
                PlayerEvent::Seeking(on) => Some(*on),
                _ => None,
            })
            .collect()
    };
    let landed = |e: &PlayerEvent| *e == PlayerEvent::Seeking(false);
    let opening = until(&rx, "the first frame", landed);
    assert_eq!(looking(&opening), [true, false]);
    assert_eq!(surface.count(), 1, "out before it says so");
    player.seek(Duration::from_millis(1500));
    assert_eq!(looking(&until(&rx, "the seek", landed)), [true, false]);
}

#[test]
fn a_paused_seek_shows_the_keyframe_first_and_lands_only_on_the_target() {
    let rig = Rig::new();
    let surface = Arc::new(Surface::default());
    // Keyframes at 0 and 1 s; 10 frames a second.
    let (player, rx) = rig.open("h264-aac.mp4", Some(surface.clone()));
    let landed = |e: &PlayerEvent| *e == PlayerEvent::Seeking(false);
    until(&rx, "the first frame", landed);
    let seek = |to: u64| {
        let before = surface.count();
        player.seek(Duration::from_millis(to));
        let positions: Vec<_> = until(&rx, "the landing", landed)
            .iter()
            .filter_map(|e| match e {
                PlayerEvent::Position(p) => Some(p.as_millis()),
                _ => None,
            })
            .collect();
        assert_eq!(
            positions,
            [u128::from(to)],
            "the keyframe is never a position"
        );
        surface.count() - before
    };
    assert_eq!(seek(800), 1, "the frame there was nearer than the keyframe");
    assert_eq!(seek(1800), 2, "the next keyframe, then the target");
    assert_colour("blue", surface.last(), BLUE);
    assert_eq!(seek(500), 2, "backwards: the keyframe, then the target");
    assert_colour("red", surface.last(), RED);
    assert_eq!(seek(1000), 1, "the target is the keyframe");
}

#[test]
fn dropping_a_player_in_the_middle_of_a_seek_lets_go_of_its_decoder() {
    let rig = Rig::new();
    for _ in 0..20 {
        let surface = Arc::new(Surface::default());
        // Large enough to decode on several threads.
        let (player, rx) = rig.open("h264-aac-1080p-2fps.mp4", Some(surface.clone()));
        until(&rx, "looking", |e| *e == PlayerEvent::Seeking(true));
        player.seek(Duration::from_millis(3900));
        drop(player);
        let deadline = Instant::now() + DEADLINE;
        while !surface.removed.load(Ordering::SeqCst) {
            assert!(Instant::now() < deadline, "the surface was never removed");
            std::thread::yield_now();
        }
    }
}

#[test]
fn a_large_video_at_two_frames_a_second_seeks_and_plays_to_its_end_on_several_threads() {
    let rig = Rig::new();
    let surface = Arc::new(Surface::default());
    let (player, rx) = rig.open("h264-aac-1080p-2fps.mp4", Some(surface.clone()));
    let landed = |e: &PlayerEvent| *e == PlayerEvent::Seeking(false);
    until(&rx, "the first frame", landed);
    assert_colour("the poster", surface.last(), RED);
    player.seek(Duration::from_millis(3000));
    until(&rx, "blue", landed);
    assert_colour("the seek", surface.last(), BLUE);
    player.seek(Duration::from_millis(500));
    until(&rx, "red again", landed);
    assert_colour("back", surface.last(), RED);
    // Past the last frame: the end of the file drains what the threads hold.
    player.seek(Duration::from_millis(3900));
    until(&rx, "the end of the file", landed);
    player.seek(Duration::ZERO);
    until(&rx, "the start", landed);
    let before = surface.count();
    player.play();
    until(&rx, "the end", state(PlaybackState::Ended));
    let shown = surface.count() - before;
    assert!((6..=8).contains(&shown), "{shown} frames of 8");
    assert_colour("the last frame", surface.last(), BLUE);
}

#[test]
fn a_frame_every_two_seconds_with_sound_plays_every_frame_on_several_threads() {
    let rig = Rig::new();
    let surface = Arc::new(Surface::default());
    let (player, rx) = rig.open("h264-aac-1080p-half-fps.mp4", Some(surface.clone()));
    until(&rx, "the first frame", |e| {
        *e == PlayerEvent::Seeking(false)
    });
    let before = surface.count();
    player.set_speed(2.0);
    player.play();
    until(&rx, "the end", state(PlaybackState::Ended));
    let shown = surface.count() - before;
    assert!((6..=8).contains(&shown), "{shown} frames of 7");
    assert_colour("the last frame", surface.last(), BLUE);
}

#[test]
fn a_paused_seek_to_the_very_end_shows_the_last_frame_not_its_keyframe() {
    let rig = Rig::new();
    let surface = Arc::new(Surface::default());
    // Red up to 12 s, a blue last frame; the keyframe before it (8 s) is red.
    let (player, rx) = rig.open("h264-aac-1080p-half-fps.mp4", Some(surface.clone()));
    let landed = |e: &PlayerEvent| *e == PlayerEvent::Seeking(false);
    until(&rx, "the first frame", landed);
    player.seek(Duration::from_secs(14));
    let events = until(&rx, "the end", landed);
    assert!(events.contains(&PlayerEvent::Position(Duration::from_secs(14))));
    assert_colour("the last frame", surface.last(), BLUE);
}

#[test]
fn a_paused_seek_past_the_end_of_the_picture_lands_on_its_last_frame() {
    let rig = Rig::new();
    let surface = Arc::new(Surface::default());
    // 2 s of picture (red, then blue), 60 s of sound.
    let (player, rx) = rig.open("h264-aac-short-video.mp4", Some(surface.clone()));
    let landed = |e: &PlayerEvent| *e == PlayerEvent::Seeking(false);
    until(&rx, "the first frame", landed);
    player.seek(Duration::from_secs(10));
    let events = until(&rx, "the landing", landed);
    assert!(events.contains(&PlayerEvent::Position(Duration::from_secs(10))));
    assert_colour("the last frame", surface.last(), BLUE);
}

/// A surface whose next upload, once armed, waits to be let go: the decode thread stands still
/// in the middle of a seek.
#[derive(Default)]
struct Held {
    gate: Mutex<Option<(mpsc::Sender<()>, Receiver<()>)>>,
}

impl VideoSink for Held {
    fn upload(&self, _: &Nv12Frame<'_>) {
        let gate = self.gate.lock().unwrap().take();
        if let Some((held, release)) = gate {
            held.send(()).unwrap();
            release.recv_timeout(DEADLINE).expect("released");
        }
    }

    fn remove(&self) {}
}

#[test]
fn twenty_quick_seeks_land_only_on_the_last() {
    let rig = Rig::new();
    let surface = Arc::new(Held::default());
    let (tx, rx) = mpsc::channel();
    let tx = Mutex::new(tx);
    let events = Arc::new(move |event: PlayerEvent| {
        let _ = tx.lock().unwrap().send(event);
    });
    let player = rig
        .players
        .open_with_sink(source("h264-aac.mp4"), events, Some(surface.clone()));
    let landed = |e: &PlayerEvent| *e == PlayerEvent::Seeking(false);
    until(&rx, "the first frame", landed);
    let (held_tx, held) = mpsc::channel();
    let (release, release_rx) = mpsc::channel();
    *surface.gate.lock().unwrap() = Some((held_tx, release_rx));
    // Its keyframe (1 s) is shown first, and held there.
    player.seek(Duration::from_millis(1800));
    held.recv_timeout(DEADLINE).expect("the keyframe");
    for step in 0..18 {
        player.seek(Duration::from_millis(1100 + step * 30));
    }
    player.seek(Duration::from_millis(500));
    release.send(()).unwrap();
    let events = until(&rx, "the last one", landed);
    let positions: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            PlayerEvent::Position(p) => Some(p.as_millis()),
            _ => None,
        })
        .collect();
    assert_eq!(positions, [500]);
    let started = events
        .iter()
        .filter(|e| **e == PlayerEvent::Seeking(true))
        .count();
    assert_eq!(started, 2, "the first, and the last of the nineteen");
}

#[test]
fn a_seek_made_while_the_file_opens_is_where_it_opens() {
    let (release, gate) = mpsc::channel::<()>();
    let gate = Mutex::new(gate);
    let opener: Opener = Arc::new(move |_, _, buffered| {
        gate.lock()
            .unwrap()
            .recv_timeout(DEADLINE)
            .expect("released");
        buffered.full();
        Ok(semaphore_player::Opened::Bytes(Box::new(Cursor::new(
            fixture("h264-aac.mp4"),
        ))))
    });
    let players = DesktopPlayers::new(Arc::new(VirtualIo::new()), opener);
    let (tx, rx) = mpsc::channel();
    let tx = Mutex::new(tx);
    let surface = Arc::new(Surface::default());
    let player = players.open_with_sink(
        source("h264-aac.mp4"),
        Arc::new(move |event| {
            let _ = tx.lock().unwrap().send(event);
        }),
        Some(surface.clone()),
    );
    player.seek(Duration::from_millis(500));
    player.seek(Duration::from_millis(1500));
    release.send(()).unwrap();
    let events = until(&rx, "the frame", |e| *e == PlayerEvent::Seeking(false));
    let positions: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            PlayerEvent::Position(p) => Some(p.as_millis()),
            _ => None,
        })
        .collect();
    assert_eq!(positions, [1500], "never the start");
    assert_colour("the second half", surface.last(), BLUE);
}

#[test]
fn a_seek_while_playing_flushes_and_plays_on_from_there() {
    let rig = Rig::new();
    let surface = Arc::new(Surface::default());
    let (player, rx) = rig.open("vp9-opus.webm", Some(surface.clone()));
    player.play();
    until(
        &rx,
        "some playing",
        |e| matches!(e, PlayerEvent::Position(p) if *p >= Duration::from_millis(300)),
    );
    player.seek(Duration::from_millis(1500));
    until(&rx, "the end", state(PlaybackState::Ended));
    assert_colour("after the seek", surface.last(), BLUE);
    // About 0.3 s before the seek and 0.5 s after it, not the whole 2 s.
    let seconds = rig.heard().len() as f64 / 48_000.0;
    assert!(seconds < 1.4, "heard {seconds} s");
}

#[test]
fn pausing_stops_frames_sound_and_the_clock() {
    let rig = Rig::new();
    let surface = Arc::new(Surface::default());
    let (player, rx) = rig.open("vp9-opus.webm", Some(surface.clone()));
    player.play();
    until(
        &rx,
        "half a second",
        |e| matches!(e, PlayerEvent::Position(p) if *p >= Duration::from_millis(500)),
    );
    player.pause();
    until(&rx, "paused", state(PlaybackState::Paused));
    let (uploads, heard) = (surface.count(), rig.speaker.lock().unwrap().len());
    // A window in which nothing may happen: no position, no frame, only silence.
    let quiet = rx.recv_timeout(Duration::from_millis(400));
    assert!(quiet.is_err(), "an event while paused: {quiet:?}");
    assert_eq!(surface.count(), uploads);
    let after = rig.speaker.lock().unwrap()[heard..].to_vec();
    assert!(after.iter().all(|s| *s == 0), "sound while paused");

    player.play();
    until(&rx, "the end", state(PlaybackState::Ended));
    assert_colour("resumed to the end", surface.last(), BLUE);
}

#[test]
fn playing_one_pauses_the_other() {
    let rig = Rig::new();
    let (first, first_rx) = rig.open("sine.flac", None);
    let (second, second_rx) = rig.open("vorbis.ogg", None);
    first.play();
    until(
        &first_rx,
        "the first playing",
        state(PlaybackState::Playing),
    );
    second.play();
    until(
        &second_rx,
        "the second playing",
        state(PlaybackState::Playing),
    );
    until(&first_rx, "the first paused", state(PlaybackState::Paused));
    assert_eq!(rig.players.active(), Some(second.id()));
    drop(second);
    assert_eq!(rig.players.active(), None);
}

#[test]
fn a_device_that_never_calls_back_pauses_within_the_timeout() {
    let rig = Rig::with_audio(
        Arc::new(DeadOutput(VirtualIo::new())),
        Arc::new(Mutex::new(Vec::new())),
    );
    let (player, rx) = rig.open("sine.wav", None);
    player.play();
    until(&rx, "playing", state(PlaybackState::Playing));
    let asked = Instant::now();
    player.pause();
    until(&rx, "paused", state(PlaybackState::Paused));
    let waited = asked.elapsed();
    assert!(
        waited >= Duration::from_millis(400),
        "paused after only {waited:?}: the output acknowledged nothing"
    );
    assert!(
        waited < Duration::from_secs(2),
        "paused after {waited:?}: the wait is not bounded"
    );

    // The engine thread is free again after giving up on the acknowledgement, and takes the
    // next command in order.
    player.play();
    until(&rx, "playing again", state(PlaybackState::Playing));
}

#[test]
fn pause_then_play_before_paused_leaves_the_player_active() {
    let rig = Rig::new();
    let (first, first_rx) = rig.open("sine.flac", None);
    let (second, second_rx) = rig.open("vorbis.ogg", None);
    first.play();
    until(
        &first_rx,
        "the first playing",
        state(PlaybackState::Playing),
    );
    // Several rounds: the queued pause may release the registration on either side of the
    // queued play, and the play has to leave the player registered either way.
    for _ in 0..3 {
        first.pause();
        first.play();
        until(
            &first_rx,
            "the first playing again",
            state(PlaybackState::Playing),
        );
    }
    assert_eq!(
        rig.players.active(),
        Some(first.id()),
        "playing but unregistered after pause then play"
    );

    second.play();
    until(
        &second_rx,
        "the second playing",
        state(PlaybackState::Playing),
    );
    until(
        &first_rx,
        "the first paused by the second",
        state(PlaybackState::Paused),
    );
}

#[test]
fn dropping_the_player_stops_it_and_removes_its_surface() {
    let rig = Rig::new();
    let surface = Arc::new(Surface::default());
    let (player, rx) = rig.open("vp9-opus.webm", Some(surface.clone()));
    player.play();
    until(&rx, "playing", state(PlaybackState::Playing));
    drop(player);
    let deadline = Instant::now() + DEADLINE;
    while !surface.removed.load(Ordering::SeqCst) {
        assert!(Instant::now() < deadline, "the surface was never removed");
        std::thread::yield_now();
    }
    let uploads = surface.count();
    assert!(rx.recv_timeout(Duration::from_millis(200)).is_err() || surface.count() == uploads);
}

#[test]
fn failures_are_reported_as_what_a_user_can_do() {
    let rig = Rig::new();
    let (_avi, rx) = rig.open("mpeg4-mp3.avi", None);
    until(
        &rx,
        "unsupported",
        state(PlaybackState::Failed(PlayerError::Unsupported)),
    );
    let (_truncated, rx) = rig.open("truncated.mp4", None);
    until(
        &rx,
        "corrupt",
        state(PlaybackState::Failed(PlayerError::Corrupt)),
    );
    let (_missing, rx) = rig.open("missing", None);
    until(
        &rx,
        "network",
        state(PlaybackState::Failed(PlayerError::Network)),
    );
}
