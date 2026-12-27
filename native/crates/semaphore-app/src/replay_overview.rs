//! A strip of stills and the loudness line over a replay's whole length, for the trimmer's film.
//!
//! [`build`] takes a snapshot, where on the recording's clock to start, the timeline's length
//! and a callback. Its own thread opens one [`Preview`] of that part of the snapshot, decodes the
//! stills at even intervals across the pictures and reports them as they are ready: first every
//! 4th still, then the ones between. It then mixes the replay's sound ([`SoundReader`], which
//! reads no pictures) and reports 400 root-mean-square levels from 0 to 1 over exactly the
//! timeline's length, of the sound that goes in the clip, voices at the volumes given, scaled so
//! the loudest slice is 1 (all zeros for silence, empty when there is no sound). With no stills
//! asked for, only the loudness is made.
//!
//! Each still is the keyframe at or before its moment (they are at most a few seconds apart),
//! and says that picture's own time. It is decoded by the player's FFmpeg decoder on one decode
//! thread; the frames between are skipped. The thread runs below normal priority, so a share's
//! encoder and a call come first.
//!
//! The snapshot is held only by the worker: dropping the returned handle cancels without
//! waiting, and the worker then lets the recording's files go. Workers given the same [`Lane`]
//! run one after the other.

use image::imageops::FilterType;
use semaphore_player::{Frame, Kind, Media};
use semaphore_replay::{ClipOptions, ClipSound, Preview, Snapshot, SoundReader, Track};
use semaphore_ui::replay::FilmStill;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

/// The default number of stills across the replay.
pub const DEFAULT_STILLS: usize = 24;
/// How many loudness values the line has.
pub const LOUDNESS_SLICES: usize = 400;
/// A still is never wider than this; smaller pictures keep their width.
pub const MAX_STILL_WIDTH: u32 = 160;
/// The sound mixed between two looks at whether to stop: 100 ms.
const SOUND_PIECE: usize = 4_800;

/// Held by a worker while it works, so the next one waits for it to end.
pub type Lane = Arc<Mutex<()>>;

/// What tests change about one worker; empty in the app.
#[derive(Default)]
pub(crate) struct Probe {
    /// Run before each still is decoded.
    #[cfg(test)]
    pub(crate) before_still: Option<Box<dyn FnMut() + Send>>,
    /// The video decoder does not open.
    #[cfg(test)]
    pub(crate) no_decoder: bool,
}

#[cfg(test)]
thread_local! {
    /// For the next [`build`] on this thread.
    pub(crate) static NEXT_PROBE: std::cell::RefCell<Option<Probe>> = Default::default();
}

impl Probe {
    fn next() -> Self {
        #[cfg(test)]
        if let Some(probe) = NEXT_PROBE.take() {
            return probe;
        }
        Self::default()
    }

    fn before_still(&mut self) {
        #[cfg(test)]
        if let Some(run) = &mut self.before_still {
            run();
        }
    }

    fn no_decoder(&self) -> bool {
        #[cfg(test)]
        return self.no_decoder;
        #[cfg(not(test))]
        false
    }
}

/// What [`build`] reports as it works.
pub enum ReplayOverviewUpdate {
    /// The still at `index` (counted from 0 in time order) is ready.
    Still { index: usize, still: FilmStill },
    /// The loudness line: 400 values from 0 to 1, or empty when there was no share sound.
    Loudness(Vec<f32>),
}

/// Dropping it stops the overview's thread, which then lets go of the snapshot.
pub struct ReplayOverviewHandle {
    cancel: Arc<AtomicBool>,
}

impl Drop for ReplayOverviewHandle {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

/// Starts building an overview of `snapshot` from `from_us` on the recording's clock (the trim
/// preview's second 0, which every `at_ms` counts from) over `length`, the timeline's, with
/// `stills` pictures. It waits for whoever holds `lane`. The callback runs on the worker thread,
/// one update at a time; the last update is the loudness.
pub fn build(
    lane: &Lane,
    snapshot: Arc<Snapshot>,
    from_us: u64,
    length: Duration,
    stills: usize,
    (sound, volumes): (ClipSound, HashMap<String, f32>),
    on_update: impl FnMut(ReplayOverviewUpdate) + Send + 'static,
) -> ReplayOverviewHandle {
    let cancel = Arc::new(AtomicBool::new(false));
    let worker = Arc::clone(&cancel);
    let lane = Arc::clone(lane);
    let probe = Probe::next();
    let started = std::thread::Builder::new()
        .name("replay-overview".into())
        .spawn(move || {
            let _turn = lane.lock().unwrap_or_else(PoisonError::into_inner);
            if !worker.load(Ordering::Relaxed) {
                let heard = (length, sound, volumes);
                run(snapshot, from_us, heard, stills, worker, probe, on_update);
            }
        });
    if let Err(error) = started {
        log::debug!("replay overview: cannot start its thread: {error}");
    }
    ReplayOverviewHandle { cancel }
}

fn run(
    snapshot: Arc<Snapshot>,
    from_us: u64,
    (length, sound, volumes): (Duration, ClipSound, HashMap<String, f32>),
    stills: usize,
    cancel: Arc<AtomicBool>,
    mut probe: Probe,
    mut on_update: impl FnMut(ReplayOverviewUpdate),
) {
    lower_priority();
    if stills > 0 {
        send_stills(
            &snapshot,
            from_us,
            length,
            stills,
            &cancel,
            &mut probe,
            &mut on_update,
        );
    }
    // The snapshot goes with the reader, before the last update.
    let loudness = read_loudness(snapshot, from_us, length, (sound, &volumes), &cancel);
    finish_loudness(&cancel, &mut on_update, loudness);
}

fn send_stills(
    snapshot: &Arc<Snapshot>,
    from_us: u64,
    length: Duration,
    stills: usize,
    cancel: &AtomicBool,
    probe: &mut Probe,
    on_update: &mut impl FnMut(ReplayOverviewUpdate),
) {
    let Some(last) = last_picture(snapshot) else {
        return;
    };
    if cancel.load(Ordering::Relaxed) {
        return;
    }
    let options = ClipOptions {
        start_us: from_us,
        end_us: u64::MAX,
        ..ClipOptions::default()
    };
    let preview = match Preview::open(Arc::clone(snapshot), &options) {
        Ok(preview) => preview,
        Err(error) => {
            log::debug!("replay overview: cannot open the preview: {error}");
            return;
        }
    };
    let info = preview.info();
    let mut media = match Media::open(preview) {
        Ok(media) => media,
        Err(error) => {
            log::debug!("replay overview: cannot read the preview: {error}");
            return;
        }
    };
    let Some(video) = media
        .streams()
        .iter()
        .position(|stream| stream.kind == Kind::Video)
    else {
        return;
    };
    let opened = if probe.no_decoder() {
        Err(semaphore_player::Error::BadStream)
    } else {
        media.enable_with_threads(video, 1)
    };
    if let Err(error) = opened {
        log::debug!("replay overview: cannot open the video decoder: {error}");
        return;
    }

    let span_us = last
        .saturating_sub(info.start_us)
        .min(length.as_micros() as u64);
    let times: Vec<u64> = (0..stills)
        .map(|index| {
            if stills <= 1 {
                0
            } else {
                let at_us = (u128::from(span_us) * index as u128 / (stills - 1) as u128) as u64;
                at_us / 1_000
            }
        })
        .collect();
    let coarse = (0..stills).step_by(4);
    let between = (0..stills).filter(|index| index % 4 != 0);
    for index in coarse.chain(between) {
        if cancel.load(Ordering::Relaxed) {
            return;
        }
        probe.before_still();
        let Some(still) = decode_still(&mut media, times[index], cancel) else {
            continue;
        };
        if cancel.load(Ordering::Relaxed) {
            return;
        }
        on_update(ReplayOverviewUpdate::Still { index, still });
    }
}

fn finish_loudness(
    cancel: &AtomicBool,
    on_update: &mut impl FnMut(ReplayOverviewUpdate),
    loudness: Vec<f32>,
) {
    if !cancel.load(Ordering::Relaxed) {
        on_update(ReplayOverviewUpdate::Loudness(loudness));
    }
}

/// Puts the calling thread behind the app's others.
fn lower_priority() {
    // On Linux a nice value belongs to the thread that asks.
    #[cfg(target_os = "linux")]
    {
        unsafe extern "C" {
            fn nice(increment: std::os::raw::c_int) -> std::os::raw::c_int;
        }
        // SAFETY: it takes and returns a plain number.
        unsafe { nice(10) };
    }
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetCurrentThread() -> *mut std::ffi::c_void;
            fn SetThreadPriority(thread: *mut std::ffi::c_void, priority: i32) -> i32;
        }
        const THREAD_PRIORITY_BELOW_NORMAL: i32 = -1;
        // SAFETY: the handle is the calling thread's own, which is never closed.
        unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
    }
}

/// The last picture's time in the snapshot.
fn last_picture(snapshot: &Snapshot) -> Option<u64> {
    let files = snapshot.files(&Track::Video);
    files.iter().map(|file| file.last).max()
}

/// The keyframe at or before `at_ms`, which is the first picture after seeking there, at its own
/// time. `None` once cancelled.
fn decode_still(media: &mut Media, at_ms: u64, cancel: &AtomicBool) -> Option<FilmStill> {
    media.seek(Duration::from_millis(at_ms)).ok()?;
    while !cancel.load(Ordering::Relaxed) {
        let Ok(Some(frame)) = media.next_frame() else {
            break;
        };
        if let Frame::Video(frame) = frame {
            // One from before second 0 is drawn from second 0.
            let at = frame
                .pts_us
                .map_or(at_ms, |us| (us.max(0) as u64 + 500) / 1_000);
            return make_still(&frame, at);
        }
    }
    None
}

fn make_still(frame: &semaphore_player::VideoFrame<'_>, at_ms: u64) -> Option<FilmStill> {
    let (width, height) = (frame.width, frame.height);
    let (still_width, still_height) = still_size(width, height)?;
    let rgb = i420_to_rgb(frame)?;
    let resized = if (still_width, still_height) == (width, height) {
        rgb
    } else {
        image::imageops::resize(&rgb, still_width, still_height, FilterType::Triangle)
    };
    let mut bgra = Vec::with_capacity(still_width as usize * still_height as usize * 4);
    for pixel in resized.pixels() {
        bgra.extend_from_slice(&[pixel[2], pixel[1], pixel[0], 255]);
    }
    Some(FilmStill {
        at_ms,
        width: still_width,
        height: still_height,
        bgra: bgra.into(),
    })
}

/// The still's width and height: at most [`MAX_STILL_WIDTH`] wide, its aspect kept.
fn still_size(width: u32, height: u32) -> Option<(u32, u32)> {
    if width == 0 || height == 0 {
        return None;
    }
    let width_out = width.min(MAX_STILL_WIDTH);
    let height_out = ((u64::from(height) * u64::from(width_out) + u64::from(width) / 2)
        / u64::from(width))
    .max(1) as u32;
    Some((width_out, height_out))
}

fn i420_to_rgb(frame: &semaphore_player::VideoFrame<'_>) -> Option<image::RgbImage> {
    let (width, height) = (frame.width as usize, frame.height as usize);
    let [y_plane, u_plane, v_plane] = frame.planes;
    let chroma_width = width.div_ceil(2);
    let mut rgb = Vec::with_capacity(width * height * 3);
    for row in 0..height {
        let y_row = y_plane
            .data
            .get(row * y_plane.stride..row * y_plane.stride + width)?;
        let uv_row = row / 2;
        let u_row = u_plane
            .data
            .get(uv_row * u_plane.stride..uv_row * u_plane.stride + chroma_width)?;
        let v_row = v_plane
            .data
            .get(uv_row * v_plane.stride..uv_row * v_plane.stride + chroma_width)?;
        for (col, &y) in y_row.iter().enumerate() {
            let u = u_row[col / 2];
            let v = v_row[col / 2];
            let c = i32::from(y) - 16;
            let d = i32::from(u) - 128;
            let e = i32::from(v) - 128;
            let r = ((298 * c + 409 * e + 128) >> 8).clamp(0, 255) as u8;
            let g = ((298 * c - 100 * d - 208 * e + 128) >> 8).clamp(0, 255) as u8;
            let b = ((298 * c + 516 * d + 128) >> 8).clamp(0, 255) as u8;
            rgb.extend_from_slice(&[r, g, b]);
        }
    }
    image::RgbImage::from_raw(frame.width, frame.height, rgb)
}

/// 400 RMS values over `length` of the replay's sound from `from_us`, scaled so the loudest is 1.
/// Empty when there is none, or once cancelled.
fn read_loudness(
    snapshot: Arc<Snapshot>,
    from_us: u64,
    length: Duration,
    (sound, volumes): (ClipSound, &HashMap<String, f32>),
    cancel: &AtomicBool,
) -> Vec<f32> {
    if cancel.load(Ordering::Relaxed) {
        return Vec::new();
    }
    let mut reader = SoundReader::new(snapshot, from_us, length, sound, volumes);
    if !reader.has_sound() {
        return Vec::new();
    }
    let total = reader.frames();
    let mut sums = [0.0f64; LOUDNESS_SLICES];
    let mut counts = [0u64; LOUDNESS_SLICES];
    let mut pcm = [0i16; SOUND_PIECE * 2];
    let mut first = 0u64;
    while first < total {
        if cancel.load(Ordering::Relaxed) {
            return Vec::new();
        }
        let frames = (total - first).min(SOUND_PIECE as u64);
        let piece = &mut pcm[..frames as usize * 2];
        if let Err(error) = reader.read(first, piece) {
            log::debug!("replay overview: cannot read the sound: {error}");
            return Vec::new();
        }
        for (frame, samples) in (first..).zip(piece.as_chunks::<2>().0) {
            let slice = (u128::from(frame) * LOUDNESS_SLICES as u128 / u128::from(total)) as usize;
            for &sample in samples {
                sums[slice] += f64::from(sample) * f64::from(sample);
                counts[slice] += 1;
            }
        }
        first += frames;
    }
    let mut values: Vec<f32> = sums
        .iter()
        .zip(&counts)
        .map(|(sum, count)| (sum / (*count).max(1) as f64).sqrt() as f32)
        .collect();
    let peak = values.iter().copied().fold(0.0f32, f32::max);
    if peak > 0.0 {
        for value in &mut values {
            *value = (*value / peak).clamp(0.0, 1.0);
        }
    }
    values
}

#[cfg(test)]
pub(crate) mod tests;
