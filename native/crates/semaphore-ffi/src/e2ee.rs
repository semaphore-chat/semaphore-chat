//! Encrypted chats' devices (`semaphore_core::e2ee`): what there is to show and what can be
//! tapped. A screen reads [`SemaphoreCore::e2ee`] again on `ViewKey::E2ee`.
//!
//! A press on the question counts only if it began [`e2ee_press_guard_ms`] or more after the
//! revision it is for was first drawn, and the first focus is on the text, never on a button.

use crate::{Abandoned, SemaphoreCore};
use semaphore_core::e2ee::store::has_state_file;
use semaphore_core::e2ee::{question, words};
use semaphore_core::model::{
    E2eeAnswer, E2eeAsk, E2eeBusy, E2eeDevice, E2eeNotice, E2eeOlder, E2eePhase, E2eeQuestion,
    E2eeRecovery, E2eeRecoveryMade as Made, E2eeRecoveryOlder, E2eeRole, E2eeSignOut, E2eeStep,
    E2eeStopped, E2eeUnavailable, E2eeView, E2eeWaiting, E2eeWayOut, RecoveryText,
};
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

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
    Mismatch,
    Typo,
    Replaced,
    StartOverInBrowser,
    StillMoving,
}

#[uniffi::remote(Enum)]
pub enum E2eeOlder {
    NeedsRecoveryKey,
    ComingBack,
    Moving,
    Back { some_missing: bool },
}

#[uniffi::remote(Enum)]
pub enum E2eeRecovery {
    Unavailable,
    None {
        offer: bool,
    },
    TurningOn,
    Saving {
        id: String,
    },
    On {
        id: String,
        older: E2eeRecoveryOlder,
        can_add_older: bool,
    },
}

#[uniffi::remote(Enum)]
pub enum E2eeRecoveryOlder {
    All,
    SomeMissing,
    Unknown,
}

/// A new recovery key, to be shown. Nothing prints it: it is an object, not a string in a record.
/// Keep it only while its screen is open, and close it then.
#[derive(uniffi::Object)]
pub struct E2eeRecoveryKey(Mutex<Option<RecoveryText>>);

impl E2eeRecoveryKey {
    fn new(key: RecoveryText) -> Self {
        Self(Mutex::new(Some(key)))
    }
}

#[uniffi::export]
impl E2eeRecoveryKey {
    /// 8 groups of 4, with dashes. Given once, and wiped here as it is: call this one time and
    /// keep the text only while its screen is open. `None` after that.
    pub fn text(&self) -> Option<String> {
        take_text(&self.0, RecoveryText::as_str)
    }
}

/// The text of what is held, which is dropped as it is given.
fn take_text<T>(held: &Mutex<Option<T>>, text: impl FnOnce(&T) -> &str) -> Option<String> {
    let taken = held.lock().unwrap_or_else(PoisonError::into_inner).take();
    taken.map(|taken| text(&taken).to_owned())
}

#[derive(uniffi::Enum)]
pub enum E2eeRecoveryMade {
    Shown {
        draft: u64,
        key: Arc<E2eeRecoveryKey>,
        replaces: bool,
    },
    No {
        answer: E2eeAnswer,
    },
}

impl Abandoned for E2eeRecoveryMade {
    fn abandoned() -> Self {
        E2eeRecoveryMade::No {
            answer: E2eeAnswer::Failed,
        }
    }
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
    pub action: Option<String>,
    pub danger: bool,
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
    pub recovery: E2eeRecovery,
    pub older: Option<E2eeOlder>,
    pub ways_out: Vec<E2eeWayOut>,
    pub doubt: Option<String>,
}

#[uniffi::remote(Enum)]
pub enum E2eeWayOut {
    UseRecoveryKey,
    StartOver,
    ThatWasMe,
    UseServerDevices,
    SetUpAgain { deletes_keys: bool },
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
    pub loss_warning: String,
    pub recovery_key: String,
    pub recovery_what: String,
    pub recovery_make: String,
    pub recovery_make_new: String,
    pub later: String,
    pub recovery_write_down: String,
    pub recovery_house_key: String,
    pub recovery_wrote_it: String,
    pub recovery_check: String,
    pub recovery_mismatch: String,
    pub recovery_turning_on: String,
    pub recovery_saving: String,
    pub recovery_on: String,
    pub recovery_replaces: String,
    pub have_recovery_key: String,
    pub remove_recovery_key: String,
    pub recovery_remove_ask: String,
    pub recovery_lost_too: String,
    pub recovery_some_missing: String,
    pub recovery_add_older: String,
    pub recovery_sent: String,
    pub recovery_not_turned_on: String,
    pub recovery_older_first: String,
    pub some_not_sent: String,
    pub recovery_use: String,
    pub recovery_type: String,
    pub recovery_typo: String,
    pub recovery_replaced: String,
    pub recovery_full: String,
    pub older_coming: String,
    pub older_type_again: String,
    pub older_back: String,
    pub older_some_missing: String,
    pub that_was_me: String,
    pub wasnt_me: String,
    pub wasnt_me_do: String,
    pub use_server_devices: String,
    pub use_server_devices_ask: String,
    pub set_up_again: String,
    pub set_up_again_ask: String,
    pub set_up_again_deletes: String,
    pub start_over_in_browser: String,
    pub older_moving: String,
    pub older_move_waits: String,
    pub recovery_not_ready: String,
    pub changed: String,
    pub wrong_password: String,
    pub signed_out_some_listed: String,
    pub try_again: String,
    pub cancel: String,
    pub password: String,
    pub checking: String,
    pub copy: String,
    pub recovery_copied: String,
    pub back: String,
    pub signing_out_here: String,
    pub keys_kept: String,
    pub keys_being_deleted: String,
    pub remove_server_keeps_keys: String,
    pub disagree: String,
    pub done: String,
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
        loss_warning: words::LOSS_WARNING.to_owned(),
        recovery_key: words::RECOVERY_KEY.to_owned(),
        recovery_what: words::RECOVERY_WHAT.to_owned(),
        recovery_make: words::RECOVERY_MAKE.to_owned(),
        recovery_make_new: words::RECOVERY_MAKE_NEW.to_owned(),
        later: words::LATER.to_owned(),
        recovery_write_down: words::RECOVERY_WRITE_DOWN.to_owned(),
        recovery_house_key: words::RECOVERY_HOUSE_KEY.to_owned(),
        recovery_wrote_it: words::RECOVERY_WROTE_IT.to_owned(),
        recovery_check: words::RECOVERY_CHECK.to_owned(),
        recovery_mismatch: words::RECOVERY_MISMATCH.to_owned(),
        recovery_turning_on: words::RECOVERY_TURNING_ON.to_owned(),
        recovery_saving: words::RECOVERY_SAVING.to_owned(),
        recovery_on: words::RECOVERY_ON.to_owned(),
        recovery_replaces: words::RECOVERY_REPLACES.to_owned(),
        have_recovery_key: words::HAVE_RECOVERY_KEY.to_owned(),
        remove_recovery_key: words::REMOVE_RECOVERY_KEY.to_owned(),
        recovery_remove_ask: words::RECOVERY_REMOVE_ASK.to_owned(),
        recovery_lost_too: words::RECOVERY_LOST_TOO.to_owned(),
        recovery_some_missing: words::RECOVERY_SOME_MISSING.to_owned(),
        recovery_add_older: words::RECOVERY_ADD_OLDER.to_owned(),
        recovery_sent: words::RECOVERY_SENT.to_owned(),
        recovery_not_turned_on: words::RECOVERY_NOT_TURNED_ON.to_owned(),
        recovery_older_first: words::RECOVERY_OLDER_FIRST.to_owned(),
        some_not_sent: words::SOME_NOT_SENT.to_owned(),
        recovery_use: words::RECOVERY_USE.to_owned(),
        recovery_type: words::RECOVERY_TYPE.to_owned(),
        recovery_typo: words::RECOVERY_TYPO.to_owned(),
        recovery_replaced: words::RECOVERY_REPLACED.to_owned(),
        recovery_full: words::RECOVERY_FULL.to_owned(),
        older_coming: words::OLDER_COMING.to_owned(),
        older_type_again: words::OLDER_TYPE_AGAIN.to_owned(),
        older_back: words::OLDER_BACK.to_owned(),
        older_some_missing: words::OLDER_SOME_MISSING.to_owned(),
        that_was_me: words::THAT_WAS_ME.to_owned(),
        wasnt_me: words::WASNT_ME.to_owned(),
        wasnt_me_do: words::WASNT_ME_DO.to_owned(),
        use_server_devices: words::USE_SERVER_DEVICES.to_owned(),
        use_server_devices_ask: words::USE_SERVER_DEVICES_ASK.to_owned(),
        set_up_again: words::SET_UP_AGAIN.to_owned(),
        set_up_again_ask: words::SET_UP_AGAIN_ASK.to_owned(),
        set_up_again_deletes: words::SET_UP_AGAIN_DELETES.to_owned(),
        start_over_in_browser: words::START_OVER_IN_BROWSER.to_owned(),
        older_moving: words::OLDER_MOVING.to_owned(),
        older_move_waits: words::OLDER_MOVE_WAITS.to_owned(),
        recovery_not_ready: words::RECOVERY_NOT_READY.to_owned(),
        changed: words::CHANGED.to_owned(),
        wrong_password: words::WRONG_PASSWORD.to_owned(),
        signed_out_some_listed: words::SIGNED_OUT_SOME_LISTED.to_owned(),
        try_again: words::TRY_AGAIN.to_owned(),
        cancel: words::CANCEL.to_owned(),
        password: words::PASSWORD.to_owned(),
        checking: words::CHECKING.to_owned(),
        copy: words::COPY.to_owned(),
        recovery_copied: words::RECOVERY_COPIED.to_owned(),
        back: words::BACK.to_owned(),
        signing_out_here: words::SIGNING_OUT_HERE.to_owned(),
        keys_kept: words::KEYS_KEPT.to_owned(),
        keys_being_deleted: words::KEYS_BEING_DELETED.to_owned(),
        remove_server_keeps_keys: words::REMOVE_SERVER_KEEPS_KEYS.to_owned(),
        disagree: words::DISAGREE.to_owned(),
        done: words::DONE.to_owned(),
    }
}

/// What an answer to a tap says. `None`: it was done, and the screen shows it.
#[uniffi::export]
pub fn e2ee_answer_line(answer: E2eeAnswer) -> Option<String> {
    words::answer_line(answer).map(str::to_owned)
}

/// Whether `typed` reads as no recovery key: a typo stays in its field to be mended.
#[uniffi::export]
pub fn e2ee_is_typo(typed: String) -> bool {
    words::is_typo(&typed)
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

/// Whether this device has an encryption state file for `user_id` on that server, also without a
/// session: the desktop's rule ([`has_state_file`]). `data_dir` is the one core was started with.
#[uniffi::export]
pub fn e2ee_keys_kept(data_dir: String, server_url: String, user_id: String) -> bool {
    has_state_file(Path::new(&data_dir), &server_url, &user_id)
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

    /// Reads the sessions list again: a tap on a device can end its session.
    pub fn e2ee_refetch_sessions(&self) {
        self.sync(move |core| {
            core.invalidate(&semaphore_core::cache::keys::op(
                semaphore_core::cache::keys::SESSIONS,
            ))
        });
    }

    /// `Taken`: dropped. `Underway`: it was sent already and stays. `Stale`: no such draft.
    pub fn e2ee_recovery_cancel(&self, draft: u64) -> E2eeAnswer {
        self.sync(move |core| core.e2ee_recovery_cancel(draft))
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

    /// The new key is given once; see `semaphore_core::Core::e2ee_recovery_make`.
    pub async fn e2ee_recovery_make(&self) -> E2eeRecoveryMade {
        self.run(move |core| async move {
            match core.e2ee_recovery_make().await {
                Made::Shown {
                    draft,
                    key,
                    replaces,
                } => E2eeRecoveryMade::Shown {
                    draft,
                    key: Arc::new(E2eeRecoveryKey::new(key)),
                    replaces,
                },
                Made::No(answer) => E2eeRecoveryMade::No { answer },
            }
        })
        .await
    }

    pub async fn e2ee_recovery_confirm(&self, draft: u64, last_groups: String) -> E2eeAnswer {
        let typed = last_groups.into();
        self.run(move |core| async move { core.e2ee_recovery_confirm(draft, typed).await })
            .await
    }

    /// `typed` is what the person typed, as it is. `remove`: the id of a device to take off, after
    /// `Full`. See `semaphore_core::Core::e2ee_recover`.
    pub async fn e2ee_recover(&self, typed: String, remove: Option<String>) -> E2eeAnswer {
        let typed = typed.into();
        self.run(move |core| async move { core.e2ee_recover(typed, remove).await })
            .await
    }

    pub async fn e2ee_recovery_later(&self) -> E2eeAnswer {
        self.run(move |core| async move { core.e2ee_recovery_later().await })
            .await
    }

    pub async fn e2ee_recovery_remove(&self, id: String) -> E2eeAnswer {
        self.run(move |core| async move { core.e2ee_recovery_remove(id).await })
            .await
    }

    /// Closes what is said once older messages are back.
    pub async fn e2ee_older_seen(&self) -> E2eeAnswer {
        self.run(move |core| async move { core.e2ee_older_seen().await })
            .await
    }

    pub async fn e2ee_that_was_me(&self) -> E2eeAnswer {
        self.run(move |core| async move { core.e2ee_that_was_me().await })
            .await
    }

    /// `doubt`: the view's, as it was on the screen.
    pub async fn e2ee_use_server_devices(&self, doubt: String) -> E2eeAnswer {
        self.run(move |core| async move { core.e2ee_use_server_devices(doubt).await })
            .await
    }

    pub async fn e2ee_set_up_again(&self) -> E2eeAnswer {
        self.run(move |core| async move { core.e2ee_set_up_again().await })
            .await
    }

    pub async fn e2ee_start_over(&self, password: Option<String>) -> E2eeAnswer {
        self.run(move |core| async move { core.e2ee_start_over(password.map(Into::into)).await })
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use semaphore_core::e2ee::store::{Account, STATE_FOLDER};

    #[test]
    fn keys_kept_are_those_of_the_account_asked_about() {
        let dir = std::env::temp_dir().join(format!("semaphore-keys-kept-{}", std::process::id()));
        let folder = dir.join(STATE_FOLDER);
        std::fs::create_dir_all(&folder).expect("the folder");
        let stem = Account::new("https://s.example", "me").file_stem();
        std::fs::write(folder.join(format!("{stem}.json")), "{}").expect("the file");
        let kept = |url: &str, user: &str| {
            e2ee_keys_kept(dir.display().to_string(), url.to_owned(), user.to_owned())
        };
        assert!(kept("https://s.example", "me"));
        assert!(!kept("https://s.example", "someone else"));
        assert!(!kept("https://other.example", "me"));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn the_text_of_a_new_key_is_given_once() {
        let held = Mutex::new(Some(String::from("0000-0000")));
        assert_eq!(
            take_text(&held, String::as_str).as_deref(),
            Some("0000-0000")
        );
        assert!(held.lock().unwrap().is_none());
        assert_eq!(take_text(&held, String::as_str), None);
    }
}
