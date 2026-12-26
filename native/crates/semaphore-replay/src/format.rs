//! The record format shared by every track.
//!
//! A file is a header followed by records. Each record is a 13 byte head (length, time, flags)
//! and its bytes. Reading stops at the first record that is torn or corrupt.

use crate::Error;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;

/// The four bytes at the start of every file.
pub const MAGIC: &[u8; 4] = b"SRPL";
/// The format version written into every header.
pub const VERSION: u8 = 1;
/// The largest record payload accepted on read or write.
pub const MAX_RECORD_BYTES: usize = 8 * 1024 * 1024;
const MAX_PERSON_BYTES: usize = 1024 * 1024;
pub(crate) const RECORD_HEAD: usize = 13;

/// One recording track.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Track {
    /// The screen share's H.264 frames.
    Video,
    /// The sound played by the shared screen.
    ShareSound,
    /// The user's microphone.
    Mic,
    /// One other person's voice, keyed by the person's id.
    Person(String),
}

/// The person's id is left out.
impl std::fmt::Debug for Track {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Video => "Video",
            Self::ShareSound => "ShareSound",
            Self::Mic => "Mic",
            Self::Person(_) => "Person(..)",
        })
    }
}

/// Codec parameters held in a file header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CodecParams {
    Video { width: u32, height: u32 },
    Audio { sample_rate: u32, channels: u16 },
}

/// One record: a frame or packet with its timestamp and keyframe flag.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Record {
    /// Microseconds on the app's monotonic clock.
    pub time: u64,
    /// True when this record is a keyframe.
    pub keyframe: bool,
    /// Encoded bytes.
    pub data: Vec<u8>,
}

/// A parsed file header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Header {
    pub track: Track,
    pub part: u32,
    pub params: CodecParams,
}

impl Track {
    fn kind_byte(&self) -> u8 {
        match self {
            Track::Video => 1,
            Track::ShareSound => 2,
            Track::Mic => 3,
            Track::Person(_) => 4,
        }
    }

    /// The file name prefix for this track: `v`, `s`, `m` or `p-<person>`.
    pub(crate) fn file_prefix(&self) -> String {
        match self {
            Track::Video => "v".into(),
            Track::ShareSound => "s".into(),
            Track::Mic => "m".into(),
            Track::Person(id) => format!("p-{}", encode_person_file(id)),
        }
    }
}

/// Encode a person id so it is safe in a file name and the encoding can be reversed.
///
/// Lowercase letters, digits and `-` stay as they are. Every other byte becomes `_` and two
/// lowercase hex digits, so ids that differ only in case get different files on Windows too. An id whose encoding would not fit in a file name (over 200 bytes) becomes `_h` and
/// 128 bits of a hash; the full id is still in each file header.
pub fn encode_person_file(id: &str) -> String {
    let mut out = String::with_capacity(id.len());
    for byte in id.bytes() {
        if byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-' {
            out.push(byte as char);
        } else {
            const HEX: &[u8; 16] = b"0123456789abcdef";
            out.push('_');
            out.push(HEX[(byte >> 4) as usize] as char);
            out.push(HEX[(byte & 0x0f) as usize] as char);
        }
    }
    if out.len() <= 200 {
        out
    } else {
        let (a, b) = hash128(id.as_bytes());
        format!("_h{a:016x}{b:016x}")
    }
}

/// Reverse [`encode_person_file`]. `None` when the name holds a hash instead of the id.
pub fn decode_person_file(encoded: &str) -> Option<String> {
    if let Some(hex_part) = encoded.strip_prefix("_h")
        && hex_part.len() == 32
        && hex_part.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return None;
    }
    let bytes = encoded.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let byte = bytes[i];
        if byte == b'_' {
            let hi = *bytes.get(i + 1)?;
            let lo = *bytes.get(i + 2)?;
            let hi = hex_value(hi)?;
            let lo = hex_value(lo)?;
            out.push((hi << 4) | lo);
            i += 3;
        } else if byte.is_ascii_alphanumeric() || byte == b'-' {
            out.push(byte);
            i += 1;
        } else {
            return None;
        }
    }
    String::from_utf8(out).ok()
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        _ => None,
    }
}

fn hash128(bytes: &[u8]) -> (u64, u64) {
    let mut a = 0xcbf2_9ce4_8422_2325u64;
    let mut b = 0x8422_2325_cbf2_9ce4u64;
    for &byte in bytes {
        a ^= u64::from(byte);
        a = a.wrapping_mul(0x0000_0100_0000_01b3);
        b ^= u64::from(byte).rotate_left(3);
        b = b.wrapping_mul(0x0000_0100_0000_01b3);
    }
    (a, b)
}

/// Write a header and return how many bytes it took.
pub(crate) fn write_header(file: &mut File, header: &Header) -> io::Result<u64> {
    let mut out = Vec::with_capacity(48);
    out.extend_from_slice(MAGIC);
    out.push(VERSION);
    out.push(header.track.kind_byte());
    out.extend_from_slice(&header.part.to_le_bytes());
    match (&header.track, &header.params) {
        (Track::Video, CodecParams::Video { width, height }) => {
            out.extend_from_slice(&width.to_le_bytes());
            out.extend_from_slice(&height.to_le_bytes());
        }
        (
            Track::Person(id),
            CodecParams::Audio {
                sample_rate,
                channels,
            },
        ) => {
            if id.len() > MAX_PERSON_BYTES {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "person id is too long for a file header",
                ));
            }
            out.extend_from_slice(&sample_rate.to_le_bytes());
            out.extend_from_slice(&channels.to_le_bytes());
            out.extend_from_slice(&(id.len() as u32).to_le_bytes());
            out.extend_from_slice(id.as_bytes());
        }
        (
            _,
            CodecParams::Audio {
                sample_rate,
                channels,
            },
        ) => {
            out.extend_from_slice(&sample_rate.to_le_bytes());
            out.extend_from_slice(&channels.to_le_bytes());
        }
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "track and codec parameters do not match",
            ));
        }
    }
    let len = out.len() as u64;
    file.write_all(&out)?;
    Ok(len)
}

fn read_header_bytes<R: Read>(reader: &mut R) -> Result<(Header, u64), Error> {
    let mut fixed = [0u8; 4 + 1 + 1 + 4];
    reader.read_exact(&mut fixed)?;
    if &fixed[0..4] != MAGIC {
        return Err(Error::Format("wrong magic"));
    }
    if fixed[4] != VERSION {
        return Err(Error::Format("unsupported version"));
    }
    let kind = fixed[5];
    let part = u32::from_le_bytes([fixed[6], fixed[7], fixed[8], fixed[9]]);
    let mut consumed = fixed.len() as u64;
    let (track, params) = match kind {
        1 => {
            let mut buf = [0u8; 8];
            reader.read_exact(&mut buf)?;
            consumed += 8;
            let width = u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]);
            let height = u32::from_le_bytes([buf[4], buf[5], buf[6], buf[7]]);
            (Track::Video, CodecParams::Video { width, height })
        }
        2..=4 => {
            let mut buf = [0u8; 6];
            reader.read_exact(&mut buf)?;
            consumed += 6;
            let sample_rate = u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]);
            let channels = u16::from_le_bytes([buf[4], buf[5]]);
            let track = match kind {
                2 => Track::ShareSound,
                3 => Track::Mic,
                _ => {
                    let mut len_buf = [0u8; 4];
                    reader.read_exact(&mut len_buf)?;
                    consumed += 4;
                    let len = u32::from_le_bytes(len_buf) as usize;
                    if len > MAX_PERSON_BYTES {
                        return Err(Error::Format("person id is too long"));
                    }
                    let mut id = vec![0u8; len];
                    reader.read_exact(&mut id)?;
                    consumed += len as u64;
                    let id = String::from_utf8(id)
                        .map_err(|_| Error::Format("person id is not UTF-8"))?;
                    Track::Person(id)
                }
            };
            (
                track,
                CodecParams::Audio {
                    sample_rate,
                    channels,
                },
            )
        }
        _ => return Err(Error::Format("unknown track kind")),
    };
    Ok((
        Header {
            track,
            part,
            params,
        },
        consumed,
    ))
}

/// Write one record.
pub(crate) fn write_record(
    file: &mut File,
    time: u64,
    keyframe: bool,
    data: &[u8],
) -> io::Result<u64> {
    if data.len() > MAX_RECORD_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "record is too large",
        ));
    }
    let mut head = [0u8; RECORD_HEAD];
    head[0..4].copy_from_slice(&(data.len() as u32).to_le_bytes());
    head[4..12].copy_from_slice(&time.to_le_bytes());
    head[12] = u8::from(keyframe);
    file.write_all(&head)?;
    file.write_all(data)?;
    Ok((RECORD_HEAD + data.len()) as u64)
}

/// Sequential reader for one recording file.
pub(crate) struct FileReader {
    file: File,
    file_len: u64,
    pos: u64,
}

impl FileReader {
    /// Open a whole file and read its header.
    #[cfg(test)]
    pub fn open(path: &Path) -> Result<Self, Error> {
        Self::open_upto(path, u64::MAX)
    }

    /// Open a file, read its header and ignore everything past `limit` bytes.
    pub fn open_upto(path: &Path, limit: u64) -> Result<Self, Error> {
        let mut file = File::open(path)?;
        let file_len = file.metadata()?.len().min(limit);
        let (_, consumed) = read_header_bytes(&mut file)?;
        Ok(Self {
            file,
            file_len,
            pos: consumed,
        })
    }

    fn read_record_head(&mut self) -> Option<(usize, u64, bool)> {
        let remaining = self.file_len.checked_sub(self.pos)?;
        if remaining < RECORD_HEAD as u64 {
            return None;
        }
        let mut head = [0u8; RECORD_HEAD];
        self.file.read_exact(&mut head).ok()?;
        let len = u32::from_le_bytes([head[0], head[1], head[2], head[3]]) as usize;
        if len > MAX_RECORD_BYTES {
            return None;
        }
        let time = u64::from_le_bytes([
            head[4], head[5], head[6], head[7], head[8], head[9], head[10], head[11],
        ]);
        let keyframe = head[12] & 1 != 0;
        self.pos += RECORD_HEAD as u64;
        if self.pos.checked_add(len as u64)? > self.file_len {
            return None;
        }
        Some((len, time, keyframe))
    }

    /// Like [`Self::next_record`], with where the record's bytes start in the file.
    pub fn next_located(&mut self) -> Option<(u64, Record)> {
        let record = self.next_record()?;
        Some((self.pos - record.data.len() as u64, record))
    }

    /// The next record's time, flag, offset and length, without loading its bytes.
    pub fn next_span(&mut self) -> Option<(u64, bool, u64, u32)> {
        let (len, time, keyframe) = self.read_record_head()?;
        let at = self.pos;
        self.file.seek(SeekFrom::Current(len as i64)).ok()?;
        self.pos += len as u64;
        Some((time, keyframe, at, len as u32))
    }

    /// Read the header of the file at `path`.
    pub fn header(path: &Path) -> Result<Header, Error> {
        Ok(read_header_bytes(&mut File::open(path)?)?.0)
    }

    /// Read the next record. `None` at the end, or at the first torn or corrupt record.
    pub fn next_record(&mut self) -> Option<Record> {
        let (len, time, keyframe) = self.read_record_head()?;
        let mut data = vec![0u8; len];
        self.file.read_exact(&mut data).ok()?;
        self.pos += len as u64;
        Some(Record {
            time,
            keyframe,
            data,
        })
    }

    /// Read the next record's time and flag without loading its bytes. `None` at the end or at
    /// the first torn or corrupt record.
    pub fn next_meta(&mut self) -> Option<(u64, bool)> {
        let (len, time, keyframe) = self.read_record_head()?;
        self.file.seek(SeekFrom::Current(len as i64)).ok()?;
        self.pos += len as u64;
        Some((time, keyframe))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn person_names_roundtrip_unsafe_ids() {
        for id in [
            "plain",
            "a/b",
            "..",
            "with space",
            "emoji \u{1f3a5}",
            "under_score",
            "_h0123456789abcdef0123456789abcdef",
            "x-9",
        ] {
            let encoded = encode_person_file(id);
            assert!(
                encoded
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
            );
            assert_eq!(decode_person_file(&encoded).as_deref(), Some(id));
        }
    }

    #[test]
    fn long_person_id_hashes_and_is_not_decodable() {
        let id = "long/".repeat(200);
        let encoded = encode_person_file(&id);
        assert!(encoded.starts_with("_h"));
        assert!(encoded.len() <= 200);
        assert_eq!(decode_person_file(&encoded), None);
    }

    fn write_small_file(path: &Path) {
        let mut file = File::create(path).unwrap();
        write_header(
            &mut file,
            &Header {
                track: Track::Video,
                part: 0,
                params: CodecParams::Video {
                    width: 640,
                    height: 360,
                },
            },
        )
        .unwrap();
        write_record(&mut file, 100, true, b"first").unwrap();
        write_record(&mut file, 200, false, b"second").unwrap();
    }

    #[test]
    fn torn_last_record_at_every_cut_position() {
        let dir =
            std::env::temp_dir().join(format!("semaphore-replay-torn-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let original = dir.join("original.rec");
        write_small_file(&original);
        let bytes = std::fs::read(&original).unwrap();
        let cut = dir.join("cut.rec");
        for end in 0..=bytes.len() {
            std::fs::write(&cut, &bytes[..end]).unwrap();
            let parsed = match FileReader::open(&cut) {
                Ok(mut reader) => {
                    let mut records = Vec::new();
                    while let Some(record) = reader.next_record() {
                        records.push(record);
                    }
                    records
                }
                Err(_) => Vec::new(),
            };
            if end == bytes.len() {
                assert_eq!(parsed.len(), 2);
            } else if parsed.len() == 2 {
                // Only the exact full length may give both records.
                assert_eq!(end, bytes.len());
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn random_bytes_never_panic() {
        let dir =
            std::env::temp_dir().join(format!("semaphore-replay-random-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("random.rec");
        let mut state = 0x1234_5678_9abc_def0u64;
        for case in 0..40 {
            let len = (case * 37) % 300;
            let mut bytes = Vec::with_capacity(len);
            for _ in 0..len {
                state = state
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                bytes.push((state >> 33) as u8);
            }
            std::fs::write(&path, &bytes).unwrap();
            if let Ok(mut reader) = FileReader::open(&path) {
                while reader.next_record().is_some() {}
                while reader.next_meta().is_some() {}
            }
        }
        // Also a valid header followed by random record bytes.
        let mut file = File::create(&path).unwrap();
        write_header(
            &mut file,
            &Header {
                track: Track::Mic,
                part: 0,
                params: CodecParams::Audio {
                    sample_rate: 48_000,
                    channels: 1,
                },
            },
        )
        .unwrap();
        let mut tail = Vec::new();
        for _ in 0..220 {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            tail.push((state >> 33) as u8);
        }
        file.write_all(&tail).unwrap();
        drop(file);
        let mut reader = FileReader::open(&path).unwrap();
        while reader.next_record().is_some() {}
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn bad_magic_is_an_error() {
        let dir =
            std::env::temp_dir().join(format!("semaphore-replay-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("bad.rec");
        std::fs::write(&path, b"nope").unwrap();
        assert!(FileReader::open(&path).is_err());
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_dir(&dir);
    }
}
