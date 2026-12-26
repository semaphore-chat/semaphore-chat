//! The clip as a file that is never written: an index in memory, the video bytes where they lie
//! in the recording's files, and PCM sound mixed when it is read. For the player.
//!
//! The frames keep their start codes (the video entry has no `avcC`), so opening reads only the
//! record heads of the video, not its bytes. FFmpeg decodes that; a browser would not, which is
//! why this is not the saved clip's layout.

use crate::clip::{self, ClipError, ClipInfo, ClipOptions};
use crate::format::{FileReader, Track};
use crate::mix::Mixer;
use crate::mp4::{self, Chunk, Format, Sizes, VIDEO_SCALE};
use crate::opus::{CHANNELS, RATE};
use crate::store::Snapshot;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

/// Sound comes in pieces of 100 ms between the video.
const SOUND_PIECE: u64 = RATE as u64 / 10;
const FRAME_BYTES: u64 = 2 * CHANNELS as u64;

enum Extent {
    Video { file: u32, offset: u64 },
    Sound { first: u64 },
}

/// A seekable MP4 over a snapshot. It keeps the snapshot, and so the files on disk, until it is
/// dropped.
pub struct Preview {
    snapshot: Arc<Snapshot>,
    info: ClipInfo,
    head: Vec<u8>,
    /// Where each extent starts in the file, in order, without gaps after the head.
    starts: Vec<u64>,
    extents: Vec<Extent>,
    files: Vec<PathBuf>,
    mixer: Mixer,
    pos: u64,
    open: Option<(u32, File)>,
    pcm: Vec<i16>,
}

impl Preview {
    pub fn open(snapshot: Arc<Snapshot>, options: &ClipOptions) -> Result<Self, ClipError> {
        let (range, _) = clip::range(&snapshot, options)?;

        let mut files = Vec::new();
        // (ticks, file, offset, len, key)
        let mut video: Vec<(u64, u32, u64, u32, bool)> = Vec::new();
        'files: for (path, bytes, ..) in snapshot.held_files(&Track::Video) {
            let Ok(mut reader) = FileReader::open_upto(&path, bytes) else {
                continue;
            };
            let file = files.len() as u32;
            files.push(path);
            while let Some((time, key, offset, len)) = reader.next_span() {
                if time >= range.end {
                    break 'files;
                }
                if video.is_empty() && !(key && time == range.start) {
                    continue;
                }
                if len == 0 {
                    continue;
                }
                let ticks = range.video_ticks(time);
                let ticks = video.last().map_or(ticks, |last| ticks.max(last.0 + 1));
                video.push((ticks, file, offset, len, key));
            }
        }
        if video.is_empty() {
            return Err(ClipError::NoVideo);
        }

        // Nothing of this is a file, so the sound has no hidden part.
        let sound_frames = range.micros() * u64::from(RATE) / 1_000_000;
        let mixer = Mixer::new(
            &snapshot,
            range.from,
            sound_frames as i64,
            options.sound,
            &options.volumes,
        );
        let sound = if mixer.has_sound() { sound_frames } else { 0 };

        // Interleave: each piece of sound goes before the first frame past its start.
        let mut starts = Vec::new();
        let mut extents = Vec::new();
        let mut video_chunks = Vec::new();
        let mut sound_chunks = Vec::new();
        let mut media = 0u64;
        let mut placed = 0u64;
        let mut place_sound =
            |until: u64, media: &mut u64, starts: &mut Vec<u64>, extents: &mut Vec<Extent>| {
                // Video ticks count from the hidden start, sound from where playback starts.
                let hidden = range.hidden(VIDEO_SCALE);
                while placed < sound
                    && placed * u64::from(VIDEO_SCALE) + hidden * u64::from(RATE)
                        <= until * u64::from(RATE)
                {
                    let frames = SOUND_PIECE.min(sound - placed);
                    sound_chunks.push(Chunk {
                        offset: *media,
                        samples: frames as u32,
                    });
                    starts.push(*media);
                    extents.push(Extent::Sound { first: placed });
                    *media += frames * FRAME_BYTES;
                    placed += frames;
                }
            };
        for &(ticks, file, offset, len, _) in &video {
            place_sound(ticks, &mut media, &mut starts, &mut extents);
            video_chunks.push(Chunk {
                offset: media,
                samples: 1,
            });
            starts.push(media);
            extents.push(Extent::Video { file, offset });
            media += u64::from(len);
        }
        place_sound(u64::MAX / 100_000, &mut media, &mut starts, &mut extents);

        let ticks: Vec<u64> = video.iter().map(|f| f.0).collect();
        let mut tracks = vec![mp4::Track {
            format: Format::Video {
                width: range.width,
                height: range.height,
                config: None,
            },
            timescale: VIDEO_SCALE,
            durations: clip::durations(&ticks, range.video_ticks(range.end)),
            sizes: Sizes::Each(video.iter().map(|f| f.3).collect()),
            keys: (1..)
                .zip(&video)
                .filter(|(_, f)| f.4)
                .map(|(n, _)| n)
                .collect(),
            chunks: video_chunks,
            start: range.hidden(VIDEO_SCALE) as u32,
        }];
        if sound > 0 {
            tracks.push(mp4::Track {
                format: Format::Pcm,
                timescale: RATE,
                durations: vec![(sound as u32, 1)],
                sizes: Sizes::Fixed {
                    size: FRAME_BYTES as u32,
                    count: sound as u32,
                },
                keys: Vec::new(),
                chunks: sound_chunks,
                start: 0,
            });
        }
        let head = mp4::head(&tracks, media, range.duration_ms());
        for start in &mut starts {
            *start += head.len() as u64;
        }
        let info = ClipInfo {
            start_us: range.from,
            duration: Duration::from_micros(range.micros()),
            width: u32::from(range.width),
            height: u32::from(range.height),
            frames: video.len() as u32,
            has_sound: mixer.has_sound(),
            has_voices: mixer.has_voices(),
            has_others: mixer.has_others(),
            bytes: head.len() as u64 + media,
        };
        Ok(Self {
            snapshot,
            info,
            head,
            starts,
            extents,
            files,
            mixer,
            pos: 0,
            open: None,
            pcm: Vec::new(),
        })
    }

    pub fn info(&self) -> ClipInfo {
        self.info
    }

    /// Read from one extent (or the head) at `pos`.
    fn read_some(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let pos = self.pos;
        if buf.is_empty() || pos >= self.info.bytes {
            return Ok(0);
        }
        if let Some(rest) = self.head.get(pos as usize..).filter(|r| !r.is_empty()) {
            let n = rest.len().min(buf.len());
            buf[..n].copy_from_slice(&rest[..n]);
            return Ok(n);
        }
        let i = self.starts.partition_point(|&start| start <= pos) - 1;
        let end = self.starts.get(i + 1).copied().unwrap_or(self.info.bytes);
        let within = pos - self.starts[i];
        let n = (end - pos).min(buf.len() as u64) as usize;
        let buf = &mut buf[..n];
        match self.extents[i] {
            Extent::Video { file, offset } => {
                if self.open.as_ref().is_none_or(|(n, _)| *n != file) {
                    self.open = Some((file, File::open(&self.files[file as usize])?));
                }
                let Some((_, open)) = self.open.as_mut() else {
                    return Err(io::ErrorKind::NotFound.into());
                };
                open.seek(SeekFrom::Start(offset + within))?;
                open.read_exact(buf)?;
            }
            Extent::Sound { first } => {
                let frame = first + within / FRAME_BYTES;
                let skip = (within % FRAME_BYTES) as usize;
                let frames = (skip + n).div_ceil(FRAME_BYTES as usize);
                self.pcm.resize(frames * CHANNELS, 0);
                self.mixer
                    .read(&self.snapshot, frame as i64, &mut self.pcm)
                    .map_err(io::Error::other)?;
                let bytes = self.pcm.iter().flat_map(|s| s.to_le_bytes()).skip(skip);
                for (out, byte) in buf.iter_mut().zip(bytes) {
                    *out = byte;
                }
            }
        }
        Ok(n)
    }
}

impl Read for Preview {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let mut done = 0;
        while done < buf.len() {
            let n = match self.read_some(&mut buf[done..]) {
                Ok(n) => n,
                // An error says nothing was read, so the bytes so far go out first; the
                // next read meets it again.
                Err(_) if done > 0 => break,
                Err(error) => return Err(error),
            };
            if n == 0 {
                break;
            }
            self.pos += n as u64;
            done += n;
        }
        Ok(done)
    }
}

impl Seek for Preview {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let pos = match to {
            SeekFrom::Start(pos) => Some(pos),
            SeekFrom::Current(by) => self.pos.checked_add_signed(by),
            SeekFrom::End(by) => self.info.bytes.checked_add_signed(by),
        };
        self.pos = pos.ok_or(io::ErrorKind::InvalidInput)?;
        Ok(self.pos)
    }
}
