//! First-run import of the Electron app's non-secret settings.
//!
//! The Electron app keeps `userData/settings.json` (`frontend/electron/main.ts`): `closeToTray`,
//! and a `native` block it writes for this app (`frontend/electron/native-handover.ts`) with the
//! server's address and name, the volumes set per person, and the voice settings. `userData` is
//! Electron's per-app config folder:
//!
//! | Platform | Folder |
//! |---|---|
//! | Linux | `$XDG_CONFIG_HOME/Semaphore Chat` (default `~/.config/Semaphore Chat`) |
//! | Windows | `%APPDATA%\Semaphore Chat` |
//! | macOS | `~/Library/Application Support/Semaphore Chat` |
//!
//! The file is only read, never written. [`import_from`] takes the settings, only when the native
//! `settings.json` doesn't exist yet. [`server_to_prefill`] takes the server's address, only while
//! no server is known; it fills in the sign-in screen's field and connects to nothing. Nothing of
//! the Electron session is read: its refresh token lives in `userData/secure-tokens`.
//!
//! The file is untrusted input: it is size-capped, a top-level `version` or `native.version` this
//! build doesn't know is not half-read, and every other bad field is dropped on its own.

use crate::services::read_last_server;
use crate::settings::{
    InputMode, MAX_USER_VOLUME, MicQuality, SETTINGS_FILE, Settings, SettingsStore,
};
use semaphore_core::links::{ServerScheme, canonical_server_url, split_server_input};
use semaphore_ui::auth::clean_server_name;
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Electron's app name, from `frontend/package.json`'s `productName`.
pub const ELECTRON_APP_NAME: &str = "Semaphore Chat";
/// The file in its `userData` folder.
pub const ELECTRON_SETTINGS_FILE: &str = "settings.json";
/// The only schema this reader knows, of the file and of its `native` block. Electron writes no
/// top-level `version`; a file without one is this one.
pub const KNOWN_VERSION: u64 = 1;
/// The most entries taken from one volume list.
const MAX_VOLUMES: usize = 500;
/// The longest user id taken.
const MAX_USER_ID: usize = 64;

/// The settings in the file that have a native equivalent; `None` or empty when absent or bad.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Carried {
    pub close_to_tray: Option<bool>,
    /// Percent (0..=200) by user id.
    pub user_volumes: BTreeMap<String, u8>,
    pub screen_share_volumes: BTreeMap<String, u8>,
    pub echo_cancellation: Option<bool>,
    pub noise_suppression: Option<bool>,
    pub auto_gain: Option<bool>,
    pub input_mode: Option<InputMode>,
    /// A GPUI key name; `None` also for a key this app has no name for.
    pub push_to_talk_key: Option<String>,
    pub mic_quality: Option<MicQuality>,
}

impl Carried {
    fn apply(&self, settings: &mut Settings) {
        if let Some(value) = self.close_to_tray {
            settings.close_to_tray = value;
        }
        settings.user_volumes.extend(self.user_volumes.clone());
        settings
            .screen_share_volumes
            .extend(self.screen_share_volumes.clone());
        let voice = &mut settings.voice;
        if let Some(value) = self.echo_cancellation {
            voice.echo_cancellation = value;
        }
        if let Some(value) = self.noise_suppression {
            voice.noise_suppression = value;
        }
        if let Some(value) = self.auto_gain {
            voice.auto_gain = value;
        }
        if let Some(mode) = self.input_mode {
            voice.input_mode = mode;
        }
        if let Some(key) = &self.push_to_talk_key {
            voice.push_to_talk_key = Some(key.clone());
        }
        if let Some(value) = self.mic_quality {
            voice.mic_quality = value;
        }
    }
}

/// The server the Electron app used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportedServer {
    /// Canonical: `http(s)://host[:port]`.
    pub url: String,
    pub name: Option<String>,
}

/// What an Electron `settings.json` held that this app understands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ElectronSettings {
    /// A file this reader understands.
    Recognised {
        settings: Box<Carried>,
        server: Option<ImportedServer>,
    },
    /// A `version` this build doesn't know: import nothing.
    UnknownVersion(u64),
    /// Not a JSON object, not UTF-8, or a `version` that is no number.
    Malformed,
}

/// What [`import_from`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Import {
    /// The native settings file was created with these.
    Imported(Box<Carried>),
    /// Nothing was read or written, for this reason.
    Nothing(Nothing),
    /// The file was understood but the native settings couldn't be saved.
    Failed(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Nothing {
    /// The native `settings.json` already exists: import only ever happens on a first run.
    NativeSettingsExist,
    /// There is no Electron `settings.json` here (or it can't be read).
    NoElectronSettings,
    /// Its `version` is newer than this build knows.
    UnknownVersion(u64),
    /// Not JSON, not an object, or a wrong type.
    Malformed,
    /// Understood, but it has no field with a native equivalent.
    NothingToImport,
}

/// Electron's `userData` folder on this platform, from the environment it would use.
pub fn electron_user_data_dir() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        let appdata = std::env::var_os("APPDATA").map(PathBuf::from)?;
        Some(appdata.join(ELECTRON_APP_NAME))
    }
    #[cfg(target_os = "macos")]
    {
        let home = std::env::var_os("HOME").map(PathBuf::from)?;
        Some(
            home.join("Library/Application Support")
                .join(ELECTRON_APP_NAME),
        )
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        let home = std::env::var_os("HOME").map(PathBuf::from);
        let config = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| home.map(|home| home.join(".config")))?;
        Some(config.join(ELECTRON_APP_NAME))
    }
}

/// The real first-run import, for the binary. Tests call [`import_from`] with fixture folders so
/// they never read a real home directory.
pub fn import_once(native_data_dir: &Path) -> Import {
    let electron = electron_user_data_dir();
    import_from(native_data_dir, electron.as_deref())
}

/// The mapping and the one write, with both folders given. See the module docs for the rules.
pub fn import_from(native_data_dir: &Path, electron_user_data: Option<&Path>) -> Import {
    if native_data_dir.join(SETTINGS_FILE).exists() {
        return Import::Nothing(Nothing::NativeSettingsExist);
    }
    let Some(electron_dir) = electron_user_data else {
        return Import::Nothing(Nothing::NoElectronSettings);
    };
    let carried = match read_electron(electron_dir) {
        Ok(ElectronSettings::Recognised { settings, .. }) => settings,
        Ok(ElectronSettings::UnknownVersion(version)) => {
            return Import::Nothing(Nothing::UnknownVersion(version));
        }
        Ok(ElectronSettings::Malformed) => return Import::Nothing(Nothing::Malformed),
        Err(nothing) => return Import::Nothing(nothing),
    };
    if *carried == Carried::default() {
        return Import::Nothing(Nothing::NothingToImport);
    }
    let mut store = SettingsStore::load(native_data_dir);
    match store.update(|settings| carried.apply(settings)) {
        Ok(()) => Import::Imported(carried),
        Err(error) => Import::Failed(error.to_string()),
    }
}

/// The address and name to fill into the sign-in screen: only while no server is known, neither
/// from a sign-in (`last-server`) nor from `--server`.
pub fn server_to_prefill(
    native_data_dir: &Path,
    command_line: Option<&str>,
    electron_user_data: Option<&Path>,
) -> Option<ImportedServer> {
    if command_line.is_some() || read_last_server(native_data_dir).is_some() {
        return None;
    }
    match read_electron(electron_user_data?) {
        Ok(ElectronSettings::Recognised { server, .. }) => server,
        _ => None,
    }
}

fn read_electron(electron_dir: &Path) -> Result<ElectronSettings, Nothing> {
    read_settings(&electron_dir.join(ELECTRON_SETTINGS_FILE)).map(|bytes| map_settings(&bytes))
}

/// The most of Electron's `settings.json` read: the real file is well under this
/// (`native-handover.ts` caps its lists).
pub const MAX_ELECTRON_SETTINGS: u64 = 64 * 1024;

/// Electron's `settings.json`, when it is a regular file of at most [`MAX_ELECTRON_SETTINGS`]
/// bytes. A FIFO or device (which could block or never end) is no settings file; a bigger file
/// is not Electron's.
fn read_settings(path: &Path) -> Result<Vec<u8>, Nothing> {
    use std::io::Read as _;
    // Checked before opening: opening a FIFO would wait for a writer.
    if !std::fs::metadata(path).is_ok_and(|meta| meta.is_file()) {
        return Err(Nothing::NoElectronSettings);
    }
    let file = std::fs::File::open(path).map_err(|_| Nothing::NoElectronSettings)?;
    if !file.metadata().is_ok_and(|meta| meta.is_file()) {
        return Err(Nothing::NoElectronSettings);
    }
    let mut bytes = Vec::new();
    file.take(MAX_ELECTRON_SETTINGS + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| Nothing::NoElectronSettings)?;
    if bytes.len() as u64 > MAX_ELECTRON_SETTINGS {
        return Err(Nothing::Malformed);
    }
    Ok(bytes)
}

/// Electron's `settings.json`, mapped to what this app can use. Pure: no file is touched.
pub fn map_settings(bytes: &[u8]) -> ElectronSettings {
    let Ok(text) = std::str::from_utf8(bytes) else {
        return ElectronSettings::Malformed;
    };
    let Ok(Value::Object(object)) = serde_json::from_str::<Value>(text) else {
        return ElectronSettings::Malformed;
    };
    if let Some(version) = object.get("version") {
        match version.as_u64() {
            Some(KNOWN_VERSION) => {}
            Some(other) => return ElectronSettings::UnknownVersion(other),
            None => return ElectronSettings::Malformed,
        }
    }
    let mut carried = Carried {
        close_to_tray: flag(&object, "closeToTray"),
        ..Carried::default()
    };
    let block = object
        .get("native")
        .and_then(Value::as_object)
        .filter(|block| block.get("version").and_then(Value::as_u64) == Some(KNOWN_VERSION));
    let Some(block) = block else {
        return ElectronSettings::Recognised {
            settings: Box::new(carried),
            server: None,
        };
    };
    carried.user_volumes = volumes(block, "userVolumes");
    carried.screen_share_volumes = volumes(block, "screenShareVolumes");
    if let Some(voice) = block.get("voice").and_then(Value::as_object) {
        carried.echo_cancellation = flag(voice, "echoCancellation");
        carried.noise_suppression = flag(voice, "noiseSuppression");
        carried.auto_gain = flag(voice, "autoGainControl");
        let threshold = voice
            .get("voiceActivityThreshold")
            .and_then(Value::as_u64)
            .and_then(|value| u8::try_from(value).ok())
            .filter(|value| *value <= 100);
        carried.input_mode = match voice.get("inputMode").and_then(Value::as_str) {
            Some("push_to_talk") => Some(InputMode::PushToTalk),
            Some("voice_activity") => Some(InputMode::VoiceActivity {
                threshold: threshold.unwrap_or(0),
            }),
            _ => threshold.map(|threshold| InputMode::VoiceActivity { threshold }),
        };
        carried.push_to_talk_key = voice
            .get("pushToTalkKey")
            .and_then(Value::as_str)
            .and_then(gpui_key);
        // Only the three names the settings file itself spells.
        carried.mic_quality = voice
            .get("micQuality")
            .and_then(|value| serde_json::from_value(value.clone()).ok());
    }
    ElectronSettings::Recognised {
        settings: Box::new(carried),
        server: server(block),
    }
}

fn flag(object: &Map<String, Value>, key: &str) -> Option<bool> {
    object.get(key).and_then(Value::as_bool)
}

/// The entries of a volume list that are a plausible user id with a percent in range.
fn volumes(block: &Map<String, Value>, key: &str) -> BTreeMap<String, u8> {
    let Some(list) = block.get(key).and_then(Value::as_object) else {
        return BTreeMap::new();
    };
    list.iter()
        .filter(|(id, _)| {
            !id.is_empty()
                && id.len() <= MAX_USER_ID
                && id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        })
        .filter_map(|(id, value)| {
            let percent = u8::try_from(value.as_u64()?).ok()?;
            (percent <= MAX_USER_VOLUME).then(|| (id.clone(), percent))
        })
        .take(MAX_VOLUMES)
        .collect()
}

/// An `http` or `https` address with no user name or path, spelled out with its scheme.
fn server(block: &Map<String, Value>) -> Option<ImportedServer> {
    let server = block.get("server")?.as_object()?;
    let url = server.get("url")?.as_str()?;
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return None;
    }
    let url = canonical_server_url(&split_server_input(url, ServerScheme::Https)).ok()?;
    let name = server
        .get("name")
        .and_then(Value::as_str)
        .filter(|name| !name.chars().any(char::is_control))
        .and_then(clean_server_name);
    Some(ImportedServer { url, name })
}

/// GPUI's name for the key the web recorded as this `KeyboardEvent.code`. `None` for a key with no
/// sure name here (modifiers, which push to talk ignores, the number pad, media keys): the key is
/// then left unset, and Settings says "Not set".
fn gpui_key(code: &str) -> Option<String> {
    if let Some(letter) = code.strip_prefix("Key")
        && letter.len() == 1
        && letter.bytes().all(|b| b.is_ascii_uppercase())
    {
        return Some(letter.to_ascii_lowercase());
    }
    if let Some(digit) = code.strip_prefix("Digit")
        && digit.len() == 1
        && digit.bytes().all(|b| b.is_ascii_digit())
    {
        return Some(digit.to_owned());
    }
    if let Some(number) = code.strip_prefix('F')
        && number
            .parse::<u8>()
            .is_ok_and(|n| (1..=24).contains(&n) && n.to_string() == number)
    {
        return Some(code.to_ascii_lowercase());
    }
    let name = match code {
        "Space" => "space",
        "Backquote" => "`",
        "Minus" => "-",
        "Equal" => "=",
        "BracketLeft" => "[",
        "BracketRight" => "]",
        "Backslash" => "\\",
        "Semicolon" => ";",
        "Quote" => "'",
        "Comma" => ",",
        "Period" => ".",
        "Slash" => "/",
        "ArrowUp" => "up",
        "ArrowDown" => "down",
        "ArrowLeft" => "left",
        "ArrowRight" => "right",
        "PageUp" => "pageup",
        "PageDown" => "pagedown",
        "Home" => "home",
        "End" => "end",
        "Insert" => "insert",
        "Delete" => "delete",
        "Backspace" => "backspace",
        "Tab" => "tab",
        "Enter" => "enter",
        _ => return None,
    };
    Some(name.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Settings;
    use std::fs;
    use std::sync::atomic::{AtomicU32, Ordering};

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let dir = std::env::temp_dir().join(format!(
                "semaphore-electron-import-test-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn electron(&self) -> PathBuf {
            let dir = self.0.join("electron");
            fs::create_dir_all(&dir).unwrap();
            dir
        }

        fn native(&self) -> PathBuf {
            let dir = self.0.join("native");
            fs::create_dir_all(&dir).unwrap();
            dir
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// What `frontend/electron/native-handover.ts` writes: its tests produce this same file.
    const HANDOVER: &str = include_str!("../../../../shared/fixtures/electron-handover.json");
    const ALICE: &str = "3f2b8a52-9a0e-4c39-8d2b-1c5a7e0f9b11";
    const BOB: &str = "9d1c0e44-52b7-4f0a-a1f3-6b8e2d9c4a70";

    fn mapped(text: &str) -> (Carried, Option<ImportedServer>) {
        match map_settings(text.as_bytes()) {
            ElectronSettings::Recognised { settings, server } => (*settings, server),
            other => panic!("{text}: {other:?}"),
        }
    }

    fn close_to_tray(value: bool) -> Carried {
        Carried {
            close_to_tray: Some(value),
            ..Carried::default()
        }
    }

    #[test]
    fn the_electron_settings_format_maps_or_refuses() {
        // What an Electron app without the `native` block writes, and the shapes around it.
        for (text, expected) in [
            (r#"{"closeToTray":true}"#, close_to_tray(true)),
            // Pretty-printed, as `setSetting` writes it with `JSON.stringify(…, null, 2)`.
            ("{\n  \"closeToTray\": false\n}", close_to_tray(false)),
            // Unknown fields are ignored: the native reader does the same.
            (
                r#"{"closeToTray":false,"windowBounds":{"width":10}}"#,
                close_to_tray(false),
            ),
            (r#"{"version":1,"closeToTray":true}"#, close_to_tray(true)),
            // A wrong type is dropped on its own.
            (r#"{"closeToTray":"yes"}"#, Carried::default()),
            (r#"{"closeToTray":1,"native":[]}"#, Carried::default()),
            ("{}", Carried::default()),
        ] {
            assert_eq!(mapped(text), (expected, None), "{text}");
        }
        for (text, expected) in [
            (
                r#"{"version":2,"closeToTray":true}"#,
                ElectronSettings::UnknownVersion(2),
            ),
            (
                r#"{"version":"1","closeToTray":true}"#,
                ElectronSettings::Malformed,
            ),
            ("[]", ElectronSettings::Malformed),
            ("null", ElectronSettings::Malformed),
            ("", ElectronSettings::Malformed),
            ("{ not json", ElectronSettings::Malformed),
        ] {
            assert_eq!(map_settings(text.as_bytes()), expected, "{text}");
        }
        assert_eq!(
            map_settings(b"{\"closeToTray\":true,\"x\":\"\xff\"}"),
            ElectronSettings::Malformed,
            "invalid UTF-8 is refused"
        );
    }

    #[test]
    fn the_shared_fixture_maps() {
        let (settings, server) = mapped(HANDOVER);
        assert_eq!(
            server,
            Some(ImportedServer {
                url: "https://chat.example.org:8443".into(),
                name: Some("Home".into()),
            })
        );
        assert_eq!(
            settings,
            Carried {
                close_to_tray: Some(false),
                user_volumes: [(ALICE.to_owned(), 0), (BOB.to_owned(), 165)].into(),
                screen_share_volumes: [(ALICE.to_owned(), 40)].into(),
                echo_cancellation: Some(true),
                noise_suppression: Some(false),
                auto_gain: Some(false),
                input_mode: Some(InputMode::PushToTalk),
                push_to_talk_key: Some("v".into()),
                mic_quality: Some(MicQuality::Music),
            }
        );
    }

    #[test]
    fn each_bad_field_of_the_block_is_dropped_alone() {
        let (settings, server) = mapped(
            r#"{"closeToTray":false,"native":{"version":1,
                "server":{"url":"https://chat.example.org","name":7},
                "userVolumes":{"a":80,"b":201,"c":-1,"d":1.5,"e":"50","f g":50,"":50},
                "screenShareVolumes":[1],
                "voice":{"echoCancellation":"no","noiseSuppression":false,
                    "inputMode":"always","voiceActivityThreshold":30,
                    "pushToTalkKey":"ControlLeft"}}}"#,
        );
        assert_eq!(
            settings,
            Carried {
                close_to_tray: Some(false),
                user_volumes: [("a".to_owned(), 80)].into(),
                noise_suppression: Some(false),
                input_mode: Some(InputMode::VoiceActivity { threshold: 30 }),
                ..Carried::default()
            }
        );
        assert_eq!(
            server.map(|s| (s.url, s.name)),
            Some(("https://chat.example.org".into(), None))
        );
        // A block of a version this build doesn't know, or with none, isn't half-read.
        for version in [r#""version":2,"#, r#""version":"1","#, ""] {
            let text = HANDOVER.replace(r#""version": 1,"#, version);
            assert_eq!(mapped(&text), (close_to_tray(false), None), "{version}");
        }
        let long = format!(
            r#"{{"native":{{"version":1,"userVolumes":{{"{}":1}}}}}}"#,
            "a".repeat(65)
        );
        assert_eq!(mapped(&long).0, Carried::default());
    }

    #[test]
    fn only_the_three_mic_qualities_are_taken() {
        let quality = |value: Value| {
            let block = serde_json::json!(
                {"native": {"version": 1, "voice": {"micQuality": value}}}
            );
            mapped(&block.to_string()).0.mic_quality
        };
        for (name, expected) in [
            ("standard", MicQuality::Standard),
            ("high", MicQuality::High),
            ("music", MicQuality::Music),
        ] {
            assert_eq!(quality(name.into()), Some(expected), "{name}");
        }
        for value in ["High", "lossless", ""] {
            assert_eq!(quality(value.into()), None, "{value}");
        }
        assert_eq!(quality(2.into()), None);
    }

    #[test]
    fn only_a_plain_http_or_https_address_is_taken() {
        let server = |url: &str| {
            let block = serde_json::json!({"native": {"version": 1, "server": {"url": url}}});
            mapped(&block.to_string()).1.map(|server| server.url)
        };
        assert_eq!(
            server("http://192.168.1.4:3000").as_deref(),
            Some("http://192.168.1.4:3000")
        );
        assert_eq!(
            server("https://chat.example.org/").as_deref(),
            Some("https://chat.example.org")
        );
        for url in [
            "",
            "chat.example.org",
            "ftp://chat.example.org",
            "file:///etc/passwd",
            "semaphore://chat.example.org",
            "javascript:alert(1)",
            "https://user@chat.example.org",
            "https://user:secret@chat.example.org",
            "https://chat.example.org/path",
            "https://chat.example.org?token=1",
            "https://chat example.org",
        ] {
            assert_eq!(server(url), None, "{url}");
        }
    }

    #[test]
    fn web_key_codes_map_to_native_names() {
        for (code, name) in [
            ("KeyV", "v"),
            ("Digit7", "7"),
            ("F13", "f13"),
            ("Space", "space"),
            ("Backquote", "`"),
            ("Backslash", "\\"),
            ("ArrowUp", "up"),
        ] {
            assert_eq!(gpui_key(code).as_deref(), Some(name), "{code}");
        }
        for code in [
            "ControlLeft",
            "Escape",
            "Numpad1",
            "F0",
            "F25",
            "F01",
            "Keyv",
            "KeyVV",
            "Digit",
            "",
        ] {
            assert_eq!(gpui_key(code), None, "{code}");
        }
    }

    #[test]
    fn a_first_run_takes_the_handover_and_fills_in_the_server() {
        let dir = TempDir::new();
        let electron = dir.electron();
        let native = dir.native();
        fs::write(electron.join(ELECTRON_SETTINGS_FILE), HANDOVER).unwrap();
        assert!(matches!(
            import_from(&native, Some(&electron)),
            Import::Imported(_)
        ));
        let store = SettingsStore::load(&native);
        let settings = store.get();
        assert!(!settings.close_to_tray);
        assert_eq!(settings.user_volumes.get(BOB), Some(&165));
        assert_eq!(settings.screen_share_volumes.get(ALICE), Some(&40));
        assert!(!settings.voice.noise_suppression);
        assert_eq!(settings.voice.input_mode, InputMode::PushToTalk);
        assert_eq!(settings.voice.push_to_talk_key.as_deref(), Some("v"));
        assert_eq!(settings.voice.input_device, None);
        // No sign-in yet, so the next start fills the server in again, whatever settings exist.
        let prefill = server_to_prefill(&native, None, Some(&electron));
        assert_eq!(
            prefill.map(|server| server.url).as_deref(),
            Some("https://chat.example.org:8443")
        );
        assert_eq!(
            server_to_prefill(&native, Some("https://other.example"), Some(&electron)),
            None,
            "--server wins"
        );
        crate::services::write_last_server(&native, "https://mine.example");
        assert_eq!(server_to_prefill(&native, None, Some(&electron)), None);
        assert_eq!(server_to_prefill(&dir.0.join("x"), None, None), None);
    }

    #[test]
    fn a_first_run_imports_close_to_tray_and_a_second_run_does_not() {
        let dir = TempDir::new();
        let electron = dir.electron();
        let native = dir.native();
        let electron_file = electron.join(ELECTRON_SETTINGS_FILE);
        fs::write(&electron_file, r#"{"closeToTray":false}"#).unwrap();

        assert_eq!(
            import_from(&native, Some(&electron)),
            Import::Imported(Box::new(close_to_tray(false)))
        );
        let mut store = SettingsStore::load(&native);
        assert!(!store.get().close_to_tray);
        assert_eq!(store.get().version, crate::settings::CURRENT_VERSION);

        // The user changes their mind in the native app; the Electron file changes too.
        store
            .update(|settings| settings.close_to_tray = true)
            .unwrap();
        fs::write(&electron_file, r#"{"closeToTray":false}"#).unwrap();
        assert_eq!(
            import_from(&native, Some(&electron)),
            Import::Nothing(Nothing::NativeSettingsExist)
        );
        assert!(SettingsStore::load(&native).get().close_to_tray);
    }

    #[test]
    fn only_a_small_regular_file_is_read() {
        let dir = TempDir::new();
        let electron = dir.electron();
        let native = dir.native();
        // A directory where the file should be.
        fs::create_dir_all(electron.join(ELECTRON_SETTINGS_FILE)).unwrap();
        assert_eq!(
            import_from(&native, Some(&electron)),
            Import::Nothing(Nothing::NoElectronSettings)
        );
        fs::remove_dir_all(electron.join(ELECTRON_SETTINGS_FILE)).unwrap();
        // Over the cap: valid JSON, padded with spaces, still refused.
        let padded = format!(
            "{{\"closeToTray\":false{}}}",
            " ".repeat(MAX_ELECTRON_SETTINGS as usize)
        );
        fs::write(electron.join(ELECTRON_SETTINGS_FILE), padded).unwrap();
        assert_eq!(
            import_from(&native, Some(&electron)),
            Import::Nothing(Nothing::Malformed)
        );
        assert!(!native.join(SETTINGS_FILE).exists());
        #[cfg(unix)]
        {
            // A FIFO: refused without opening it (opening would block this test forever).
            fs::remove_file(electron.join(ELECTRON_SETTINGS_FILE)).unwrap();
            let status = std::process::Command::new("mkfifo")
                .arg(electron.join(ELECTRON_SETTINGS_FILE))
                .status();
            if status.is_ok_and(|status| status.success()) {
                assert_eq!(
                    import_from(&native, Some(&electron)),
                    Import::Nothing(Nothing::NoElectronSettings)
                );
            }
        }
    }

    #[test]
    fn a_native_settings_file_is_never_overwritten() {
        let dir = TempDir::new();
        let electron = dir.electron();
        let native = dir.native();
        fs::write(
            native.join(SETTINGS_FILE),
            r#"{"version":4,"close_to_tray":true,"theme":"dark-teal-balanced"}"#,
        )
        .unwrap();
        fs::write(
            electron.join(ELECTRON_SETTINGS_FILE),
            r#"{"closeToTray":false}"#,
        )
        .unwrap();
        let before = fs::read(native.join(SETTINGS_FILE)).unwrap();
        assert_eq!(
            import_from(&native, Some(&electron)),
            Import::Nothing(Nothing::NativeSettingsExist)
        );
        assert_eq!(fs::read(native.join(SETTINGS_FILE)).unwrap(), before);
    }

    #[test]
    fn electron_files_are_never_written() {
        let dir = TempDir::new();
        let electron = dir.electron();
        let native = dir.native();
        let electron_file = electron.join(ELECTRON_SETTINGS_FILE);
        let original = r#"{"closeToTray":false,"unknown":1}"#;
        fs::write(&electron_file, original).unwrap();
        let modified = fs::metadata(&electron_file).unwrap().modified().unwrap();
        import_from(&native, Some(&electron));
        assert_eq!(fs::read_to_string(&electron_file).unwrap(), original);
        assert_eq!(
            fs::metadata(&electron_file).unwrap().modified().unwrap(),
            modified,
            "the Electron file wasn't touched"
        );
        assert!(!electron.join("secure-tokens").exists());
    }

    #[test]
    fn a_malformed_or_unknown_file_imports_nothing() {
        let dir = TempDir::new();
        let electron = dir.electron();
        let native = dir.native();
        for (text, nothing) in [
            ("{ not json", Nothing::Malformed),
            (
                r#"{"version":7,"closeToTray":true}"#,
                Nothing::UnknownVersion(7),
            ),
            (r#"{"other":true}"#, Nothing::NothingToImport),
        ] {
            fs::write(electron.join(ELECTRON_SETTINGS_FILE), text).unwrap();
            assert_eq!(
                import_from(&native, Some(&electron)),
                Import::Nothing(nothing),
                "{text}"
            );
            assert!(
                !native.join(SETTINGS_FILE).exists(),
                "nothing to import writes no file: {text}"
            );
        }
    }

    #[test]
    fn no_electron_folder_is_a_normal_first_run() {
        let dir = TempDir::new();
        let native = dir.native();
        assert_eq!(
            import_from(&native, None),
            Import::Nothing(Nothing::NoElectronSettings)
        );
        assert_eq!(
            import_from(&native, Some(&dir.0.join("absent"))),
            Import::Nothing(Nothing::NoElectronSettings)
        );
        assert_eq!(SettingsStore::load(&native).get(), &Settings::default());
    }
}
