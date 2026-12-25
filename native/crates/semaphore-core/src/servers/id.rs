//! [`ServerId`], and notification tags that carry one.

use serde::{Deserialize, Serialize};
use std::fmt;

/// A server's name on this device: 16 random hex digits. Never sent to a server.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct ServerId(String);

impl ServerId {
    /// `None` if the OS has no random bytes to give.
    pub fn random() -> Option<Self> {
        let mut bytes = [0u8; 8];
        getrandom::fill(&mut bytes).ok()?;
        Some(Self(format!("{:016x}", u64::from_be_bytes(bytes))))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for ServerId {
    type Error = &'static str;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        let hex = |byte: u8| matches!(byte, b'0'..=b'9' | b'a'..=b'f');
        if text.len() == 16 && text.bytes().all(hex) {
            Ok(Self(text))
        } else {
            Err("a server id is 16 hex digits")
        }
    }
}

impl From<ServerId> for String {
    fn from(id: ServerId) -> Self {
        id.0
    }
}

impl fmt::Display for ServerId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A notification tag that names its server: `<ServerId>/<tag>`.
pub fn scoped_tag(server: &ServerId, tag: &str) -> String {
    format!("{server}/{tag}")
}

/// [`scoped_tag`]'s two parts. `None`: a tag that names no server.
pub fn split_tag(scoped: &str) -> Option<(ServerId, &str)> {
    let (server, tag) = scoped.split_once('/')?;
    Some((ServerId::try_from(server.to_owned()).ok()?, tag))
}
