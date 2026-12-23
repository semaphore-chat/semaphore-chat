//! Settings > Language and the composer's spellcheck: "Check spelling" and the languages are this
//! device's (the settings file), the personal dictionary is the user's own (`Core::dictionary`,
//! kept per user on the server; on a server older than it, kept here per account).
//! `semaphore_ui::spell::Spelling` is what every composer reads; this keeps it up to date.

use super::AppRoot;
use crate::settings::Settings;
use gpui_kit::{App, Context, Entity, Window};
use semaphore_core::model::{DictionaryView, LoadState, SessionState};
use semaphore_ui::settings::{LanguageEvent, LanguageSettings, LanguageState};
use semaphore_ui::spell::{SpellLanguage, Spelling};

/// The system's language as a locale (`en_GB.UTF-8`, `en-GB`), empty when it names none. Linux
/// says it in the environment; Windows and macOS don't.
fn system_locale() -> String {
    let environment = || {
        ["LC_ALL", "LC_MESSAGES", "LANG"]
            .into_iter()
            .find_map(|name| std::env::var(name).ok().filter(|value| !value.is_empty()))
    };
    if cfg!(target_os = "linux") {
        environment()
    } else {
        sys_locale::get_locale().or_else(environment)
    }
    .unwrap_or_default()
}

/// Whether spelling starts on for this locale: the dictionaries are English only. No language set
/// (`C`, `POSIX`, nothing) reads as English, which is what the app then shows.
fn english(locale: &str) -> bool {
    let language = locale
        .split(['.', '@', '_', '-'])
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    matches!(language.as_str(), "en" | "c" | "posix" | "")
}

/// "Check spelling": the user's choice, or else on where the system's language is English.
fn check_spelling(settings: &Settings, locale: &str) -> bool {
    settings.check_spelling.unwrap_or_else(|| english(locale))
}

/// The languages the settings file names, or the system locale's when it names none.
fn languages(settings: &Settings, locale: &str) -> Vec<SpellLanguage> {
    let chosen: Vec<SpellLanguage> = settings
        .spell_languages
        .iter()
        .filter_map(|code| SpellLanguage::from_code(code))
        .collect();
    if !chosen.is_empty() {
        return chosen;
    }
    vec![SpellLanguage::default_for_locale(locale)]
}

/// What Settings > Language shows of the settings file.
pub fn language_state(settings: &Settings) -> LanguageState {
    state_for(settings, &system_locale())
}

fn state_for(settings: &Settings, locale: &str) -> LanguageState {
    LanguageState {
        check_spelling: check_spelling(settings, locale),
        languages: languages(settings, locale),
    }
}

/// Keeps what the user changed, and only that: what still follows the system goes on doing so.
fn choose(settings: &mut Settings, state: &LanguageState, locale: &str) {
    let shown = state_for(settings, locale);
    if state.check_spelling != shown.check_spelling {
        settings.check_spelling = Some(state.check_spelling);
    }
    if state.languages != shown.languages {
        settings.spell_languages = state
            .languages
            .iter()
            .map(|language| language.code().to_owned())
            .collect();
    }
}

/// The personal words spelling may accept: the signed-in account's, and only once its dictionary
/// is loaded. Signed out (`None`), loading or failed: none, so no other account's words carry over.
pub fn personal_words(view: Option<&DictionaryView>) -> Vec<String> {
    view.filter(|view| view.state == LoadState::Ready)
        .map(|view| view.words.clone())
        .unwrap_or_default()
}

/// Signed out: the last account's words go.
pub fn forget_personal_words(cx: &mut App) {
    Spelling::set_personal_words(personal_words(None), cx);
}

/// Turns spelling on or off and loads its dictionaries, from the settings file.
pub fn configure(settings: &Settings, cx: &mut App) {
    let state = language_state(settings);
    Spelling::configure(state.check_spelling, state.languages, cx);
}

impl AppRoot {
    fn language_tab(&self, cx: &App) -> Option<Entity<LanguageSettings>> {
        self.account
            .settings
            .as_ref()
            .map(|screen| screen.read(cx).language())
    }

    /// Signed in: the device's settings into the tab, the words kept on this device for this
    /// account into core (used only on a server without the dictionary), and the dictionary read.
    pub(super) fn start_dictionary(&mut self, cx: &mut Context<Self>) {
        if let Some(tab) = self.language_tab(cx) {
            let state = language_state(self.settings.get());
            tab.update(cx, |tab, cx| tab.set_state(state, cx));
        }
        if let (Some(core), Some(key)) = (self.core(), self.media_account_key()) {
            let words = self
                .settings
                .get()
                .device_dictionaries
                .get(&key)
                .cloned()
                .unwrap_or_default();
            core.set_device_dictionary(words);
        }
        self.refresh_dictionary(cx);
    }

    /// `ViewChanged { Dictionary }`: the words go to the spelling and the tab; on a server
    /// without the dictionary they are saved on this device too, and once a server that gained it
    /// has been sent them, the device's copy goes.
    pub(super) fn refresh_dictionary(&mut self, cx: &mut Context<Self>) {
        let Some(core) = self.core() else {
            forget_personal_words(cx);
            return;
        };
        if !matches!(core.session(), SessionState::SignedIn { .. }) {
            forget_personal_words(cx);
            return;
        }
        let view = core.dictionary();
        Spelling::set_personal_words(personal_words(Some(&view)), cx);
        if view.state == LoadState::Ready
            && let Some(key) = self.media_account_key()
        {
            let kept = self.settings.get().device_dictionaries.get(&key);
            if !view.synced && kept != Some(&view.words) {
                // A server without the dictionary: this device keeps it for the account.
                let words = view.words.clone();
                self.update_settings(cx, |settings| {
                    settings.device_dictionaries.insert(key, words);
                });
            } else if view.synced && !view.device_words_left && kept.is_some() {
                // The server has it now and core has sent it what was kept here.
                self.update_settings(cx, |settings| {
                    settings.device_dictionaries.remove(&key);
                });
            }
        }
        if let Some(tab) = self.language_tab(cx) {
            tab.update(cx, |tab, cx| tab.set_dictionary(view, cx));
        }
    }

    pub(super) fn on_language(
        &mut self,
        _: &Entity<LanguageSettings>,
        event: &LanguageEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(core) = self.core() else {
            return;
        };
        match event.clone() {
            LanguageEvent::Changed(state) => {
                let locale = system_locale();
                self.update_settings(cx, |settings| choose(settings, &state, &locale));
                configure(self.settings.get(), cx);
            }
            LanguageEvent::AddWord(word) => self.change_dictionary(word, true, cx),
            LanguageEvent::RemoveWord(word) => self.change_dictionary(word, false, cx),
            LanguageEvent::Retry => core.retry_failed(),
        }
    }

    fn change_dictionary(&mut self, word: String, add: bool, cx: &mut Context<Self>) {
        let (Some(core), Some(services)) = (self.core(), self.services.as_ref()) else {
            return;
        };
        let change = services.exec.handle().spawn(async move {
            if add {
                core.add_dictionary_word(&word).await
            } else {
                core.remove_dictionary_word(&word).await
            }
        });
        // Core shows the change at once and takes a refused one back; the tab says it failed.
        cx.spawn(async move |_, _| match change.await {
            Ok(Ok(())) => {}
            Ok(Err(error)) => log::warn!("changing the dictionary failed: {error}"),
            Err(error) => log::warn!("changing the dictionary failed: {error}"),
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(state: LoadState) -> DictionaryView {
        DictionaryView {
            state,
            words: vec!["dropbearz".into()],
            ..DictionaryView::default()
        }
    }

    #[test]
    fn only_a_loaded_dictionary_of_the_signed_in_account_counts() {
        assert_eq!(personal_words(Some(&view(LoadState::Ready))), ["dropbearz"]);
        assert!(personal_words(Some(&view(LoadState::Loading))).is_empty());
        assert!(personal_words(None).is_empty(), "signed out");
    }

    #[gpui_kit::test]
    fn signing_out_forgets_the_last_accounts_words(cx: &mut gpui_kit::TestAppContext) {
        cx.update(|cx| {
            Spelling::configure_now(true, vec![SpellLanguage::EnUs], cx);
            Spelling::set_personal_words(personal_words(Some(&view(LoadState::Ready))), cx);
            assert!(Spelling::snapshot(cx).unwrap().accepts("dropbearz"));
            forget_personal_words(cx);
            assert!(!Spelling::snapshot(cx).unwrap().accepts("dropbearz"));
        });
    }

    #[test]
    fn languages_come_from_the_file_first() {
        let settings = Settings {
            spell_languages: vec!["en-GB".into(), "xx-YY".into()],
            ..Settings::default()
        };
        assert_eq!(languages(&settings, "en_US.UTF-8"), [SpellLanguage::EnGb]);
    }

    #[test]
    fn until_the_user_chooses_spelling_follows_the_systems_language() {
        use SpellLanguage::{EnGb, EnUs};
        let new = Settings::default();
        assert_eq!(new.check_spelling, None);
        for (locale, on, language) in [
            ("en_US.UTF-8", true, EnUs),
            ("en_GB.UTF-8", true, EnGb),
            ("en-AU", true, EnGb),
            ("en", true, EnUs),
            ("EN_CA@euro", true, EnUs),
            ("C", true, EnUs),
            ("C.UTF-8", true, EnUs),
            ("POSIX", true, EnUs),
            ("", true, EnUs),
            ("de_DE.UTF-8", false, EnUs),
            ("fr-CA", false, EnUs),
            ("es", false, EnUs),
            ("eo.UTF-8", false, EnUs),
        ] {
            assert_eq!(
                state_for(&new, locale),
                LanguageState {
                    check_spelling: on,
                    languages: vec![language],
                },
                "{locale}"
            );
        }
    }

    #[test]
    fn a_saved_choice_wins_over_the_system() {
        for chosen in [true, false] {
            let settings = Settings {
                check_spelling: Some(chosen),
                ..Settings::default()
            };
            assert_eq!(check_spelling(&settings, "en_US"), chosen);
            assert_eq!(check_spelling(&settings, "de_DE"), chosen);
        }
        // Every file an earlier build wrote says `true`: it stays on in any language.
        let old: Settings = serde_json::from_str(r#"{"version":4,"check_spelling":true}"#).unwrap();
        assert!(check_spelling(&old, "de_DE.UTF-8"));
    }

    #[test]
    fn only_what_the_user_changed_is_kept() {
        let mut settings = Settings::default();
        let mut state = state_for(&settings, "de_DE");
        choose(&mut settings, &state, "de_DE");
        assert_eq!(settings, Settings::default(), "nothing changed");
        state.check_spelling = true;
        choose(&mut settings, &state, "de_DE");
        assert_eq!(settings.check_spelling, Some(true));
        assert!(settings.spell_languages.is_empty(), "still the system's");
        state.languages = vec![SpellLanguage::EnGb];
        choose(&mut settings, &state, "de_DE");
        assert_eq!(settings.spell_languages, ["en-GB"]);
        // A language ticked leaves an unchosen switch following the system.
        let mut settings = Settings::default();
        let mut state = state_for(&settings, "en_US");
        state.languages.push(SpellLanguage::EnGb);
        choose(&mut settings, &state, "en_US");
        assert_eq!(settings.check_spelling, None);
    }

    #[test]
    fn the_settings_file_keeps_them() {
        let mut settings = Settings {
            check_spelling: Some(false),
            spell_languages: vec!["en-US".into(), "en-GB".into()],
            ..Settings::default()
        };
        settings
            .device_dictionaries
            .insert("https://chat.example me".into(), vec!["dropbear".into()]);
        let json = serde_json::to_string(&settings).unwrap();
        let back: Settings = serde_json::from_str(&json).unwrap();
        assert_eq!(back, settings);
        // Not chosen is not written, so an older build reads its own default.
        let unchosen = serde_json::to_string(&Settings::default()).unwrap();
        assert!(!unchosen.contains("check_spelling"));
        // A file from before these settings follows the system too.
        let old: Settings = serde_json::from_str(r#"{"version":4}"#).unwrap();
        assert!(old.check_spelling.is_none() && old.spell_languages.is_empty());
    }
}
