//! A strip of stills and the loudness line over a replay's whole length, for the trimmer's film.
//!
//! [`build`] takes a snapshot, where on the recording's clock to start, and a callback. Its own
//! thread opens one [`Preview`] of that part of the snapshot, decodes the stills at even intervals across the pictures and reports them as they
//! are ready: first every 4th still, then the ones between. It then reads the share's sound and
//! reports 400 root-mean-square levels from 0 to 1, scaled so the loudest slice is 1 (all zeros
//! for silence, empty when the recording has no share sound).
//!
//! Each still is the keyframe at or before its moment (they are at most a few seconds apart),
//! decoded by the player's FFmpeg decoder on one decode thread; the frames between are skipped.
//! The thread runs below normal priority, so a share's encoder and a call come first.
//!
//! The snapshot is held only by the worker: dropping the returned handle cancels at the next
//! still, without waiting, and the worker then lets the recording's files go.

use image::imageops::FilterType;
use semaphore_player::{Frame, Kind, Media};
use semaphore_replay::{ClipOptions, Preview, Snapshot, Track};
use semaphore_ui::replay::FilmStill;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// The default number of stills across the replay.
pub const DEFAULT_STILLS: usize = 24;
/// How many loudness values the line has.
pub const LOUDNESS_SLICES: usize = 400;
/// A still is never wider than this; smaller pictures keep their width.
pub const MAX_STILL_WIDTH: u32 = 160;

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
/// preview's second 0, which every `at_ms` counts from) with `stills` pictures. The callback runs
/// on the worker thread, one update at a time; the last update is the loudness.
pub fn build(
    snapshot: Arc<Snapshot>,
    from_us: u64,
    stills: usize,
    on_update: impl FnMut(ReplayOverviewUpdate) + Send + 'static,
) -> ReplayOverviewHandle {
    let cancel = Arc::new(AtomicBool::new(false));
    let worker = Arc::clone(&cancel);
    let started = std::thread::Builder::new()
        .name("replay-overview".into())
        .spawn(move || run(snapshot, from_us, stills, worker, on_update));
    if let Err(error) = started {
        log::debug!("replay overview: cannot start its thread: {error}");
    }
    ReplayOverviewHandle { cancel }
}

fn run(
    snapshot: Arc<Snapshot>,
    from_us: u64,
    stills: usize,
    cancel: Arc<AtomicBool>,
    mut on_update: impl FnMut(ReplayOverviewUpdate),
) {
    lower_priority();
    let Some(last) = last_picture(&snapshot) else {
        finish_loudness(&cancel, &mut on_update, Vec::new());
        return;
    };
    let options = ClipOptions {
        start_us: from_us,
        end_us: u64::MAX,
        ..ClipOptions::default()
    };
    let preview = match Preview::open(snapshot, &options) {
        Ok(preview) => preview,
        Err(error) => {
            log::debug!("replay overview: cannot open the preview: {error}");
            finish_loudness(&cancel, &mut on_update, Vec::new());
            return;
        }
    };
    let info = preview.info();
    let mut media = match Media::open(preview) {
        Ok(media) => media,
        Err(error) => {
            log::debug!("replay overview: cannot read the preview: {error}");
            finish_loudness(&cancel, &mut on_update, Vec::new());
            return;
        }
    };
    let streams = media.streams();
    let video = streams.iter().position(|stream| stream.kind == Kind::Video);
    let audio = streams.iter().position(|stream| stream.kind == Kind::Audio);
    if let Some(stream) = video
        && let Err(error) = media.enable_with_threads(stream, 1)
    {
        log::debug!("replay overview: cannot open the video decoder: {error}");
    }

    let span_us = last.saturating_sub(info.start_us);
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
        let at_ms = times[index];
        let Some(still) = decode_still(&mut media, at_ms) else {
            continue;
        };
        if cancel.load(Ordering::Relaxed) {
            return;
        }
        on_update(ReplayOverviewUpdate::Still { index, still });
    }

    let loudness = match (video, audio) {
        (Some(video), Some(audio)) => {
            media.disable(video);
            if let Err(error) = media.enable(audio) {
                log::debug!("replay overview: cannot open the audio decoder: {error}");
                Vec::new()
            } else if let Err(error) = media.seek(Duration::ZERO) {
                log::debug!("replay overview: cannot seek to the sound: {error}");
                Vec::new()
            } else {
                read_loudness(&mut media, info.duration.as_micros() as u64, &cancel)
            }
        }
        (None, Some(audio)) => {
            if media.enable(audio).is_err() || media.seek(Duration::ZERO).is_err() {
                Vec::new()
            } else {
                read_loudness(&mut media, info.duration.as_micros() as u64, &cancel)
            }
        }
        _ => Vec::new(),
    };
    finish_loudness(&cancel, &mut on_update, loudness);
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

/// The keyframe at or before `at_ms`: the first picture after seeking there.
fn decode_still(media: &mut Media, at_ms: u64) -> Option<FilmStill> {
    media.seek(Duration::from_millis(at_ms)).ok()?;
    while let Ok(Some(frame)) = media.next_frame() {
        if let Frame::Video(frame) = frame {
            return make_still(&frame, at_ms);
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

/// 400 RMS values over `duration_us` of the preview's sound, scaled so the loudest is 1.
fn read_loudness(media: &mut Media, duration_us: u64, cancel: &AtomicBool) -> Vec<f32> {
    let mut sums = [0.0f64; LOUDNESS_SLICES];
    let mut counts = [0u64; LOUDNESS_SLICES];
    let mut position = 0u64;
    let mut total_frames = 0u64;
    let mut channels = 0usize;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Vec::new();
        }
        let Ok(Some(frame)) = media.next_frame() else {
            break;
        };
        let Frame::Audio(frame) = frame else {
            continue;
        };
        if frame.channels == 0 || frame.sample_rate == 0 {
            continue;
        }
        let frame_channels = frame.channels as usize;
        let frame_frames = (frame.samples.len() / frame_channels) as u64;
        if frame_frames == 0 {
            continue;
        }
        if channels != frame_channels {
            channels = frame_channels;
            total_frames = duration_us * u64::from(frame.sample_rate) / 1_000_000;
            total_frames = total_frames.max(1);
        }
        let mut used = 0usize;
        while used < frame_frames as usize {
            let index = position + used as u64;
            let bucket = ((u128::from(index) * LOUDNESS_SLICES as u128 / u128::from(total_frames))
                as usize)
                .min(LOUDNESS_SLICES - 1);
            let end = ((bucket + 1) as u128 * u128::from(total_frames)).div_ceil(400) as u64;
            let end = end.max(index + 1);
            let take = (end - index).min(frame_frames - used as u64) as usize;
            let samples = &frame.samples[used * frame_channels..(used + take) * frame_channels];
            let mut sum = 0.0f64;
            for &sample in samples {
                let sample = f64::from(sample);
                sum += sample * sample;
            }
            sums[bucket] += sum;
            counts[bucket] += samples.len() as u64;
            used += take;
        }
        position += frame_frames;
    }
    if position == 0 {
        return Vec::new();
    }
    let mut values: Vec<f32> = sums
        .iter()
        .zip(&counts)
        .map(|(sum, count)| {
            if *count == 0 {
                0.0
            } else {
                (*sum / *count as f64).sqrt() as f32
            }
        })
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
