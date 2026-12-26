//! `expect clip NAME trimmed`: a clip saved from this computer's own recording, read back with the
//! app's player: its length against the trim that was set, its picture and its sound.

use anyhow::{Result, anyhow};
use std::path::Path;

/// The trim as the dialog had it: the handles and the buffer's length, in seconds.
#[derive(Debug, Clone, Copy)]
#[cfg_attr(not(feature = "player"), allow(dead_code))]
pub struct Trim {
    pub start: u32,
    pub end: u32,
    pub length: u32,
}

#[cfg(feature = "player")]
pub fn expect_trimmed(path: &Path, trim: Trim) -> Result<()> {
    use anyhow::{Context as _, ensure};
    use semaphore_player::{Frame, Kind, Media};

    let file = std::fs::File::open(path).with_context(|| format!("opening {}", path.display()))?;
    let mut media = Media::open(file).map_err(|error| anyhow!("reading the clip: {error}"))?;
    let streams = media.streams();
    let video = streams.iter().position(|s| s.kind == Kind::Video);
    let audio = streams.iter().position(|s| s.kind == Kind::Audio);
    ensure!(
        streams.len() == 2 && video.is_some() && audio.is_some(),
        "the clip has {} streams, not a picture and a sound",
        streams.len()
    );
    for stream in [video, audio].into_iter().flatten() {
        media
            .enable(stream)
            .map_err(|error| anyhow!("decoding the clip: {error}"))?;
    }
    let seconds = media
        .duration()
        .ok_or_else(|| anyhow!("the clip has no length"))?
        .as_secs_f64();
    let (mut pictures, mut samples, mut loud) = (0u32, 0u64, 0u64);
    while let Some(frame) = media
        .next_frame()
        .map_err(|error| anyhow!("decoding the clip: {error}"))?
    {
        match frame {
            Frame::Video(_) => pictures += 1,
            Frame::Audio(sound) => {
                samples += sound.samples.len() as u64;
                loud += sound.samples.iter().filter(|s| s.abs() > 0.05).count() as u64;
            }
        }
    }
    eprintln!(
        "clip: {seconds:.2} s, {pictures} pictures, {samples} samples ({loud} heard); trimmed \
         {}..{} of {} s",
        trim.start, trim.end, trim.length
    );
    let asked = f64::from(trim.end - trim.start);
    // The clip starts at the keyframe at or before the chosen start: up to 4 s early.
    ensure!(
        seconds >= asked - 0.5 && seconds <= asked + 4.5,
        "the clip is {seconds:.2} s for a {asked} s trim"
    );
    ensure!(
        seconds < f64::from(trim.length) - 1.,
        "the clip is {seconds:.2} s of a {} s buffer: not trimmed",
        trim.length
    );
    ensure!(pictures > 0, "the clip has no picture");
    ensure!(loud > 0, "the clip's sound is silent");
    Ok(())
}

#[cfg(not(feature = "player"))]
pub fn expect_trimmed(_: &Path, _: Trim) -> Result<()> {
    Err(anyhow!("expect clip needs the player feature"))
}
