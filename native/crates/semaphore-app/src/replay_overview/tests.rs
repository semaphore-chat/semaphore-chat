use super::*;
use semaphore_replay::{Limits, Recorder, Track};
use std::path::PathBuf;
use std::sync::atomic::AtomicUsize;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;

const SECOND: u64 = 1_000_000;
const T0: u64 = 100 * SECOND;
const PACKET_FRAMES: usize = 960;
const OPUS_RATE: u32 = 48_000;
const LIMIT: Duration = Duration::from_secs(10);

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("replay-overview-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn recorder(dir: &TempDir) -> Recorder {
    let limits = Limits {
        keep: Duration::from_secs(3600),
        max_total_bytes: u64::MAX,
        min_free_to_start: 0,
        min_free_after: 0,
        queue_bytes: 1 << 30,
        ..Limits::default()
    };
    Recorder::open(&dir.0.join("buffer"), limits).unwrap()
}

fn nals(data: &[u8]) -> Vec<&[u8]> {
    let mut found = Vec::new();
    let mut at = start_code(data, 0);
    while let Some(from) = at {
        let next = start_code(data, from);
        let mut end = next.map_or(data.len(), |next| next - 3);
        while end > from && data[end - 1] == 0 {
            end -= 1;
        }
        at = next;
        if end > from {
            found.push(&data[from..end]);
        }
    }
    found
}

fn start_code(data: &[u8], from: usize) -> Option<usize> {
    let mut i = from;
    while i + 3 <= data.len() {
        match data[i + 2] {
            1 if data[i] == 0 && data[i + 1] == 0 => return Some(i + 3),
            0 => i += 1,
            _ => i += 3,
        }
    }
    None
}

/// The 20 frames of the fixture: 160x90, a keyframe every 5th.
pub(crate) fn h264() -> Vec<(bool, Vec<u8>)> {
    let data: &[u8] = include_bytes!("../../../semaphore-replay/tests/fixtures/frames.h264");
    let mut frames: Vec<(bool, Vec<u8>)> = Vec::new();
    for nal in nals(data) {
        let kind = nal[0] & 0x1f;
        if kind == 9 {
            frames.push((false, Vec::new()));
        }
        let frame = frames.last_mut().unwrap();
        frame.0 |= kind == 5;
        frame.1.extend_from_slice(&[0, 0, 0, 1]);
        frame.1.extend_from_slice(nal);
    }
    assert_eq!(frames.len(), 20);
    frames
}

fn even() -> Vec<u64> {
    (0..20).map(|n| n * 100_000).collect()
}

fn push_video(recorder: &Recorder, times: &[u64]) {
    for (time, (key, data)) in times.iter().zip(h264().iter().cycle()) {
        recorder.push_video(T0 + time, 160, 90, *key, data);
    }
}

#[repr(C)]
struct OpusEncoder {
    _private: [u8; 0],
}

unsafe extern "C" {
    fn opus_encoder_create(
        fs: std::os::raw::c_int,
        channels: std::os::raw::c_int,
        application: std::os::raw::c_int,
        error: *mut std::os::raw::c_int,
    ) -> *mut OpusEncoder;
    fn opus_encoder_ctl(
        encoder: *mut OpusEncoder,
        request: std::os::raw::c_int,
        ...
    ) -> std::os::raw::c_int;
    fn opus_encode(
        encoder: *mut OpusEncoder,
        pcm: *const i16,
        frame_size: std::os::raw::c_int,
        data: *mut u8,
        max_data_bytes: std::os::raw::c_int,
    ) -> std::os::raw::c_int;
    fn opus_encoder_destroy(encoder: *mut OpusEncoder);
}

struct ToneEncoder(*mut OpusEncoder);

impl ToneEncoder {
    fn new() -> Self {
        let mut error = 0;
        let state = unsafe { opus_encoder_create(OPUS_RATE as _, 2, 2049, &mut error) };
        assert!(!state.is_null() && error == 0);
        let encoder = Self(state);
        // 96 kbit/s, as semaphore-replay's own tests encode their tones.
        let set = unsafe { opus_encoder_ctl(encoder.0, 4002, 96_000 as std::os::raw::c_int) };
        assert_eq!(set, 0);
        encoder
    }

    fn encode(&mut self, pcm: &[i16]) -> Vec<u8> {
        assert_eq!(pcm.len(), PACKET_FRAMES * 2);
        let mut out = vec![0u8; 4000];
        let n = unsafe {
            opus_encode(
                self.0,
                pcm.as_ptr(),
                PACKET_FRAMES as _,
                out.as_mut_ptr(),
                out.len() as _,
            )
        };
        assert!(n > 0, "opus_encode: {n}");
        out.truncate(n as usize);
        out
    }
}

impl Drop for ToneEncoder {
    fn drop(&mut self) {
        unsafe { opus_encoder_destroy(self.0) };
    }
}

fn tone(hz: f32, level: f32, packets: usize) -> Vec<Vec<u8>> {
    let mut encoder = ToneEncoder::new();
    (0..packets)
        .map(|n| {
            let pcm: Vec<i16> = (0..PACKET_FRAMES)
                .flat_map(|i| {
                    let t = (n * PACKET_FRAMES + i) as f32 / OPUS_RATE as f32;
                    let s = ((t * hz * std::f32::consts::TAU).sin() * level * 32_767.0) as i16;
                    [s, s]
                })
                .collect();
            encoder.encode(&pcm)
        })
        .collect()
}

fn push_tone(recorder: &Recorder, from: u64, packets: &[Vec<u8>]) {
    for (n, packet) in packets.iter().enumerate() {
        recorder.push_audio(
            T0 + from + n as u64 * 20_000,
            Track::ShareSound,
            OPUS_RATE,
            2,
            packet,
        );
    }
}

/// Longer than any replay here, for tests that don't look at the loudness's times.
const LENGTH: Duration = Duration::from_secs(2);

/// [`build`] with a lane of its own.
fn start(
    snapshot: Arc<Snapshot>,
    from_us: u64,
    length: Duration,
    stills: usize,
    on_update: impl FnMut(ReplayOverviewUpdate) + Send + 'static,
) -> ReplayOverviewHandle {
    build(
        &Lane::default(),
        snapshot,
        from_us,
        length,
        stills,
        (crate::local_replays::ALL_SOUND, Default::default()),
        on_update,
    )
}

fn collect(snapshot: Arc<Snapshot>, stills: usize) -> Vec<ReplayOverviewUpdate> {
    collect_over(snapshot, T0, LENGTH, stills)
}

fn collect_over(
    snapshot: Arc<Snapshot>,
    from_us: u64,
    length: Duration,
    stills: usize,
) -> Vec<ReplayOverviewUpdate> {
    let (updates, received) = mpsc::channel();
    let handle = start(snapshot, from_us, length, stills, move |update| {
        let _ = updates.send(update);
    });
    let mut seen = Vec::new();
    loop {
        match received.recv_timeout(LIMIT) {
            Ok(update) => seen.push(update),
            Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => panic!("timed out waiting for the replay overview"),
        }
    }
    drop(handle);
    seen
}

fn split(updates: Vec<ReplayOverviewUpdate>) -> (Vec<(usize, FilmStill)>, Vec<f32>) {
    let mut stills = Vec::new();
    let mut loudness = Vec::new();
    for update in updates {
        match update {
            ReplayOverviewUpdate::Still { index, still } => stills.push((index, still)),
            ReplayOverviewUpdate::Loudness(values) => loudness.push(values),
        }
    }
    assert_eq!(loudness.len(), 1, "one loudness update");
    (stills, loudness.remove(0))
}

#[test]
fn stills_arrive_in_the_promised_order_and_cover_the_replay() {
    let dir = TempDir::new();
    let recorder = recorder(&dir);
    push_video(&recorder, &even());
    let snapshot = Arc::new(recorder.snapshot().unwrap());
    let updates = collect(snapshot, DEFAULT_STILLS);
    assert!(matches!(
        updates.last(),
        Some(ReplayOverviewUpdate::Loudness(_))
    ));
    let (stills, loudness) = split(updates);
    assert!(loudness.is_empty(), "no share sound");
    assert_eq!(stills.len(), DEFAULT_STILLS);

    let order: Vec<usize> = (0..DEFAULT_STILLS)
        .step_by(4)
        .chain((0..DEFAULT_STILLS).filter(|index| index % 4 != 0))
        .collect();
    assert_eq!(
        stills.iter().map(|(index, _)| *index).collect::<Vec<_>>(),
        order
    );

    let span_us = 1_900_000u64;
    for (index, still) in &stills {
        let asked =
            (u128::from(span_us) * *index as u128 / (DEFAULT_STILLS - 1) as u128) as u64 / 1_000;
        // The keyframe at or before the moment asked for, at its own time.
        assert_eq!(still.at_ms, asked / 500 * 500, "index {index}");
        assert_eq!((still.width, still.height), (160, 90));
        assert_eq!(still.bgra.len(), 160 * 90 * 4);
        assert!(
            still
                .bgra
                .as_chunks::<4>()
                .0
                .iter()
                .all(|pixel| pixel[3] == 255)
        );
    }
    let first = stills.iter().find(|(index, _)| *index == 0).unwrap();
    let last = stills
        .iter()
        .find(|(index, _)| *index == DEFAULT_STILLS - 1)
        .unwrap();
    assert_eq!((first.1.at_ms, last.1.at_ms), (0, 1_500));
    assert_ne!(first.1.bgra, last.1.bgra, "the fixtures differ by time");
}

#[test]
fn stills_keep_their_aspect_at_most_160_pixels_wide() {
    assert_eq!(still_size(1920, 1080), Some((160, 90)));
    assert_eq!(still_size(1280, 720), Some((160, 90)));
    assert_eq!(still_size(640, 360), Some((160, 90)));
    assert_eq!(still_size(160, 90), Some((160, 90)));
    assert_eq!(still_size(80, 60), Some((80, 60)));
    assert_eq!(still_size(161, 100), Some((160, 99)));
    assert_eq!(still_size(0, 90), None);
    assert_eq!(still_size(160, 0), None);
}

#[test]
fn dropping_the_handle_stops_and_lets_the_files_go() {
    let dir = TempDir::new();
    let recorder = recorder(&dir);
    push_video(&recorder, &even());
    push_tone(&recorder, 0, &tone(440.0, 0.5, 10));
    let snapshot = Arc::new(recorder.snapshot().unwrap());
    let paths: Vec<PathBuf> = snapshot
        .tracks()
        .into_iter()
        .flat_map(|track| track.files.into_iter().map(|file| file.file))
        .collect();
    assert!(!paths.is_empty());
    recorder.stop();

    let (updates, received) = mpsc::channel();
    let seen = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&seen);
    let count = 100_000usize;
    let handle = start(Arc::clone(&snapshot), 0, LENGTH, count, move |update| {
        if matches!(update, ReplayOverviewUpdate::Still { .. }) {
            counted.fetch_add(1, Ordering::Relaxed);
        }
        let _ = updates.send(update);
    });
    let first = received.recv_timeout(LIMIT).expect("the first still");
    assert!(matches!(
        first,
        ReplayOverviewUpdate::Still { index: 0, .. }
    ));
    drop(handle);
    // The worker lets the snapshot go before its callback.
    loop {
        match received.recv_timeout(LIMIT) {
            Ok(_) => {}
            Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => panic!("the overview did not stop"),
        }
    }
    let stopped_after = seen.load(Ordering::Relaxed);
    assert!(stopped_after < count, "it ran to the end: {stopped_after}");

    drop(snapshot);
    for path in paths {
        assert!(!path.exists(), "{} was kept", path.display());
    }
}

#[test]
fn stills_count_from_the_trims_start() {
    let dir = TempDir::new();
    let recorder = recorder(&dir);
    push_video(&recorder, &even());
    let snapshot = Arc::new(recorder.snapshot().unwrap());
    // The second half: a keyframe is at 1 s, the last picture at 1.9 s.
    let (updates, received) = mpsc::channel();
    let _handle = start(snapshot, T0 + SECOND, LENGTH, 2, move |update| {
        let _ = updates.send(update);
    });
    let mut at = Vec::new();
    loop {
        match received.recv_timeout(LIMIT) {
            Ok(ReplayOverviewUpdate::Still { still, .. }) => at.push(still.at_ms),
            Ok(ReplayOverviewUpdate::Loudness(_)) => break,
            Err(error) => panic!("no overview: {error}"),
        }
    }
    // 900 ms was asked for: its picture is the keyframe at 500.
    assert_eq!(at, [0, 500]);
}

#[cfg(target_os = "linux")]
#[test]
fn the_worker_runs_below_normal_priority() {
    let dir = TempDir::new();
    let recorder = recorder(&dir);
    push_video(&recorder, &even());
    let snapshot = Arc::new(recorder.snapshot().unwrap());
    let nice = || {
        let stat = std::fs::read_to_string("/proc/thread-self/stat").unwrap();
        // The 17th field after the name, which may hold spaces.
        let after = stat.rsplit_once(") ").unwrap().1;
        after.split(' ').nth(16).unwrap().parse::<i32>().unwrap()
    };
    let mine = nice();
    let (said, heard) = mpsc::channel();
    let _handle = start(snapshot, 0, LENGTH, 1, move |_| {
        let _ = said.send(nice());
    });
    assert_eq!(heard.recv_timeout(LIMIT).unwrap(), (mine + 10).min(19));
    assert_eq!(nice(), mine, "only the worker's");
}

#[test]
fn missing_share_sound_has_no_loudness() {
    let dir = TempDir::new();
    let recorder = recorder(&dir);
    push_video(&recorder, &even());
    let snapshot = Arc::new(recorder.snapshot().unwrap());
    let (stills, loudness) = split(collect(snapshot, 4));
    assert_eq!(stills.len(), 4);
    assert!(loudness.is_empty());
}

#[test]
fn silent_share_sound_is_zero() {
    let dir = TempDir::new();
    let recorder = recorder(&dir);
    push_video(&recorder, &even());
    push_tone(&recorder, 0, &tone(440.0, 0.0, 50));
    let snapshot = Arc::new(recorder.snapshot().unwrap());
    let (_, loudness) = split(collect(snapshot, 4));
    assert_eq!(loudness.len(), LOUDNESS_SLICES);
    assert!(loudness.iter().all(|value| *value == 0.0), "{loudness:?}");
}

#[test]
fn loud_share_sound_is_scaled_to_one() {
    let dir = TempDir::new();
    let recorder = recorder(&dir);
    push_video(&recorder, &even());
    push_tone(&recorder, 0, &tone(440.0, 0.6, 50));
    let snapshot = Arc::new(recorder.snapshot().unwrap());
    let (_, loudness) = split(collect(snapshot, 4));
    assert_eq!(loudness.len(), LOUDNESS_SLICES);
    assert!(loudness.iter().all(|value| (0.0..=1.0).contains(value)));
    let peak = loudness.iter().copied().fold(0.0f32, f32::max);
    assert_eq!(peak, 1.0);
    assert!(loudness.iter().filter(|value| **value > 0.9).count() > 100);
    assert!(loudness.iter().filter(|value| **value == 0.0).count() > 100);
}

#[test]
fn a_damaged_file_never_panics() {
    // Destroying the sound file still gives the pictures; the loudness is empty.
    let dir = TempDir::new();
    let first = recorder(&dir);
    push_video(&first, &even());
    push_tone(&first, 0, &tone(440.0, 0.5, 10));
    let snapshot = Arc::new(first.snapshot().unwrap());
    let sound = snapshot.files(&Track::ShareSound)[0].file.clone();
    first.stop();
    std::fs::write(&sound, b"not a recording").unwrap();
    let (stills, loudness) = split(collect(snapshot, 4));
    assert_eq!(stills.len(), 4);
    assert!(loudness.is_empty());

    // The loudness reads none of the pictures: it comes when their file is destroyed.
    let dir = TempDir::new();
    let third = recorder(&dir);
    push_video(&third, &even());
    push_tone(&third, 0, &tone(440.0, 0.5, 10));
    let snapshot = Arc::new(third.snapshot().unwrap());
    let video = snapshot.files(&Track::Video)[0].file.clone();
    third.stop();
    std::fs::write(&video, b"not a recording").unwrap();
    let (stills, loudness) = split(collect_over(snapshot, T0, LENGTH, 4));
    assert!(stills.is_empty());
    assert_eq!(loudness.len(), LOUDNESS_SLICES);

    // Destroying the picture file gives no stills and no panic.
    let dir = TempDir::new();
    let second = recorder(&dir);
    push_video(&second, &even());
    let snapshot = Arc::new(second.snapshot().unwrap());
    let video = snapshot.files(&Track::Video)[0].file.clone();
    second.stop();
    std::fs::write(&video, b"not a recording").unwrap();
    let (stills, loudness) = split(collect(snapshot, 4));
    assert!(stills.is_empty());
    assert!(loudness.is_empty());
}

#[test]
fn a_burst_lands_where_the_timeline_says() {
    // 11.93 s of recording under a timeline of 11 whole seconds, a burst at 10 s.
    let dir = TempDir::new();
    let recorder = recorder(&dir);
    push_video(&recorder, &[0, 5 * SECOND, 11_900_000]);
    push_tone(&recorder, 0, &tone(440.0, 0.0, 500));
    push_tone(&recorder, 10 * SECOND, &tone(440.0, 0.8, 10));
    push_tone(&recorder, 10_200_000, &tone(440.0, 0.0, 86));
    let snapshot = Arc::new(recorder.snapshot().unwrap());
    let (_, loudness) = split(collect_over(snapshot, T0, Duration::from_secs(11), 1));
    assert_eq!(loudness.len(), LOUDNESS_SLICES);
    let first = loudness.iter().position(|level| *level > 0.5).unwrap();
    // 10 s of 11 s is slice 363.6 (a slice is 27.5 ms; the codec's onset takes a few). Over the
    // recording's 11.9 s it would be about 336.
    assert!((362..=367).contains(&first), "{first}");
}

#[test]
fn a_decoder_that_does_not_open_ends_the_stills_once() {
    let dir = TempDir::new();
    let recorder = recorder(&dir);
    push_video(&recorder, &even());
    push_tone(&recorder, 0, &tone(440.0, 0.5, 50));
    let snapshot = Arc::new(recorder.snapshot().unwrap());
    let tries = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&tries);
    NEXT_PROBE.set(Some(Probe {
        before_still: Some(Box::new(move || {
            counted.fetch_add(1, Ordering::SeqCst);
        })),
        no_decoder: true,
    }));
    let (stills, loudness) = split(collect_over(snapshot, T0, LENGTH, DEFAULT_STILLS));
    assert!(stills.is_empty());
    assert_eq!(loudness.len(), LOUDNESS_SLICES);
    assert_eq!(tries.load(Ordering::SeqCst), 0);
}

#[test]
fn a_cancelled_still_reads_nothing_more() {
    let dir = TempDir::new();
    let recorder = recorder(&dir);
    push_video(&recorder, &even());
    let snapshot = Arc::new(recorder.snapshot().unwrap());
    let preview = Preview::open(
        snapshot,
        &ClipOptions {
            end_us: u64::MAX,
            ..ClipOptions::default()
        },
    )
    .unwrap();
    let mut media = Media::open(preview).unwrap();
    let video = media
        .streams()
        .iter()
        .position(|stream| stream.kind == Kind::Video)
        .unwrap();
    media.enable_with_threads(video, 1).unwrap();
    let cancel = AtomicBool::new(true);
    assert!(decode_still(&mut media, 0, &cancel).is_none());
    cancel.store(false, Ordering::Relaxed);
    assert!(decode_still(&mut media, 0, &cancel).is_some());
}

#[test]
fn a_new_worker_waits_for_the_last_to_end() {
    let dir = TempDir::new();
    let recorder = recorder(&dir);
    push_video(&recorder, &even());
    let snapshot = Arc::new(recorder.snapshot().unwrap());
    let lane = Lane::default();
    let (held, holding) = mpsc::channel();
    let (release, released) = mpsc::channel::<()>();
    NEXT_PROBE.set(Some(Probe {
        before_still: Some(Box::new(move || {
            let _ = held.send(());
            let _ = released.recv_timeout(LIMIT);
        })),
        no_decoder: false,
    }));
    let first = build(
        &lane,
        Arc::clone(&snapshot),
        T0,
        LENGTH,
        1,
        Default::default(),
        |_| {},
    );
    holding.recv_timeout(LIMIT).expect("the first is at work");
    let (said, heard) = mpsc::channel();
    let _second = build(
        &lane,
        snapshot,
        T0,
        LENGTH,
        1,
        (crate::local_replays::ALL_SOUND, Default::default()),
        move |_| {
            let _ = said.send(());
        },
    );
    assert_eq!(
        heard.recv_timeout(Duration::from_millis(500)),
        Err(RecvTimeoutError::Timeout)
    );
    drop(first);
    drop(release);
    heard.recv_timeout(LIMIT).expect("the second, after it");
}

#[test]
fn the_loudness_line_covers_voices() {
    for track in [Track::Mic, Track::Person("ana".into())] {
        let dir = TempDir::new();
        let recorder = recorder(&dir);
        push_video(&recorder, &even());
        for n in 0..50 {
            let packet = tone(440.0, 0.5, 1).remove(0);
            recorder.push_audio(T0 + n * 20_000, track.clone(), OPUS_RATE, 2, &packet);
        }
        let snapshot = Arc::new(recorder.snapshot().unwrap());
        let (_, loudness) = split(collect(snapshot, 1));
        assert_eq!(loudness.len(), 400, "{track:?}");
        assert!(loudness.iter().any(|&value| value > 0.0), "{track:?}");
    }
}

#[test]
fn the_loudness_line_is_of_the_sound_in_the_clip_and_needs_no_stills() {
    let dir = TempDir::new();
    let recorder = recorder(&dir);
    push_video(&recorder, &even());
    for n in 0..50 {
        let packet = tone(440.0, 0.5, 1).remove(0);
        recorder.push_audio(T0 + n * 20_000, Track::Mic, OPUS_RATE, 2, &packet);
    }
    let snapshot = Arc::new(recorder.snapshot().unwrap());
    for (mic, heard) in [(true, 400), (false, 0)] {
        let (said, updates) = mpsc::channel();
        let _handle = build(
            &Lane::default(),
            snapshot.clone(),
            T0,
            LENGTH,
            0,
            (
                ClipSound {
                    system: true,
                    mic,
                    others: true,
                },
                Default::default(),
            ),
            move |update| {
                let _ = said.send(update);
            },
        );
        match updates.recv_timeout(LIMIT).expect("the loudness") {
            ReplayOverviewUpdate::Loudness(loudness) => assert_eq!(loudness.len(), heard),
            ReplayOverviewUpdate::Still { .. } => panic!("a still nobody asked for"),
        }
    }
}
