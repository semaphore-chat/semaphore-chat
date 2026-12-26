//! A range of a snapshot as an MP4 file: the H.264 frames copied, the sound mixed and encoded
//! to Opus, `moov` in front so playback starts at once.

use crate::annexb;
use crate::format::{CodecParams, FileReader, Record, Track};
use crate::mix::{self, Mixer};
use crate::mp4::{self, Chunk, Format, Sizes, VIDEO_SCALE};
use crate::opus::{CHANNELS, Encoder, PACKET_FRAMES, RATE};
use crate::store::Snapshot;
use std::collections::HashMap;
use std::fmt;
use std::fs::{File, OpenOptions};
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// The clip's sound.
const BITRATE: i32 = 160_000;
/// Video and sound are interleaved in pieces this long, in microseconds.
const INTERLEAVE: u64 = 500_000;
/// Far above what a buffer keeps; a longer range is a damaged one.
const MAX_MICROS: u64 = 60 * 60 * 1_000_000;
const MAX_FRAMES: usize = 1_000_000;
/// How long the picture at the very end of the data stays.
const LAST_PICTURE: u64 = 33_333;

/// Why a clip or preview could not be made. Nothing here names a path or a person.
#[derive(Debug, thiserror::Error)]
pub enum ClipError {
    #[error("the range is empty")]
    EmptyRange,
    #[error("there is no video to start from in the range")]
    NoVideo,
    #[error("the range is too long")]
    TooLong,
    #[error("cancelled")]
    Cancelled,
    #[error("someone in the clip was removed from the buffer while it was written")]
    Forgotten,
    #[error("the recording is damaged")]
    Damaged,
    #[error("the sound could not be decoded or encoded")]
    Codec,
    #[error("I/O error: {0}")]
    Io(#[from] io::Error),
}

/// The three kinds of sound a recording keeps apart, each in or out on its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClipSound {
    /// The share's own sound.
    pub system: bool,
    /// The user's microphone.
    pub mic: bool,
    /// Other people.
    pub others: bool,
}

/// The share's sound and nobody's voice.
impl Default for ClipSound {
    fn default() -> Self {
        Self {
            system: true,
            mic: false,
            others: false,
        }
    }
}

/// What to put in a clip. Times are on the records' clock, in microseconds.
#[derive(Clone, Default)]
pub struct ClipOptions {
    /// Where the clip starts playing. The file holds the video from the keyframe at or before
    /// this (up to 4 s earlier, more if the picture stood still), and an edit list hides what
    /// comes before: that picture is still in the file. The sound of that stretch is silence.
    pub start_us: u64,
    pub end_us: u64,
    /// Whose sound goes in. What is left out is nowhere in the file.
    pub sound: ClipSound,
    /// Volume per person (1 is as recorded, 0 leaves them out); missing people are at 1.
    pub volumes: HashMap<String, f32>,
}

impl fmt::Debug for ClipOptions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ClipOptions")
            .field("start_us", &self.start_us)
            .field("end_us", &self.end_us)
            .field("sound", &self.sound)
            .field("volumes", &self.volumes.len())
            .finish()
    }
}

/// What a clip or preview holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClipInfo {
    /// Where it starts playing, on the records' clock.
    pub start_us: u64,
    pub duration: Duration,
    pub width: u32,
    pub height: u32,
    pub frames: u32,
    pub has_sound: bool,
    /// The microphone or another person is in the sound.
    pub has_voices: bool,
    /// Another person is in the sound.
    pub has_others: bool,
    /// The size of the file.
    pub bytes: u64,
}

/// The range and the keyframe it is decoded from.
pub(crate) struct Range {
    /// The first frame's time: a keyframe.
    pub start: u64,
    /// The frame on screen at `from`; in the file it is stamped `from`, so that playback
    /// begins with it.
    shown: u64,
    /// Time zero of the file's tracks: the keyframe, or `from` when the keyframe is the frame
    /// on screen there and nothing is to be hidden.
    pub base: u64,
    /// Where playback starts.
    pub from: u64,
    pub end: u64,
    pub width: u16,
    pub height: u16,
}

impl Range {
    /// How long it plays.
    pub(crate) fn micros(&self) -> u64 {
        self.end - self.from
    }

    pub(crate) fn duration_ms(&self) -> u32 {
        (self.micros().div_ceil(1_000)).min(u64::from(u32::MAX)) as u32
    }

    /// What the edit list skips, in ticks of `scale` a second.
    pub(crate) fn hidden(&self, scale: u32) -> u64 {
        (self.from - self.base) * u64::from(scale) / 1_000_000
    }

    pub(crate) fn video_ticks(&self, time: u64) -> u64 {
        let time = if time == self.shown { self.from } else { time };
        time.saturating_sub(self.base) * u64::from(VIDEO_SCALE) / 1_000_000
    }
}

fn video_size(snapshot: &Snapshot) -> Option<(u16, u16)> {
    let files = snapshot.held_files(&Track::Video);
    files
        .iter()
        .find_map(|(path, ..)| match FileReader::header(path).ok()?.params {
            CodecParams::Video { width, height } => {
                Some((u16::try_from(width).ok()?, u16::try_from(height).ok()?))
            }
            CodecParams::Audio { .. } => None,
        })
}

/// Choose where the clip starts and ends. Returns the range and the first keyframe's `avcC`.
pub(crate) fn range(
    snapshot: &Snapshot,
    options: &ClipOptions,
) -> Result<(Range, Vec<u8>), ClipError> {
    if options.end_us <= options.start_us {
        return Err(ClipError::EmptyRange);
    }
    let newest = snapshot
        .tracks()
        .iter()
        // Only what is in the clip: a voice left out must not show in its length.
        .filter(|t| {
            t.track == Track::Video
                || mix::gain(&t.track, options.sound, &options.volumes).is_some()
        })
        .flat_map(|t| &t.files)
        .map(|f| f.last)
        .max()
        .ok_or(ClipError::NoVideo)?;
    let end = options.end_us.min(newest.saturating_add(LAST_PICTURE));
    if end <= options.start_us {
        return Err(ClipError::EmptyRange);
    }
    let (width, height) = video_size(snapshot).ok_or(ClipError::NoVideo)?;
    let (start, config) =
        first_keyframe(snapshot, options.start_us, end).ok_or(ClipError::NoVideo)?;
    if end - start > MAX_MICROS {
        return Err(ClipError::TooLong);
    }
    let from = options.start_us.max(start);
    let mut range = Range {
        start,
        shown: start,
        base: start,
        from,
        end,
        width,
        height,
    };
    range.shown = frames(snapshot, &range)
        .map(|record| record.time)
        .take_while(|&time| time <= from)
        .last()
        .unwrap_or(start);
    if range.shown == start {
        range.base = from;
    }
    Ok((range, config))
}

/// The keyframe a range from `from` begins with, and its `avcC`: the one at or before `from`.
/// One without its parameter sets can't begin a file; then the last good one before it does,
/// else the next good one.
fn first_keyframe(snapshot: &Snapshot, from: u64, end: u64) -> Option<(u64, Vec<u8>)> {
    let keyframes = |from| {
        snapshot
            .records(&Track::Video, from)
            .take_while(|record| record.time < end)
            .filter(|record| record.keyframe)
    };
    let usable = |record: Record| Some((record.time, annexb::decoder_config(&record.data)?));
    keyframes(from)
        .next()
        .and_then(usable)
        .or_else(|| {
            keyframes(0)
                .take_while(|record| record.time <= from)
                .filter_map(usable)
                .last()
        })
        .or_else(|| keyframes(from).find_map(usable))
}

/// The video records of a range. A frame with nothing in it drops the frames that lean on it,
/// up to the next keyframe.
fn frames<'a>(snapshot: &'a Snapshot, range: &'a Range) -> impl Iterator<Item = Record> + 'a {
    let mut broken = false;
    snapshot
        .records(&Track::Video, range.start)
        .skip_while(|record| !(record.keyframe && record.time == range.start))
        .take_while(|record| record.time < range.end)
        .filter(move |record| {
            if annexb::nals(&record.data).next().is_none() {
                broken = true;
                return false;
            }
            broken &= !record.keyframe;
            !broken
        })
}

/// Strictly increasing sample times to run-length durations, the last one reaching `end`.
pub(crate) fn durations(times: &[u64], end: u64) -> Vec<(u32, u32)> {
    let mut runs = Vec::new();
    for (i, &time) in times.iter().enumerate() {
        let next = times.get(i + 1).copied().unwrap_or(end.max(time + 1));
        mp4::add_duration(&mut runs, u32::try_from(next - time).unwrap_or(u32::MAX));
    }
    runs
}

struct FrameMeta {
    ticks: u64,
    size: u32,
    key: bool,
}

const TEMP_PREFIX: &str = ".replay-";
const TEMP_SUFFIX: &str = ".part";
/// A temporary file untouched this long is nobody's: a write touches it all the way through.
const TEMP_AGE: Duration = Duration::from_secs(10 * 60);

fn is_temp_name(name: &str) -> bool {
    name.strip_prefix(TEMP_PREFIX)
        .and_then(|rest| rest.strip_suffix(TEMP_SUFFIX))
        .is_some_and(|random| {
            random.len() == 16
                && random
                    .bytes()
                    .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        })
}

/// Delete the temporary files that a killed app (or a power cut) left in `folder`, once they are
/// ten minutes old. They can hold voices: call this at start with every folder clips are written
/// to. Only files named as [`write_clip`] names them are touched; a missing folder is fine.
pub fn sweep_clips(folder: &Path) -> io::Result<()> {
    let entries = match std::fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    for entry in entries.flatten() {
        let ours = entry.file_name().to_str().is_some_and(is_temp_name)
            && entry.file_type().is_ok_and(|t| t.is_file());
        let old = entry
            .metadata()
            .and_then(|m| m.modified())
            .is_ok_and(|time| time.elapsed().is_ok_and(|age| age >= TEMP_AGE));
        if ours && old {
            let _ = std::fs::remove_file(entry.path());
        }
    }
    Ok(())
}

/// The temporary file, removed unless it was renamed into place.
struct Temp {
    path: PathBuf,
    keep: bool,
}

impl Temp {
    fn create(dest: &Path) -> io::Result<(Self, File)> {
        let mut random = [0u8; 8];
        getrandom::fill(&mut random).map_err(|e| io::Error::other(e.to_string()))?;
        let name = format!(
            "{TEMP_PREFIX}{:016x}{TEMP_SUFFIX}",
            u64::from_le_bytes(random)
        );
        let path = dest.with_file_name(name);
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        // It can hold voices, so it and the clip it becomes are the user's alone.
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let file = options.open(&path)?;
        Ok((Self { path, keep: false }, file))
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        if !self.keep {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

fn check(cancel: &AtomicBool) -> Result<(), ClipError> {
    if cancel.load(Ordering::Relaxed) {
        return Err(ClipError::Cancelled);
    }
    Ok(())
}

/// Write the range to `dest`, replacing what is there. It is written under a temporary name in
/// the same folder and renamed when whole; on an error or `cancel` nothing is left.
///
/// The video is read from disk twice and never held; the encoded sound (about 1.2 MB a minute)
/// is held until it is written.
pub fn write_clip(
    snapshot: &Snapshot,
    options: &ClipOptions,
    dest: &Path,
    cancel: &AtomicBool,
) -> Result<ClipInfo, ClipError> {
    write_clip_hooked(snapshot, options, dest, cancel, || {})
}

/// `written` lets tests act once the file is whole, before it gets its name.
pub(crate) fn write_clip_hooked(
    snapshot: &Snapshot,
    options: &ClipOptions,
    dest: &Path,
    cancel: &AtomicBool,
    written: impl FnOnce(),
) -> Result<ClipInfo, ClipError> {
    check(cancel)?;
    let (range, config) = range(snapshot, options)?;

    // First pass: the sizes and times, for the index in front.
    let mut video: Vec<FrameMeta> = Vec::new();
    for record in frames(snapshot, &range) {
        check(cancel)?;
        if video.len() >= MAX_FRAMES {
            return Err(ClipError::TooLong);
        }
        let ticks = range.video_ticks(record.time);
        video.push(FrameMeta {
            ticks: video.last().map_or(ticks, |last| ticks.max(last.ticks + 1)),
            size: annexb::sample_len(&record.data) as u32,
            key: record.keyframe,
        });
    }
    if video.is_empty() {
        return Err(ClipError::NoVideo);
    }

    // The sound starts where the video does, so that a player which ignores edit lists is early
    // but in step. What comes before the chosen start is silence: only the chosen part of the
    // sound is in the file.
    let sound_frames = (range.end - range.base) * u64::from(RATE) / 1_000_000;
    let hidden = range.hidden(RATE);
    let chosen = sound_frames.saturating_sub(hidden);
    let mut mixer = Mixer::new(
        snapshot,
        range.from,
        chosen as i64,
        options.sound,
        &options.volumes,
    );
    let mut sound: Vec<Vec<u8>> = Vec::new();
    let mut preskip = 0;
    if mixer.has_sound() {
        let mut encoder = Encoder::new(BITRATE).ok_or(ClipError::Codec)?;
        preskip = encoder.lookahead();
        // The encoder's delay pushes the end out, so that much more is encoded.
        let packets = (sound_frames + u64::from(preskip)).div_ceil(PACKET_FRAMES as u64);
        let mut pcm = vec![0i16; PACKET_FRAMES * CHANNELS];
        for n in 0..packets {
            check(cancel)?;
            let first = n * PACKET_FRAMES as u64;
            mixer.read(snapshot, first as i64 - hidden as i64, &mut pcm)?;
            // The encoder is never given sound from outside the chosen part.
            let before = hidden.saturating_sub(first) as usize;
            pcm[..before.min(PACKET_FRAMES) * CHANNELS].fill(0);
            let past = sound_frames.saturating_sub(first) as usize;
            pcm[past.min(PACKET_FRAMES) * CHANNELS..].fill(0);
            sound.push(encoder.encode(&pcm).ok_or(ClipError::Codec)?);
        }
    }

    // The layout: a piece of video, the sound of the same time, and so on.
    let step_ticks = INTERLEAVE * u64::from(VIDEO_SCALE) / 1_000_000;
    let per_step = (INTERLEAVE * u64::from(RATE) / 1_000_000) as usize / PACKET_FRAMES;
    let mut video_chunks = Vec::new();
    let mut sound_chunks = Vec::new();
    let mut media = 0u64;
    let (mut v, mut a, mut step) = (0, 0, 1u64);
    while v < video.len() || a < sound.len() {
        let from = v;
        let offset = media;
        while v < video.len() && video[v].ticks < step * step_ticks {
            media += u64::from(video[v].size);
            v += 1;
        }
        if v > from {
            video_chunks.push(Chunk {
                offset,
                samples: (v - from) as u32,
            });
        }
        let end = (a + per_step).min(sound.len());
        if end > a {
            sound_chunks.push(Chunk {
                offset: media,
                samples: (end - a) as u32,
            });
            media += sound[a..end].iter().map(|p| p.len() as u64).sum::<u64>();
            a = end;
        }
        step += 1;
    }

    let ticks: Vec<u64> = video.iter().map(|f| f.ticks).collect();
    let mut tracks = vec![mp4::Track {
        format: Format::Video {
            width: range.width,
            height: range.height,
            config: Some(config),
        },
        timescale: VIDEO_SCALE,
        durations: durations(&ticks, range.video_ticks(range.end)),
        sizes: Sizes::Each(video.iter().map(|f| f.size).collect()),
        keys: (1..)
            .zip(&video)
            .filter(|(_, f)| f.key)
            .map(|(n, _)| n)
            .collect(),
        chunks: video_chunks.clone(),
        start: range.hidden(VIDEO_SCALE) as u32,
    }];
    if !sound.is_empty() {
        tracks.push(mp4::Track {
            format: Format::Opus { preskip },
            timescale: RATE,
            durations: vec![(sound.len() as u32, PACKET_FRAMES as u32)],
            sizes: Sizes::Each(sound.iter().map(|p| p.len() as u32).collect()),
            keys: Vec::new(),
            chunks: sound_chunks.clone(),
            start: u32::from(preskip) + range.hidden(RATE) as u32,
        });
    }
    let head = mp4::head(&tracks, media, range.duration_ms());

    // Second pass: the bytes.
    let (mut temp, file) = Temp::create(dest)?;
    let mut out = BufWriter::with_capacity(1 << 20, file);
    out.write_all(&head)?;
    let mut records = frames(snapshot, &range);
    let mut sample = Vec::new();
    let (mut v, mut a) = (0, 0);
    let mut sound_chunks = sound_chunks.iter().peekable();
    let mut write_sound = |out: &mut BufWriter<File>, before: u64, a: &mut usize| {
        while let Some(chunk) = sound_chunks.next_if(|c| c.offset < before) {
            for packet in &sound[*a..*a + chunk.samples as usize] {
                out.write_all(packet)?;
            }
            *a += chunk.samples as usize;
        }
        io::Result::Ok(())
    };
    for chunk in &video_chunks {
        write_sound(&mut out, chunk.offset, &mut a)?;
        for _ in 0..chunk.samples {
            check(cancel)?;
            let record = records.next().ok_or(ClipError::Damaged)?;
            annexb::to_sample(&record.data, &mut sample);
            if sample.len() != video[v].size as usize {
                return Err(ClipError::Damaged);
            }
            out.write_all(&sample)?;
            v += 1;
        }
    }
    write_sound(&mut out, u64::MAX, &mut a)?;
    let file = out.into_inner().map_err(|e| e.into_error())?;
    file.sync_all()?;
    drop(file);
    written();
    check(cancel)?;
    if !mixer.all_present(snapshot) {
        return Err(ClipError::Forgotten);
    }
    std::fs::rename(&temp.path, dest)?;
    temp.keep = true;

    Ok(ClipInfo {
        start_us: range.from,
        duration: Duration::from_micros(range.micros()),
        width: u32::from(range.width),
        height: u32::from(range.height),
        frames: v as u32,
        has_sound: mixer.has_sound(),
        has_voices: mixer.has_voices(),
        has_others: mixer.has_others(),
        bytes: head.len() as u64 + media,
    })
}
