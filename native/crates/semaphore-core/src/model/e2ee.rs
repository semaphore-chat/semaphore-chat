//! `Core::e2ee`: where this device stands with encrypted chats.

pub use semaphore_e2ee::Role as E2eeRole;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct E2eeView {
    pub phase: E2eePhase,
    /// This device's id, once it has keys.
    pub device_id: Option<String>,
    /// The devices on my list.
    pub devices: Vec<E2eeDevice>,
    /// Devices of mine that wait for a yes or a no from this one.
    pub waiting: Vec<E2eeWaiting>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct E2eeWaiting {
    pub id: String,
    pub session_id: Option<String>,
    /// The session's device name, once the server has said.
    pub name: Option<String>,
    pub signed_in_at_ms: Option<u64>,
    pub ask: E2eeAsk,
    /// Which keys this entry stands for: a yes hands it back.
    pub shown: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum E2eeAsk {
    Ask,
    /// There is no room for another device.
    Full,
    /// My own list is in doubt: new devices have to wait.
    Doubt,
}

/// The choice made when signing out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum E2eeSignOut {
    /// "Sign out", before any question.
    Ask,
    /// "Sign out and keep this device's keys".
    Keep,
    /// "Sign out and delete them".
    Delete,
}

/// How a tap went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum E2eeAnswer {
    Taken,
    /// What the person saw is no longer so.
    Stale,
    Doubt,
    Full,
    Failed,
    /// Begun and not ended yet; the view says how it went.
    Underway,
    /// Signing out: nothing was changed, ask which way.
    LastDevice,
    /// Signing out: older messages are still to be sent; nothing was changed, ask which way.
    SendingHistory,
    /// Signing out: sign out, this device keeps its keys and stays on the list.
    KeptKeys,
    /// Start over needs the password; `warn` if older messages would be lost.
    NeedsProof {
        warn: bool,
    },
    WrongPassword,
    /// This device's clock and the server's are more than a day apart.
    ClockWrong,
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
