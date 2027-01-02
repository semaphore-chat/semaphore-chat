//! Encrypted chats in the core: what was sent sealed, opened.
//!
//! - [`opened`]: the overlay. Stores keep exactly what the server sent; the opened text lives
//!   beside them by chat and message id and is used when a row is drawn.
//! - [`records`]: which chats' on/off records are to be read, the record a device signs, and the
//!   calls for the apps. The engine's part is `engine/records.rs`.
//! - [`keys`]: the sending keys, what is checked of one the server gives, and the device lists
//!   and headers that takes.
//!
//! Opened text and keys are only in memory, never logged, and gone with the session. The
//! engine's part, which asks for keys, is `engine/opening.rs`.

pub(crate) mod keys;
pub(crate) mod opened;
pub(crate) mod records;
