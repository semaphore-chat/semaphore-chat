//! `Core::e2ee`: where this device stands with encrypted chats.

use std::fmt;

use zeroize::Zeroizing;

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
    /// What to ask about one of them now.
    pub question: Option<E2eeQuestion>,
    /// What to tell. Each stays until [`Core::e2ee_dismiss`](crate::Core::e2ee_dismiss).
    pub notices: Vec<E2eeNotice>,
    /// The sentence for this phase.
    pub line: Option<String>,
    /// Whether "Try again" ([`Core::e2ee_retry`](crate::Core::e2ee_retry)) can help.
    pub can_retry: bool,
    /// Where my recovery key stands. It is not one of `devices`.
    pub recovery: E2eeRecovery,
    /// The older messages of this device itself; `None`: nothing to say.
    pub older: Option<E2eeOlder>,
    /// The buttons that lead out of this phase, in order.
    pub ways_out: Vec<E2eeWayOut>,
    /// With [`E2eeWayOut::UseServerDevices`]: what that button is drawn from. Hand it back to
    /// [`Core::e2ee_use_server_devices`](crate::Core::e2ee_use_server_devices).
    pub doubt: Option<String>,
}

/// One way out of a state this device can't go on in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum E2eeWayOut {
    /// "Use your recovery key": [`Core::e2ee_recover`](crate::Core::e2ee_recover). It is there
    /// only while my list has a recovery key, so a "Start over" beside it says that the key
    /// would stop working.
    UseRecoveryKey,
    /// "Start over": [`Core::e2ee_start_over`](crate::Core::e2ee_start_over). On a stopped
    /// device it is "It wasn't me": change the password first.
    StartOver,
    /// "That was me": [`Core::e2ee_that_was_me`](crate::Core::e2ee_that_was_me).
    ThatWasMe,
    /// "Use the devices the server has now":
    /// [`Core::e2ee_use_server_devices`](crate::Core::e2ee_use_server_devices).
    UseServerDevices,
    /// "Set up again": [`Core::e2ee_set_up_again`](crate::Core::e2ee_set_up_again), after a
    /// question. With `deletes_keys` the question says that this device's keys are deleted.
    SetUpAgain { deletes_keys: bool },
}

/// Where this device stands with the older messages a recovery key brings back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum E2eeOlder {
    /// Some are not here: "Some older messages aren't here yet. Type your recovery key again to
    /// get them."
    ///
    /// Making a new recovery key and removing this one stay allowed. While this shows, a screen
    /// says "Some older messages aren't here yet. Type your recovery key first, or you may lose
    /// them." ([`words::RECOVERY_OLDER_FIRST`](crate::e2ee::words::RECOVERY_OLDER_FIRST))
    /// before either.
    NeedsRecoveryKey,
    /// They are arriving.
    ComingBack,
    /// They are being moved from this device's earlier keys to its new ones, by itself.
    Moving,
    /// They are here, but for the ones that could not be opened, or did not arrive before what
    /// held them was taken off the list, if `some_missing`. Shown until
    /// [`Core::e2ee_older_seen`](crate::Core::e2ee_older_seen) closes it.
    Back { some_missing: bool },
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum E2eeRecovery {
    /// None can be made now: this device is not on its list, or the list is in doubt.
    #[default]
    Unavailable,
    /// `offer`: ask for one now.
    None { offer: bool },
    /// Typed back, and not on the list yet.
    TurningOn,
    /// On; older messages are still being added to it.
    Saving { id: String },
    On {
        id: String,
        /// How much of the older messages this device put into it.
        older: E2eeRecoveryOlder,
        /// Whether to offer "Add older messages from this device", which is
        /// [`Core::e2ee_send_older`](crate::Core::e2ee_send_older) with `id`.
        can_add_older: bool,
    },
}

/// What a recovery key that is on holds of the older messages, as far as this device knows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum E2eeRecoveryOlder {
    /// This device added them and none was missing: "Your recovery key is ready."
    All,
    /// This device added them and some could not be.
    SomeMissing,
    /// This device never added them, for instance as another one made the key.
    Unknown,
}

/// A new recovery key as the person writes it down. Wiped on drop, never printed by `Debug`.
pub struct RecoveryText(Zeroizing<String>);

impl RecoveryText {
    pub(crate) fn new(text: Zeroizing<String>) -> Self {
        Self(text)
    }

    /// 8 groups of 4, with dashes.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for RecoveryText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("RecoveryText(..)")
    }
}

/// What [`Core::e2ee_recovery_make`](crate::Core::e2ee_recovery_make) came to.
#[derive(Debug)]
pub enum E2eeRecoveryMade {
    /// The only time the key is given. `draft` goes back with the last two groups.
    Shown {
        draft: u64,
        key: RecoveryText,
        /// There is a recovery key, which this one would end.
        replaces: bool,
    },
    No(E2eeAnswer),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct E2eeNotice {
    pub key: String,
    pub text: String,
    /// The words of a button that opens my devices.
    pub action: Option<String>,
    /// A warning: it is drawn as one and stays until the person closes it.
    pub danger: bool,
}

/// "New sign-in. Is this you?". A button is drawn when its words are there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct E2eeQuestion {
    pub device: String,
    /// Goes up whenever what is asked or the buttons change. A yes hands it back.
    pub revision: u64,
    pub title: String,
    pub name: String,
    /// "Signed in just now".
    pub signed_in: Option<String>,
    /// Whether to draw a phone.
    pub phone: bool,
    pub warning: Option<String>,
    /// The switch "Show older messages too", on until the person turns it off; its value goes
    /// with the yes. `None`: no switch.
    pub older_label: Option<String>,
    pub older_hint: Option<String>,
    pub yes: Option<String>,
    pub no: Option<String>,
    /// The button that closes it, after a no.
    pub done: Option<String>,
    pub note: Option<String>,
    pub error: Option<String>,
    /// The button that was pressed, while its answer is under way.
    pub busy: Option<E2eeBusy>,
    pub step: E2eeStep,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum E2eeBusy {
    Yes,
    No,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum E2eeStep {
    Ask,
    /// A no that the other session has not felt yet.
    SignedOutLater,
    SignedOut,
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
    /// The chat is held with somebody other than the one it is now said to be with.
    OtherPerson,
    Doubt,
    Full,
    Failed,
    /// A no to a listed device: its session is ended, and it could not be taken off the list.
    SessionOnly,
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
    /// The groups typed are not the key's last two.
    Mismatch,
    /// What was typed is not a recovery key.
    Typo,
    /// The recovery key typed is not the one on my list.
    Replaced,
    /// This account can't prove itself with a password here: start over in a browser, then say
    /// yes to this device there.
    StartOverInBrowser,
    /// That entry stays until the older messages its keys open are moved to this device's new
    /// ones, which starts once it is on the list. Nothing changed.
    StillMoving,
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
    /// The session's device name.
    pub name: String,
    /// When the server last saw it.
    pub last_used_at_ms: Option<u64>,
    pub role: E2eeRole,
    pub this_device: bool,
    /// The device that let it in.
    pub added_by: String,
    pub removing: bool,
    /// What to say under the row: a removal that is taking long, or older messages that the
    /// last sending from here left out.
    pub note: Option<String>,
    /// Older messages are on their way to it.
    pub sending_older: bool,
    /// Whether to offer "Send older messages to this device".
    pub can_send_older: bool,
}

/// An on/off record of a chat, as a screen showed it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordPoint {
    pub number: u64,
    pub hash: String,
}
