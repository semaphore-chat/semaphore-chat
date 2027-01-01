//! Encrypted chats' devices (`semaphore_core::e2ee`): what there is to show and what can be
//! tapped. A screen reads [`SemaphoreCore::e2ee`] again on `ViewKey::E2ee`.
//!
//! A press on the question counts only if it began [`e2ee_press_guard_ms`] or more after the
//! revision it is for was first drawn, and the first focus is on the text, never on a button.

use crate::{Abandoned, SemaphoreCore};
use semaphore_core::e2ee::{question, words};
use semaphore_core::model::{
    E2eeAnswer, E2eeAsk, E2eeBusy, E2eeDevice, E2eeNotice, E2eePhase, E2eeQuestion, E2eeRole,
    E2eeSignOut, E2eeStep, E2eeStopped, E2eeUnavailable, E2eeView, E2eeWaiting,
};

#[uniffi::remote(Enum)]
pub enum E2eeRole {
    App,
    Recovery,
}

#[uniffi::remote(Enum)]
pub enum E2eeStopped {
    StartedOver,
    Forked,
    Removed,
}

#[uniffi::remote(Enum)]
pub enum E2eeUnavailable {
    KeysUnreadable,
    KeysMissing,
    StateMissing,
    StateDamaged,
    TooNew,
    OtherRun,
    CannotSave,
}

#[uniffi::remote(Enum)]
pub enum E2eePhase {
    Off,
    Starting,
    Waiting,
    Listed,
    Stopped(E2eeStopped),
    Unavailable(E2eeUnavailable),
}

#[uniffi::remote(Enum)]
pub enum E2eeAsk {
    Ask,
    Full,
    Doubt,
}

#[uniffi::remote(Enum)]
pub enum E2eeBusy {
    Yes,
    No,
}

#[uniffi::remote(Enum)]
pub enum E2eeStep {
    Ask,
    SignedOutLater,
    SignedOut,
}

#[uniffi::remote(Enum)]
pub enum E2eeSignOut {
    Ask,
    Keep,
    Delete,
}

#[uniffi::remote(Enum)]
pub enum E2eeAnswer {
    Taken,
    Stale,
    Doubt,
    Full,
    Failed,
    SessionOnly,
    Underway,
    LastDevice,
    SendingHistory,
    KeptKeys,
    NeedsProof { warn: bool },
    WrongPassword,
    ClockWrong,
}

impl Abandoned for E2eeAnswer {
    fn abandoned() -> Self {
        E2eeAnswer::Failed
    }
}

#[uniffi::remote(Record)]
pub struct E2eeDevice {
    pub id: String,
    pub session_id: Option<String>,
    pub name: String,
    pub last_used_at_ms: Option<u64>,
    pub role: E2eeRole,
    pub this_device: bool,
    pub added_by: String,
    pub removing: bool,
    pub note: Option<String>,
    pub sending_older: bool,
    pub can_send_older: bool,
}

#[uniffi::remote(Record)]
pub struct E2eeWaiting {
    pub id: String,
    pub session_id: Option<String>,
    pub name: Option<String>,
    pub signed_in_at_ms: Option<u64>,
    pub ask: E2eeAsk,
    pub shown: String,
}

#[uniffi::remote(Record)]
pub struct E2eeNotice {
    pub key: String,
    pub text: String,
}

#[uniffi::remote(Record)]
pub struct E2eeQuestion {
    pub device: String,
    pub revision: u64,
    pub title: String,
    pub name: String,
    pub signed_in: Option<String>,
    pub phone: bool,
    pub warning: Option<String>,
    pub older_label: Option<String>,
    pub older_hint: Option<String>,
    pub yes: Option<String>,
    pub no: Option<String>,
    pub done: Option<String>,
    pub note: Option<String>,
    pub error: Option<String>,
    pub busy: Option<E2eeBusy>,
    pub step: E2eeStep,
}

#[uniffi::remote(Record)]
pub struct E2eeView {
    pub phase: E2eePhase,
    pub device_id: Option<String>,
    pub devices: Vec<E2eeDevice>,
    pub waiting: Vec<E2eeWaiting>,
    pub question: Option<E2eeQuestion>,
    pub notices: Vec<E2eeNotice>,
    pub line: Option<String>,
    pub can_retry: bool,
}

/// The fixed words of Settings' rows, signing out and starting over.
#[derive(uniffi::Record)]
pub struct E2eeWords {
    pub row_ask: String,
    pub answer: String,
    pub can_read: String,
    pub this_waits: String,
    pub signed_out_device: String,
    pub remove: String,
    pub removed_device: String,
    pub may_hold_only_keys: String,
    pub keys_not_deleted: String,
    pub last_device_warning: String,
    pub sign_out_keep: String,
    pub sign_out_delete: String,
    pub no_devices: String,
    pub start_over_title: String,
    pub cant_be_brought_back: String,
    pub start_over: String,
    pub clock_wrong: String,
    pub send_older: String,
    pub sending_older: String,
    pub older_still_sending: String,
}

#[uniffi::export]
pub fn e2ee_words() -> E2eeWords {
    E2eeWords {
        row_ask: words::ROW_ASK.to_owned(),
        answer: words::ANSWER.to_owned(),
        can_read: words::CAN_READ.to_owned(),
        this_waits: words::THIS_WAITS.to_owned(),
        signed_out_device: words::SIGNED_OUT_DEVICE.to_owned(),
        remove: words::REMOVE.to_owned(),
        removed_device: words::REMOVED_DEVICE.to_owned(),
        may_hold_only_keys: words::MAY_HOLD_ONLY_KEYS.to_owned(),
        keys_not_deleted: words::KEYS_NOT_DELETED.to_owned(),
        last_device_warning: words::LAST_DEVICE_WARNING.to_owned(),
        sign_out_keep: words::SIGN_OUT_KEEP.to_owned(),
        sign_out_delete: words::SIGN_OUT_DELETE.to_owned(),
        no_devices: words::NO_DEVICES.to_owned(),
        start_over_title: words::START_OVER_TITLE.to_owned(),
        cant_be_brought_back: words::CANT_BE_BROUGHT_BACK.to_owned(),
        start_over: words::START_OVER.to_owned(),
        clock_wrong: words::CLOCK_WRONG.to_owned(),
        send_older: words::SEND_OLDER.to_owned(),
        sending_older: words::SENDING_OLDER.to_owned(),
        older_still_sending: words::OLDER_STILL_SENDING.to_owned(),
    }
}

/// The name of the "Answer" button of a device's row, for a screen reader.
#[uniffi::export]
pub fn e2ee_answer_for(device: String) -> String {
    words::answer_for(&device)
}

/// The names of a row's "Send older messages" button, for a screen reader.
#[uniffi::export]
pub fn e2ee_send_older_to(device: String) -> String {
    words::send_older_to(&device)
}

#[uniffi::export]
pub fn e2ee_sending_older_to(device: String) -> String {
    words::sending_older_to(&device)
}

/// What to say after [`E2eeAnswer::SessionOnly`].
#[uniffi::export]
pub fn e2ee_signed_out_still_listed(device: String) -> String {
    words::signed_out_still_listed(&device)
}

#[uniffi::export]
pub fn e2ee_press_guard_ms() -> u64 {
    question::PRESS_GUARD_MS
}

#[uniffi::export]
impl SemaphoreCore {
    pub fn e2ee(&self) -> E2eeView {
        self.sync(move |core| core.e2ee())
    }

    pub fn e2ee_retry(&self) {
        self.sync(move |core| core.e2ee_retry());
    }
}

#[uniffi::export]
impl SemaphoreCore {
    /// Yes on the open question, handing back its revision. `older` is the question's switch,
    /// false where no switch is drawn.
    pub async fn e2ee_yes(&self, device: String, revision: u64, older: bool) -> E2eeAnswer {
        self.run(move |core| async move { core.e2ee_yes(device, revision, older).await })
            .await
    }

    pub async fn e2ee_send_older(&self, device: String) -> E2eeAnswer {
        self.run(move |core| async move { core.e2ee_send_older(device).await })
            .await
    }

    pub async fn e2ee_no(&self, device: String) -> E2eeAnswer {
        self.run(move |core| async move { core.e2ee_no(device).await })
            .await
    }

    pub async fn e2ee_ask(&self, device: String) -> E2eeAnswer {
        self.run(move |core| async move { core.e2ee_ask(device).await })
            .await
    }

    /// Close or Done on the question that is shown, handing back its device and revision.
    pub async fn e2ee_close_question(&self, device: String, revision: u64) -> E2eeAnswer {
        self.run(move |core| async move { core.e2ee_close_question(device, revision).await })
            .await
    }

    pub async fn e2ee_dismiss(&self, key: String) -> E2eeAnswer {
        self.run(move |core| async move { core.e2ee_dismiss(key).await })
            .await
    }

    pub async fn e2ee_sign_out(&self, choice: E2eeSignOut) -> E2eeAnswer {
        self.run(move |core| async move { core.e2ee_sign_out(choice).await })
            .await
    }

    pub async fn e2ee_start_over(&self, password: Option<String>) -> E2eeAnswer {
        self.run(move |core| async move { core.e2ee_start_over(password.map(Into::into)).await })
            .await
    }
}
