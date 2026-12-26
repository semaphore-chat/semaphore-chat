//! Clips and previews made from real recordings and read back, by hand and by the player.

use crate::clip::{range, write_clip_hooked};
use crate::mix::{CEILING, Mixer};
use crate::opus::{Encoder, PACKET_FRAMES};
use crate::{
    ClipError, ClipOptions, ClipSound, Limits, Preview, Recorder, RecorderState, Snapshot,
    StopReason, Track, annexb, sweep_clips, write_clip,
};
use semaphore_player::{Frame, Kind, Media};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

/// Counts each thread's live and highest heap use, so a test can bound its own.
struct Counting;

thread_local! {
    static LIVE: Cell<isize> = const { Cell::new(0) };
    static PEAK: Cell<isize> = const { Cell::new(0) };
}

fn count(by: isize) {
    let _ = LIVE.try_with(|live| {
        live.set(live.get() + by);
        let _ = PEAK.try_with(|peak| peak.set(peak.get().max(live.get())));
    });
}

// SAFETY: everything is passed to the system allocator unchanged.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count(layout.size() as isize);
        // SAFETY: the caller's contract.
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        count(-(layout.size() as isize));
        // SAFETY: the caller's contract.
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

const SECOND: u64 = 1_000_000;
/// Every test recording starts here on the clock.
const T0: u64 = 100 * SECOND;

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("replay-clip-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(&self.0)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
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

/// The 20 frames of the fixture: 160x90, a keyframe every 5th, split at the delimiters.
fn h264() -> Vec<(bool, Vec<u8>)> {
    let data: &[u8] = include_bytes!("../tests/fixtures/frames.h264");
    let mut frames: Vec<(bool, Vec<u8>)> = Vec::new();
    for nal in annexb::nals(data) {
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

/// Push the fixture's frames at `times` after [`T0`].
fn push_video(recorder: &Recorder, times: &[u64]) {
    for (time, (key, data)) in times.iter().zip(h264().iter().cycle()) {
        recorder.push_video(T0 + time, 160, 90, *key, data);
    }
}

/// 20 frames, 10 a second.
fn even() -> Vec<u64> {
    (0..20).map(|n| n * 100_000).collect()
}

/// `count` 20 ms Opus packets of a tone.
fn tone(hz: f32, level: f32, count: usize) -> Vec<Vec<u8>> {
    let mut encoder = Encoder::new(96_000).unwrap();
    (0..count)
        .map(|n| {
            let pcm: Vec<i16> = (0..PACKET_FRAMES)
                .flat_map(|i| {
                    let t = (n * PACKET_FRAMES + i) as f32 / 48_000.0;
                    let s = ((t * hz * std::f32::consts::TAU).sin() * level * 32_767.0) as i16;
                    [s, s]
                })
                .collect();
            encoder.encode(&pcm).unwrap()
        })
        .collect()
}

fn push_tone(recorder: &Recorder, track: &Track, from: u64, packets: &[Vec<u8>]) {
    for (n, packet) in packets.iter().enumerate() {
        recorder.push_audio(
            T0 + from + n as u64 * 20_000,
            track.clone(),
            48_000,
            2,
            packet,
        );
    }
}

fn ana() -> Track {
    Track::Person("ana".into())
}

/// Two seconds of video with share sound, mic and one person.
const EVERYTHING: ClipSound = ClipSound {
    system: true,
    mic: true,
    others: true,
};

fn usual(dir: &TempDir) -> Recorder {
    let recorder = recorder(dir);
    push_video(&recorder, &even());
    push_tone(&recorder, &Track::ShareSound, 0, &tone(440.0, 0.2, 100));
    push_tone(&recorder, &Track::Mic, 500_000, &tone(700.0, 0.2, 50));
    push_tone(&recorder, &ana(), 1_000_000, &tone(1000.0, 0.2, 50));
    recorder
}

fn options(start: u64, end: u64) -> ClipOptions {
    ClipOptions {
        start_us: T0 + start,
        end_us: T0 + end,
        sound: EVERYTHING,
        volumes: HashMap::new(),
    }
}

fn write(snapshot: &Snapshot, options: &ClipOptions, to: &Path) -> Result<Vec<u8>, ClipError> {
    let info = write_clip(snapshot, options, to, &AtomicBool::new(false))?;
    let bytes = std::fs::read(to).unwrap();
    assert_eq!(bytes.len() as u64, info.bytes);
    Ok(bytes)
}

struct Played {
    duration: Duration,
    video_us: Vec<i64>,
    /// Interleaved stereo.
    sound: Vec<f32>,
}

fn play(mut media: Media) -> Played {
    let mut size = (0, 0);
    for (i, stream) in media.streams().into_iter().enumerate() {
        if stream.kind == Kind::Video {
            size = (stream.width, stream.height);
        }
        media.enable(i).unwrap();
    }
    assert_eq!(size, (160, 90));
    let duration = media.duration().unwrap();
    let mut played = Played {
        duration,
        video_us: Vec::new(),
        sound: Vec::new(),
    };
    while let Some(frame) = media.next_frame().unwrap() {
        match frame {
            Frame::Video(frame) => {
                assert_eq!((frame.width, frame.height), (160, 90));
                played.video_us.push(frame.pts_us.unwrap());
            }
            Frame::Audio(frame) => {
                assert_eq!((frame.sample_rate, frame.channels), (48_000, 2));
                played.sound.extend_from_slice(frame.samples);
            }
        }
    }
    assert_eq!(media.skipped_packets(), 0);
    played
}

fn level(sound: &[f32], from: f32, to: f32) -> f32 {
    let part = &sound[(from * 48_000.0) as usize * 2..(to * 48_000.0) as usize * 2];
    (part.iter().map(|s| s * s).sum::<f32>() / part.len() as f32).sqrt()
}

/// The boxes at one level: (type, payload).
fn boxes(mut data: &[u8]) -> Vec<(&str, &[u8])> {
    let mut found = Vec::new();
    while !data.is_empty() {
        let mut len = u64::from(u32::from_be_bytes(data[..4].try_into().unwrap()));
        let mut head = 8;
        if len == 1 {
            len = u64::from_be_bytes(data[8..16].try_into().unwrap());
            head = 16;
        }
        let kind = std::str::from_utf8(&data[4..8]).unwrap();
        found.push((kind, &data[head..len as usize]));
        data = &data[len as usize..];
    }
    found
}

fn inside<'a>(data: &'a [u8], path: &[&str]) -> &'a [u8] {
    path.iter().fold(data, |data, want| {
        boxes(data).into_iter().find(|(k, _)| k == want).unwrap().1
    })
}

#[test]
fn a_clip_is_laid_out_for_the_web() {
    let dir = TempDir::new();
    let snapshot = usual(&dir).snapshot().unwrap();
    let file = write(&snapshot, &options(0, 2 * SECOND), &dir.0.join("a.mp4")).unwrap();
    // `boxes` walks by the sizes, so they add up to the file.
    let top: Vec<&str> = boxes(&file).into_iter().map(|(k, _)| k).collect();
    assert_eq!(top, ["ftyp", "moov", "mdat"]);
    let moov = inside(&file, &["moov"]);
    let kinds: Vec<&str> = boxes(moov).into_iter().map(|(k, _)| k).collect();
    assert_eq!(kinds, ["mvhd", "trak", "trak"]);
    let stbl = inside(moov, &["trak", "mdia", "minf", "stbl"]);
    let sizes = inside(stbl, &["stsz"]);
    assert_eq!(&sizes[8..12], 20u32.to_be_bytes());
    let sync = inside(stbl, &["stss"]);
    assert_eq!(
        &sync[4..],
        [4u32, 1, 6, 11, 16].map(u32::to_be_bytes).concat()
    );
    // The first chunk starts where the media does.
    let first = u32::from_be_bytes(inside(stbl, &["stco"])[8..12].try_into().unwrap()) as usize;
    let mdat = inside(&file, &["mdat"]);
    assert_eq!(first, file.len() - mdat.len());
    // Samples carry lengths, not start codes.
    let size = u32::from_be_bytes(sizes[12..16].try_into().unwrap()) as usize;
    let mut at = 0;
    while at < size {
        at += 4 + u32::from_be_bytes(mdat[at..at + 4].try_into().unwrap()) as usize;
    }
    assert_eq!(at, size);
}

#[test]
fn the_player_reads_a_clip_back() {
    let dir = TempDir::new();
    let snapshot = usual(&dir).snapshot().unwrap();
    let file = write(&snapshot, &options(0, 2 * SECOND), &dir.0.join("a.mp4")).unwrap();
    let played = play(Media::open_bytes(file).unwrap());
    assert_eq!(played.duration, Duration::from_secs(2));
    assert_eq!(
        played.video_us,
        (0..20).map(|n| n * 100_000).collect::<Vec<_>>()
    );
    let frames = played.sound.len() / 2;
    assert!(
        (96_000..96_000 + 2 * PACKET_FRAMES).contains(&frames),
        "{frames}"
    );
    // Share alone, then with the mic, then all three, at their levels.
    let one = 0.2 / 2f32.sqrt();
    for (from, to, tracks) in [(0.1, 0.4, 1.0f32), (0.6, 0.9, 2.0), (1.1, 1.4, 3.0)] {
        let got = level(&played.sound, from, to);
        assert!((got - one * tracks.sqrt()).abs() < 0.02, "{tracks}: {got}");
    }
}

#[test]
fn times_follow_an_uneven_frame_rate() {
    let dir = TempDir::new();
    let times = [0, 10_000, 500_000, 533_000, 2_000_000, 2_000_000, 2_100_000];
    let recorder = recorder(&dir);
    push_video(&recorder, &times);
    let snapshot = recorder.snapshot().unwrap();
    let file = write(&snapshot, &options(0, 3 * SECOND), &dir.0.join("a.mp4")).unwrap();
    let played = play(Media::open_bytes(file).unwrap());
    let want = [0, 10_000, 500_000, 533_000, 2_000_000, 2_000_011, 2_100_000];
    assert_eq!(played.video_us.len(), want.len());
    for (got, want) in played.video_us.iter().zip(want) {
        assert!((got - want).abs() <= 12, "{got} {want}");
    }
    // The end of the data, plus one picture.
    assert_eq!(played.duration.as_millis(), 2133);
}

/// Every picture that plays: its time and its brightness plane. And the sound.
fn pictures(mut media: Media) -> (Vec<(i64, Vec<u8>)>, Vec<f32>) {
    for i in 0..media.streams().len() {
        media.enable(i).unwrap();
    }
    let (mut video, mut sound) = (Vec::new(), Vec::new());
    while let Some(frame) = media.next_frame().unwrap() {
        match frame {
            Frame::Video(frame) => {
                let luma = frame.planes[0];
                let rows = luma.data.chunks(luma.stride);
                let picture = rows.flat_map(|row| &row[..160]).copied().collect();
                video.push((frame.pts_us.unwrap(), picture));
            }
            Frame::Audio(frame) => sound.extend_from_slice(frame.samples),
        }
    }
    (video, sound)
}

/// Two seconds of video, a keyframe every half second, and share sound that is silent but for
/// 100 ms from 1.6 s.
fn beeped(dir: &TempDir) -> Recorder {
    let recorder = recorder(dir);
    push_video(&recorder, &even());
    push_tone(&recorder, &Track::ShareSound, 0, &tone(440.0, 0.0, 80));
    push_tone(
        &recorder,
        &Track::ShareSound,
        1_600_000,
        &tone(440.0, 0.5, 5),
    );
    push_tone(
        &recorder,
        &Track::ShareSound,
        1_700_000,
        &tone(440.0, 0.0, 15),
    );
    recorder
}

/// Seconds to the first loud sample.
fn onset(sound: &[f32]) -> f64 {
    let first = sound.iter().position(|s| s.abs() > 0.1).unwrap();
    (first / 2) as f64 / 48_000.0
}

#[test]
fn a_clip_and_its_preview_play_exactly_the_chosen_part() {
    let dir = TempDir::new();
    let snapshot = Arc::new(beeped(&dir).snapshot().unwrap());
    let whole = write(&snapshot, &options(0, 2 * SECOND), &dir.0.join("all.mp4")).unwrap();
    let (all, _) = pictures(Media::open_bytes(whole).unwrap());
    assert_eq!(all.len(), 20);
    // Else the pictures below would prove nothing.
    for (i, a) in all.iter().enumerate() {
        assert!(all[..i].iter().all(|b| a.1 != b.1), "picture {i} repeats");
    }
    // Between keyframes, between pictures, within a keyframe's own time, and on a keyframe.
    for (start, end) in [
        (300_000, 1_900_000),
        (730_000, 1_900_000),
        (900_000, 1_900_000),
        (530_000, 1_800_000),
        (1_000_000, 2_000_000),
        (1_450_000, 1_800_000),
    ] {
        let clip = options(start, end);
        let file = write(&snapshot, &clip, &dir.0.join("a.mp4")).unwrap();
        let preview = Preview::open(snapshot.clone(), &clip).unwrap();
        assert_eq!(preview.info().start_us, T0 + start);
        for (what, media) in [
            ("file", Media::open_bytes(file).unwrap()),
            ("preview", Media::open(preview).unwrap()),
        ] {
            let length = media.duration().unwrap().as_micros() as u64;
            assert!(
                length.abs_diff(end - start) <= 1_000,
                "{what} {start}: {length}"
            );
            let (video, sound) = pictures(media);
            let first = (start / 100_000) as usize;
            let last = (end.div_ceil(100_000) - 1) as usize;
            assert_eq!(video.len(), last - first + 1, "{what} {start}");
            assert_eq!(video[0].0, 0, "{what} {start}");
            assert!(video[0].1 == all[first].1, "{what} {start}: first picture");
            assert!(
                video.last().unwrap().1 == all[last].1,
                "{what} {start}: last"
            );
            for (n, (at, _)) in video.iter().enumerate().skip(1) {
                let want = ((first + n) as i64) * 100_000 - start as i64;
                assert!((at - want).abs() <= 12, "{what} {start}: {at} {want}");
            }
            let want = (1_600_000 - start) as f64 / 1e6;
            let got = onset(&sound);
            assert!((got - want).abs() < 0.015, "{what} {start}: {got} {want}");
        }
    }
}

/// Every sample in a clip's sound, as a player that ignores the edit list decodes it. (FFmpeg
/// still takes the encoder's delay off the front, so sample 0 is the keyframe's time.)
fn every_sample(mut file: Vec<u8>) -> Vec<f32> {
    for i in 0..file.len() - 4 {
        if &file[i..i + 4] == b"edts" {
            file[i..i + 4].copy_from_slice(b"free");
        }
    }
    pictures(Media::open_bytes(file).unwrap()).1
}

#[test]
fn nothing_of_the_sound_outside_the_chosen_part_is_in_the_file() {
    let dir = TempDir::new();
    let recorder = recorder(&dir);
    push_video(&recorder, &even());
    push_tone(&recorder, &Track::ShareSound, 0, &tone(440.0, 0.5, 100));
    // Someone who spoke only before the chosen start.
    push_tone(&recorder, &ana(), 500_000, &tone(1000.0, 0.3, 15));
    let snapshot = Arc::new(recorder.snapshot().unwrap());
    // The keyframe is at 0.5 s, so 0.4 s are hidden, and sound goes on after the end.
    let clip = options(900_000, 1_700_000);
    let info = write_clip(
        &snapshot,
        &clip,
        &dir.0.join("a.mp4"),
        &AtomicBool::new(false),
    )
    .unwrap();
    let all = every_sample(std::fs::read(dir.0.join("a.mp4")).unwrap());
    let (hidden, chosen) = (19_200, 38_400);
    let (start, end) = (hidden, hidden + chosen);
    // All the packets: the hidden stretch, the chosen one and at most one packet more.
    assert!((end..end + 2 * PACKET_FRAMES).contains(&(all.len() / 2)));
    let peak = |from: usize, to: usize| {
        all[from * 2..to * 2]
            .iter()
            .fold(0f32, |m, s| m.max(s.abs()))
    };
    // The last packet before the start holds a little of the chosen sound's own onset.
    let before = peak(0, start - PACKET_FRAMES);
    assert!(before < 0.001, "before the start: {before}");
    let after = peak((end + PACKET_FRAMES).min(all.len() / 2), all.len() / 2);
    assert!(after < 0.001, "after the end: {after}");
    // The chosen part is what the preview plays.
    let (_, played) = pictures(Media::open(Preview::open(snapshot, &clip).unwrap()).unwrap());
    let file = &all[(start + 480) * 2..(end - 480) * 2];
    let want = &played[480 * 2..(chosen - 480) * 2];
    let worst = file
        .iter()
        .zip(want)
        .fold(0f32, |m, (a, b)| m.max((a - b).abs()));
    assert!(worst < 0.05, "chosen part: {worst}");
    assert!(!info.has_voices, "heard only in the hidden part");
}

#[test]
fn a_clip_says_where_it_starts_and_ends() {
    let dir = TempDir::new();
    let snapshot = usual(&dir).snapshot().unwrap();
    let info = write_clip(
        &snapshot,
        &options(730_000, 1_200_000),
        &dir.0.join("a.mp4"),
        &AtomicBool::new(false),
    )
    .unwrap();
    assert_eq!(info.start_us, T0 + 730_000);
    assert_eq!(info.duration, Duration::from_millis(470));
    // In the file from the keyframe at 0.5 s, which the edit list hides.
    assert_eq!(info.frames, 7);
    // Before the buffer: from its first keyframe.
    let mut early = options(0, 300_000);
    early.start_us = 0;
    let (from_first, _) = range(&snapshot, &early).unwrap();
    assert_eq!((from_first.from, from_first.end), (T0, T0 + 300_000));
}

#[test]
fn impossible_ranges_are_typed_errors_and_leave_nothing() {
    let dir = TempDir::new();
    let out = TempDir::new();
    let to = out.0.join("a.mp4");
    let cancel = AtomicBool::new(false);
    let snapshot = usual(&dir).snapshot().unwrap();
    let refused = |options: &ClipOptions| write_clip(&snapshot, options, &to, &cancel).unwrap_err();
    assert!(matches!(
        refused(&options(SECOND, SECOND)),
        ClipError::EmptyRange
    ));
    assert!(matches!(
        refused(&options(2 * SECOND, SECOND)),
        ClipError::EmptyRange
    ));
    let mut past = options(0, SECOND);
    (past.start_us, past.end_us) = (0, T0);
    assert!(matches!(refused(&past), ClipError::NoVideo));
    // No video at all.
    let other = TempDir::new();
    let recorder = recorder(&other);
    push_tone(&recorder, &Track::Mic, 0, &tone(440.0, 0.2, 5));
    let silent = recorder.snapshot().unwrap();
    assert!(matches!(
        write_clip(&silent, &options(0, SECOND), &to, &cancel),
        Err(ClipError::NoVideo)
    ));
    assert!(matches!(
        Preview::open(Arc::new(silent), &options(0, SECOND)),
        Err(ClipError::NoVideo)
    ));
    assert!(out.names().is_empty());
}

#[test]
fn cancel_and_failures_leave_nothing_behind() {
    let dir = TempDir::new();
    let out = TempDir::new();
    let snapshot = usual(&dir).snapshot().unwrap();
    let all = options(0, 2 * SECOND);
    let cancelled = write_clip(
        &snapshot,
        &all,
        &out.0.join("a.mp4"),
        &AtomicBool::new(true),
    );
    assert!(matches!(cancelled, Err(ClipError::Cancelled)));
    assert!(out.names().is_empty());
    // The rename fails: a folder is in the way. The temporary file goes.
    std::fs::create_dir_all(out.0.join("taken.mp4/inside")).unwrap();
    let failed = write(&snapshot, &all, &out.0.join("taken.mp4"));
    assert!(matches!(failed, Err(ClipError::Io(_))));
    assert_eq!(out.names(), ["taken.mp4"]);
    // A folder that isn't there.
    let failed = write(&snapshot, &all, &out.0.join("none/a.mp4"));
    assert!(matches!(failed, Err(ClipError::Io(_))));
}

#[test]
fn no_sound_means_no_sound_track() {
    let dir = TempDir::new();
    let recorder = recorder(&dir);
    push_video(&recorder, &even());
    // Sound that is over before the range.
    recorder.push_audio(1, Track::ShareSound, 48_000, 2, &tone(440.0, 0.2, 1)[0]);
    let snapshot = recorder.snapshot().unwrap();
    let file = write(&snapshot, &options(0, 2 * SECOND), &dir.0.join("a.mp4")).unwrap();
    let traks = boxes(inside(&file, &["moov"]))
        .into_iter()
        .filter(|(k, _)| *k == "trak")
        .count();
    assert_eq!(traks, 1);
    let played = play(Media::open_bytes(file).unwrap());
    assert_eq!((played.video_us.len(), played.sound.len()), (20, 0));
}

/// A recording of the picture and only the tracks `sound` names.
fn only(dir: &TempDir, sound: ClipSound) -> Snapshot {
    let recorder = recorder(dir);
    push_video(&recorder, &even());
    if sound.system {
        push_tone(&recorder, &Track::ShareSound, 0, &tone(440.0, 0.2, 100));
    }
    if sound.mic {
        push_tone(&recorder, &Track::Mic, 500_000, &tone(700.0, 0.2, 50));
    }
    if sound.others {
        push_tone(&recorder, &ana(), 1_000_000, &tone(1000.0, 0.2, 50));
    }
    recorder.snapshot().unwrap()
}

/// All eight choices: the clip and the preview of a full recording are byte for byte what a
/// recording of only the chosen tracks gives, so nothing left out is anywhere in them.
#[test]
fn every_choice_of_sound_holds_exactly_what_it_names() {
    let full_dir = TempDir::new();
    let full = Arc::new(usual(&full_dir).snapshot().unwrap());
    let mut seen = Vec::new();
    for bits in 0..8 {
        let sound = ClipSound {
            system: bits & 1 != 0,
            mic: bits & 2 != 0,
            others: bits & 4 != 0,
        };
        let dir = TempDir::new();
        let bare = Arc::new(only(&dir, sound));
        let mut chosen = options(0, 2 * SECOND);
        chosen.sound = sound;
        let whole = options(0, 2 * SECOND);

        let path = dir.0.join("chosen.mp4");
        let info = write_clip(&full, &chosen, &path, &AtomicBool::new(false)).unwrap();
        assert_eq!(info.has_sound, bits != 0, "{sound:?}");
        assert_eq!(info.has_voices, sound.mic || sound.others, "{sound:?}");
        assert_eq!(info.has_others, sound.others, "{sound:?}");
        let clip = std::fs::read(&path).unwrap();
        let want = write(&bare, &whole, &dir.0.join("bare.mp4")).unwrap();
        assert!(clip == want, "clip with {sound:?}");

        let read = |snapshot: &Arc<Snapshot>, options: &ClipOptions| {
            let mut preview = Preview::open(snapshot.clone(), options).unwrap();
            let info = preview.info();
            let mut bytes = Vec::new();
            preview.read_to_end(&mut bytes).unwrap();
            assert_eq!(bytes.len() as u64, info.bytes);
            (info, bytes)
        };
        let (shown, preview) = read(&full, &chosen);
        assert_eq!(
            (shown.has_sound, shown.has_voices, shown.has_others),
            (info.has_sound, info.has_voices, info.has_others),
            "{sound:?}"
        );
        assert!(preview == read(&bare, &whole).1, "preview with {sound:?}");
        seen.push((clip, preview));
    }
    for (i, one) in seen.iter().enumerate() {
        for other in &seen[i + 1..] {
            assert!(
                one.0 != other.0 && one.1 != other.1,
                "two choices sound alike"
            );
        }
    }
}

#[test]
fn voices_off_is_the_same_as_no_voices() {
    let dir = TempDir::new();
    let snapshot = usual(&dir).snapshot().unwrap();
    let bare_dir = TempDir::new();
    let bare = recorder(&bare_dir);
    push_video(&bare, &even());
    push_tone(&bare, &Track::ShareSound, 0, &tone(440.0, 0.2, 100));
    let bare = bare.snapshot().unwrap();

    let mut off = options(0, 2 * SECOND);
    off.sound = ClipSound::default();
    let info = write_clip(
        &snapshot,
        &off,
        &dir.0.join("off.mp4"),
        &AtomicBool::new(false),
    );
    assert!(!info.unwrap().has_voices);
    let without = write(&bare, &off, &dir.0.join("bare.mp4")).unwrap();
    assert_eq!(std::fs::read(dir.0.join("off.mp4")).unwrap(), without);
    let with = write(&snapshot, &options(0, 2 * SECOND), &dir.0.join("on.mp4")).unwrap();
    assert_ne!(with, without);
}

#[test]
fn a_volume_of_zero_leaves_a_person_out() {
    let dir = TempDir::new();
    let snapshot = usual(&dir).snapshot().unwrap();
    let mut quiet = options(0, 2 * SECOND);
    quiet.volumes.insert("ana".into(), 0.0);
    let mut left = Mixer::new(&snapshot, T0, 96_000, EVERYTHING, &quiet.volumes);
    let mut right = Mixer::new(&snapshot, T0, 96_000, EVERYTHING, &HashMap::new());
    let (mut a, mut b) = (vec![0; 192_000], vec![0; 192_000]);
    left.read(&snapshot, 0, &mut a).unwrap();
    right.read(&snapshot, 0, &mut b).unwrap();
    assert_eq!(a[..94_000], b[..94_000]);
    assert_ne!(a[100_000..], b[100_000..]);
}

fn mixed(snapshot: &Snapshot, frames: usize) -> Vec<i16> {
    let mut mixer = Mixer::new(snapshot, T0, frames as i64, EVERYTHING, &HashMap::new());
    let mut pcm = vec![0; frames * 2];
    mixer.read(snapshot, 0, &mut pcm).unwrap();
    pcm
}

/// The first and last frame that is not silence.
fn sounding(pcm: &[i16]) -> (usize, usize) {
    let first = pcm.iter().position(|&s| s != 0).unwrap() / 2;
    let last = pcm.iter().rposition(|&s| s != 0).unwrap() / 2;
    (first, last)
}

#[test]
fn tracks_start_stop_and_overlap_to_the_sample() {
    let one = tone(440.0, 0.2, 10);
    let record = |tracks: &[(Track, u64)]| {
        let dir = TempDir::new();
        let recorder = recorder(&dir);
        for (track, from) in tracks {
            push_tone(&recorder, track, *from, &one);
        }
        mixed(&recorder.snapshot().unwrap(), 48_000)
    };
    let a = record(&[(Track::ShareSound, 100_000)]);
    let b = record(&[(Track::Mic, 200_000)]);
    let both = record(&[(Track::ShareSound, 100_000), (Track::Mic, 200_000)]);
    // 100 ms in, 200 ms long, less the recording encoder's 312 samples.
    let (first, last) = sounding(&a);
    assert!((4_488..4_520).contains(&first), "{first}");
    assert_eq!(last, 4_800 - 312 + 9_600 - 1);
    assert_eq!(sounding(&b).1, last + 4_800);
    for i in 0..both.len() {
        let sum = i32::from(a[i]) + i32::from(b[i]);
        assert!((i32::from(both[i]) - sum).abs() <= 1, "at {i}");
    }
}

#[test]
fn a_track_counts_samples_until_it_drifts_past_40_ms() {
    let one = tone(440.0, 0.2, 10);
    let at = |times: &[u64]| {
        let dir = TempDir::new();
        let recorder = recorder(&dir);
        for (time, packet) in times.iter().zip(&one) {
            recorder.push_audio(T0 + time, Track::Mic, 48_000, 1, packet);
        }
        sounding(&mixed(&recorder.snapshot().unwrap(), 96_000)).1
    };
    let even: Vec<u64> = (0..10).map(|n| n * 20_000).collect();
    let mut jitter = even.clone();
    jitter[9] += 39_000;
    assert_eq!(at(&jitter), at(&even));
    let mut jump = even.clone();
    jump[9] += 500_000;
    assert_eq!(at(&jump), at(&even) + 24_000);
}

#[test]
fn five_full_tones_stay_under_minus_one_db() {
    let dir = TempDir::new();
    let recorder = recorder(&dir);
    for (n, hz) in [220.0, 330.0, 440.0, 550.0, 660.0].into_iter().enumerate() {
        let track = Track::Person(format!("p{n}"));
        push_tone(&recorder, &track, 0, &tone(hz, 1.0, 100));
    }
    let pcm = mixed(&recorder.snapshot().unwrap(), 96_000);
    let top = (CEILING * 32_767.0) as i16;
    let peak = pcm.iter().map(|s| s.unsigned_abs()).max().unwrap();
    assert!(peak <= top.unsigned_abs() && peak > 25_000, "{peak}");
}

#[test]
fn damage_costs_only_what_it_touches() {
    let dir = TempDir::new();
    let recorder = recorder(&dir);
    for (n, (key, data)) in h264().iter().enumerate() {
        // Frame 7 is garbage: it and the frames leaning on it (8, 9) go.
        let data: &[u8] = if n == 7 { &[1, 2, 3] } else { data };
        recorder.push_video(T0 + n as u64 * 100_000, 160, 90, *key, data);
    }
    let packets = tone(440.0, 0.2, 100);
    push_tone(&recorder, &Track::Mic, 0, &packets[..50]);
    recorder.push_audio(T0 + SECOND, Track::Mic, 48_000, 1, &[0xfb, 0x3f]);
    push_tone(&recorder, &Track::Mic, SECOND, &packets[50..]);
    let snapshot = recorder.snapshot().unwrap();
    let info = write_clip(
        &snapshot,
        &options(0, 2 * SECOND),
        &dir.0.join("a.mp4"),
        &AtomicBool::new(false),
    )
    .unwrap();
    assert_eq!(info.frames, 17);

    // A video file cut off in the middle of a record ends the clip's video there.
    let path = snapshot.files(&Track::Video)[0].file.clone();
    let len = std::fs::metadata(&path).unwrap().len();
    let file = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
    file.set_len(len / 2).unwrap();
    let cut = write(&snapshot, &options(0, 2 * SECOND), &dir.0.join("b.mp4")).unwrap();
    let played = play(Media::open_bytes(cut).unwrap());
    assert!((1..17).contains(&played.video_us.len()));
    let mut preview = Preview::open(Arc::new(snapshot), &options(0, 2 * SECOND)).unwrap();
    preview.read_to_end(&mut Vec::new()).unwrap();
}

#[test]
fn a_new_size_is_a_new_part_and_only_it_is_clipped() {
    let dir = TempDir::new();
    let recorder = recorder(&dir);
    let frames = h264();
    recorder.push_video(T0, 320, 180, true, &frames[0].1);
    recorder.push_video(T0 + SECOND, 160, 90, true, &frames[0].1);
    let snapshot = recorder.snapshot().unwrap();
    let (got, _) = range(&snapshot, &options(0, 2 * SECOND)).unwrap();
    assert_eq!((got.start, got.width, got.height), (T0 + SECOND, 160, 90));
}

#[test]
fn a_preview_is_the_same_bytes_wherever_you_read() {
    let dir = TempDir::new();
    let recorder = usual(&dir);
    // Past one mixer block.
    push_video(&recorder, &[4_900_000]);
    push_tone(&recorder, &Track::Mic, 3_900_000, &tone(500.0, 0.3, 30));
    let snapshot = Arc::new(recorder.snapshot().unwrap());
    let mut preview = Preview::open(snapshot.clone(), &options(0, 5 * SECOND)).unwrap();
    let mut whole = Vec::new();
    preview.read_to_end(&mut whole).unwrap();
    assert_eq!(whole.len() as u64, preview.info().bytes);
    let mut preview = Preview::open(snapshot, &options(0, 5 * SECOND)).unwrap();
    let mut state = 0x2545_f491_4f6c_dd1du64;
    let mut buf = vec![0; 9000];
    for _ in 0..300 {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        let at = state % (whole.len() as u64 + 50);
        let len = (state >> 40) as usize % buf.len();
        preview.seek(SeekFrom::Start(at)).unwrap();
        let n = preview.read(&mut buf[..len]).unwrap();
        let from = (at as usize).min(whole.len());
        assert_eq!(n, len.min(whole.len() - from), "at {at}");
        assert!(buf[..n] == whole[from..from + n], "at {at} for {len}");
    }
    assert_eq!(
        preview.seek(SeekFrom::End(-1)).unwrap(),
        whole.len() as u64 - 1
    );
    assert!(preview.seek(SeekFrom::Current(-(1 << 40))).is_err());
}

#[test]
fn the_player_plays_a_preview_with_the_clips_sound() {
    let dir = TempDir::new();
    let snapshot = Arc::new(usual(&dir).snapshot().unwrap());
    let preview = Preview::open(snapshot.clone(), &options(0, 2 * SECOND)).unwrap();
    let info = preview.info();
    assert!(info.has_sound && info.has_voices);
    let played = play(Media::open(preview).unwrap());
    assert_eq!(played.duration, Duration::from_secs(2));
    assert_eq!(
        played.video_us,
        (0..20).map(|n| n * 100_000).collect::<Vec<_>>()
    );
    let want: Vec<f32> = mixed(&snapshot, 96_000)
        .into_iter()
        .map(|s| f32::from(s) / 32_768.0)
        .collect();
    assert_eq!(played.sound.len(), want.len());
    assert!(
        played
            .sound
            .iter()
            .zip(&want)
            .all(|(a, b)| (a - b).abs() < 1e-4)
    );
    // And it seeks: to the keyframe at or before.
    let preview = Preview::open(snapshot, &options(0, 2 * SECOND)).unwrap();
    let mut media = Media::open(preview).unwrap();
    media.enable(0).unwrap();
    media.seek(Duration::from_millis(1_250)).unwrap();
    let Some(Frame::Video(frame)) = media.next_frame().unwrap() else {
        panic!("no frame after a seek");
    };
    assert_eq!(frame.pts_us, Some(1_000_000));
}

#[test]
fn forgetting_a_person_silences_them_in_an_open_preview() {
    let dir = TempDir::new();
    let recorder = usual(&dir);
    let snapshot = Arc::new(recorder.snapshot().unwrap());
    let mut mixer = Mixer::new(&snapshot, T0, 96_000, EVERYTHING, &HashMap::new());
    let mut before = vec![0; 192_000];
    mixer.read(&snapshot, 0, &mut before).unwrap();
    assert!(mixer.all_present(&snapshot));
    recorder.forget("ana");
    assert!(!mixer.all_present(&snapshot));
    let mut after = vec![0; 192_000];
    mixer.read(&snapshot, 0, &mut after).unwrap();
    assert_ne!(before[100_000..], after[100_000..]);
    let without = Mixer::new(&snapshot, T0, 96_000, EVERYTHING, &HashMap::new()).has_voices();
    assert!(without, "the mic is still there");
    assert_eq!(after, mixed(&snapshot, 96_000));
}

#[test]
fn a_voice_left_out_does_not_show_in_the_length() {
    let make = |voices: bool, voice_after: bool, volume: f32| {
        let dir = TempDir::new();
        let recorder = recorder(&dir);
        push_video(&recorder, &even());
        push_tone(&recorder, &Track::ShareSound, 0, &tone(440.0, 0.2, 100));
        if voice_after {
            // Talking goes on two seconds after the picture ended.
            push_tone(&recorder, &ana(), SECOND, &tone(700.0, 0.2, 200));
        }
        let mut options = options(0, 10 * SECOND);
        options.sound = ClipSound {
            mic: voices,
            others: voices,
            ..ClipSound::default()
        };
        options.volumes.insert("ana".into(), volume);
        let snapshot = recorder.snapshot().unwrap();
        write(&snapshot, &options, &dir.0.join("a.mp4")).unwrap()
    };
    let without = make(false, false, 1.0);
    assert!(make(false, true, 1.0) == without, "voices off");
    assert!(make(true, true, 0.0) == without, "volume 0");
    assert!(make(true, true, 1.0).len() > without.len());
}

#[test]
fn a_start_after_the_data_is_an_empty_range() {
    let dir = TempDir::new();
    let out = TempDir::new();
    let snapshot = usual(&dir).snapshot().unwrap();
    let got = write_clip(
        &snapshot,
        &options(60 * SECOND, 70 * SECOND),
        &out.0.join("a.mp4"),
        &AtomicBool::new(false),
    );
    assert!(matches!(got, Err(ClipError::EmptyRange)), "{got:?}");
    assert!(out.names().is_empty());
}

#[test]
fn a_start_keyframe_without_parameter_sets_falls_back_to_the_one_before() {
    let dir = TempDir::new();
    let recorder = recorder(&dir);
    for (n, (key, data)) in h264().iter().enumerate() {
        let data = if n == 5 {
            // Only the slice.
            let slice = annexb::nals(data).last().unwrap();
            [&[0, 0, 0, 1][..], slice].concat()
        } else {
            data.clone()
        };
        recorder.push_video(T0 + n as u64 * 100_000, 160, 90, *key, &data);
    }
    let snapshot = recorder.snapshot().unwrap();
    let (got, _) = range(&snapshot, &options(700_000, 2 * SECOND)).unwrap();
    assert_eq!(got.start, T0);
}

#[test]
fn a_keyframe_stamped_before_the_recording_is_not_a_start() {
    let dir = TempDir::new();
    let snapshot = usual(&dir).snapshot().unwrap();
    let path = snapshot.files(&Track::Video)[0].file.clone();
    let mut bytes = std::fs::read(&path).unwrap();
    // The last keyframe's time, damaged to 1 us.
    let time = (T0 + 1_500_000).to_le_bytes();
    let at = bytes.windows(8).position(|w| w == time).unwrap();
    bytes[at..at + 8].copy_from_slice(&1u64.to_le_bytes());
    std::fs::write(&path, bytes).unwrap();
    let (got, _) = range(&snapshot, &options(700_000, 2 * SECOND)).unwrap();
    assert_eq!(got.start, T0 + 500_000);
}

#[test]
fn a_packet_stamped_before_the_recording_moves_nothing() {
    let dir = TempDir::new();
    let recorder = recorder(&dir);
    push_tone(&recorder, &Track::Mic, 0, &tone(440.0, 0.2, 100));
    let snapshot = recorder.snapshot().unwrap();
    let path = snapshot.files(&Track::Mic)[0].file.clone();
    let mut bytes = std::fs::read(&path).unwrap();
    let time = (T0 + 600_000).to_le_bytes();
    let at = bytes.windows(8).position(|w| w == time).unwrap();
    bytes[at..at + 8].copy_from_slice(&1u64.to_le_bytes());
    std::fs::write(&path, bytes).unwrap();
    let (first, _) = sounding(&mixed(&snapshot, 96_000));
    assert!(first < 100, "{first}");
}

#[test]
fn new_parameter_sets_at_the_same_size_start_a_new_part() {
    let dir = TempDir::new();
    let recorder = recorder(&dir);
    push_video(&recorder, &even());
    // Another encoder's SPS: the same stream at another level.
    for (n, (key, data)) in h264().iter().enumerate() {
        let mut data = data.clone();
        if *key {
            let at = data
                .windows(5)
                .position(|w| w == [0, 0, 0, 1, 0x67])
                .unwrap();
            data[at + 7] = 0x1f;
        }
        let time = T0 + 2 * SECOND + n as u64 * 100_000;
        recorder.push_video(time, 160, 90, *key, &data);
    }
    let snapshot = recorder.snapshot().unwrap();
    let (got, config) = range(&snapshot, &options(0, 4 * SECOND)).unwrap();
    assert_eq!((got.start, config[3]), (T0 + 2 * SECOND, 0x1f));
    let info = write_clip(
        &snapshot,
        &options(0, 4 * SECOND),
        &dir.0.join("a.mp4"),
        &AtomicBool::new(false),
    )
    .unwrap();
    assert_eq!(info.frames, 20);
}

/// What is at the destination stays when the write stops at the last moment.
#[test]
fn a_person_forgotten_or_a_cancel_during_a_write_stops_it() {
    let dir = TempDir::new();
    let out = TempDir::new();
    let to = out.0.join("a.mp4");
    std::fs::write(&to, b"old").unwrap();
    let recorder = usual(&dir);
    let snapshot = recorder.snapshot().unwrap();
    let all = options(0, 2 * SECOND);
    let cancel = AtomicBool::new(false);
    let got = write_clip_hooked(&snapshot, &all, &to, &cancel, || {
        cancel.store(true, Ordering::Relaxed)
    });
    assert!(matches!(got, Err(ClipError::Cancelled)), "{got:?}");
    cancel.store(false, Ordering::Relaxed);
    let got = write_clip_hooked(&snapshot, &all, &to, &cancel, || recorder.forget("ana"));
    assert!(matches!(got, Err(ClipError::Forgotten)), "{got:?}");
    assert_eq!(std::fs::read(&to).unwrap(), b"old");
    assert_eq!(out.names(), ["a.mp4"]);
}

#[test]
fn an_open_preview_stops_giving_out_a_forgotten_voice() {
    let dir = TempDir::new();
    let recorder = usual(&dir);
    let snapshot = Arc::new(recorder.snapshot().unwrap());
    let mut preview = Preview::open(snapshot.clone(), &options(0, 2 * SECOND)).unwrap();
    let mut before = Vec::new();
    preview.read_to_end(&mut before).unwrap();
    recorder.forget("ana");
    preview.rewind().unwrap();
    let mut after = Vec::new();
    preview.read_to_end(&mut after).unwrap();
    assert!(before != after);
    let mut fresh = Preview::open(snapshot, &options(0, 2 * SECOND)).unwrap();
    let mut without = Vec::new();
    fresh.read_to_end(&mut without).unwrap();
    assert!(after == without);
}

#[test]
fn a_preview_read_that_fails_halfway_gives_what_it_read() {
    let dir = TempDir::new();
    let snapshot = Arc::new(usual(&dir).snapshot().unwrap());
    let mut preview = Preview::open(snapshot.clone(), &options(0, 2 * SECOND)).unwrap();
    let path = snapshot.files(&Track::Video)[0].file.clone();
    let file = std::fs::OpenOptions::new().write(true).open(path).unwrap();
    file.set_len(30).unwrap();
    let mut buf = vec![0; 1 << 20];
    let read = preview.read(&mut buf).unwrap();
    assert!(read > 0);
    assert_eq!(preview.stream_position().unwrap(), read as u64);
    assert!(preview.read(&mut buf).is_err());
}

#[test]
fn one_late_burst_of_packets_keeps_the_sound_whole() {
    let packets = tone(440.0, 0.3, 100);
    let make = |late: bool| {
        let dir = TempDir::new();
        let recorder = recorder(&dir);
        for (n, packet) in packets.iter().enumerate() {
            // A stall: packets 50 to 53 are stamped together with 54.
            let n_at = if late && (50..54).contains(&n) { 54 } else { n };
            let time = T0 + n_at as u64 * 20_000;
            recorder.push_audio(time, Track::Mic, 48_000, 2, packet);
        }
        mixed(&recorder.snapshot().unwrap(), 96_000)
    };
    assert!(make(false) == make(true));
}

#[test]
fn old_temporary_files_are_swept_and_nothing_else() {
    let dir = TempDir::new();
    let old = std::time::SystemTime::now() - Duration::from_secs(3600);
    let make = |name: &str, aged: bool| {
        let file = std::fs::File::create(dir.0.join(name)).unwrap();
        if aged {
            file.set_modified(old).unwrap();
        }
    };
    make(".replay-0123456789abcdef.part", true);
    make(".replay-fedcba9876543210.part", false);
    make(".replay-notes.part", true);
    make("replay-0123456789abcdef.mp4", true);
    sweep_clips(&dir.0).unwrap();
    let mut left = dir.names();
    left.sort();
    assert_eq!(
        left,
        [
            ".replay-fedcba9876543210.part",
            ".replay-notes.part",
            "replay-0123456789abcdef.mp4"
        ]
    );
    sweep_clips(&dir.0.join("none")).unwrap();
}

/// The name the sweep knows is the one a write uses, and only the user can read it.
#[cfg(unix)]
#[test]
fn a_written_clip_is_the_users_alone() {
    use std::os::unix::fs::PermissionsExt;
    let dir = TempDir::new();
    let out = TempDir::new();
    let snapshot = usual(&dir).snapshot().unwrap();
    let to = out.0.join("a.mp4");
    let cancel = AtomicBool::new(false);
    let all = options(0, 2 * SECOND);
    write_clip_hooked(&snapshot, &all, &to, &cancel, || {
        let names = out.names();
        assert_eq!(names.len(), 1);
        let path = out.0.join(&names[0]);
        let file = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
        file.set_modified(std::time::UNIX_EPOCH).unwrap();
        let mode = file.metadata().unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        sweep_clips(&out.0).unwrap();
        assert!(!path.exists(), "the sweep did not know {names:?}");
        std::fs::write(&path, b"back").unwrap();
    })
    .unwrap();
}

#[test]
fn debug_output_of_a_snapshot_names_no_path_or_person() {
    let dir = TempDir::new();
    let snapshot = usual(&dir).snapshot().unwrap();
    let text = format!("{:?}", snapshot.tracks());
    assert!(text.contains("Person(..)"), "{text}");
    for secret in ["ana", "replay-clip", ".rec", "buffer"] {
        assert!(!text.contains(secret), "{secret} in {text}");
    }
}

/// Damaged recordings: no panic, no hang, nothing left behind, never a start before the data.
#[test]
fn random_damage_is_survived() {
    let mut x = 0x9e37_79b9_7f4a_7c15u64;
    let mut random = move || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x as usize
    };
    for round in 0..40 {
        let dir = TempDir::new();
        let out = TempDir::new();
        let snapshot = Arc::new(usual(&dir).snapshot().unwrap());
        for file in snapshot.tracks().into_iter().flat_map(|t| t.files) {
            let mut bytes = std::fs::read(&file.file).unwrap();
            match round % 3 {
                0 => bytes.truncate(random() % (bytes.len() + 1)),
                1 => {
                    for _ in 0..3 {
                        let at = random() % bytes.len();
                        bytes[at] ^= 1 << (random() % 8);
                    }
                }
                _ => {
                    let at = random() % bytes.len();
                    bytes[at..].fill_with(|| random() as u8);
                }
            }
            std::fs::write(&file.file, bytes).unwrap();
        }
        let options = options(700_000, 2 * SECOND);
        let cancel = AtomicBool::new(false);
        match write_clip(&snapshot, &options, &out.0.join("a.mp4"), &cancel) {
            Ok(info) => assert!(info.start_us >= T0, "round {round}"),
            Err(_) => assert!(out.names().is_empty(), "round {round}"),
        }
        if let Ok(mut preview) = Preview::open(snapshot, &options) {
            let _ = preview.read_to_end(&mut Vec::new());
        }
    }
}

#[test]
fn debug_output_names_nobody() {
    let mut options = options(0, SECOND);
    options.volumes.insert("secret-person".into(), 1.0);
    assert!(!format!("{options:?}").contains("secret"));
    let error = ClipError::Io(std::fs::File::open("/nowhere/secret").unwrap_err());
    assert!(!format!("{error:?} {error}").contains("secret"));
}

#[test]
fn offsets_past_4_gb_use_64_bit_tables() {
    use crate::mp4::{self, Chunk, Format, Sizes, Track};
    let head = |media: u64| {
        let track = Track {
            format: Format::Pcm,
            timescale: 48_000,
            durations: vec![(2, 1)],
            sizes: Sizes::Fixed { size: 4, count: 2 },
            keys: Vec::new(),
            chunks: vec![
                Chunk {
                    offset: 0,
                    samples: 1,
                },
                Chunk {
                    offset: media - 4,
                    samples: 1,
                },
            ],
            start: 0,
        };
        mp4::head(&[track], media, 1)
    };
    for (media, table) in [(1000u64, "stco"), (5_000_000_000, "co64")] {
        let head = head(media);
        let moov_len = u32::from_be_bytes(head[32..36].try_into().unwrap()) as usize;
        let stbl = inside(
            &head[32..32 + moov_len],
            &["moov", "trak", "mdia", "minf", "stbl"],
        );
        let offsets = inside(stbl, &[table]);
        let last = if table == "co64" {
            u64::from_be_bytes(offsets[16..24].try_into().unwrap())
        } else {
            u64::from(u32::from_be_bytes(offsets[12..16].try_into().unwrap()))
        };
        assert_eq!(last, head.len() as u64 + media - 4);
    }
}

#[test]
fn ten_minutes_without_holding_the_video() {
    let dir = TempDir::new();
    let recorder = recorder(&dir);
    // 5 frames a second of 40 KB: 120 MB.
    let key = h264()[0].1.clone();
    let mut delta = vec![0, 0, 0, 1, 0x41];
    delta.resize(40_000, 0x55);
    let packets = tone(440.0, 0.2, 50);
    // In time order, so the files roll as they would.
    for n in 0..3_000u64 {
        let keyframe = n % 20 == 0;
        let data = if keyframe { &key } else { &delta };
        recorder.push_video(T0 + n * 200_000, 160, 90, keyframe, data);
        if n % 5 == 0 {
            push_tone(&recorder, &Track::ShareSound, n * 200_000, &packets[..5]);
        }
    }
    let snapshot = Arc::new(recorder.snapshot().unwrap());
    let all = options(0, 600 * SECOND);
    let start = LIVE.get();
    PEAK.set(start);
    let info = write_clip(
        &snapshot,
        &all,
        &dir.0.join("a.mp4"),
        &AtomicBool::new(false),
    )
    .unwrap();
    assert_eq!(info.frames, 3_000);
    assert_eq!(info.duration.as_secs(), 599);
    assert!(info.bytes > 100_000_000);
    let held = PEAK.get() - start;
    // The sound (12 MB at 160 kbit/s) and the index, not the 120 MB of video.
    assert!(held < 32_000_000, "{held}");
    PEAK.set(LIVE.get());
    let start = LIVE.get();
    let mut preview = Preview::open(snapshot, &all).unwrap();
    preview
        .seek(SeekFrom::Start(preview.info().bytes / 2))
        .unwrap();
    preview.read_exact(&mut [0; 65_536]).unwrap();
    let held = PEAK.get() - start;
    assert!(held < 16_000_000, "{held}");
}

/// Not a test: writes the file the playback check in other players uses.
#[test]
#[ignore = "set REPLAY_SAMPLE_OUT to a path"]
fn write_a_sample() {
    let Some(to) = std::env::var_os("REPLAY_SAMPLE_OUT") else {
        return;
    };
    let dir = TempDir::new();
    let snapshot = usual(&dir).snapshot().unwrap();
    write(&snapshot, &options(0, 2 * SECOND), Path::new(&to)).unwrap();
}

/// A picture a second (the records' own clock: nothing waits) up to and with `to`.
fn record_seconds(recorder: &Recorder, from: u64, to: u64) {
    let (key, data) = h264().remove(0);
    for second in from..=to {
        recorder.push_video(T0 + second * SECOND, 640, 360, key, &data);
    }
    drop(recorder.snapshot());
}

fn kept_seconds(recorder: &Recorder) -> u64 {
    drop(recorder.snapshot());
    let (first, last) = recorder.video_span().expect("a recording");
    (last - first) / SECOND
}

fn keeping(dir: &TempDir, minutes: u64) -> Recorder {
    let limits = Limits {
        keep: Duration::from_secs(minutes * 60),
        min_free_to_start: 0,
        min_free_after: 0,
        ..Limits::default()
    };
    Recorder::open(&dir.0, limits).unwrap()
}

#[test]
fn each_length_keeps_that_much_and_one_file_more() {
    for minutes in [5, 10, 15, 20] {
        let dir = TempDir::new();
        let recorder = keeping(&dir, minutes);
        record_seconds(&recorder, 0, minutes * 60 + 300);
        let kept = kept_seconds(&recorder);
        assert!(
            (minutes * 60..=minutes * 60 + 30).contains(&kept),
            "{minutes} min kept {kept} s"
        );
    }
}

#[test]
fn a_length_changed_mid_recording_keeps_more_or_lets_the_oldest_go() {
    let dir = TempDir::new();
    let recorder = keeping(&dir, 5);
    record_seconds(&recorder, 0, 600);
    assert!((300..=330).contains(&kept_seconds(&recorder)));

    // Longer: nothing that went comes back, and more is kept from here on.
    recorder.set_keep(Duration::from_secs(20 * 60), 5_000_000_000);
    record_seconds(&recorder, 601, 1800);
    let kept = kept_seconds(&recorder);
    assert!((1200..=1230).contains(&kept), "{kept}");

    // Shorter, while the files are held: the holder keeps them.
    let held = recorder.snapshot().expect("files");
    let held_files = held.files(&Track::Video).len();
    recorder.set_keep(Duration::from_secs(5 * 60), 2_500_000_000);
    record_seconds(&recorder, 1801, 1802);
    assert!((300..=330).contains(&kept_seconds(&recorder)));
    assert_eq!(held.files(&Track::Video).len(), held_files);
    for (path, ..) in held.held_files(&Track::Video) {
        assert!(path.exists(), "a held file went");
    }
}

/// The free space a test says the disk has.
struct SaidFree(Arc<AtomicU64>);

impl crate::DiskSpace for SaidFree {
    fn free_bytes(&self, _: &Path) -> std::io::Result<u64> {
        Ok(self.0.load(Ordering::SeqCst))
    }
}

#[test]
fn a_shorter_length_frees_the_disk_after_recording_stopped_for_space() {
    let dir = TempDir::new();
    let free = Arc::new(AtomicU64::new(u64::MAX));
    let limits = Limits {
        keep: Duration::from_secs(20 * 60),
        min_free_to_start: 0,
        min_free_after: 1_000,
        free_check_interval: Duration::ZERO,
        ..Limits::default()
    };
    let recorder = Recorder::open_with(
        &dir.0,
        limits,
        Arc::new(crate::SystemClock),
        Arc::new(SaidFree(free.clone())),
    )
    .unwrap();
    record_seconds(&recorder, 0, 1200);
    free.store(0, Ordering::SeqCst);
    record_seconds(&recorder, 1201, 1202);
    assert_eq!(
        recorder.state(),
        RecorderState::Stopped(StopReason::LowSpace)
    );
    assert!(kept_seconds(&recorder) > 1100);

    recorder.set_keep(Duration::from_secs(5 * 60), 2_500_000_000);
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while kept_seconds(&recorder) > 330 {
        assert!(std::time::Instant::now() < deadline, "the old files stay");
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(kept_seconds(&recorder) >= 270);
}
