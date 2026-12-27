//! Words and formats both native apps show, so that they can't differ.

use std::time::Duration;

use crate::model::{MentionCandidate, MentionKind, RegistrationMode};

/// An invite that reached its maximum number of uses.
pub const USED_UP: &str = "Used up";

/// Asked before something would cut a running upload off: a quit, or an update's install.
pub const UPLOAD_RUNNING: &str = "An upload is still running.";

/// Asked before a quit that would delete a replay clip whose upload stopped.
pub const CLIP_NOT_UPLOADED: &str = "A clip hasn't been uploaded. Quitting deletes it.";

/// For a failure whose own words may not be shown, where the screen has no line of its own.
pub const SERVER_ERROR: &str = "The server answered with an error. Try again in a moment.";

/// After a person's name in a list of who is here, where the person is the reader.
pub const YOU_SUFFIX: &str = " (you)";

/// That someone's replay includes voices: by their name, or "Your" for this account.
pub fn replay_includes_voices(name: &str, is_self: bool) -> String {
    if is_self {
        "Your replay includes voices".to_owned()
    } else {
        format!("{name}'s replay includes voices")
    }
}

/// [`replay_includes_voices`] for everyone at once, where only a line fits.
pub fn replay_includes_voices_short(names: &[&str]) -> String {
    format!("Replay includes voices: {}", names.join(", "))
}

/// The switch, beside the replay length, for voices in replays recorded on this computer.
pub const RECORD_VOICES: &str = "Record voices too";

/// Under [`RECORD_VOICES`].
pub const RECORD_VOICES_NOTE: &str = "Replays include your microphone and the voices of others in the call. They are told, and can keep their voice out. Turning this off deletes the voices already recorded.";

/// The capture dialog's reasons for a sound that can't be put in the clip.
pub const NO_SYSTEM_SOUND: &str = "No system audio was recorded in this part.";
pub const NO_MICROPHONE_SOUND: &str = "Your microphone wasn't recorded in this part.";
/// Voices were off while this share was recorded.
pub const VOICES_NOT_RECORDED: &str = "Voices weren't recorded for this share.";
/// The server can't say who keeps voices, so nobody else is recorded.
pub const VOICES_SERVER_TOO_OLD: &str =
    "This server is too old to tell people, so their voices aren't recorded.";
/// The server didn't take the word that voices are kept, or hasn't yet.
pub const VOICES_SERVER_NOT_TOLD: &str =
    "The server couldn't tell people, so their voices aren't recorded.";
pub const NOBODY_ELSE_RECORDED: &str = "Nobody else's voice was recorded in this part.";

/// Voices that went while the capture dialog was open, all of them at once.
pub const VOICES_REMOVED: &str = "Voices were removed from this replay.";

/// "Ana", "Ana and Ben", "Ana, Ben and Cal", "Ana, Ben and 3 others".
pub fn name_list(names: &[&str]) -> String {
    match names {
        [] => String::new(),
        [one] => (*one).to_owned(),
        [first, second] => format!("{first} and {second}"),
        [first, second, third] => format!("{first}, {second} and {third}"),
        [first, second, rest @ ..] => format!("{first}, {second} and {} others", rest.len()),
    }
}

/// Under the capture dialog's voices switch: who is left out.
pub fn voices_not_included(names: &[&str]) -> String {
    format!("Not included: {}", name_list(names))
}

/// The voices of `names` went while the capture dialog was open.
pub fn voices_removed(names: &[&str]) -> String {
    match names {
        [one] => format!("{one}'s voice was removed from this replay."),
        names => format!(
            "The voices of {} were removed from this replay.",
            name_list(names)
        ),
    }
}

/// The setting that keeps this account's voice out of other people's replays.
pub const KEEP_VOICE_OUT: &str = "Keep my voice out of replays";

/// Under [`KEEP_VOICE_OUT`].
pub const KEEP_VOICE_OUT_NOTE: &str = "Semaphore Chat apps leave your voice out of replays when this is on. It can't stop someone using a changed app or another recorder.";

/// [`KEEP_VOICE_OUT`] on a server that doesn't know it.
pub const KEEP_VOICE_OUT_UNAVAILABLE: &str =
    "This server needs an update before you can turn this on.";

/// A change of [`KEEP_VOICE_OUT`] that wasn't saved.
pub const KEEP_VOICE_OUT_NOT_SAVED: &str = "Couldn't save the setting. Try again.";

/// A file over a size limit, by name, with the limit in words ("256 MB").
pub fn file_too_large(name: &str, limit: &str) -> String {
    format!("File \"{name}\" exceeds the {limit} size limit")
}

/// "42 s", "12 min", "2 h 5 min": the web's `formatTimeLeft`. Rounded up, so it never reads "0".
pub fn format_time_left(left: Duration) -> String {
    let seconds = left.as_millis().div_ceil(1000).max(1);
    if seconds < 60 {
        return format!("{seconds} s");
    }
    let minutes = seconds.div_ceil(60);
    if minutes < 60 {
        return format!("{minutes} min");
    }
    match (minutes / 60, minutes % 60) {
        (hours, 0) => format!("{hours} h"),
        (hours, minutes) => format!("{hours} h {minutes} min"),
    }
}

/// The line over the message field while slow mode holds the next send.
pub fn slowmode_line(left_ms: u64) -> String {
    format!(
        "Slow mode: you can send again in {}",
        format_time_left(Duration::from_millis(left_ms))
    )
}

/// How a mention suggestion reads: the name, and the quieter line saying who or what it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SuggestionText {
    pub name: String,
    pub detail: String,
}

/// A person reads as their name over their handle; anything else as what is inserted over what it
/// does ("@here" over who hears it, "@devs" over "4 members").
pub fn mention_suggestion_text(candidate: &MentionCandidate) -> SuggestionText {
    if candidate.kind == MentionKind::User {
        return SuggestionText {
            name: candidate.label.clone(),
            detail: candidate.insert_text.clone(),
        };
    }
    // Core's label for @here and @channel is the word again: say who hears it.
    let detail = match (candidate.kind, candidate.id.as_str()) {
        (MentionKind::Special, "here") => "Notify online members in this channel",
        (MentionKind::Special, "channel") => "Notify all members in this channel",
        _ => candidate.label.as_str(),
    };
    SuggestionText {
        name: candidate.insert_text.clone(),
        detail: detail.to_owned(),
    }
}

/// The speeds the players offer, as recorded first being 1.0.
pub const PLAYBACK_SPEEDS: [f32; 5] = [0.5, 1., 1.25, 1.5, 2.];

/// "1x", "1.25x".
pub fn speed_label(speed: f32) -> String {
    format!("{speed}x")
}

/// The warning that this account was signed in to on another device, from `ip_address` if the
/// server knows it; with `provider_linked`, that a sign-in provider was connected to it.
/// Disconnecting one is on the web page only.
pub fn new_sign_in(ip_address: Option<&str>, provider_linked: bool) -> String {
    if provider_linked {
        return "A sign-in provider was connected to your account. If this wasn't you, disconnect it in Settings > Sessions on the web.".to_owned();
    }
    let from = ip_address
        .map(|ip| format!(" from {ip}"))
        .unwrap_or_default();
    format!(
        "Your account was signed in to on another device{from}. If this wasn't you, sign it out in Settings > Sessions. Then change your password if you can."
    )
}

/// Who removed a message and why, from the removing user's shown name and the reason: only
/// moderators are sent those. `None` when neither is known.
pub fn removed_line(by: Option<&str>, reason: Option<&str>) -> Option<String> {
    match (by, reason.filter(|reason| !reason.is_empty())) {
        (None, None) => None,
        (Some(by), None) => Some(format!("Removed by {by}")),
        (None, Some(reason)) => Some(format!("Removed: {reason}")),
        (Some(by), Some(reason)) => Some(format!("Removed by {by}: {reason}")),
    }
}

/// The line for a failed call that never reached the server, by its client code.
pub fn connection_problem(code: &str) -> Option<&'static str> {
    use crate::auth_forms::{SignInProblem, sign_in_problem_text};
    use crate::backend::client_codes::{CLIENT_TLS, CLIENT_UNREACHABLE};
    let problem = match code {
        CLIENT_UNREACHABLE => SignInProblem::Unreachable,
        CLIENT_TLS => SignInProblem::Tls,
        _ => return None,
    };
    Some(sign_in_problem_text(problem))
}

/// `n.toLocaleString()` in English: thousands separated by commas.
pub fn grouped(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// A tile's number: grouped below a million, from there compact with at most one decimal ("1M",
/// "1.2M"), as the web's `Intl.NumberFormat(.., { notation: "compact", maximumFractionDigits: 1 })`.
pub fn count_label(n: u64) -> String {
    const UNITS: [(f64, &str); 3] = [(1e6, "M"), (1e9, "B"), (1e12, "T")];
    if n < 1_000_000 {
        return grouped(n);
    }
    let value = n as f64;
    let mut unit = 0;
    while unit + 1 < UNITS.len() && value >= UNITS[unit + 1].0 {
        unit += 1;
    }
    let mut scaled = (value / UNITS[unit].0 * 10.).round() / 10.;
    // 999.95M rounds to 1000M: Intl moves it up a unit.
    if scaled >= 1000. && unit + 1 < UNITS.len() {
        unit += 1;
        scaled = (value / UNITS[unit].0 * 10.).round() / 10.;
    }
    format!("{scaled}{}", UNITS[unit].1)
}

// ----- signing in with the server's own provider (#287): the web's words --------------------------

/// The browser button when the server names no other words for it.
/// Settings: the switch for the scheduled update check.
pub const AUTOMATIC_UPDATE_CHECKS: &str = "Check for updates automatically";
/// Settings: the update line before the first check.
pub const UPDATE_NOT_CHECKED: &str = "Not checked yet.";
/// The call view's filter that leaves out people with no camera or screen share.
pub const ONLY_SHOW_SHARING: &str = "Only show people sharing";
/// The call's way into Settings > Voice and video.
pub const VOICE_AND_VIDEO_SETTINGS: &str = "Voice and video settings";

pub const SIGN_IN_WITH_BROWSER: &str = "Sign in with browser";
/// Under that button.
pub const BROWSER_SIGN_IN_HINT: &str =
    "Opens your browser, so you can use its password manager or the session you already have.";
/// A password sign-in the server refused because it has passwords off.
pub const PASSWORD_SIGN_IN_OFF: &str =
    "Password sign-in is turned off on this server. Use the other sign-in button.";
/// Passwords off and nothing else this app can use.
pub const NO_WAY_TO_SIGN_IN: &str = "Password sign-in is turned off on this server, and it offers this app no other way to sign in. Ask an administrator.";
pub const SIGN_IN_METHODS: &str = "Sign-in methods";
pub const SIGN_IN_PROVIDER: &str = "Sign-in provider";
pub const NOT_CONNECTED: &str = "Not connected";
pub const LINKED_TO_PROVIDER: &str = "Linked to the provider";
pub const NO_PASSWORD: &str = "No password";
pub const REMOVE_PROVIDER_LINK: &str = "Remove provider link";
/// Under the owner's "Sign-in" page title: the one place the interface says "OIDC", since an
/// owner needs the term to set up their provider.
pub const SIGN_IN_SETTINGS_CAPTION: &str =
    "Let people sign in with your own identity provider, using OpenID Connect (OIDC).";
pub const SIGN_IN_SETTINGS_FAILED: &str = "Couldn't load the sign-in settings";
pub const SIGN_IN_METHODS_FAILED: &str = "Couldn't load your sign-in methods";
pub const CONNECTED: &str = "Connected";
/// The button that opens the web page where sign-in is changed.
pub const CHANGE_IN_BROWSER: &str = "Change in browser";
/// Added to "delete this user" while a provider is on.
pub const DELETE_WITH_PROVIDER: &str = "If new accounts are made automatically, they can sign in with the provider again and get a new, empty account. Ban them instead to keep them out.";

/// The browser button's words: the server's for its provider, else [`SIGN_IN_WITH_BROWSER`].
pub fn browser_sign_in_label(provider_button_text: Option<&str>) -> String {
    provider_button_text
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .unwrap_or(SIGN_IN_WITH_BROWSER)
        .to_owned()
}

/// The screen before joining, while this app's call is on another server: joining leaves it.
pub fn call_elsewhere_note(server: &str) -> String {
    format!("You're in a call on {server}. Joining moves you here.")
}

/// "Connected as alice@example.com", or "Connected".
pub fn connected_line(label: Option<&str>) -> String {
    match label.filter(|label| !label.is_empty()) {
        Some(label) => format!("Connected as {label}"),
        None => "Connected".to_owned(),
    }
}

/// The "Password" row of the sign-in methods.
pub fn password_line(has_password: bool, password_sign_in: bool) -> &'static str {
    if !has_password {
        "This account has no password"
    } else if password_sign_in {
        "Set"
    } else {
        "Password sign-in is off on this server"
    }
}

/// Why the connection can't be changed, when it can't.
pub fn sign_in_methods_note(
    linked: bool,
    has_password: bool,
    password_sign_in: bool,
) -> Option<&'static str> {
    if linked && !password_sign_in {
        Some("Password sign-in is off on this server, so the provider can't be disconnected.")
    } else if linked && !has_password {
        Some(
            "You sign in only through the provider. To disconnect it, first ask an administrator to set a password for you.",
        )
    } else if !has_password {
        Some("To connect the provider, first ask an administrator to set a password for you.")
    } else {
        None
    }
}

/// What the "Remove provider link" confirm says.
pub fn remove_provider_link_description(has_password: bool, password_sign_in: bool) -> String {
    let base = "This signs them out everywhere.";
    match (has_password, password_sign_in) {
        (true, true) => base.to_owned(),
        (true, false) => format!(
            "{base} Password sign-in is off, so they can't sign in until they're linked again or passwords are turned back on."
        ),
        (false, true) => format!(
            "{base} They have no password, so they can't sign in until you set one with Reset password."
        ),
        // Connecting again takes the account's password.
        (false, false) => format!(
            "{base} They have no password, so they can't connect again until you set one with Reset password."
        ),
    }
}

/// date-fns' `formatDistanceToNow(.., { addSuffix: true })`, in English, as the web shows it.
pub fn relative_time(now_ms: i64, then_ms: i64) -> String {
    let seconds = (now_ms - then_ms) as f64 / 1000.;
    let future = seconds < 0.;
    let seconds = seconds.abs();
    let minutes = (seconds / 60.).round() as i64;
    let distance = if seconds < 30. {
        "less than a minute".to_owned()
    } else if minutes < 2 {
        "1 minute".to_owned()
    } else if minutes < 45 {
        format!("{minutes} minutes")
    } else if minutes < 90 {
        "about 1 hour".to_owned()
    } else if minutes < 1440 {
        format!("about {} hours", (minutes as f64 / 60.).round() as i64)
    } else if minutes < 2520 {
        "1 day".to_owned()
    } else if minutes < 43200 {
        format!("{} days", (minutes as f64 / 1440.).round() as i64)
    } else if minutes < 86400 {
        let months = (minutes as f64 / 43200.).round() as i64;
        format!("about {months} month{}", if months == 1 { "" } else { "s" })
    } else if minutes < 525_600 {
        format!(
            "{} months",
            (minutes as f64 / 43200.).round().max(2.) as i64
        )
    } else {
        // A year and up: "about", "over" or "almost", by the months left over.
        let months = minutes / 43200;
        let years = months / 12;
        let rest = months % 12;
        if rest < 3 {
            format!("about {years} year{}", if years == 1 { "" } else { "s" })
        } else if rest < 9 {
            format!("over {years} year{}", if years == 1 { "" } else { "s" })
        } else {
            format!("almost {} years", years + 1)
        }
    };
    if future {
        format!("in {distance}")
    } else {
        format!("{distance} ago")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_account_is_named_with_its_username() {
        assert_eq!(account_name("amy", Some("Amy Lee")), "Amy Lee (@amy)");
        assert_eq!(account_name("amy", Some("amy")), "amy");
        assert_eq!(account_name("amy", Some("")), "amy");
        assert_eq!(account_name("amy", None), "amy");
    }

    #[test]
    fn a_new_sign_in_names_the_address_only_when_known() {
        assert_eq!(
            new_sign_in(Some("203.0.113.7"), false),
            "Your account was signed in to on another device from 203.0.113.7. If this wasn't you, sign it out in Settings > Sessions. Then change your password if you can."
        );
        assert_eq!(
            new_sign_in(None, false),
            "Your account was signed in to on another device. If this wasn't you, sign it out in Settings > Sessions. Then change your password if you can."
        );
        assert_eq!(
            new_sign_in(Some("203.0.113.7"), true),
            "A sign-in provider was connected to your account. If this wasn't you, disconnect it in Settings > Sessions on the web."
        );
    }

    #[test]
    fn a_removed_message_says_what_is_known() {
        assert_eq!(removed_line(None, None), None);
        assert_eq!(removed_line(None, Some("")), None);
        assert_eq!(
            removed_line(Some("Ada"), Some("")).as_deref(),
            Some("Removed by Ada")
        );
        assert_eq!(
            removed_line(None, Some("spam")).as_deref(),
            Some("Removed: spam")
        );
        assert_eq!(
            removed_line(Some("Ada"), Some("spam")).as_deref(),
            Some("Removed by Ada: spam")
        );
    }

    #[test]
    fn speeds_are_labelled_without_trailing_zeros() {
        assert_eq!(
            PLAYBACK_SPEEDS.map(speed_label),
            ["0.5x", "1x", "1.25x", "1.5x", "2x"]
        );
    }

    #[test]
    fn counts_go_compact_from_a_million() {
        assert_eq!(count_label(999_999), "999,999");
        assert_eq!(count_label(1_000_000), "1M");
        assert_eq!(count_label(1_250_000), "1.3M");
        assert_eq!(count_label(999_950_000), "1B");
    }
}

#[cfg(test)]
mod suggestion_tests {
    use super::*;

    fn candidate(kind: MentionKind, id: &str, label: &str, insert: &str) -> MentionCandidate {
        MentionCandidate {
            kind,
            id: id.into(),
            label: label.into(),
            insert_text: insert.into(),
            avatar_file_id: None,
        }
    }

    #[test]
    fn suggestions_say_who_or_what_they_are() {
        let read = |c| {
            let text = mention_suggestion_text(&c);
            (text.name, text.detail)
        };
        let is = |name: &str, detail: &str| (name.to_owned(), detail.to_owned());
        assert_eq!(
            read(candidate(MentionKind::User, "u", "Ava Chen", "@ava")),
            is("Ava Chen", "@ava")
        );
        assert_eq!(
            read(candidate(MentionKind::Special, "here", "here", "@here")),
            is("@here", "Notify online members in this channel")
        );
        assert_eq!(
            read(candidate(
                MentionKind::Special,
                "channel",
                "channel",
                "@channel"
            )),
            is("@channel", "Notify all members in this channel")
        );
        assert_eq!(
            read(candidate(MentionKind::Alias, "g", "4 members", "@devs")),
            is("@devs", "4 members")
        );
    }
}

#[cfg(test)]
mod sign_in_tests {
    use super::*;

    #[test]
    fn the_browser_button_takes_the_servers_words() {
        assert_eq!(browser_sign_in_label(None), "Sign in with browser");
        assert_eq!(browser_sign_in_label(Some("  ")), "Sign in with browser");
        assert_eq!(
            browser_sign_in_label(Some("Sign in with Acme")),
            "Sign in with Acme"
        );
    }

    #[test]
    fn the_method_rows_say_each_state() {
        assert_eq!(connected_line(Some("a@b.c")), "Connected as a@b.c");
        assert_eq!(connected_line(None), "Connected");
        assert_eq!(password_line(false, true), "This account has no password");
        assert_eq!(password_line(true, true), "Set");
        assert_eq!(
            password_line(true, false),
            "Password sign-in is off on this server"
        );
    }

    #[test]
    fn the_note_explains_only_what_cannot_be_changed() {
        assert_eq!(sign_in_methods_note(true, true, true), None);
        assert_eq!(sign_in_methods_note(false, true, true), None);
        assert_eq!(sign_in_methods_note(false, true, false), None);
        assert!(
            sign_in_methods_note(true, true, false)
                .unwrap()
                .contains("can't be disconnected")
        );
        assert!(
            sign_in_methods_note(true, false, true)
                .unwrap()
                .starts_with("You sign in only")
        );
        assert!(
            sign_in_methods_note(false, false, true)
                .unwrap()
                .starts_with("To connect")
        );
    }

    #[test]
    fn removing_a_link_warns_of_a_lock_out() {
        assert_eq!(
            remove_provider_link_description(true, true),
            "This signs them out everywhere."
        );
        assert!(remove_provider_link_description(false, true).contains("Reset password"));
        assert!(remove_provider_link_description(true, false).contains("Password sign-in is off"));
        let neither = remove_provider_link_description(false, false);
        assert!(
            neither.contains("can't connect again until you set one"),
            "{neither}"
        );
        assert!(!neither.contains("turned back on"), "{neither}");
    }
}

// ----- what is at an address that isn't a server to sign in to (the connect screens' words) -------

pub const TLS_TITLE: &str = "The connection isn't secure";
pub const NOT_SEMAPHORE_TITLE: &str = "That isn't a Semaphore Chat server";
pub const NOT_SEMAPHORE_BODY: &str =
    "Something answered at that address, but not Semaphore Chat. Check the address.";

/// Under [`TLS_TITLE`]. `this`: "device" or "computer".
pub fn tls_body(this: &str) -> String {
    format!(
        "This {this} doesn't trust the server's certificate, or the server doesn't use HTTPS at that address."
    )
}

// ----- signing in with a code: a signed-in device shows it, a new one reads it ---------------------

/// The settings row, its button and the dialog's first title.
pub const SHOW_CODE_TITLE: &str = "Sign in on your phone";
pub const SHOW_CODE_ROW_HINT: &str = "Scan a code instead of typing your password.";
pub const SHOW_CODE: &str = "Show code";
pub const SHOW_CODE_PROVE: &str = "Enter your password to show the code.";
pub const SHOW_CODE_PROVE_IN_BROWSER: &str = "Sign in with your provider again to show the code.";
pub const CONTINUE_IN_BROWSER: &str = "Continue in browser";
pub const SHOW_CODE_NO_PROOF_PASSWORDS_OFF: &str = "Password sign-in is turned off and this account isn't connected to a sign-in provider. Sign out, then sign in through the provider to connect it.";
pub const SHOW_CODE_NO_PROOF: &str = "This account has no password and isn't connected to a sign-in provider. Ask an administrator to set a password.";
pub const SHOW_CODE_SCAN: &str = "Scan this with your phone";
pub const SHOW_CODE_SCAN_BODY: &str =
    "On your phone, open Semaphore Chat and tap Scan a code. Don't see it? Update the app.";
/// Above the server's address and the letters.
pub const SHOW_CODE_TYPE_INSTEAD: &str = "Can't scan? Choose Type the code and enter:";
pub const SHOW_CODE_LIFE: &str = "Works for 5 minutes.";
pub const COPY_CODE: &str = "Copy code";
pub const SHOW_CODE_REFUSE: &str = "Don't sign in";
pub const SHOW_CODE_EXPIRED: &str = "This code has expired";
pub const SHOW_CODE_EXPIRED_BODY: &str =
    "Codes only work for a few minutes, and a new code replaces the old one.";
pub const SHOW_NEW_CODE: &str = "Show a new code";
/// After an approval, when nothing says whether it was used.
pub const SHOW_CODE_UNKNOWN_BODY: &str = "Check your list of devices.";
/// The button under [`SHOW_CODE_UNKNOWN_BODY`], to the list of devices.
pub const SEE_DEVICES: &str = "See your devices";
pub const SHOW_CODE_OFFLINE: &str = "Couldn't reach the server. Trying again.";
pub const SHOW_CODE_UNREACHABLE: &str = "Couldn't reach the server. Try again.";
pub const SHOW_CODE_LOCAL: &str = "Your phone can't reach this address";
pub const SHOW_CODE_JUST_OFF: &str = "Signing in with a code was just turned off on this server.";
pub const WRONG_PASSWORD: &str = "Wrong password";
pub const TOO_MANY_TRIES: &str = "Too many tries. Wait a few minutes, then try again.";

/// What the device waiting to sign in is, for the words about it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum DeviceKind {
    Phone,
    Computer,
    Browser,
    #[default]
    Device,
}

impl DeviceKind {
    fn noun(self) -> &'static str {
        match self {
            Self::Phone => "phone",
            Self::Computer => "computer",
            Self::Browser => "browser",
            Self::Device => "device",
        }
    }

    /// "Sign in this phone?"
    pub fn confirm_title(self) -> String {
        format!("{}?", self.approve())
    }

    /// The button.
    pub fn approve(self) -> String {
        format!("Sign in this {}", self.noun())
    }

    pub fn same_digits(self) -> String {
        format!("Your {} should show the same number.", self.noun())
    }

    pub fn warning(self) -> String {
        let which = match self {
            Self::Phone => "a phone you're holding".to_owned(),
            _ => format!("a {} that's in front of you", self.noun()),
        };
        format!("Only approve {which}. Nobody from Semaphore Chat will ask you to do this.")
    }

    pub fn signed_in(self) -> String {
        format!("Your {} is signed in", self.noun())
    }

    pub fn unknown(self) -> String {
        format!("We couldn't tell if your {} finished", self.noun())
    }
}

/// "**Pixel 8** wants to sign in as you."
pub fn device_wants_in(device: &str) -> String {
    format!("{device} wants to sign in as you.")
}

pub fn device_signed_in(device: &str) -> String {
    format!("{device} is now in your list of devices. You can sign it out there.")
}

pub fn address_is_local(host: &str) -> String {
    format!(
        "You opened Semaphore Chat at {host}. Open it at the address your phone uses, then try again."
    )
}

/// The QR code's accessible name.
pub fn code_label(letters: &str) -> String {
    format!("Code for your phone. You can type {letters} instead.")
}

/// Six digits as `482 913`.
pub fn code_digits(digits: &str) -> String {
    match digits.split_at_checked(3) {
        Some((first, rest)) if digits.len() == 6 => format!("{first} {rest}"),
        _ => digits.to_owned(),
    }
}

// The new device.
pub const SCAN_A_CODE: &str = "Scan a code";
pub const SCAN_A_CODE_HINT: &str = "Signed in on a computer? Open Settings, then Sessions there.";
pub const TYPE_THE_CODE: &str = "Type the code";
pub const SCAN_PROMPT: &str = "Point your phone at the code on your computer.";
/// The camera was refused.
pub const SCAN_CAMERA_NEEDED: &str =
    "Semaphore Chat needs the camera to scan. You can type the code instead.";
/// A call has the camera.
pub const SCAN_CAMERA_IN_CALL: &str =
    "You can't scan during a call. You can type the code instead.";
pub const SCAN_CAMERA_FAILED: &str = "The camera didn't start. You can type the code instead.";
/// "Type the code" from the scanner with no server chosen yet.
pub const SCAN_TYPE_NEEDS_SERVER: &str = "To type the code, first enter your server's address.";
pub const TYPE_PROMPT: &str = "Enter the code from your computer.";
pub const NOT_A_SIGN_IN_CODE: &str = "That isn't a Semaphore Chat code.";
pub const ALREADY_SIGNED_IN: &str = "You're already signed in";
pub const ALREADY_SIGNING_IN: &str = "You're already signing in";
pub const CODE_FROM_OUTSIDE: &str = "You opened a sign-in code from another app.";
/// Under [`CODE_FROM_OUTSIDE`], before the person agrees.
pub const CODE_WHOSE_ACCOUNT: &str = "This signs you in to the account of whoever made the code.";
pub const CODE_PLAIN_HTTP: &str = "This server's address isn't secure.";
pub const CODE_APPROVE_TITLE: &str = "Now approve on your computer";
pub const CODE_SAME_DIGITS: &str = "Your computer should show the same number.";
pub const CODE_REFUSED: &str = "The sign-in was refused on your computer.";
pub const CODE_USED: &str =
    "This code was already used. If that wasn't you, don't approve it on your computer.";
pub const CODE_EXPIRED: &str = "This code has expired. Show a new one on your computer.";
pub const CODE_NEEDS_NEWER_APP: &str = "This code needs a newer version of the app.";
pub const CODE_OFF: &str = "This server doesn't allow signing in with a code.";
pub const CODE_DID_NOT_FINISH: &str =
    "The sign-in didn't finish. Show a new code on your computer.";
pub const SCAN_AGAIN: &str = "Scan again";
/// The admin's switch for signing in with a code, and what is under it.
pub const CODE_SWITCH: &str = "Sign in with a code";
pub const CODE_SWITCH_HINT: &str =
    "People can sign in on a phone by scanning a code on a device where they're already signed in.";
pub const USE_A_PASSWORD: &str = "Use a password";

/// "Sign in to chat.example.com?"
pub fn sign_in_to(server: &str) -> String {
    format!("Sign in to {server}?")
}

pub fn connecting_to(server: &str) -> String {
    format!("Connecting to {server}")
}

pub fn cant_reach_retrying(server: &str) -> String {
    format!("Can't reach {server}. Trying again.")
}

pub fn cant_reach(server: &str) -> String {
    format!("Can't reach {server}.")
}

/// Under a failed step: which server it was.
pub fn code_server(server: &str) -> String {
    format!("Server: {server}")
}

pub fn signed_in_as(name: &str) -> String {
    format!("Signed in as {name}")
}

/// The account as a notice names it: the username is always in it, a display name alone could be
/// anyone's.
pub fn account_name(username: &str, display_name: Option<&str>) -> String {
    match display_name {
        Some(name) if !name.is_empty() && name != username => format!("{name} (@{username})"),
        _ => username.to_owned(),
    }
}

// ----- custom invite links --------------------------------------------------------------------

pub const CUSTOM_LINK_TOO_SHORT: &str = "Use at least 3 characters.";
pub const CUSTOM_LINK_TOO_LONG: &str = "Use 32 characters or fewer.";
pub const CUSTOM_LINK_BAD_CHARACTERS: &str = "Use only letters, numbers and hyphens.";
pub const CUSTOM_LINK_BAD_HYPHENS: &str =
    "Start and end with a letter or number, and use one hyphen at a time.";
pub const CUSTOM_LINK_NOTE_OPEN: &str = "Anyone who knows or guesses this link can join this community, including people new to this server.";
pub const CUSTOM_LINK_NOTE_ACCOUNT: &str =
    "Anyone with an account on this server who knows or guesses this link can join this community.";
pub const CUSTOM_LINK_NOTE_PROVIDER: &str =
    "Anyone who can sign in to this server and knows or guesses this link can join this community.";
pub const CUSTOM_LINK_NOTE_INVITE_ONLY: &str =
    "People without an account still need an invite link.";
pub const CUSTOM_LINK_NOTE_CLOSED: &str = "This server isn't taking new accounts.";
pub const CUSTOM_LINK_NO_ACCOUNT_INVITE_ONLY: &str =
    "No account yet? Ask someone on this server for an invite link.";

/// The community settings card for the custom link, and its dialogs.
pub const CUSTOM_LINK_TITLE: &str = "Custom link";
pub const CUSTOM_LINK_LOADING: &str = "Loading the custom link";
pub const CUSTOM_LINK_LOAD_FAILED: &str = "Couldn't load the custom link.";
pub const CUSTOM_LINK_SET: &str = "Set a custom link";
pub const CUSTOM_LINK_CHANGE_TITLE: &str = "Change the custom link";
pub const CUSTOM_LINK_FIELD: &str = "Link name";
pub const CUSTOM_LINK_EXAMPLE: &str = "our-name";
pub const CUSTOM_LINK_HELPER: &str = "3 to 32 characters: letters, numbers and hyphens.";
pub const CUSTOM_LINK_SAVE: &str = "Save link";
pub const CUSTOM_LINK_TAKEN: &str = "That name is taken. Try another.";
pub const CUSTOM_LINK_SAVE_FAILED: &str = "Couldn't save the link. Try again.";
pub const CUSTOM_LINK_SAVED: &str = "Custom link saved";
pub const CUSTOM_LINK_COPY: &str = "Copy link";
pub const CUSTOM_LINK_TURN_OFF_TITLE: &str = "Turn off the custom link?";
pub const CUSTOM_LINK_TURN_OFF: &str = "Turn off link";
pub const CUSTOM_LINK_TURN_OFF_FAILED: &str = "Couldn't turn off the link. Try again.";
pub const CUSTOM_LINK_TURNED_OFF: &str = "Custom link turned off";

/// The note under a community's custom link, by the server's registration mode. A sign-in provider
/// may make accounts in every mode, so with one the note doesn't say who has an account.
pub fn custom_link_note(mode: RegistrationMode, has_provider: bool) -> String {
    match mode {
        RegistrationMode::Open => CUSTOM_LINK_NOTE_OPEN.to_owned(),
        _ if has_provider => CUSTOM_LINK_NOTE_PROVIDER.to_owned(),
        RegistrationMode::InviteOnly => {
            format!("{CUSTOM_LINK_NOTE_ACCOUNT} {CUSTOM_LINK_NOTE_INVITE_ONLY}")
        }
        RegistrationMode::Closed => {
            format!("{CUSTOM_LINK_NOTE_ACCOUNT} {CUSTOM_LINK_NOTE_CLOSED}")
        }
    }
}

/// The warning while a custom link is about to be renamed.
pub fn custom_link_change_warning(old: &str) -> String {
    format!("\u{201c}{old}\u{201d} stops working at once, and another community can take it.")
}

/// What turning off a custom link does, naming the link.
pub fn custom_link_turn_off_text(name: &str) -> String {
    format!(
        "\u{201c}{name}\u{201d} stops working at once, and another community can take the name. People who joined with it stay."
    )
}

/// How many people joined with a custom link.
pub fn custom_link_joined(uses: u32) -> String {
    format!("{} joined with this link", grouped(u64::from(uses)))
}

/// The first line of a signed-out join page for a custom link that doesn't take new accounts.
pub fn custom_link_sign_in_text(has_provider: bool) -> String {
    if has_provider {
        "Sign in to join."
    } else {
        "Sign in to join with your account on this server."
    }
    .to_owned()
}

/// What that page says to people without an account. `provider_button` is the text on the sign-in
/// provider's button, on a server that has one.
pub fn custom_link_no_account_text(
    mode: RegistrationMode,
    provider_button: Option<&str>,
) -> String {
    match (mode, provider_button) {
        (RegistrationMode::Open, _) => String::new(),
        (_, Some(button)) => {
            format!("No account yet? \u{201c}{button}\u{201d} may create one.")
        }
        (RegistrationMode::InviteOnly, None) => CUSTOM_LINK_NO_ACCOUNT_INVITE_ONLY.to_owned(),
        (RegistrationMode::Closed, None) => CUSTOM_LINK_NOTE_CLOSED.to_owned(),
    }
}

#[cfg(test)]
mod voice_line_tests {
    use super::*;

    #[test]
    fn a_long_list_of_names_is_cut() {
        assert_eq!(name_list(&[]), "");
        assert_eq!(name_list(&["Ana"]), "Ana");
        assert_eq!(name_list(&["Ana", "Ben"]), "Ana and Ben");
        assert_eq!(name_list(&["Ana", "Ben", "Cal"]), "Ana, Ben and Cal");
        assert_eq!(
            name_list(&["Ana", "Ben", "Cal", "Dan", "Eve"]),
            "Ana, Ben and 3 others"
        );
    }

    #[test]
    fn the_removal_says_whose() {
        assert_eq!(
            voices_removed(&["Ben"]),
            "Ben's voice was removed from this replay."
        );
        assert_eq!(
            voices_removed(&["Ana", "Ben"]),
            "The voices of Ana and Ben were removed from this replay."
        );
    }
}
