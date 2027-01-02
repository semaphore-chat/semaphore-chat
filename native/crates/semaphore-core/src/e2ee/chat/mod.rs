//! Encrypted chats in the core: what was sent sealed, opened.
//!
//! - [`opened`]: the overlay. Stores keep exactly what the server sent; the opened text lives
//!   beside them by chat and message id and is used when a row is drawn.
//! - [`keys`]: the sending keys, what is checked of one the server gives, and the device lists
//!   and headers that takes.
//!
//! Opened text and keys are only in memory, never logged, and gone with the session. The
//! engine's part, which asks for keys, is `engine/opening.rs`.

pub(crate) mod keys;
pub(crate) mod opened;
