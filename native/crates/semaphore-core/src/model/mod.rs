//! View models: what a UI renders. Frozen by U0, so UI units can build against them before core
//! is real. Change one only with the coordinator's agreement, because every UI unit reads them.
//!
//! All owned, no lifetimes or generics, so UniFFI can export them as records.
//!
//! Split by area; every type is re-exported here, so `model::X` is the path to use.

mod account;
mod actions;
mod admin;
mod call_controls;
mod call_notice;
mod calls;
mod common;
mod communities;
mod device_link;
mod diagnostics;
mod dms;
mod e2ee;
mod files;
mod gifs;
mod instance_admin;
mod messages;
mod moderation;
mod notify;
mod onboarding;
mod permission_catalog;
mod profile;
mod reading;
mod remote_content;
mod replay;
mod roles;
mod row_facts;
mod session;
mod social;
mod soundboard;
pub mod themes;
mod voice;

pub use account::*;
pub use actions::*;
pub use admin::*;
pub use call_controls::*;
pub use call_notice::*;
pub use calls::*;
pub use common::*;
pub use communities::*;
pub use device_link::*;
pub use diagnostics::*;
pub use dms::*;
pub use e2ee::*;
pub use files::*;
pub use gifs::*;
pub use instance_admin::*;
pub use messages::*;
pub use moderation::*;
pub use notify::*;
pub use onboarding::*;
pub use permission_catalog::*;
pub use profile::*;
pub use reading::*;
pub use remote_content::*;
pub use replay::*;
pub use roles::*;
pub use row_facts::*;
pub use session::*;
pub use social::*;
pub use soundboard::*;
pub use themes::{CustomLook, CustomPick, ThemeLook, ThemePick, ThemeSettings, ThemeStrength};
pub use voice::*;
