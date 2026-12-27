//! Signing in with a code, the new device's half (`semaphore_core::commands::device_link`).
//! Android never shows a code, so the signed-in half is not exported. Scanned texts, opened links
//! and typed letters are secrets: never log them, or a `CodeSignInStep`.

use crate::SemaphoreCore;
use semaphore_core::CoreError;
use semaphore_core::model::{CodeSignInFailure, CodeSignInStep, CodeSignInView, Private};
use semaphore_core::wording;

uniffi::custom_type!(Private, String, {
    remote,
    lower: |private| private.into_text(),
    try_lift: |text| Ok(Private::new(text)),
});

#[uniffi::remote(Enum)]
pub enum CodeSignInFailure {
    Refused,
    AlreadyUsed,
    Expired,
    NeedsNewerApp,
    Off,
    ServerTooOld,
    TooManyTries,
    Unusable,
    DidNotFinish,
}

#[uniffi::remote(Enum)]
pub enum CodeSignInStep {
    Idle,
    Confirm {
        server: String,
        insecure: bool,
        from_outside: bool,
    },
    Connecting {
        server: String,
    },
    Waiting {
        server: String,
        digits: Private,
    },
    SigningIn {
        server: String,
    },
    SignedIn,
    Failed {
        failure: CodeSignInFailure,
        server: Option<String>,
        scan_again: bool,
        use_password: bool,
    },
}

#[uniffi::remote(Record)]
pub struct CodeSignInView {
    pub title: String,
    pub body: String,
    pub alert: Option<String>,
    pub step: CodeSignInStep,
}

/// The fixed words of the screens around [`CodeSignInView`].
#[derive(uniffi::Record)]
pub struct CodeSignInWords {
    pub scan_a_code: String,
    pub scan_a_code_hint: String,
    pub type_the_code: String,
    pub scan_prompt: String,
    pub camera_needed: String,
    pub camera_in_call: String,
    pub camera_failed: String,
    pub type_needs_server: String,
    pub type_prompt: String,
    pub scan_again: String,
    pub use_a_password: String,
}

#[uniffi::export]
pub fn code_sign_in_words() -> CodeSignInWords {
    CodeSignInWords {
        scan_a_code: wording::SCAN_A_CODE.to_owned(),
        scan_a_code_hint: wording::SCAN_A_CODE_HINT.to_owned(),
        type_the_code: wording::TYPE_THE_CODE.to_owned(),
        scan_prompt: wording::SCAN_PROMPT.to_owned(),
        camera_needed: wording::SCAN_CAMERA_NEEDED.to_owned(),
        camera_in_call: wording::SCAN_CAMERA_IN_CALL.to_owned(),
        camera_failed: wording::SCAN_CAMERA_FAILED.to_owned(),
        type_needs_server: wording::SCAN_TYPE_NEEDS_SERVER.to_owned(),
        type_prompt: wording::TYPE_PROMPT.to_owned(),
        scan_again: wording::SCAN_AGAIN.to_owned(),
        use_a_password: wording::USE_A_PASSWORD.to_owned(),
    }
}

/// What is said of a text that holds no sign-in code.
#[uniffi::export]
pub fn not_a_sign_in_code() -> String {
    wording::NOT_A_SIGN_IN_CODE.to_owned()
}

/// What the typing field shows: `semaphore_core::link_code::format_typed_code`.
#[uniffi::export]
pub fn format_typed_code(input: String) -> String {
    semaphore_core::link_code::format_typed_code(&input)
}

#[uniffi::export]
impl SemaphoreCore {
    pub fn code_sign_in(&self) -> CodeSignInView {
        self.sync(move |core| core.code_sign_in())
    }

    /// `Err` is a hint to show while scanning goes on.
    pub fn scan_sign_in_code(&self, text: String) -> Result<(), CoreError> {
        self.sync(move |core| core.scan_sign_in_code(text))
    }

    /// Whether `url` was a sign-in link.
    pub fn open_sign_in_link(&self, url: String) -> Result<bool, CoreError> {
        self.sync(move |core| core.open_sign_in_link(url))
    }

    pub fn type_sign_in_code(&self, letters: String) -> Result<(), CoreError> {
        self.sync(move |core| core.type_sign_in_code(letters))
    }

    pub fn continue_code_sign_in(&self) {
        self.sync(move |core| core.continue_code_sign_in());
    }

    pub fn cancel_code_sign_in(&self) {
        self.sync(move |core| core.cancel_code_sign_in());
    }

    pub fn set_code_sign_in_shown(&self, shown: bool) {
        self.sync(move |core| core.set_code_sign_in_shown(shown));
    }
}
