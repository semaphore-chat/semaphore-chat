//! An encrypted file (2.6): `salt 16 ‖ chunks`. The content is cut into chunks of 1,048,576
//! bytes, the last maybe shorter; an empty file is one empty chunk. Each chunk is AES-256-GCM with
//! nonce = 7 zero bytes ‖ chunk number `u32` ‖ 1 if last, else 0, written as ciphertext ‖ tag.
//!
//! Every encryption run draws its own file key and salt, so no nonce is ever used twice.
//!
//! Everybody who can read the message has the file key and could make other content that opens with
//! it. The message therefore also names the SHA-256 of the stored bytes (salt and all chunks).

use crate::{FileKey, Hash, Random, ReadError, Reason, WriteError, drawn, label, labeled};
use aes_gcm::{Aes256Gcm, KeyInit, aead::Aead};
use sha2::{Digest, Sha256};
use std::fmt;
use zeroize::Zeroizing;

/// The length of every chunk of content but the last.
pub const CHUNK_LEN: usize = 1 << 20;
const TAG: usize = 16;
const SALT: usize = 16;

fn chunk_count(size: u64) -> u64 {
    size.div_ceil(CHUNK_LEN as u64).max(1)
}

/// The size on the server of a file of `size` bytes: 16 + size + 16 × chunks. `None` for a size no
/// file can have.
pub fn file_len(size: u64) -> Option<u64> {
    let chunks = chunk_count(size);
    // Chunk numbers are `u32`.
    if chunks > u64::from(u32::MAX) {
        return None;
    }
    size.checked_add(SALT as u64 + TAG as u64 * chunks)
}

fn chunk_cipher(key: &FileKey, salt: &[u8; SALT]) -> Aes256Gcm {
    let mut chunk_key = Zeroizing::new([0; 32]);
    hkdf::Hkdf::<Sha256>::new(Some(salt), key.bytes())
        .expand(&labeled(label::FILE, &[]), chunk_key.as_mut_slice())
        .expect("32 bytes of output");
    Aes256Gcm::new_from_slice(chunk_key.as_slice()).expect("32 bytes")
}

fn nonce(number: u32, last: bool) -> [u8; 12] {
    let mut out = [0; 12];
    out[7..11].copy_from_slice(&number.to_be_bytes());
    out[11] = u8::from(last);
    out
}

/// One encryption run of one file, chunk by chunk.
pub struct FileEncryptor {
    cipher: Aes256Gcm,
    number: u32,
    /// Of the stored bytes so far.
    hash: Sha256,
}

impl fmt::Debug for FileEncryptor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("FileEncryptor(..)")
    }
}

impl FileEncryptor {
    /// A new file key and salt. The key goes inside the message, the salt is written first.
    pub fn new(random: &mut dyn Random) -> (FileKey, [u8; SALT], Self) {
        let salt = *drawn::<SALT>(random);
        let key = FileKey::new(&drawn(random));
        let cipher = chunk_cipher(&key, &salt);
        let hash = Sha256::new_with_prefix(salt);
        (
            key,
            salt,
            Self {
                cipher,
                number: 0,
                hash,
            },
        )
    }

    fn seal(&self, plain: &[u8], last: bool) -> Vec<u8> {
        self.cipher
            .encrypt((&nonce(self.number, last)).into(), plain)
            .expect("a chunk is short")
    }

    /// A chunk that is not the last: exactly [`CHUNK_LEN`] bytes.
    pub fn chunk(&mut self, plain: &[u8]) -> Result<Vec<u8>, WriteError> {
        // The number after this one has to be left for the last chunk.
        if plain.len() != CHUNK_LEN || self.number == u32::MAX - 1 {
            return Err(WriteError::Chunk);
        }
        let out = self.seal(plain, false);
        self.hash.update(&out);
        self.number += 1;
        Ok(out)
    }

    /// The last chunk, empty only for an empty file, and the hash of all stored bytes for the
    /// message.
    pub fn last(mut self, plain: &[u8]) -> Result<(Vec<u8>, Hash), WriteError> {
        if plain.len() > CHUNK_LEN || (plain.is_empty() && self.number > 0) {
            return Err(WriteError::Chunk);
        }
        let out = self.seal(plain, true);
        self.hash.update(&out);
        Ok((out, Hash(self.hash.finalize().into())))
    }
}

/// Encrypt a whole file: its key, the stored bytes and their hash.
pub fn encrypt_file(random: &mut dyn Random, content: &[u8]) -> (FileKey, Vec<u8>, Hash) {
    let (key, salt, mut encryptor) = FileEncryptor::new(random);
    let mut out = salt.to_vec();
    let mut rest = content;
    while rest.len() > CHUNK_LEN {
        let (chunk, after) = rest.split_at(CHUNK_LEN);
        out.extend_from_slice(&encryptor.chunk(chunk).expect("a full chunk"));
        rest = after;
    }
    let (last, hash) = encryptor.last(rest).expect("the rest of a file");
    out.extend_from_slice(&last);
    (key, out, hash)
}

/// Reading one file chunk by chunk. Keep what it gives in a temporary file or in memory, and show
/// or save nothing before [`FileDecryptor::finish`] returned good. A reader that must show content
/// before the end, such as a video player, stops and says so when `finish` refuses the file.
pub struct FileDecryptor {
    cipher: Aes256Gcm,
    number: u32,
    /// Content still to come.
    left: u64,
    done: bool,
    /// Of the stored bytes so far, and what the message says it must come to.
    hash: Sha256,
    expected: Hash,
}

impl fmt::Debug for FileDecryptor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("FileDecryptor(..)")
    }
}

impl FileDecryptor {
    /// Step 1: `stored`, the size on the server, fits `size`, the size the message names. `hash`
    /// is the one the message names.
    pub fn new(
        key: &FileKey,
        hash: &Hash,
        salt: &[u8; SALT],
        size: u64,
        stored: u64,
    ) -> Result<Self, ReadError> {
        if file_len(size) != Some(stored) {
            return Err(ReadError::new(1, Reason::Size));
        }
        Ok(Self {
            cipher: chunk_cipher(key, salt),
            number: 0,
            left: size,
            done: false,
            hash: Sha256::new_with_prefix(salt),
            expected: *hash,
        })
    }

    /// The length on the server of the next chunk, or `None` after the last.
    pub fn next_len(&self) -> Option<usize> {
        (!self.done).then(|| self.left.min(CHUNK_LEN as u64) as usize + TAG)
    }

    /// Step 2: the next chunk opens with its number and last flag.
    pub fn open(&mut self, chunk: &[u8]) -> Result<Vec<u8>, ReadError> {
        if self.next_len() != Some(chunk.len()) {
            return Err(ReadError::new(3, Reason::Chunks));
        }
        let last = self.left <= CHUNK_LEN as u64;
        let plain = self
            .cipher
            .decrypt((&nonce(self.number, last)).into(), chunk)
            .map_err(|_| ReadError::new(2, Reason::Open))?;
        self.hash.update(chunk);
        self.left -= plain.len() as u64;
        self.done = last;
        if !last {
            self.number += 1;
        }
        Ok(plain)
    }

    /// Steps 3 and 4: every chunk was there, and they are the bytes the message names.
    pub fn finish(self) -> Result<(), ReadError> {
        if !self.done {
            return Err(ReadError::new(3, Reason::Chunks));
        }
        if Hash(self.hash.finalize().into()) != self.expected {
            return Err(ReadError::new(4, Reason::FileHash));
        }
        Ok(())
    }
}

/// Decrypt a whole file of `size` bytes with this hash: all of it, or nothing.
pub fn decrypt_file(
    key: &FileKey,
    hash: &Hash,
    size: u64,
    stored: &[u8],
) -> Result<Vec<u8>, ReadError> {
    let Some((salt, mut rest)) = stored.split_first_chunk::<SALT>() else {
        return Err(ReadError::new(1, Reason::Size));
    };
    let mut reader = FileDecryptor::new(key, hash, salt, size, stored.len() as u64)?;
    let mut out = Vec::with_capacity(rest.len());
    while let Some(length) = reader.next_len() {
        let (chunk, after) = rest.split_at(length);
        out.extend_from_slice(&reader.open(chunk)?);
        rest = after;
    }
    reader.finish()?;
    Ok(out)
}
