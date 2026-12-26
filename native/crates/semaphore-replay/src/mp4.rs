//! The MP4 boxes (ISO 14496-12) both the clip and the preview need: `ftyp`, `moov` in front of
//! the media, and the `mdat` header.

/// Video times are in these ticks per second, as RTP's.
pub(crate) const VIDEO_SCALE: u32 = 90_000;
const MOVIE_SCALE: u32 = 1_000;
const MDAT_HEADER: u64 = 16;

pub(crate) enum Format {
    Video {
        width: u16,
        height: u16,
        /// `None` for samples that still have their start codes (the preview).
        config: Option<Vec<u8>>,
    },
    Opus {
        preskip: u16,
    },
    /// 16-bit little-endian stereo at 48 kHz.
    Pcm,
}

pub(crate) enum Sizes {
    Each(Vec<u32>),
    Fixed { size: u32, count: u32 },
}

/// A run of samples that lie together in the media data.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Chunk {
    /// From the start of the media data.
    pub offset: u64,
    pub samples: u32,
}

pub(crate) struct Track {
    pub format: Format,
    pub timescale: u32,
    /// (sample count, duration of each) runs.
    pub durations: Vec<(u32, u32)>,
    pub sizes: Sizes,
    /// 1-based numbers of the sync samples; empty when every sample is one.
    pub keys: Vec<u32>,
    pub chunks: Vec<Chunk>,
    /// Where in the track's own time playback starts (Opus's pre-skip).
    pub start: u32,
}

/// Add one sample's duration to run-length coded durations.
pub(crate) fn add_duration(runs: &mut Vec<(u32, u32)>, duration: u32) {
    match runs.last_mut() {
        Some((count, last)) if *last == duration => *count += 1,
        _ => runs.push((1, duration)),
    }
}

fn boxed(kind: &[u8; 4], parts: &[&[u8]]) -> Vec<u8> {
    let len = 8 + parts.iter().map(|part| part.len()).sum::<usize>();
    let mut out = Vec::with_capacity(len);
    out.extend_from_slice(&(len as u32).to_be_bytes());
    out.extend_from_slice(kind);
    for part in parts {
        out.extend_from_slice(part);
    }
    out
}

fn u32s(values: &[u32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_be_bytes()).collect()
}

fn u16s(values: &[u16]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_be_bytes()).collect()
}

const MATRIX: [u32; 9] = [0x1_0000, 0, 0, 0, 0x1_0000, 0, 0, 0, 0x4000_0000];

/// Everything before the media data: `ftyp`, `moov` and the `mdat` header. `media` is how many
/// bytes of media follow, `duration_ms` how long the movie plays.
pub(crate) fn head(tracks: &[Track], media: u64, duration_ms: u32) -> Vec<u8> {
    let ftyp = boxed(b"ftyp", &[b"isom", &u32s(&[512]), b"isomiso2avc1mp41"]);
    let mut large = false;
    let build = |base: u64, large: bool| {
        let mvhd = boxed(
            b"mvhd",
            &[
                &u32s(&[0, 0, 0, MOVIE_SCALE, duration_ms, 0x1_0000]),
                &u16s(&[0x100, 0]),
                &u32s(&[0, 0]),
                &u32s(&MATRIX),
                &[0; 24],
                &u32s(&[tracks.len() as u32 + 1]),
            ],
        );
        let traks: Vec<u8> = tracks
            .iter()
            .enumerate()
            .flat_map(|(i, track)| trak(i as u32 + 1, track, duration_ms, base, large))
            .collect();
        boxed(b"moov", &[&mvhd, &traks])
    };
    let mut len = ftyp.len() as u64 + build(0, large).len() as u64 + MDAT_HEADER;
    // co64 only when an offset may not fit 32 bits.
    if len + media > u64::from(u32::MAX) {
        large = true;
        len = ftyp.len() as u64 + build(0, large).len() as u64 + MDAT_HEADER;
    }
    let mut out = ftyp;
    out.extend_from_slice(&build(len, large));
    out.extend_from_slice(&1u32.to_be_bytes());
    out.extend_from_slice(b"mdat");
    out.extend_from_slice(&(MDAT_HEADER + media).to_be_bytes());
    out
}

fn sample_entry(format: &Format) -> Vec<u8> {
    let audio = |kind: &[u8; 4], extra: &[u8]| {
        boxed(
            kind,
            &[
                &[0; 6],
                &u16s(&[1]),
                &[0; 8],
                &u16s(&[2, 16, 0, 0]),
                &u32s(&[48_000 << 16]),
                extra,
            ],
        )
    };
    match format {
        Format::Video {
            width,
            height,
            config,
        } => {
            let config = config
                .as_ref()
                .map(|config| boxed(b"avcC", &[config]))
                .unwrap_or_default();
            boxed(
                b"avc1",
                &[
                    &[0; 6],
                    &u16s(&[1]),
                    &[0; 16],
                    &u16s(&[*width, *height]),
                    &u32s(&[0x48_0000, 0x48_0000, 0]),
                    &u16s(&[1]),
                    &[0; 32],
                    &u16s(&[24, 0xffff]),
                    &config,
                ],
            )
        }
        Format::Opus { preskip } => {
            let dops = boxed(
                b"dOps",
                &[&[0, 2], &u16s(&[*preskip]), &u32s(&[48_000]), &[0, 0, 0]],
            );
            audio(b"Opus", &dops)
        }
        Format::Pcm => audio(b"sowt", &[]),
    }
}

fn trak(id: u32, track: &Track, duration_ms: u32, base: u64, large: bool) -> Vec<u8> {
    let video = matches!(track.format, Format::Video { .. });
    let (width, height) = match track.format {
        Format::Video { width, height, .. } => (u32::from(width), u32::from(height)),
        _ => (0, 0),
    };
    let media: u64 = track
        .durations
        .iter()
        .map(|&(count, each)| u64::from(count) * u64::from(each))
        .sum();
    let tkhd = boxed(
        b"tkhd",
        &[
            &u32s(&[3, 0, 0, id, 0, duration_ms, 0, 0]),
            &u16s(&[0, u16::from(!video), if video { 0 } else { 0x100 }, 0]),
            &u32s(&MATRIX),
            &u32s(&[width << 16, height << 16]),
        ],
    );
    let elst = boxed(
        b"elst",
        &[&u32s(&[0, 1, duration_ms, track.start, 0x1_0000])],
    );
    let edts = boxed(b"edts", &[&elst]);
    let mdhd = boxed(
        b"mdhd",
        &[
            &u32s(&[
                0,
                0,
                0,
                track.timescale,
                u32::try_from(media).unwrap_or(u32::MAX),
            ]),
            &u16s(&[0x55c4, 0]),
        ],
    );
    let handler: &[u8] = if video { b"vide" } else { b"soun" };
    let hdlr = boxed(b"hdlr", &[&u32s(&[0, 0]), handler, &[0; 13]]);
    let media_header = if video {
        boxed(b"vmhd", &[&u32s(&[1]), &[0; 8]])
    } else {
        boxed(b"smhd", &[&u32s(&[0, 0])])
    };
    let url = boxed(b"url ", &[&u32s(&[1])]);
    let dref = boxed(b"dref", &[&u32s(&[0, 1]), &url]);
    let dinf = boxed(b"dinf", &[&dref]);

    let mut tables = boxed(b"stsd", &[&u32s(&[0, 1]), &sample_entry(&track.format)]);
    let runs: Vec<u32> = track.durations.iter().flat_map(|&(c, d)| [c, d]).collect();
    tables.extend(boxed(
        b"stts",
        &[&u32s(&[0, track.durations.len() as u32]), &u32s(&runs)],
    ));
    if !track.keys.is_empty() {
        tables.extend(boxed(
            b"stss",
            &[&u32s(&[0, track.keys.len() as u32]), &u32s(&track.keys)],
        ));
    }
    let mut stsc: Vec<u32> = Vec::new();
    for (i, chunk) in track.chunks.iter().enumerate() {
        if stsc.len() < 3 || stsc[stsc.len() - 2] != chunk.samples {
            stsc.extend([i as u32 + 1, chunk.samples, 1]);
        }
    }
    tables.extend(boxed(
        b"stsc",
        &[&u32s(&[0, stsc.len() as u32 / 3]), &u32s(&stsc)],
    ));
    tables.extend(match &track.sizes {
        Sizes::Each(sizes) => boxed(b"stsz", &[&u32s(&[0, 0, sizes.len() as u32]), &u32s(sizes)]),
        Sizes::Fixed { size, count } => boxed(b"stsz", &[&u32s(&[0, *size, *count])]),
    });
    let count = u32s(&[0, track.chunks.len() as u32]);
    tables.extend(if large {
        let offsets: Vec<u8> = track
            .chunks
            .iter()
            .flat_map(|c| (base + c.offset).to_be_bytes())
            .collect();
        boxed(b"co64", &[&count, &offsets])
    } else {
        // Wraps only while sizing a head that then turns out to need co64.
        let offsets: Vec<u8> = track
            .chunks
            .iter()
            .flat_map(|c| ((base + c.offset) as u32).to_be_bytes())
            .collect();
        boxed(b"stco", &[&count, &offsets])
    });
    // Opus needs 80 ms decoded before a seek point: four 20 ms packets.
    if let (Format::Opus { .. }, Sizes::Each(sizes)) = (&track.format, &track.sizes) {
        let mut sgpd = u32s(&[0x0100_0000]);
        sgpd.extend_from_slice(b"roll");
        sgpd.extend(u32s(&[2, 1]));
        sgpd.extend((-4i16).to_be_bytes());
        tables.extend(boxed(b"sgpd", &[&sgpd]));
        let mut sbgp = u32s(&[0]);
        sbgp.extend_from_slice(b"roll");
        sbgp.extend(u32s(&[1, sizes.len() as u32, 1]));
        tables.extend(boxed(b"sbgp", &[&sbgp]));
    }

    let stbl = boxed(b"stbl", &[&tables]);
    let minf = boxed(b"minf", &[&media_header, &dinf, &stbl]);
    let mdia = boxed(b"mdia", &[&mdhd, &hdlr, &minf]);
    boxed(b"trak", &[&tkhd, &edts, &mdia])
}
