//! Signing in with a code (`commands::device_link`): one view for the signed-in device that shows
//! the code, one for the new device that reads it. Each view has its title, body and alert written
//! out, so a screen only lays them out and offers the step's buttons.

/// Text that must not reach a log: the code, the digits. `Debug` hides it.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Private(String);

impl Private {
    pub fn new(text: String) -> Self {
        Self(text)
    }

    /// For the screen only.
    pub fn text(&self) -> &str {
        &self.0
    }

    pub fn into_text(self) -> String {
        self.0
    }
}

impl std::fmt::Debug for Private {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("<private>")
    }
}

/// The code a signed-in device shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeToShow {
    /// What the QR code holds.
    pub qr_text: Private,
    /// The letters to type instead, as `KXRT-WMPB`; also what "Copy code" copies.
    pub letters: Private,
    /// The server's address, as typed on the new device.
    pub server: String,
    /// The QR code's accessible name.
    pub qr_label: Private,
}

/// Where the signed-in device is. `Core::show_code`; `ViewKey::ShowCode` says when to read again.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum ShowCodeStep {
    #[default]
    Closed,
    /// Reading what the server offers and how this account can prove it's them.
    Checking,
    /// That couldn't be read (the alert says why): "Show code" again.
    CheckFailed,
    /// The server doesn't offer it, or an admin switched it off.
    Off,
    /// No password to enter and no provider to go to.
    NoWayToProve,
    /// The server's address reaches only this computer. No code is left open.
    LocalAddress,
    /// "Prove it's you". `password`: show the field. `browser_url`: offer "Continue in browser",
    /// which opens the web page's own version of this dialog.
    Prove {
        password: bool,
        browser_url: Option<String>,
        busy: bool,
    },
    /// The code is up.
    Waiting { code: CodeToShow },
    /// A device read it: "Sign in this phone" or "Don't sign in".
    Scanned {
        device_name: String,
        digits: Private,
        /// The approve button's words.
        approve: String,
    },
    /// Approved, or being approved, and not signed in yet: the button is busy. "Don't sign in"
    /// still takes it back.
    Approving {
        device_name: String,
        digits: Private,
        approve: String,
    },
    /// The device signed in.
    Done,
    /// "Show a new code".
    Expired,
    /// Approved, and nothing says whether the device got in: "See your devices"
    /// ([`crate::wording::SEE_DEVICES`]) or "Show a new code".
    CouldNotTell,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ShowCodeView {
    pub title: String,
    pub body: String,
    /// Something went wrong that the step survives.
    pub alert: Option<String>,
    pub step: ShowCodeStep,
}

/// Why the new device's attempt ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodeSignInFailure {
    /// "Don't sign in" on the other device.
    Refused,
    AlreadyUsed,
    Expired,
    NeedsNewerApp,
    /// The server doesn't offer it, or an admin switched it off.
    Off,
    ServerTooOld,
    TooManyTries,
    /// The server can't be used at that address: its certificate, or not this app's kind of
    /// server.
    Unusable,
    /// Approved, but the sign-in itself failed.
    DidNotFinish,
}

/// Where the new device is. `Core::code_sign_in`; `ViewKey::CodeSignIn` says when to read again.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum CodeSignInStep {
    /// Scanning or typing: the screen's own business.
    #[default]
    Idle,
    /// Ask before anything is sent: the code came from another app, or the server is on plain
    /// `http` (`insecure`: show the "not secure" notice). `Core::continue_code_sign_in`.
    Confirm {
        server: String,
        insecure: bool,
        from_outside: bool,
    },
    Connecting {
        server: String,
    },
    /// Approve on the other device, which shows the same digits.
    Waiting {
        server: String,
        digits: Private,
    },
    SigningIn {
        server: String,
    },
    /// Signed in: the title is "Signed in as Ana". `Core::cancel_code_sign_in` once it is shown.
    SignedIn,
    /// Which buttons to offer: "Scan again", "Use a password". With neither, "Back". The app is
    /// back on the server it had before the attempt; `server` is the code's, when it could be read.
    Failed {
        failure: CodeSignInFailure,
        server: Option<String>,
        scan_again: bool,
        use_password: bool,
    },
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CodeSignInView {
    pub title: String,
    pub body: String,
    pub alert: Option<String>,
    pub step: CodeSignInStep,
}
