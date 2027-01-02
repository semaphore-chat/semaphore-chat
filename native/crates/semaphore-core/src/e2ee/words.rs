//! What people read about their devices and encrypted chats: the web's words
//! (`frontend/src/data/e2eeDeviceWords.ts`), with the lines only a browser needs replaced by the
//! apps' own.

use crate::model::{E2eeAnswer, E2eePhase, E2eeStopped, E2eeUnavailable};

pub const QUESTION_TITLE: &str = "New sign-in. Is this you?";
// Messages of an encrypted chat (the web's `data/chat/encryptionWords.ts`)
/// A message that isn't open here.
pub const ENCRYPTED_MESSAGE: &str = "Encrypted message";
pub const CANT_OPEN_MESSAGE: &str = "Can't open this message on this device";
/// Also what the server writes where a sealed message's text would be.
pub const UPDATE_TO_READ: &str = "Update Semaphore Chat to read this";
pub const ATTACHMENT: &str = "Attachment";
/// In the chat list, of a message with files and no words.
pub const SENT_AN_ATTACHMENT: &str = "Sent an attachment";
/// All a notification says about an encrypted message.
pub const SEALED_NOTIFICATION_TEXT: &str = "New encrypted message";
/// A message, edit or anything else that did not go.
pub const COULD_NOT_SEND: &str = "Couldn't send.";
/// A file, where the chat turned encrypted before it was there.
pub const FILE_CHAT_ENCRYPTED: &str = "Not sent. This chat is encrypted now.";
pub const CANT_REACT: &str = "Can't change your reactions here yet.";
pub const CLIPS_NOT_ENCRYPTED: &str = "Clips can't be shared to encrypted chats yet.";

// Older messages
pub const OLDER_LABEL: &str = "Show older messages too";
pub const OLDER_HINT: &str = "Your encrypted messages from before today";
pub const SEND_OLDER: &str = "Send older messages to this device";
pub const SENDING_OLDER: &str = "Sending older messages";
pub const OLDER_STILL_SENDING: &str = "Older messages are still being sent to your other device.";
/// Android only: nothing is sent while the app is in the background.
pub const OLDER_KEEP_OPEN: &str = "Keep this app open to send them faster.";
/// Under a device's row, after a sending that left some out.
pub const SOME_NOT_SENT: &str =
    "Some older messages couldn't be sent. Send them from another device.";

/// The name of the "Send older messages" button of a device's row, for a screen reader.
pub fn send_older_to(device: &str) -> String {
    format!("{SEND_OLDER}: {device}")
}

pub fn sending_older_to(device: &str) -> String {
    format!("{SENDING_OLDER}: {device}")
}

// The recovery key
pub const LOSS_WARNING: &str = "If you lose all your devices and your recovery key, nobody can bring these messages back for you. Keep a copy of anything important somewhere else.";
pub const RECOVERY_KEY: &str = "Recovery key";
pub const RECOVERY_WHAT: &str =
    "It brings your encrypted messages back if you lose all your devices.";
pub const RECOVERY_MAKE: &str = "Make a recovery key";
pub const RECOVERY_MAKE_NEW: &str = "Make a new recovery key";
pub const LATER: &str = "Later";
pub const RECOVERY_WRITE_DOWN: &str =
    "Write this down and keep it somewhere safe. It's shown only once.";
pub const RECOVERY_HOUSE_KEY: &str = "Keep it like a house key. Whoever finds it and can get into your account can read your encrypted messages.";
pub const RECOVERY_WROTE_IT: &str = "I wrote it down";
pub const RECOVERY_CHECK: &str = "Type the last two groups.";
pub const RECOVERY_MISMATCH: &str = "That doesn't match. Check what you wrote down.";
pub const RECOVERY_TURNING_ON: &str = "Turning it on…";
pub const RECOVERY_SAVING: &str = "Adding your older messages. Keep this device until that's done.";
pub const RECOVERY_ON: &str = "Your recovery key is ready.";
pub const RECOVERY_SOME_MISSING: &str =
    "Some older messages aren't in it. Add them from a device that has them.";
pub const RECOVERY_ADD_OLDER: &str = "Add older messages from this device";
/// After a cancel of a key that was sent already.
pub const RECOVERY_SENT: &str = "It was already sent. Keep what you wrote down.";
pub const RECOVERY_OLDER_FIRST: &str =
    "Some older messages aren't here yet. Type your recovery key first, or you may lose them.";
pub const RECOVERY_REPLACES: &str = "Your old recovery key will stop working. An old copy of the server's data still opens with it.";
pub const HAVE_RECOVERY_KEY: &str = "You have a recovery key.";
pub const REMOVE_RECOVERY_KEY: &str = "Remove recovery key";
pub const RECOVERY_REMOVE_ASK: &str = "Remove your recovery key? If you lose all your devices, your encrypted messages can't be brought back.";
pub const RECOVERY_ADDED: &str = "Recovery key added. Not you? Remove it and change your password.";
/// The button of [`RECOVERY_ADDED`].
pub const SEE_DEVICES: &str = "See my devices";
/// In place of [`CANT_BE_BROUGHT_BACK`] for someone with a recovery key.
pub const RECOVERY_LOST_TOO: &str = "If you start over, your recovery key stops working and your encrypted messages can't be brought back.";

pub const RECOVERY_USE: &str = "Use your recovery key";
pub const RECOVERY_TYPE: &str = "Type your recovery key";
pub const RECOVERY_TYPO: &str = "That isn't a recovery key. Check for typos.";
pub const RECOVERY_REPLACED: &str = "This recovery key was replaced or belongs to another account.";
pub const RECOVERY_FULL: &str =
    "You already have 10 devices. Choose one you no longer have to remove it.";
pub const OLDER_COMING: &str = "Bringing your older messages back…";
pub const OLDER_TYPE_AGAIN: &str =
    "Some older messages aren't here yet. Type your recovery key again to get them.";
pub const OLDER_BACK: &str =
    "Your older messages are back. Remove devices you no longer have from the list below.";
pub const OLDER_SOME_MISSING: &str = "Some messages couldn't be opened.";

pub const NEW_DEVICE: &str = "A new device";
pub const SIGNED_IN_NOW: &str = "Signed in just now";
pub const YES_WARNING: &str =
    "Say yes only if you're signing in right now. It will be able to read your encrypted messages.";
pub const NO_BUTTON: &str = "No, sign it out";
pub const YES_BUTTON: &str = "Yes, that's me";
pub const DOUBT: &str = "Your devices don't agree. Check your devices in Settings, Sessions.";
pub const FULL: &str = "You already have 10 devices. Sign one out first, in Settings, Sessions.";
pub const FAILED: &str = "Couldn't do that. Try again.";
pub const SIGNED_OUT_LATER: &str = "That device will be signed out as soon as you're online again.";
pub const SIGNING_OUT: &str = "Signing it out…";
pub const STILL_TRYING: &str = "Still trying. You can close this.";
pub const DENIED_TITLE: &str = "Signed out";
pub const DENIED_BODY: &str =
    "That device is signed out and got nothing. If it wasn't you, change your password.";
pub const DENIED_PLAIN: &str = "That device is signed out. If it wasn't you, change your password.";
/// The web says "this browser".
pub const DENIED_LISTED: &str = "That device is signed out. It's still on your device list and will be removed as soon as this device can. If it wasn't you, change your password.";
pub const DONE: &str = "Done";

// Settings > Sessions
pub const ROW_ASK: &str = "Is this you?";
pub const ANSWER: &str = "Answer";
pub const CAN_READ: &str = "Can read your encrypted chats";
pub const THIS_WAITS: &str = "Waiting for your yes on another device";
pub const SIGNED_OUT_DEVICE: &str = "Signed-out device";
pub const REMOVE: &str = "Remove";
pub const REMOVED_DEVICE: &str = "Removed that device";
pub const STILL_REMOVING: &str = "Still being removed";

// Why encrypted chats are not working here
pub const STARTED_OVER: &str =
    "Your encrypted chats were started over on another device. Not you? Change your password.";
pub const DISAGREE: &str = "Your devices don't agree.";
pub const REMOVED: &str = "This device was removed from your encrypted chats.";
pub const UPDATE_APP: &str = "Update Semaphore Chat to use encrypted chats here.";
pub const STORE_LOCKED: &str = "Semaphore Chat can't open your system's password storage, so encrypted chats are off here. Unlock it and try again.";
pub const KEYS_UNREADABLE: &str = "This device can't read its encryption keys right now.";
pub const KEYS_GONE: &str = "The encryption keys of this device are missing or damaged.";
pub const OTHER_RUN: &str = "Semaphore Chat is already open. Encrypted chats work in that window.";
pub const CANNOT_SAVE: &str =
    "This device can't save its encryption keys. Check that there is free space.";

// Ways out
pub const THAT_WAS_ME: &str = "That was me";
pub const WASNT_ME: &str = "It wasn't me";
pub const WASNT_ME_DO: &str =
    "Change your password first. Then start over, so that nobody else can read new messages.";
pub const USE_SERVER_DEVICES: &str = "Use the devices the server has now";
pub const USE_SERVER_DEVICES_ASK: &str = "Check that you know every device on your list. Someone who runs the server could have added one.";
pub const SET_UP_AGAIN: &str = "Set up again";
pub const SET_UP_AGAIN_ASK: &str =
    "This device gets new keys. Say yes to it on another device, or use your recovery key.";
pub const SET_UP_AGAIN_DELETES: &str =
    "This deletes the encryption keys on this device. Messages only this device can open are lost.";
pub const START_OVER_IN_BROWSER: &str =
    "Start over in your browser, then say yes to this device there.";
pub const OLDER_MOVING: &str = "Older messages are still being moved to this device's new keys.";
pub const OLDER_MOVE_WAITS: &str = "This is this device before it was set up again. It still holds older messages, so choose another one.";
pub const RECOVERY_NOT_READY: &str =
    "Your recovery key isn't ready yet. Some older messages would be lost.";

// Taps and their dialogs
/// What the person saw is no longer so.
pub const CHANGED: &str = "This changed in the meantime. Check again.";
pub const WRONG_PASSWORD: &str = "Wrong password";
pub const SIGNED_OUT_SOME_LISTED: &str =
    "Signed out the other devices. They are still on your device list.";
pub const TRY_AGAIN: &str = "Try again";
pub const CANCEL: &str = "Cancel";
pub const PASSWORD: &str = "Password";
pub const CHECKING: &str = "Checking";

/// What an answer to a tap says. `None`: it was done, and the screen shows it.
pub fn answer_line(answer: E2eeAnswer) -> Option<&'static str> {
    use E2eeAnswer as A;
    Some(match answer {
        A::Taken | A::NeedsProof { .. } => return None,
        A::Stale | A::OtherPerson => CHANGED,
        A::Doubt => DOUBT,
        A::Full => FULL,
        A::Failed | A::LastDevice | A::SendingHistory | A::KeptKeys => FAILED,
        A::SessionOnly => DENIED_LISTED,
        A::Underway => STILL_TRYING,
        A::WrongPassword => WRONG_PASSWORD,
        A::ClockWrong => CLOCK_WRONG,
        A::Mismatch => RECOVERY_MISMATCH,
        A::Typo => RECOVERY_TYPO,
        A::Replaced => RECOVERY_REPLACED,
        A::StartOverInBrowser => START_OVER_IN_BROWSER,
        A::StillMoving => OLDER_MOVING,
    })
}

/// Whether `typed` reads as no recovery key, before it is handed to
/// [`Core::e2ee_recover`](crate::Core::e2ee_recover): a typo stays in the field to be mended.
pub fn is_typo(typed: &str) -> bool {
    semaphore_e2ee::RecoveryKey::read(typed).is_err()
}

// Signing out and starting over
pub const MAY_HOLD_ONLY_KEYS: &str =
    "This device may have the only keys to your older encrypted messages.";
pub const KEYS_NOT_DELETED: &str = "Couldn't delete this device's keys.";
pub const LAST_DEVICE_WARNING: &str = "This is your last device. If you sign out, your encrypted messages can't be opened again without your recovery key.";
pub const SIGN_OUT_KEEP: &str = "Sign out and keep this device's keys";
pub const SIGN_OUT_DELETE: &str = "Sign out and delete them";
pub const NO_DEVICES: &str = "I don't have my other devices";
pub const START_OVER_TITLE: &str = "Start over?";
pub const CANT_BE_BROUGHT_BACK: &str = "Your encrypted messages can't be brought back.";
pub const START_OVER: &str = "Start over";
pub const CLOCK_WRONG: &str = "This device's clock is wrong.";

pub fn signed_in_ago(ago: &str) -> String {
    format!("Signed in {ago}")
}

pub fn is_ready(device: &str) -> String {
    format!("{device} is ready")
}

pub fn can_read_now(device: &str) -> String {
    format!("{device} can read your encrypted chats now")
}

pub fn signed_out_still_listed(device: &str) -> String {
    format!("Signed out of {device}. It's still on your device list.")
}

pub fn answer_for(device: &str) -> String {
    format!("Answer for {device}")
}

/// The sentence for a phase. `locked`: the password storage is locked or not there.
pub(crate) fn line(phase: E2eePhase, locked: bool) -> Option<&'static str> {
    use E2eeUnavailable as U;
    Some(match phase {
        E2eePhase::Off | E2eePhase::Starting | E2eePhase::Listed => return None,
        E2eePhase::Waiting => THIS_WAITS,
        E2eePhase::Stopped(E2eeStopped::StartedOver) => STARTED_OVER,
        E2eePhase::Stopped(E2eeStopped::Forked) => DISAGREE,
        E2eePhase::Stopped(E2eeStopped::Removed) => REMOVED,
        E2eePhase::Unavailable(U::KeysUnreadable) if locked => STORE_LOCKED,
        E2eePhase::Unavailable(U::KeysUnreadable) => KEYS_UNREADABLE,
        E2eePhase::Unavailable(U::KeysMissing | U::StateMissing | U::StateDamaged) => KEYS_GONE,
        E2eePhase::Unavailable(U::TooNew) => UPDATE_APP,
        E2eePhase::Unavailable(U::OtherRun) => OTHER_RUN,
        E2eePhase::Unavailable(U::CannotSave) => CANNOT_SAVE,
    })
}

/// Whether "Try again" can change the phase.
pub(crate) fn can_retry(phase: E2eePhase) -> bool {
    use E2eeUnavailable as U;
    matches!(
        phase,
        E2eePhase::Unavailable(U::KeysUnreadable | U::CannotSave | U::OtherRun)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn try_again_is_offered_only_where_it_can_help() {
        use E2eeUnavailable as U;
        for why in [U::KeysUnreadable, U::CannotSave, U::OtherRun] {
            assert!(can_retry(E2eePhase::Unavailable(why)), "{why:?}");
        }
        for why in [U::KeysMissing, U::StateMissing, U::StateDamaged, U::TooNew] {
            assert!(!can_retry(E2eePhase::Unavailable(why)), "{why:?}");
        }
        assert!(!can_retry(E2eePhase::Listed));
        let locked = E2eePhase::Unavailable(U::KeysUnreadable);
        assert_eq!(line(locked, true), Some(STORE_LOCKED));
        assert_eq!(line(locked, false), Some(KEYS_UNREADABLE));
    }

    /// Each sentence the web has too reads the same there.
    #[test]
    fn the_shared_sentences_are_the_webs() {
        let web = include_str!("../../../../../frontend/src/data/e2eeDeviceWords.ts");
        let web = web.replace("\\'", "'");
        for words in [
            QUESTION_TITLE,
            NEW_DEVICE,
            SIGNED_IN_NOW,
            YES_WARNING,
            NO_BUTTON,
            YES_BUTTON,
            DOUBT,
            FULL,
            FAILED,
            SIGNED_OUT_LATER,
            DENIED_TITLE,
            DENIED_BODY,
            DENIED_PLAIN,
            DONE,
            ROW_ASK,
            ANSWER,
            CAN_READ,
            THIS_WAITS,
            SIGNED_OUT_DEVICE,
            REMOVE,
            REMOVED_DEVICE,
            STARTED_OVER,
            DISAGREE,
            REMOVED,
            UPDATE_APP,
            MAY_HOLD_ONLY_KEYS,
            KEYS_NOT_DELETED,
            LAST_DEVICE_WARNING,
            SIGN_OUT_KEEP,
            SIGN_OUT_DELETE,
            NO_DEVICES,
            START_OVER_TITLE,
            CANT_BE_BROUGHT_BACK,
            START_OVER,
            CLOCK_WRONG,
            OLDER_LABEL,
            OLDER_HINT,
            SEND_OLDER,
            SENDING_OLDER,
            OLDER_STILL_SENDING,
            RECOVERY_KEY,
            HAVE_RECOVERY_KEY,
            REMOVE_RECOVERY_KEY,
            RECOVERY_REMOVE_ASK,
            RECOVERY_ADDED,
            RECOVERY_LOST_TOO,
            SIGNED_OUT_SOME_LISTED,
        ] {
            let quoted = [format!("'{words}'"), format!("\"{words}\"")];
            assert!(quoted.iter().any(|words| web.contains(words)), "{words}");
        }
        let chat = include_str!("../../../../../frontend/src/data/chat/encryptionWords.ts");
        assert!(chat.contains(&format!("'{SEE_DEVICES}'")), "{SEE_DEVICES}");
        let sends = include_str!("../../../../../frontend/src/data/chat/dmSend.ts");
        for words in [
            COULD_NOT_SEND,
            FILE_CHAT_ENCRYPTED,
            CANT_REACT,
            CLIPS_NOT_ENCRYPTED,
        ] {
            let quoted = [format!("'{words}'"), format!("\"{words}\"")];
            let said = |text: &str| quoted.iter().any(|words| text.contains(words));
            assert!(said(chat) || said(sends), "{words}");
        }
        // The web builds these two from the sentences above.
        for (made, name) in [
            (send_older_to("${device}"), "SEND_OLDER"),
            (sending_older_to("${device}"), "SENDING_OLDER"),
        ] {
            let said = if name == "SEND_OLDER" {
                SEND_OLDER
            } else {
                SENDING_OLDER
            };
            assert_eq!(made, format!("{said}: ${{device}}"));
            assert!(
                web.contains(&format!("`${{{name}}}: ${{device}}`")),
                "{name}"
            );
        }
        let listed = DENIED_LISTED.replace("this device can", "this browser can");
        assert!(web.contains(&format!("\"{listed}\"")), "{listed}");
        for made in [
            signed_in_ago("${ago}"),
            is_ready("${device}"),
            can_read_now("${device}"),
            answer_for("${device}"),
            signed_out_still_listed("${device}"),
        ] {
            assert!(web.contains(&format!("`{made}`")), "{made}");
        }
    }
}
