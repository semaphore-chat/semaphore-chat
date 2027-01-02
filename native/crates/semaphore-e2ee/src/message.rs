//! A sealed message or set of reactions (2.5).
//!
//! | at | bytes | field |
//! |---:|---:|---|
//! | 0 | 1 | version, 1 |
//! | 1 | 1 | kind: 1 message, 2 reactions |
//! | 2 | 1 | place, 1 |
//! | 3 | 16 | chat id |
//! | 19 | 16 | author's user id |
//! | 35 | 16 | author's device id |
//! | 51 | 16 | message id |
//! | 67 | 4 | revision |
//! | 71 | 32 | key ref |
//! | 103 | 12 | nonce |
//! | 115 | n + 16 | AES-256-GCM, `aad` = `L(message body)` ‖ bytes 0 to 114 |
//! | last | 64 | `Sign(message; everything before)` |
//!
//! The content is `u32` length ‖ JSON ‖ zeros up to the next multiple of 256.

use crate::header::{PLACE_DM, check_place};
use crate::json::{self, MAX_WHOLE};
use crate::text::{base64url, from_base64url};
use crate::{
    ChatId, DeviceId, FileId, Hash, Header, MessageId, Random, ReadError, Reason, SendingKey,
    SigningKey, UserId, WriteError, drawn, label, labeled, verify,
};
use aes_gcm::{
    Aes256Gcm, KeyInit,
    aead::{Aead, Payload},
};
use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error};
use serde_json::Value;
use std::{fmt, io};
use zeroize::{Zeroize, Zeroizing};

const VERSION: u8 = 1;
const BODY_VERSION: u64 = 1;
const HEAD: usize = 115;
const TAG: usize = 16;
const SIGNATURE: usize = 64;
const BLOCK: usize = 256;
const MAX_CONTENT: usize = 48_896;
const MAX_JSON: usize = MAX_CONTENT - 4;
const OVERHEAD: usize = HEAD + TAG + SIGNATURE;
/// `shared/src/messageLimits.ts`: code points of the text, and spans.
const MAX_TEXT: usize = 4000;
const MAX_SPANS: usize = 1000;
const MAX_FILES: usize = 10;
const MAX_NAME: usize = 255;
const MAX_REACTIONS: usize = 20;
const MAX_REACTION: usize = 64;

/// What a sealed row holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum SealedKind {
    Message = 1,
    Reactions = 2,
}

/// A file's key: 32 random bytes, carried inside the message. Wiped on drop and never printed.
pub struct FileKey {
    bytes: [u8; 32],
}

impl FileKey {
    pub(crate) fn new(bytes: &[u8; 32]) -> Self {
        Self { bytes: *bytes }
    }
}

impl FileKey {
    pub(crate) fn bytes(&self) -> &[u8; 32] {
        &self.bytes
    }
}

impl Clone for FileKey {
    fn clone(&self) -> Self {
        Self::new(&self.bytes)
    }
}

impl PartialEq for FileKey {
    fn eq(&self, other: &Self) -> bool {
        self.bytes == other.bytes
    }
}

impl Eq for FileKey {}

impl fmt::Debug for FileKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("FileKey(..)")
    }
}

impl Drop for FileKey {
    fn drop(&mut self) {
        self.bytes.zeroize();
    }
}

impl Serialize for FileKey {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let text = Zeroizing::new(base64url(&self.bytes));
        serializer.serialize_str(&text)
    }
}

impl<'de> Deserialize<'de> for FileKey {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = Zeroizing::new(String::deserialize(deserializer)?);
        let bytes = from_base64url(&text).ok_or_else(|| D::Error::custom("not base64url"))?;
        let bytes = <&[u8; 32]>::try_from(bytes.as_slice())
            .map_err(|_| D::Error::custom("not 32 bytes"))?;
        Ok(Self::new(bytes))
    }
}

/// One span of a message, with the fields of `CreateMessageSpanDto`. `null` counts as absent.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Span {
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub special_kind: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub community_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub channel_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub alias_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub emoji_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bold: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub italic: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub strikethrough: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<bool>,
}

/// A file's small picture: a second file with its own key.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Thumb {
    pub id: FileId,
    pub key: FileKey,
    /// SHA-256 of the stored bytes, as the encryption run returned it.
    pub hash: Hash,
    pub size: u64,
}

/// A file a message carries.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileRef {
    pub id: FileId,
    pub key: FileKey,
    /// SHA-256 of the stored bytes, as the encryption run returned it.
    pub hash: Hash,
    /// As the sender wrote it; reading drops only path parts and control characters, so it is not
    /// safe to show or save as it is. To show it, strip direction characters. To save under it,
    /// use the app's safe file name. It may be empty.
    pub name: String,
    /// The sender's word. It only picks how to show the file.
    pub mime: String,
    /// The size before encryption.
    pub size: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thumb: Option<Thumb>,
}

/// A message body, without its `v`.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Body {
    pub spans: Vec<Span>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reply_to: Option<MessageId>,
    #[serde(
        default,
        deserialize_with = "null_as_empty",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub files: Vec<FileRef>,
}

fn null_as_empty<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<FileRef>, D::Error> {
    Option::<Vec<FileRef>>::deserialize(deserializer).map(Option::unwrap_or_default)
}

// What people write is never printed.
impl fmt::Debug for Span {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Span(..)")
    }
}

impl fmt::Debug for FileRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("FileRef(..)")
    }
}

impl fmt::Debug for Body {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Body(..)")
    }
}

/// What a sealed row holds.
#[derive(Clone, PartialEq, Eq)]
pub enum Content {
    Message(Body),
    /// All reactions of one person on one message.
    Reactions(Vec<String>),
}

impl fmt::Debug for Content {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Message(_) => "Message(..)",
            Self::Reactions(_) => "Reactions(..)",
        })
    }
}

impl Content {
    pub fn kind(&self) -> SealedKind {
        match self {
            Self::Message(_) => SealedKind::Message,
            Self::Reactions(_) => SealedKind::Reactions,
        }
    }

    /// Whether this can be sealed: within the limits of a message, and its JSON fits in one.
    /// [`seal_message`] refuses exactly what this says no to for its content.
    pub fn fits(&self) -> bool {
        self.within_limits() && self.to_json().is_some()
    }

    /// The limits of 2.5, for the sender and the reader.
    fn within_limits(&self) -> bool {
        match self {
            Self::Message(body) => {
                body.spans.len() <= MAX_SPANS
                    && text_length(&body.spans) <= MAX_TEXT
                    && body.files.len() <= MAX_FILES
                    && !(body.spans.is_empty() && body.files.is_empty())
                    && body.files.iter().all(|file| {
                        file.name.chars().count() <= MAX_NAME
                            && file.size <= MAX_WHOLE
                            && file.thumb.as_ref().is_none_or(|t| t.size <= MAX_WHOLE)
                    })
            }
            Self::Reactions(emoji) => {
                emoji.len() <= MAX_REACTIONS
                    && emoji.iter().enumerate().all(|(i, one)| {
                        !one.is_empty()
                            && one.chars().count() <= MAX_REACTION
                            && !emoji[..i].contains(one)
                    })
            }
        }
    }

    /// The JSON, or `None` if it is longer than a message holds. It carries file keys, so it is
    /// written into one buffer of the full size, which is wiped: none is left behind by growing.
    fn to_json(&self) -> Option<Zeroizing<Vec<u8>>> {
        #[derive(Serialize)]
        struct Message<'a> {
            v: u64,
            #[serde(flatten)]
            body: &'a Body,
        }
        #[derive(Serialize)]
        struct Reactions<'a> {
            v: u64,
            emoji: &'a [String],
        }
        let v = BODY_VERSION;
        let mut out = Bounded(Zeroizing::new(Vec::with_capacity(MAX_JSON)));
        match self {
            Self::Message(body) => serde_json::to_writer(&mut out, &Message { v, body }),
            Self::Reactions(emoji) => serde_json::to_writer(&mut out, &Reactions { v, emoji }),
        }
        // Strings and numbers serialize, so only a full buffer fails.
        .ok()?;
        Some(out.0)
    }

    /// Steps 7 and 8 on the JSON: `v` first, then the shape, then the limits.
    fn from_json(kind: SealedKind, json: Value) -> Result<Self, ReadError> {
        if json.get("v").and_then(Value::as_u64) != Some(BODY_VERSION) {
            return Err(ReadError::new(7, Reason::BodyVersion));
        }
        let shape = || ReadError::new(8, Reason::Json);
        let mut content = match kind {
            SealedKind::Message => {
                // Serde would also read a struct from an array; other readers do not.
                let objects = |name: &str| {
                    json.get(name)
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                };
                let files_ok = objects("files").all(|file| {
                    file.is_object()
                        && file
                            .get("thumb")
                            .is_none_or(|t| t.is_object() || t.is_null())
                });
                if !objects("spans").all(Value::is_object) || !files_ok {
                    return Err(shape());
                }
                Self::Message(serde_json::from_value(json).map_err(|_| shape())?)
            }
            SealedKind::Reactions => {
                let emoji = json.get("emoji").cloned().ok_or_else(shape)?;
                Self::Reactions(serde_json::from_value(emoji).map_err(|_| shape())?)
            }
        };
        if !content.within_limits() {
            return Err(ReadError::new(8, Reason::Limits));
        }
        if let Self::Message(body) = &mut content {
            for file in &mut body.files {
                file.name = clean_name(&file.name);
            }
        }
        Ok(content)
    }
}

/// Takes [`MAX_JSON`] bytes and never grows.
struct Bounded(Zeroizing<Vec<u8>>);

impl io::Write for Bounded {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > MAX_JSON - self.0.len() {
            return Err(io::ErrorKind::WriteZero.into());
        }
        self.0.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// A file name without path parts and control characters.
fn clean_name(name: &str) -> String {
    let last = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let clean: String = last.chars().filter(|c| !c.is_control()).collect();
    if clean == "." || clean == ".." {
        String::new()
    } else {
        clean
    }
}

/// Code points of the text the spans produce, as `messageTextLength` counts them.
fn text_length(spans: &[Span]) -> usize {
    spans
        .iter()
        .map(|span| {
            let text = span.text.as_deref().unwrap_or_default();
            let count = text.chars().count();
            let or_id = |id: &Option<String>| match id {
                Some(id) if text.is_empty() && !id.is_empty() => 1 + id.chars().count(),
                _ => count,
            };
            match span.kind.as_str() {
                "USER_MENTION" => or_id(&span.user_id),
                "COMMUNITY_MENTION" => or_id(&span.community_id),
                "ALIAS_MENTION" => or_id(&span.alias_id),
                "SPECIAL_MENTION" => {
                    // The longer of the text and `@kind`, compared in UTF-16 units as shared does.
                    let drawn = format!("@{}", span.special_kind.as_deref().unwrap_or_default());
                    if text.encode_utf16().count() > drawn.encode_utf16().count() {
                        count
                    } else {
                        drawn.chars().count()
                    }
                }
                "CHANNEL_MENTION" => "#unknown-channel".len(),
                _ => count,
            }
        })
        .sum()
}

fn is_random_uuid(id: MessageId) -> bool {
    id.0[6] >> 4 == 4 && id.0[8] >> 6 == 2
}

fn cipher(key: &SendingKey) -> Aes256Gcm {
    Aes256Gcm::new_from_slice(&key.bytes).expect("32 bytes")
}

/// Seal a message or reactions under the sending key of `header`, with a new nonce. Chat, author
/// and key ref come from the header, so they cannot disagree with it.
///
/// A key may seal at most 5,000 of these (3.4); counting them is the caller's job.
pub fn seal_message(
    random: &mut dyn Random,
    writer: &SigningKey,
    header: &Header,
    key: &SendingKey,
    message: MessageId,
    revision: u32,
    content: &Content,
) -> Result<Vec<u8>, WriteError> {
    if writer.public() != header.writer() {
        return Err(WriteError::NotTheWriter);
    }
    if key.key_id() != header.key_id() {
        return Err(WriteError::WrongKey);
    }
    if content.kind() == SealedKind::Message && !is_random_uuid(message) {
        return Err(WriteError::MessageId);
    }
    if !content.within_limits() {
        return Err(WriteError::Limits);
    }
    let json = content.to_json().ok_or(WriteError::TooLong)?;
    let mut padded = Zeroizing::new(vec![0; (4 + json.len()).next_multiple_of(BLOCK)]);
    padded[..4].copy_from_slice(&(json.len() as u32).to_be_bytes());
    padded[4..4 + json.len()].copy_from_slice(&json);

    let nonce = drawn::<12>(random);
    let mut out = vec![VERSION, content.kind() as u8, PLACE_DM];
    out.extend_from_slice(&header.chat().0);
    out.extend_from_slice(&header.user().0);
    out.extend_from_slice(&header.device().0);
    out.extend_from_slice(&message.0);
    out.extend_from_slice(&revision.to_be_bytes());
    out.extend_from_slice(&header.key_ref().0);
    out.extend_from_slice(nonce.as_slice());
    let sealed = cipher(key)
        .encrypt(
            (&*nonce).into(),
            Payload {
                msg: &padded,
                aad: &labeled(label::MESSAGE_BODY, &out),
            },
        )
        .expect("content is short");
    out.extend_from_slice(&sealed);
    let signature = writer.sign_labeled(label::MESSAGE, &out);
    out.extend_from_slice(&signature);
    Ok(out)
}

/// Where a sealed row came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Expected {
    pub kind: SealedKind,
    pub chat: ChatId,
    pub message: MessageId,
    pub revision: u32,
    /// The row's author, or `None` because the account is gone.
    pub row_author: Option<UserId>,
    /// The author this id was shown under before, if it was.
    pub shown_author: Option<UserId>,
}

/// A sealed row that passed steps 1 and 2. Nothing but the name of its key can be read from it
/// until [`Unopened::open`] passed the rest.
#[derive(Clone, Copy)]
pub struct Unopened<'a> {
    bytes: &'a [u8],
    kind: SealedKind,
}

impl fmt::Debug for Unopened<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Unopened(..)")
    }
}

/// A good message or set of reactions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Opened {
    pub author: UserId,
    pub device: DeviceId,
    pub content: Content,
}

fn array<const N: usize>(bytes: &[u8], at: usize) -> [u8; N] {
    bytes[at..at + N].try_into().expect("size was checked")
}

/// Steps 1 and 2 of 2.5.
pub fn read_message<'a>(bytes: &'a [u8], expected: &Expected) -> Result<Unopened<'a>, ReadError> {
    let refuse = |step, reason| Err(ReadError::new(step, reason));

    // Step 1: version, size, content length, kind, place.
    match bytes.first() {
        None => return refuse(1, Reason::Size),
        Some(&VERSION) => {}
        Some(&other) => return refuse(1, Reason::Version(other)),
    }
    if !(OVERHEAD + BLOCK..=OVERHEAD + MAX_CONTENT).contains(&bytes.len())
        || !(bytes.len() - OVERHEAD).is_multiple_of(BLOCK)
    {
        return refuse(1, Reason::Size);
    }
    let kind = match bytes[1] {
        1 => SealedKind::Message,
        2 => SealedKind::Reactions,
        other => return refuse(1, Reason::Kind(other)),
    };
    if kind != expected.kind {
        return refuse(1, Reason::WrongKind);
    }
    check_place(1, bytes[2])?;

    // Step 2: the row it came in.
    if ChatId(array(bytes, 3)) != expected.chat {
        return refuse(2, Reason::Chat);
    }
    if MessageId(array(bytes, 51)) != expected.message
        || u32::from_be_bytes(array(bytes, 67)) != expected.revision
    {
        return refuse(2, Reason::Row);
    }
    let author = UserId(array(bytes, 19));
    if [expected.row_author, expected.shown_author]
        .iter()
        .flatten()
        .any(|known| *known != author)
    {
        return refuse(2, Reason::Author);
    }
    Ok(Unopened { bytes, kind })
}

impl Unopened<'_> {
    pub fn key_ref(&self) -> Hash {
        Hash(array(self.bytes, 71))
    }

    /// Steps 3 to 8, with the checked header for [`Unopened::key_ref`] and its sending key.
    pub fn open(&self, header: &Header, key: &SendingKey) -> Result<Opened, ReadError> {
        let refuse = |step, reason| Err(ReadError::new(step, reason));
        let bytes = self.bytes;
        let author = UserId(array(bytes, 19));
        let device = DeviceId(array(bytes, 35));

        // Step 3: it is this row's header.
        if header.key_ref() != self.key_ref()
            || header.chat() != ChatId(array(bytes, 3))
            || header.user() != author
            || header.device() != device
        {
            return refuse(3, Reason::Header);
        }

        // Step 4: the signature of the device that wrote the header.
        let (signed, signature) = bytes.split_at(bytes.len() - SIGNATURE);
        verify(
            header.writer().as_bytes(),
            label::MESSAGE,
            signed,
            signature.try_into().expect("64 bytes"),
        )
        .map_err(|error| ReadError::new(4, Reason::Signature(error)))?;

        // Step 5: the sending key.
        if key.key_id() != header.key_id() {
            return refuse(5, Reason::KeyId);
        }

        // Step 6: decrypts, the length fits, the rest is zeros, an object by the JSON rules.
        let nonce: [u8; 12] = array(bytes, 103);
        let padded = cipher(key)
            .decrypt(
                (&nonce).into(),
                Payload {
                    msg: &signed[HEAD..],
                    aad: &labeled(label::MESSAGE_BODY, &signed[..HEAD]),
                },
            )
            .map(Zeroizing::new)
            .map_err(|_| ReadError::new(6, Reason::Open))?;
        let length = u32::from_be_bytes(array(&padded, 0)) as usize;
        if length > MAX_JSON || (4 + length).next_multiple_of(BLOCK) != padded.len() {
            return refuse(6, Reason::Padding);
        }
        if padded[4 + length..].iter().any(|byte| *byte != 0) {
            return refuse(6, Reason::Padding);
        }
        let json = json::object(&padded[4..4 + length]).ok_or(ReadError::new(6, Reason::Json))?;

        Ok(Opened {
            author,
            device,
            content: Content::from_json(self.kind, json)?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_json_never_leaves_its_first_buffer() {
        let short = Content::Reactions(vec!["x".to_owned()]).to_json().unwrap();
        assert_eq!(short.capacity(), MAX_JSON);
        let span = |length| Span {
            kind: "k".repeat(length),
            ..Span::default()
        };
        let body = |length| {
            Content::Message(Body {
                spans: vec![span(length)],
                ..Body::default()
            })
        };
        let empty = body(0).to_json().unwrap().len();
        let full = body(MAX_JSON - empty).to_json().unwrap();
        assert_eq!((full.len(), full.capacity()), (MAX_JSON, MAX_JSON));
        assert!(body(MAX_JSON - empty + 1).to_json().is_none());
    }

    /// `fits` at each limit, on both sides of it.
    #[test]
    fn what_fits() {
        let span = |text: usize| Span {
            kind: "PLAINTEXT".to_owned(),
            text: Some("x".repeat(text)),
            ..Span::default()
        };
        let fits = |spans| {
            Content::Message(Body {
                spans,
                ..Body::default()
            })
            .fits()
        };
        assert!(!fits(Vec::new()), "nothing to send");
        assert!(fits(vec![span(MAX_TEXT)]));
        assert!(!fits(vec![span(MAX_TEXT + 1)]));
        assert!(fits(vec![span(1); MAX_SPANS]));
        assert!(!fits(vec![span(1); MAX_SPANS + 1]));
        // Within every count, and too long as JSON.
        let long = Span {
            user_id: Some("u".repeat(MAX_JSON)),
            ..span(1)
        };
        assert!(!fits(vec![long]));
    }
}
