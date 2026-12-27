//! `Core::e2ee`: where this device stands with encrypted chats.

pub use semaphore_e2ee::Role as E2eeRole;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct E2eeView {
    pub phase: E2eePhase,
    /// This device's id, once it has keys.
    pub device_id: Option<String>,
    /// The devices on my list.
    pub devices: Vec<E2eeDevice>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum E2eePhase {
    /// Signed out, or the server has no encrypted chats.
    #[default]
    Off,
    Starting,
    /// Another of my devices has to let this one in.
    Waiting,
    Listed,
    Stopped(E2eeStopped),
    Unavailable(E2eeUnavailable),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum E2eeStopped {
    StartedOver,
    Forked,
    Removed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum E2eeUnavailable {
    KeysUnreadable,
    KeysMissing,
    StateMissing,
    StateDamaged,
    TooNew,
    OtherRun,
    CannotSave,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct E2eeDevice {
    pub id: String,
    /// The session it was last seen in.
    pub session_id: Option<String>,
    pub role: E2eeRole,
    pub this_device: bool,
    /// The device that let it in.
    pub added_by: String,
    pub removing: bool,
}
