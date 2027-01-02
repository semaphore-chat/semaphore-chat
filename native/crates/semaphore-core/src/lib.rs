//! The client core: state and lifecycle, with no UI framework and no OS dependency.
//!
//! The public API stays binding-friendly so UniFFI or similar can expose it to SwiftUI
//! and Compose later: owned records and enums, no lifetimes or generics, callback traits
//! for anything pushed out. A UI reads the records in [`model`] and calls [`Core`]; generated
//! wire types and `serde_json` values stay behind that line.

pub mod auth_forms;
pub mod backend;
pub mod cache;
pub mod channel_presets;
pub mod channel_slowmode;
pub mod client;
pub mod commands;
pub mod community_forms;
pub mod compat;
pub mod composer;
pub mod custom_links;
pub mod deep_links;
pub mod e2ee;
pub mod emoji;
pub mod entrance;
pub mod events;
pub mod friends;
pub mod inbox;
pub mod invites;
pub mod lifecycle;
pub mod link_code;
pub mod links;
pub mod model;
pub mod moderation;
pub mod notify;
pub mod password;
mod pkce;
pub mod platform;
pub mod player;
pub mod qr;
pub mod realtime;
pub mod reception;
pub mod redact;
pub mod resync;
pub mod retry;
#[cfg(feature = "fixtures")]
pub mod scenario;
pub mod send;
pub mod servers;
pub mod socketio;
pub mod store;
pub mod text;
pub mod trimmer;
pub mod uploads;
pub mod voice_bitrate;
pub mod wording;

pub use cache::{CacheEntry, QueryCache, QueryKey};
pub use client::{Core, Services};
pub use e2ee::{Closed, E2eeRow};
pub use lifecycle::{ConnectionState, NetworkState, ResyncPlan};
pub use platform::{CoreError, CoreEvent, EventSink, ReadMark};
