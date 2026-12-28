//! A scan of a sign-in code counts as the yes (2.9). The device that signs in makes its keys
//! before it has a session and sends their public halves with the code's claim; the device that
//! showed the code remembers them when its person approves, and lets exactly that device in when
//! it turns up waiting. Nothing signs the note: it is as good as the server's word.
//!
//! Both halves are kept in memory only. An approval is used once, and ends ten minutes after it
//! by the monotonic clock or by the wall clock, whichever says so first: only the second counts
//! the time a computer sleeps.

use std::time::Duration;

use semaphore_e2ee::{DeviceNote, base64url};
use semaphore_wire::types as wire;
use tokio::time::Instant;

use super::account::Pair;
use super::store::Account;

/// How long after the approval the device may turn up.
const LIFE: Duration = Duration::from_secs(600);

/// The device a code of this one is signing in.
#[derive(Clone)]
pub(crate) struct Expected {
    who: Account,
    note: DeviceNote,
    /// Send it the older messages too.
    pub older: bool,
    until: Instant,
    until_ms: u64,
}

impl Expected {
    pub fn new(who: Account, note: DeviceNote, older: bool, now_ms: u64) -> Self {
        Self {
            who,
            note,
            older,
            until: Instant::now() + LIFE,
            until_ms: now_ms.saturating_add(LIFE.as_millis() as u64),
        }
    }

    pub fn still_stands(&self, who: &Account, now_ms: u64) -> bool {
        self.who == *who && Instant::now() <= self.until && now_ms <= self.until_ms
    }

    /// Whether a waiting device has exactly the noted keys.
    pub fn is_for(&self, row: &wire::EeDeviceDto) -> bool {
        row.sign_key == base64url(self.note.sign.as_bytes())
            && row.seal_key == base64url(self.note.seal.as_bytes())
    }
}

/// The keys a device made for its claim, for the engine once it is signed in.
pub(crate) struct Made {
    pub who: Account,
    pub pair: Pair,
    /// The sign-in attempt they were made for.
    pub attempt: u64,
}

/// The note that says which keys `pair` is, as `deviceNote` carries it.
pub(crate) fn note_of(pair: &Pair) -> String {
    DeviceNote {
        sign: pair.signing_key().public(),
        seal: pair.seal_secret().public(),
    }
    .to_text()
}
