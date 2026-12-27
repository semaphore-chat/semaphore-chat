//! Core's shared words and formats (`semaphore_core::wording`).

use semaphore_core::model::{ErrorView, MentionCandidate};
use semaphore_core::platform::CoreError;
use semaphore_core::wording::{self, SuggestionText};

#[uniffi::remote(Record)]
pub struct SuggestionText {
    pub name: String,
    pub detail: String,
}

/// A file over a size limit, by name, with the limit in words ("256 MB").
#[uniffi::export]
pub fn file_too_large(name: String, limit: String) -> String {
    semaphore_core::wording::file_too_large(&name, &limit)
}

/// The browser sign-in button's words: the server's own for its provider, else ours.
#[uniffi::export]
pub fn browser_sign_in_label(provider_button_text: Option<String>) -> String {
    semaphore_core::wording::browser_sign_in_label(provider_button_text.as_deref())
}

/// What the sign-in screen says when passwords are off and there is no other way in.
#[uniffi::export]
pub fn no_way_to_sign_in_text() -> String {
    semaphore_core::wording::NO_WAY_TO_SIGN_IN.to_owned()
}

/// The fixed words of the sign-in settings pages, as the desktop writes them.
#[derive(uniffi::Record)]
pub struct SignInWords {
    pub methods_title: String,
    pub methods_failed: String,
    pub provider_label: String,
    pub connected: String,
    pub change_in_browser: String,
    pub settings_caption: String,
    pub settings_failed: String,
    pub remove_provider_link: String,
    pub code_switch: String,
    pub code_switch_hint: String,
}

#[uniffi::export]
pub fn sign_in_words() -> SignInWords {
    SignInWords {
        methods_title: wording::SIGN_IN_METHODS.to_owned(),
        methods_failed: wording::SIGN_IN_METHODS_FAILED.to_owned(),
        provider_label: wording::SIGN_IN_PROVIDER.to_owned(),
        connected: wording::CONNECTED.to_owned(),
        change_in_browser: wording::CHANGE_IN_BROWSER.to_owned(),
        settings_caption: wording::SIGN_IN_SETTINGS_CAPTION.to_owned(),
        settings_failed: wording::SIGN_IN_SETTINGS_FAILED.to_owned(),
        remove_provider_link: wording::REMOVE_PROVIDER_LINK.to_owned(),
        code_switch: wording::CODE_SWITCH.to_owned(),
        code_switch_hint: wording::CODE_SWITCH_HINT.to_owned(),
    }
}

/// The entrance sound dialog's and switch's words, as the native apps show them.
#[derive(uniffi::Record)]
pub struct EntranceSoundWords {
    pub title: String,
    pub none: String,
    pub preview: String,
    pub stop: String,
    pub your_sound: String,
    pub empty: String,
    pub deleted: String,
    pub no_right: String,
    pub load_failed: String,
    pub try_again: String,
    pub save_failed: String,
    pub old_server: String,
    pub switch: String,
    pub switch_help: String,
}

#[uniffi::export]
pub fn entrance_sound_words() -> EntranceSoundWords {
    use semaphore_core::entrance as words;
    EntranceSoundWords {
        title: words::TITLE.to_owned(),
        none: words::NONE.to_owned(),
        preview: words::PREVIEW.to_owned(),
        stop: words::STOP.to_owned(),
        your_sound: words::YOUR_SOUND.to_owned(),
        empty: words::EMPTY.to_owned(),
        deleted: words::DELETED.to_owned(),
        no_right: words::NO_RIGHT.to_owned(),
        load_failed: words::LOAD_FAILED.to_owned(),
        try_again: words::TRY_AGAIN.to_owned(),
        save_failed: words::SAVE_FAILED.to_owned(),
        old_server: words::OLD_SERVER.to_owned(),
        switch: words::SWITCH.to_owned(),
        switch_help: words::SWITCH_HELP.to_owned(),
    }
}

/// The entrance sound dialog's note, with the community's name.
#[uniffi::export]
pub fn entrance_sound_note(community: String) -> String {
    semaphore_core::entrance::note(&community)
}

/// How long an entrance sound preview plays before stopping.
#[uniffi::export]
pub fn entrance_preview_ms() -> u64 {
    semaphore_core::entrance::PREVIEW_MAX_MS
}

#[uniffi::export]
pub fn entrance_preview_max_ms() -> u64 {
    entrance_preview_ms()
}

/// The community settings card for the custom link, and its dialogs.
#[derive(uniffi::Record)]
pub struct CustomLinkWords {
    pub title: String,
    pub loading: String,
    pub load_failed: String,
    pub set: String,
    pub change_title: String,
    pub field: String,
    pub example: String,
    pub helper: String,
    pub save: String,
    pub saved: String,
    pub copy: String,
    pub taken: String,
    /// The server's error code for a taken or reserved name.
    pub taken_code: String,
    pub save_failed: String,
    pub turn_off_title: String,
    pub turn_off: String,
    pub turn_off_failed: String,
    pub turned_off: String,
}

#[uniffi::export]
pub fn custom_link_words() -> CustomLinkWords {
    CustomLinkWords {
        title: wording::CUSTOM_LINK_TITLE.to_owned(),
        loading: wording::CUSTOM_LINK_LOADING.to_owned(),
        load_failed: wording::CUSTOM_LINK_LOAD_FAILED.to_owned(),
        set: wording::CUSTOM_LINK_SET.to_owned(),
        change_title: wording::CUSTOM_LINK_CHANGE_TITLE.to_owned(),
        field: wording::CUSTOM_LINK_FIELD.to_owned(),
        example: wording::CUSTOM_LINK_EXAMPLE.to_owned(),
        helper: wording::CUSTOM_LINK_HELPER.to_owned(),
        save: wording::CUSTOM_LINK_SAVE.to_owned(),
        saved: wording::CUSTOM_LINK_SAVED.to_owned(),
        copy: wording::CUSTOM_LINK_COPY.to_owned(),
        taken: wording::CUSTOM_LINK_TAKEN.to_owned(),
        taken_code: semaphore_core::custom_links::CUSTOM_LINK_TAKEN_CODE.to_owned(),
        save_failed: wording::CUSTOM_LINK_SAVE_FAILED.to_owned(),
        turn_off_title: wording::CUSTOM_LINK_TURN_OFF_TITLE.to_owned(),
        turn_off: wording::CUSTOM_LINK_TURN_OFF.to_owned(),
        turn_off_failed: wording::CUSTOM_LINK_TURN_OFF_FAILED.to_owned(),
        turned_off: wording::CUSTOM_LINK_TURNED_OFF.to_owned(),
    }
}

/// What is at an address that isn't a server to sign in to, on the connect screens.
#[derive(uniffi::Record)]
pub struct ServerTroubleWords {
    pub tls_title: String,
    pub tls_body: String,
    pub not_semaphore_title: String,
    pub not_semaphore_body: String,
}

#[uniffi::export]
pub fn server_trouble_words() -> ServerTroubleWords {
    ServerTroubleWords {
        tls_title: wording::TLS_TITLE.to_owned(),
        tls_body: wording::tls_body("device"),
        not_semaphore_title: wording::NOT_SEMAPHORE_TITLE.to_owned(),
        not_semaphore_body: wording::NOT_SEMAPHORE_BODY.to_owned(),
    }
}

/// The fixed words of the update settings and the call's options, as the desktop writes them.
#[derive(uniffi::Record)]
pub struct DeviceWords {
    pub automatic_update_checks: String,
    pub update_not_checked: String,
    pub only_show_sharing: String,
    pub voice_and_video_settings: String,
}

#[uniffi::export]
pub fn device_words() -> DeviceWords {
    DeviceWords {
        automatic_update_checks: wording::AUTOMATIC_UPDATE_CHECKS.to_owned(),
        update_not_checked: wording::UPDATE_NOT_CHECKED.to_owned(),
        only_show_sharing: wording::ONLY_SHOW_SHARING.to_owned(),
        voice_and_video_settings: wording::VOICE_AND_VIDEO_SETTINGS.to_owned(),
    }
}

/// How a mention suggestion reads.
#[uniffi::export]
pub fn mention_suggestion_text(candidate: MentionCandidate) -> SuggestionText {
    wording::mention_suggestion_text(&candidate)
}

/// The line the user may see about a failure (`CoreError::shown`); null for the caller's own.
#[uniffi::export]
pub fn shown_error(error: CoreError) -> Option<String> {
    error.shown().map(str::to_owned)
}

/// The line for a failed read or change (`ErrorView::line`).
#[uniffi::export]
pub fn error_line(error: ErrorView) -> String {
    error.line().to_owned()
}

/// `wording::SERVER_ERROR`.
#[uniffi::export]
pub fn server_error_text() -> String {
    wording::SERVER_ERROR.into()
}

#[uniffi::export]
pub fn count_label(count: u64) -> String {
    wording::count_label(count)
}

#[uniffi::export]
pub fn used_up_label() -> String {
    wording::USED_UP.into()
}

/// The players' speeds.
#[uniffi::export]
pub fn playback_speeds() -> Vec<f32> {
    wording::PLAYBACK_SPEEDS.to_vec()
}

#[uniffi::export]
pub fn speed_label(speed: f32) -> String {
    wording::speed_label(speed)
}

/// The one-line form of a call's replay notices (core's `replay_notice_line`).
#[uniffi::export]
pub fn replay_notice_line(notices: Vec<semaphore_core::model::ReplayNotice>) -> String {
    semaphore_core::model::replay_notice_line(&notices)
}

/// The warning that this account was signed in to on another device, or that a sign-in provider
/// was connected to it.
#[uniffi::export]
pub fn new_sign_in_warning(ip_address: Option<String>, provider_linked: bool) -> String {
    wording::new_sign_in(ip_address.as_deref(), provider_linked)
}

/// Who removed a message and why; null when neither is known.
#[uniffi::export]
pub fn removed_line(by: Option<String>, reason: Option<String>) -> Option<String> {
    wording::removed_line(by.as_deref(), reason.as_deref())
}

#[cfg(test)]
mod tests {
    use super::*;
    use semaphore_core::model::RegistrationMode;

    #[test]
    fn the_entrance_words_and_preview_length_are_core_s() {
        use semaphore_core::entrance as words;
        let entrance = entrance_sound_words();
        assert_eq!(entrance.title, "Entrance sound");
        assert_eq!(entrance.stop, "Stop");
        assert_eq!(entrance.your_sound, "Your sound");
        assert_eq!(entrance.try_again, "Try again");
        assert_eq!(
            entrance_sound_note("Squad".into()),
            "Plays for everyone when you join a voice channel in Squad. Up to 6 seconds."
        );
        assert_eq!(entrance_preview_ms(), 6_000);
        assert_eq!(entrance_preview_max_ms(), 6_000);
        assert_eq!(entrance_preview_ms(), words::PREVIEW_MAX_MS);
        assert_eq!(words::ENTRANCE_PREVIEW_MS, 6_000);
    }

    #[test]
    fn the_custom_link_words_and_card_note_are_core_s() {
        let words = custom_link_words();
        assert_eq!(words.title, "Custom link");
        assert_eq!(words.taken_code, "CUSTOM_LINK_TAKEN");
        assert_eq!(words.taken, wording::CUSTOM_LINK_TAKEN);
        // The link's own answer wins over an old reading of the server.
        let note = crate::admin_w5a::custom_link_card_note(false, RegistrationMode::Open, false);
        assert!(
            note.ends_with(wording::CUSTOM_LINK_NOTE_INVITE_ONLY),
            "{note}"
        );
    }
}
