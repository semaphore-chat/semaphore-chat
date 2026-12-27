//! The local settings store: typed, versioned JSON at `<data dir>/settings.json`.
//!
//! - A missing file gives the defaults; unknown fields are ignored.
//! - A file written by a newer build (`version` above [`CURRENT_VERSION`]) is never touched: the app
//!   runs on defaults in memory and `save` refuses, so an older build can't overwrite newer settings.
//! - A corrupt file is renamed to `settings.json.corrupt` and the defaults are used.
//! - Saves are atomic: a temp file in the same directory, fsynced, renamed over the old file. Mode
//!   0600 on Unix.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::{Path, PathBuf};

/// The settings file's name inside the data directory.
pub const SETTINGS_FILE: &str = "settings.json";
/// The schema version this build reads and writes.
pub const CURRENT_VERSION: u32 = 4;
/// A user's volume, in percent, is clamped to this.
pub const MAX_USER_VOLUME: u8 = 200;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VoiceSettings {
    pub input_device: Option<String>,
    pub output_device: Option<String>,
    pub noise_suppression: bool,
    pub echo_cancellation: bool,
    pub auto_gain: bool,
    /// Voice activity (with its threshold) or push to talk. v1's `push_to_talk` switch.
    pub input_mode: InputMode,
    /// A GPUI key name, lowercase (`"f13"`, `"space"`): `semaphore_ui::settings::key_capture`.
    pub push_to_talk_key: Option<String>,
    pub mic_quality: MicQuality,
    /// The camera's device id; `None` is the system's default.
    pub camera_device: Option<String>,
    /// How screen shares are sent. Wayland's portal starts straight from these, with no dialog of
    /// ours in between.
    pub screen_share: ShareSettings,
    /// Fetch Cisco's OpenH264 where this build has no H.264 encoder of its own (`crate::openh264`).
    /// On by default, and missing from older files reads as on: nobody is asked.
    pub openh264: bool,
    /// Settings › Voice & video › Video encoder: a stable id from `video_encoder_options()`, or
    /// `None` for Automatic. This device's choice; a screen share tries it first.
    pub video_encoder: Option<String>,
    /// How loud soundboard sounds play here, 0 (off) to 100.
    pub soundboard_volume: u8,
    /// Whether the sounds people picked for when they join play here. On by default.
    pub entrance_sounds: bool,
    /// How long a replay recorded on this computer keeps, in minutes
    /// (`semaphore_core::model::LOCAL_REPLAY_LENGTHS`); anything else reads as the default.
    #[serde(deserialize_with = "replay_minutes")]
    pub replay_minutes: u32,
    /// "Record voices too": a replay recorded on this computer holds our microphone and the
    /// others in the call who allow it. On by default.
    pub record_voices: bool,
    /// The capture dialog's last choice of what goes in a clip recorded on this computer: the
    /// share's sound, our microphone and the others' voices. All on until switched off.
    pub clip_system_audio: bool,
    pub clip_microphone: bool,
    pub clip_voices: bool,
}

fn replay_minutes<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<u32, D::Error> {
    let saved = serde_json::Value::deserialize(deserializer)?;
    Ok(semaphore_core::model::local_replay_minutes(
        saved.as_u64().unwrap_or_default(),
    ))
}

/// How the microphone opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum InputMode {
    /// Open while unmuted, gated below `threshold` (0..=100; 0 = most sensitive, the default).
    VoiceActivity {
        #[serde(default)]
        threshold: u8,
    },
    /// Open while the push-to-talk key (or the bar's button) is held.
    PushToTalk,
}

impl Default for InputMode {
    fn default() -> Self {
        Self::VoiceActivity { threshold: 0 }
    }
}

/// The microphone's encoding preset: `MicPreset` in the engine. High is the default.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MicQuality {
    Standard,
    #[default]
    High,
    Music,
}

/// The box a screen share is scaled to fit, as the settings file spells it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ShareSize {
    Native,
    #[serde(rename = "2160p")]
    P2160,
    #[serde(rename = "1440p")]
    P1440,
    #[default]
    #[serde(rename = "1080p")]
    P1080,
    #[serde(rename = "720p")]
    P720,
    #[serde(rename = "480p")]
    P480,
}

impl ShareSize {
    pub const ALL: [ShareSize; 6] = [
        Self::Native,
        Self::P2160,
        Self::P1440,
        Self::P1080,
        Self::P720,
        Self::P480,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Native => "Native",
            Self::P2160 => "4K",
            Self::P1440 => "1440p",
            Self::P1080 => "1080p",
            Self::P720 => "720p",
            Self::P480 => "480p",
        }
    }

    pub fn resolution(self) -> semaphore_core::model::ShareResolution {
        use semaphore_core::model::ShareResolution as R;
        match self {
            Self::Native => R::Native,
            Self::P2160 => R::P2160,
            Self::P1440 => R::P1440,
            Self::P1080 => R::P1080,
            Self::P720 => R::P720,
            Self::P480 => R::P480,
        }
    }
}

/// The frame rates offered.
pub const SHARE_FPS: [u32; 3] = [15, 30, 60];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ShareSettings {
    pub resolution: ShareSize,
    /// 15, 30 or 60; anything else reads as 30.
    pub fps: u32,
    /// Send the system's audio with the screen: everything except our own call.
    pub audio: bool,
}

impl Default for ShareSettings {
    /// 1080p at 30 fps with audio. 60 fps is offered, but software VP8 at 1080p60 is a heavy default.
    fn default() -> Self {
        Self {
            resolution: ShareSize::P1080,
            fps: 30,
            audio: true,
        }
    }
}

impl ShareSettings {
    /// What to ask core for. `source_id` is `None` where the system's picker chooses.
    pub fn request(&self, source_id: Option<String>) -> semaphore_core::model::ScreenShareRequest {
        semaphore_core::model::ScreenShareRequest {
            source_id,
            resolution: self.resolution.resolution(),
            fps: if SHARE_FPS.contains(&self.fps) {
                self.fps
            } else {
                30
            },
            audio: self.audio,
        }
    }
}

impl Default for VoiceSettings {
    fn default() -> Self {
        Self {
            input_device: None,
            output_device: None,
            noise_suppression: true,
            echo_cancellation: true,
            auto_gain: true,
            input_mode: InputMode::default(),
            push_to_talk_key: None,
            mic_quality: MicQuality::default(),
            camera_device: None,
            screen_share: ShareSettings::default(),
            openh264: true,
            video_encoder: None,
            replay_minutes: semaphore_core::model::LOCAL_REPLAY_DEFAULT_MINUTES,
            record_voices: true,
            clip_system_audio: true,
            clip_microphone: true,
            clip_voices: true,
            soundboard_volume: 100,
            entrance_sounds: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WindowState {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub maximized: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub version: u32,
    pub voice: VoiceSettings,
    /// Per-user playback volume in percent (0..=200), by `"<server URL> <my id> <their id>"`
    /// ([`Account`]). A key with their id alone is from before (or from an older build): it is
    /// only moved to an account ([`Settings::move_bare_entries`]) and stays for older builds.
    pub user_volumes: BTreeMap<String, u8>,
    /// The same for the audio of a user's screen share, which the web keeps apart from the mic.
    pub screen_share_volumes: BTreeMap<String, u8>,
    /// Whose soundboard sounds are muted here ("Mute soundboard"), keyed as `user_volumes`.
    pub soundboard_muted: std::collections::BTreeSet<String>,
    pub close_to_tray: bool,
    /// Settings › Desktop app, "Check for updates automatically". On by default, and missing
    /// from older files reads as on.
    pub auto_update: bool,
    /// The app's zoom in percent, one of `semaphore_ui::zoom::ZOOM_STEPS`. On this device only:
    /// it depends on the monitor.
    #[serde(deserialize_with = "lenient_zoom")]
    pub zoom_percent: u16,
    pub window: Option<WindowState>,
    /// The text channel last viewed in each community, by `"<server URL> <user id>"` and then
    /// community id: a community opens there again after a restart. Kept per server and account
    /// so two of either never share one. (The old single `last_channel` string was never read;
    /// a file that has it still loads, and it is dropped on the next save.)
    #[serde(deserialize_with = "lenient_last_channels")]
    pub last_channels: BTreeMap<String, BTreeMap<String, String>>,
    /// A save of "Load pictures and previews from other sites" = off that the server refused, by
    /// `"<server URL> <user id>"`: pictures from other sites stay off for that account, whatever
    /// the server says, across restarts and sign-outs, and the save is tried again, until one
    /// succeeds or the user turns them back on (`root/media.rs`).
    pub remote_off_pending: std::collections::BTreeSet<String>,
    /// The last appearance this app showed (`ThemeInput::name`; an older `dark-teal-minimal` reads as
    /// that accent's primary), so a start draws in it before
    /// the server's appearance arrives, and the signed-out screens keep it.
    pub theme: Option<String>,
    /// The old float card's placements (gone in B11, replaced by the call surface). Kept so a
    /// settings file that has them still loads; nothing reads them.
    pub float_placements: BTreeMap<String, StoredPlacement>,
    /// W4: the DM call's stage share of the column's height (0..1), as the web's
    /// `semaphore_dm_stage_ratio`. `None`: the default split.
    pub dm_stage_ratio: Option<f32>,
    /// W13: the release version whose update card the user dismissed, so the card stays away
    /// until a newer release. `None`: nothing dismissed.
    pub dismissed_update: Option<String>,
    /// Home's "Invite people" card was dismissed: the web keeps this per browser, here per
    /// install.
    pub home_invite_dismissed: bool,
    /// "Open semaphore:// links with this app": register on every start, or never and take this
    /// app's registration away. `None` is today's behaviour by build: a packaged build registers
    /// (`SEMAPHORE_PACKAGED=1`), a development build doesn't.
    pub open_links: Option<bool>,
    /// Settings › Notifications › Sounds, on this device: the volume of every app sound and the
    /// call cues switched off.
    pub sounds: SoundSettings,
    /// Settings > Language: underline misspelled words in the composer. `None` until the user
    /// chooses: then it follows the system's language (`root::spelling::check_spelling`). Files
    /// from before this hold `true`, written for everyone, and it stays.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub check_spelling: Option<bool>,
    /// The dictionaries to check with, as BCP 47 tags (`semaphore_ui::spell::SpellLanguage::code`).
    /// Empty: the one for the system's locale.
    pub spell_languages: Vec<String>,
    /// The personal dictionary an earlier build kept here for a server without the synced one, by
    /// `"<server URL> <user id>"`: handed to core after each sign-in, which sends it to the server,
    /// and then dropped.
    pub device_dictionaries: BTreeMap<String, Vec<String>>,
    /// The floating call card's corner and width. `None`: bottom right, the default width.
    pub call_card: Option<StoredCallCard>,
    /// The call view's layout and "only show people sharing" switch, as last chosen. `None`: the
    /// grid, everyone.
    pub call_view: Option<StoredCallView>,
    /// The name the person gave the server they use, for that server only (`url` is the address in
    /// `last-server`); written after sign-in. It is a field of its own, not a second line of
    /// `last-server`, so older builds still read that file, and it needs no new `version`.
    #[serde(deserialize_with = "lenient_server_name")]
    pub server_name: Option<SavedServerName>,
    /// The call that is up, by `"<server URL> <user id>"`, to rejoin after a crash or a restart
    /// (`root/rejoin.rs`). Empty outside a call.
    #[serde(deserialize_with = "lenient_saved_calls")]
    pub saved_calls: BTreeMap<String, SavedCall>,
    /// The emoji picker's "Recently used", newest first, by `"<server URL> <user id>"`: the
    /// character, or `custom:<id>` (`semaphore_core::emoji::note_recent`).
    #[serde(deserialize_with = "lenient_recent_emoji")]
    pub recent_emoji: BTreeMap<String, Vec<String>>,
    /// The address the install had at the first start of a build whose keys name an account:
    /// the server the bare volume and mute entries are about. `None` with none yet.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bare_server: Option<String>,
    /// The bare entries were copied to an account's keys, which happens once.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub bare_moved: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedCall {
    /// The channel's id, or the DM group's.
    pub room_id: String,
    pub community_id: Option<String>,
    pub dm: bool,
    pub muted: bool,
    pub deafened: bool,
    /// Unix time the app was last in the call, refreshed about once a minute while connected.
    #[serde(default)]
    pub seen_at_ms: u64,
    /// When this call, rejoined after a restart, got connected; `None` for one the user joined.
    #[serde(default)]
    pub rejoined_at_ms: Option<u64>,
}

/// A zoom that isn't a whole, positive number is the default, any other the nearest step, and
/// never costs the rest of the settings.
fn lenient_zoom<'de, D>(deserializer: D) -> Result<u16, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = Value::deserialize(deserializer)?;
    Ok(value
        .as_u64()
        .filter(|percent| *percent > 0)
        .map_or(semaphore_ui::zoom::DEFAULT_ZOOM, |percent| {
            semaphore_ui::zoom::nearest(u16::try_from(percent).unwrap_or(u16::MAX))
        }))
}

/// A record that doesn't read is no call, and never costs the rest of the settings.
fn lenient_saved_calls<'de, D>(deserializer: D) -> Result<BTreeMap<String, SavedCall>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = Value::deserialize(deserializer)?;
    Ok(serde_json::from_value(value).unwrap_or_default())
}

/// A name entry that doesn't read is no name, and never costs the rest of the settings.
fn lenient_server_name<'de, D>(deserializer: D) -> Result<Option<SavedServerName>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = Value::deserialize(deserializer)?;
    Ok(serde_json::from_value(value).ok().flatten())
}

/// Remembered channels that don't read are none, and never cost the rest of the settings.
fn lenient_last_channels<'de, D>(
    deserializer: D,
) -> Result<BTreeMap<String, BTreeMap<String, String>>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = Value::deserialize(deserializer)?;
    Ok(serde_json::from_value(value).unwrap_or_default())
}

/// An account's list that doesn't read is left out, and costs neither the others nor the rest of
/// the settings.
fn lenient_recent_emoji<'de, D>(deserializer: D) -> Result<BTreeMap<String, Vec<String>>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = Value::deserialize(deserializer)?;
    let Value::Object(accounts) = value else {
        return Ok(BTreeMap::new());
    };
    Ok(accounts
        .into_iter()
        .filter_map(|(scope, list)| {
            let tokens = semaphore_core::emoji::clean_recent(
                list.as_array()?.iter().filter_map(Value::as_str),
            );
            Some((scope, tokens))
        })
        .collect())
}

/// A server's name as the person typed it, with the server it was typed for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedServerName {
    pub url: String,
    pub name: String,
}

/// What [`Settings::last_channels`] is keyed by: the server's address and the account.
pub fn last_channel_scope(server_url: &str, user_id: &str) -> String {
    semaphore_core::servers::account_key(server_url, user_id)
}

/// The account that what is kept per person belongs to: two servers, or two accounts, may know
/// the same user id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Account {
    /// [`last_channel_scope`].
    pub scope: String,
}

impl Account {
    fn key(&self, user_id: &str) -> String {
        semaphore_core::servers::person_key(&self.scope, user_id)
    }

    /// Their id, if `key` is this account's.
    fn reads<'a>(&self, key: &'a str) -> Option<&'a str> {
        semaphore_core::servers::person_of(&self.scope, key)
    }

    /// The account's entries, by their id.
    fn volumes(&self, saved: &BTreeMap<String, u8>) -> BTreeMap<String, u8> {
        saved
            .iter()
            .filter_map(|(key, percent)| Some((self.reads(key)?.to_owned(), *percent)))
            .collect()
    }

    fn set_volume(&self, saved: &mut BTreeMap<String, u8>, user_id: &str, percent: u8) {
        if percent != 100 {
            saved.insert(self.key(user_id), percent);
        } else {
            saved.remove(&self.key(user_id));
        }
    }

    /// Copies the bare entries to this account's keys; its own values win.
    fn take_bare(&self, saved: &mut BTreeMap<String, u8>) {
        let bare: Vec<_> = saved
            .iter()
            .filter(|(key, _)| !key.contains(' '))
            .map(|(id, percent)| (self.key(id), *percent))
            .collect();
        for (key, percent) in bare {
            saved.entry(key).or_insert(percent);
        }
    }
}

impl Settings {
    pub fn user_volumes_of(&self, account: &Account) -> BTreeMap<String, u8> {
        account.volumes(&self.user_volumes)
    }

    pub fn screen_share_volumes_of(&self, account: &Account) -> BTreeMap<String, u8> {
        account.volumes(&self.screen_share_volumes)
    }

    pub fn soundboard_muted_of(&self, account: &Account) -> std::collections::BTreeSet<String> {
        self.soundboard_muted
            .iter()
            .filter_map(|key| Some(account.reads(key)?.to_owned()))
            .collect()
    }

    /// 100 is the default, and keeps no entry.
    pub fn set_user_volume_of(&mut self, account: &Account, user_id: &str, percent: u8) {
        account.set_volume(&mut self.user_volumes, user_id, percent);
    }

    pub fn set_screen_share_volume_of(&mut self, account: &Account, user_id: &str, percent: u8) {
        account.set_volume(&mut self.screen_share_volumes, user_id, percent);
    }

    pub fn set_soundboard_muted_of(&mut self, account: &Account, user_id: &str, muted: bool) {
        if muted {
            self.soundboard_muted.insert(account.key(user_id));
            return;
        }
        self.soundboard_muted.remove(&account.key(user_id));
    }

    /// At a sign-in on `url`: if that is the server the bare entries are about (none recorded: the
    /// first signed in to, which covers values imported from Electron), they become this
    /// account's, once. They stay in the file, for an older build. One of those that saves the
    /// file forgets that it was done, so this may run again: what the account has wins.
    pub fn move_bare_entries(&mut self, account: &Account, url: &str) {
        if self.bare_moved || self.bare_server.as_deref().is_some_and(|old| old != url) {
            return;
        }
        account.take_bare(&mut self.user_volumes);
        account.take_bare(&mut self.screen_share_volumes);
        let muted: Vec<_> = self
            .soundboard_muted
            .iter()
            .filter(|key| !key.contains(' '))
            .map(|id| account.key(id))
            .collect();
        self.soundboard_muted.extend(muted);
        self.bare_moved = true;
    }

    /// The channels to reopen for one server and account, by community id.
    /// Takes away everything kept for the server at `url`. `legacy`: it also owned the entries
    /// that name no server.
    pub fn forget_server(&mut self, url: &str, legacy: bool) {
        // Every per-account key starts with its server's address (`account_key`).
        let at = semaphore_core::servers::account_key(url, "");
        let keeps = |key: &String| !(key.starts_with(&at) || (legacy && !key.contains(' ')));
        self.user_volumes.retain(|key, _| keeps(key));
        self.screen_share_volumes.retain(|key, _| keeps(key));
        self.soundboard_muted.retain(keeps);
        self.last_channels.retain(|key, _| keeps(key));
        self.remote_off_pending.retain(keeps);
        self.device_dictionaries.retain(|key, _| keeps(key));
        self.saved_calls.retain(|key, _| keeps(key));
        self.recent_emoji.retain(|key, _| keeps(key));
        let same = |other: &str| semaphore_core::servers::same_address(other, url);
        if self
            .server_name
            .as_ref()
            .is_some_and(|name| same(&name.url))
        {
            self.server_name = None;
        }
        if self.bare_server.as_deref().is_some_and(same) || legacy {
            self.bare_server = None;
            self.bare_moved = true;
        }
    }

    pub fn last_channels_for(&self, scope: &str) -> std::collections::HashMap<String, String> {
        self.last_channels
            .get(scope)
            .map(|channels| channels.clone().into_iter().collect())
            .unwrap_or_default()
    }

    /// Remembers (`Some`) or forgets (`None`) a community's channel for one scope; whether that
    /// changed anything.
    pub fn set_last_channel(
        &mut self,
        scope: &str,
        community_id: &str,
        channel_id: Option<&str>,
    ) -> bool {
        match channel_id {
            Some(channel_id) => {
                let channels = self.last_channels.entry(scope.to_owned()).or_default();
                if channels.get(community_id).map(String::as_str) == Some(channel_id) {
                    return false;
                }
                channels.insert(community_id.to_owned(), channel_id.to_owned());
                true
            }
            None => {
                let Some(channels) = self.last_channels.get_mut(scope) else {
                    return false;
                };
                let removed = channels.remove(community_id).is_some();
                if channels.is_empty() {
                    self.last_channels.remove(scope);
                }
                removed
            }
        }
    }

    /// The name saved for this server: none for any other address.
    pub fn name_for(&self, url: &str) -> Option<&str> {
        self.server_name
            .as_ref()
            .filter(|saved| saved.url == url)
            .map(|saved| saved.name.as_str())
    }
}

/// The app's sounds on this device.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SoundSettings {
    /// Every app sound's volume, 0 to 100: notifications, call cues, the ring. Not soundboard
    /// previews.
    pub volume: u8,
    /// The call cue rows switched off, by `CueRow::key` (`mic-muted`, `share-failed`, …). A key
    /// this build doesn't know is kept and ignored.
    pub off: std::collections::BTreeSet<String>,
}

impl Default for SoundSettings {
    fn default() -> Self {
        Self {
            volume: 100,
            off: std::collections::BTreeSet::new(),
        }
    }
}

impl SoundSettings {
    /// A row's switch: on, or off by its key.
    pub fn set_cue(&mut self, row: semaphore_ui::notifications::CueRow, on: bool) {
        if on {
            self.off.remove(row.key());
        } else {
            self.off.insert(row.key().to_owned());
        }
    }

    /// As the settings section shows it.
    pub fn model(&self) -> semaphore_ui::notifications::CallSoundsModel {
        semaphore_ui::notifications::CallSoundsModel {
            volume: self.volume.min(100),
            off: self
                .off
                .iter()
                .filter_map(|key| semaphore_ui::notifications::CueRow::from_key(key))
                .collect(),
        }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            version: CURRENT_VERSION,
            voice: VoiceSettings::default(),
            user_volumes: BTreeMap::new(),
            screen_share_volumes: BTreeMap::new(),
            soundboard_muted: std::collections::BTreeSet::new(),
            // On, like Electron. Closing only hides while a tray host shows our icon.
            close_to_tray: true,
            auto_update: true,
            zoom_percent: semaphore_ui::zoom::DEFAULT_ZOOM,
            window: None,
            last_channels: BTreeMap::new(),
            remote_off_pending: std::collections::BTreeSet::new(),
            theme: None,
            float_placements: BTreeMap::new(),
            dm_stage_ratio: None,
            dismissed_update: None,
            home_invite_dismissed: false,
            open_links: None,
            sounds: SoundSettings::default(),
            check_spelling: None,
            bare_server: None,
            bare_moved: false,
            spell_languages: Vec::new(),
            device_dictionaries: BTreeMap::new(),
            call_card: None,
            call_view: None,
            server_name: None,
            saved_calls: BTreeMap::new(),
            recent_emoji: BTreeMap::new(),
        }
    }
}

/// Where the floating call card sits: `corner` is `CardCorner::key` ("bottom-right"); one that
/// doesn't parse is the default corner. `width` is bounded when it is used. A missing or `null`
/// field reads as its default, so a bad entry never costs the rest of the settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StoredCallCard {
    #[serde(deserialize_with = "null_is_default")]
    pub corner: String,
    #[serde(deserialize_with = "null_is_default")]
    pub width: f32,
    /// Minimised to a pill. Missing or `null`: expanded.
    #[serde(deserialize_with = "null_is_default")]
    pub minimised: bool,
}

impl Default for StoredCallCard {
    fn default() -> Self {
        Self {
            corner: "bottom-right".into(),
            width: 320.,
            minimised: false,
        }
    }
}

/// What the call view remembers across calls and restarts: `layout` is "grid", "sidebar" or
/// "spotlight" (one that doesn't parse is the grid) and `only_sharing` the "only show people
/// sharing" switch. Missing or `null` fields read as their defaults, like [`StoredCallCard`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StoredCallView {
    #[serde(deserialize_with = "null_is_default")]
    pub layout: String,
    #[serde(deserialize_with = "null_is_default")]
    pub only_sharing: bool,
}

impl Default for StoredCallView {
    fn default() -> Self {
        Self {
            layout: "grid".into(),
            only_sharing: false,
        }
    }
}

/// `null` as the field's default (a `serde(default)` field only covers a missing one).
fn null_is_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de> + Default,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

/// The old float card's placement, one per `semaphore_ui::voice::dock::viewport_bucket`.
/// `anchor` is `PipAnchor::name`; one that doesn't parse, or isn't `PipPlacement::is_valid`, is
/// ignored.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StoredPlacement {
    pub anchor: String,
    pub offset_x: f32,
    pub offset_y: f32,
    pub width: f32,
    pub height: f32,
    pub docked: bool,
    pub collapsed: bool,
}

/// Why a save didn't happen.
#[derive(Debug)]
pub enum SaveError {
    /// The store never writes: see [`ReadOnly`].
    ReadOnly,
    Io(std::io::Error),
}

impl std::fmt::Display for SaveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ReadOnly => f.write_str("settings.json is newer or unreadable; not overwriting"),
            Self::Io(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for SaveError {}

impl From<std::io::Error> for SaveError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}

/// The settings and where they live.
#[derive(Debug, Clone)]
pub struct SettingsStore {
    path: PathBuf,
    settings: Settings,
    /// Set when the store must never write, and why.
    read_only: Option<ReadOnly>,
}

/// Why a store never writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadOnly {
    /// The file on disk is newer than this build knows.
    NewerVersion,
    /// The file can't be read, or a corrupt one can't be moved aside.
    Unreadable,
    /// [`SettingsStore::ephemeral`]: there is no file.
    MemoryOnly,
}

impl SettingsStore {
    /// Loads `<data_dir>/settings.json`. Never fails: see the module docs for each bad case.
    pub fn load(data_dir: &Path) -> Self {
        let path = data_dir.join(SETTINGS_FILE);
        let mut store = Self {
            path,
            settings: Settings::default(),
            read_only: None,
        };
        let text = match std::fs::read_to_string(&store.path) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return store,
            Err(error) => {
                // Unreadable (permissions, not UTF-8): don't clobber it either.
                if error.kind() == std::io::ErrorKind::InvalidData {
                    store.quarantine();
                } else {
                    log::warn!("cannot read {}: {error}", store.path.display());
                    store.read_only = Some(ReadOnly::Unreadable);
                }
                return store;
            }
        };
        let Ok(value) = serde_json::from_str::<Value>(&text) else {
            store.quarantine();
            return store;
        };
        let Some(object) = value.as_object() else {
            store.quarantine();
            return store;
        };
        let version = match object.get("version") {
            None => 0,
            Some(v) => match v.as_u64().and_then(|v| u32::try_from(v).ok()) {
                Some(v) => v,
                None => {
                    store.quarantine();
                    return store;
                }
            },
        };
        if version > CURRENT_VERSION {
            log::warn!(
                "settings.json is version {version}, newer than {CURRENT_VERSION}: using defaults and leaving it alone"
            );
            store.read_only = Some(ReadOnly::NewerVersion);
            return store;
        }
        let migrated = migrate(version, value);
        match serde_json::from_value::<Settings>(migrated) {
            Ok(mut settings) => {
                settings.version = CURRENT_VERSION;
                settings.sounds.volume = settings.sounds.volume.min(100);
                settings.voice.soundboard_volume = settings.voice.soundboard_volume.min(100);
                for percent in settings.user_volumes.values_mut() {
                    *percent = (*percent).min(MAX_USER_VOLUME);
                }
                for percent in settings.screen_share_volumes.values_mut() {
                    *percent = (*percent).min(MAX_USER_VOLUME);
                }
                // Keys are GPUI's lowercase names; an older build stored "F13".
                if let Some(key) = &mut settings.voice.push_to_talk_key {
                    *key = key.to_lowercase();
                }
                store.settings = settings;
            }
            Err(_) => store.quarantine(),
        }
        store
    }

    /// Settings that live only in memory: `save` refuses. For rigs and tests of other code.
    pub fn ephemeral(settings: Settings) -> Self {
        Self {
            path: PathBuf::new(),
            settings,
            read_only: Some(ReadOnly::MemoryOnly),
        }
    }

    pub fn get(&self) -> &Settings {
        &self.settings
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Whether `save` will refuse, whatever it is asked to write.
    pub fn is_read_only(&self) -> bool {
        self.read_only.is_some()
    }

    /// Why `save` will refuse.
    pub fn read_only(&self) -> Option<ReadOnly> {
        self.read_only
    }

    /// Changes the settings in memory, then saves them.
    pub fn update(&mut self, change: impl FnOnce(&mut Settings)) -> Result<(), SaveError> {
        change(&mut self.settings);
        self.settings.version = CURRENT_VERSION;
        for percent in self.settings.user_volumes.values_mut() {
            *percent = (*percent).min(MAX_USER_VOLUME);
        }
        for percent in self.settings.screen_share_volumes.values_mut() {
            *percent = (*percent).min(MAX_USER_VOLUME);
        }
        self.save()
    }

    /// Changes the settings in memory only: the caller saves them soon with [`Self::save`], or the
    /// next [`Self::update`] does. For a change that comes in bursts.
    pub fn update_unsaved(&mut self, change: impl FnOnce(&mut Settings)) {
        change(&mut self.settings);
        self.settings.version = CURRENT_VERSION;
    }

    /// Writes the settings atomically. Refuses when a newer build's file is on disk.
    pub fn save(&self) -> Result<(), SaveError> {
        // A newer build may have written the file since this one loaded it.
        if self.is_read_only() || newer_on_disk(&self.path) {
            return Err(SaveError::ReadOnly);
        }
        let dir = self.path.parent().unwrap_or_else(|| Path::new("."));
        std::fs::create_dir_all(dir)?;
        let json = serde_json::to_vec_pretty(&self.settings).map_err(std::io::Error::other)?;
        let tmp = dir.join(format!("{SETTINGS_FILE}.tmp-{}", std::process::id()));
        let written = (|| -> std::io::Result<()> {
            let mut options = std::fs::OpenOptions::new();
            options.write(true).create(true).truncate(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt as _;
                options.mode(0o600);
            }
            let mut file = options.open(&tmp)?;
            file.write_all(&json)?;
            file.write_all(b"\n")?;
            file.sync_all()?;
            drop(file);
            std::fs::rename(&tmp, &self.path)
        })();
        if written.is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
        Ok(written?)
    }

    /// Moves a file we can't parse aside, so the next save doesn't destroy what a person may want
    /// to repair by hand.
    fn quarantine(&mut self) {
        let mut corrupt = self.path.clone().into_os_string();
        corrupt.push(".corrupt");
        if let Err(error) = std::fs::rename(&self.path, PathBuf::from(&corrupt)) {
            log::warn!("cannot move the corrupt settings file aside: {error}");
            // Couldn't move it: don't write over it either.
            self.read_only = Some(ReadOnly::Unreadable);
        } else {
            log::warn!(
                "settings.json was unreadable; kept as settings.json.corrupt, using defaults"
            );
        }
    }
}

/// Whether the file now there says it is from a newer build.
fn newer_on_disk(path: &Path) -> bool {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .and_then(|value| value.get("version")?.as_u64())
        .is_some_and(|version| version > u64::from(CURRENT_VERSION))
}

/// Brings an older file's JSON up to [`CURRENT_VERSION`], one step per version.
fn migrate(from_version: u32, mut value: Value) -> Value {
    let mut version = from_version;
    while version < CURRENT_VERSION {
        value = match version {
            0 => migrate_v0_to_v1(value),
            1 => migrate_v1_to_v2(value),
            2 => migrate_v2_to_v3(value),
            3 => migrate_v3_to_v4(value),
            _ => value,
        };
        version += 1;
    }
    value
}

/// v0 had no `version` field and kept the push-to-talk and device choices at the top level.
fn migrate_v0_to_v1(mut value: Value) -> Value {
    if let Some(object) = value.as_object_mut() {
        let mut voice = match object.remove("voice") {
            Some(Value::Object(voice)) => voice,
            _ => serde_json::Map::new(),
        };
        for (old, new) in [
            ("input_device", "input_device"),
            ("output_device", "output_device"),
            ("push_to_talk", "push_to_talk"),
            ("push_to_talk_key", "push_to_talk_key"),
        ] {
            if let Some(v) = object.remove(old) {
                voice.entry(new).or_insert(v);
            }
        }
        object.insert("voice".to_owned(), Value::Object(voice));
        object.insert("version".to_owned(), Value::from(1));
    }
    value
}

/// v1 had a `push_to_talk` switch; v2 has `input_mode`, plus the mic quality, the camera and the
/// last theme (all defaulted when absent).
fn migrate_v1_to_v2(mut value: Value) -> Value {
    if let Some(object) = value.as_object_mut() {
        if let Some(Value::Object(voice)) = object.get_mut("voice") {
            let push_to_talk = matches!(voice.remove("push_to_talk"), Some(Value::Bool(true)));
            let mode = if push_to_talk {
                serde_json::json!({ "mode": "push_to_talk" })
            } else {
                serde_json::json!({ "mode": "voice_activity", "threshold": 0 })
            };
            voice.entry("input_mode").or_insert(mode);
        }
        object.insert("version".to_owned(), Value::from(2));
    }
    value
}

/// v2 had `link_preview_images`, the switch for pictures from other sites, which the server's
/// synced setting has since replaced: it is dropped.
fn migrate_v2_to_v3(mut value: Value) -> Value {
    if let Some(object) = value.as_object_mut() {
        object.remove("link_preview_images");
        object.insert("version".to_owned(), Value::from(3));
    }
    value
}

/// v4 adds the dismissed update version, which starts empty.
fn migrate_v3_to_v4(mut value: Value) -> Value {
    if let Some(object) = value.as_object_mut() {
        object.entry("dismissed_update").or_insert(Value::Null);
        object.insert("version".to_owned(), Value::from(4));
    }
    value
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let dir = std::env::temp_dir().join(format!(
                "semaphore-settings-test-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
        fn file(&self) -> PathBuf {
            self.0.join(SETTINGS_FILE)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn missing_file_gives_defaults() {
        let dir = TempDir::new();
        let store = SettingsStore::load(&dir.0);
        assert_eq!(store.get(), &Settings::default());
        assert!(!store.is_read_only());
        assert!(!dir.file().exists(), "loading writes nothing");
    }

    #[test]
    fn the_replay_length_is_saved_and_a_damaged_one_is_ten() {
        let read = |json: &str| {
            serde_json::from_str::<VoiceSettings>(json)
                .unwrap()
                .replay_minutes
        };
        assert_eq!(read("{}"), 10);
        for minutes in [5, 10, 15, 20] {
            assert_eq!(read(&format!(r#"{{"replay_minutes":{minutes}}}"#)), minutes);
        }
        for damaged in [
            "0", "7", "600", "-5", "2.5", r#""20""#, "null", "true", "[]", "{}",
        ] {
            assert_eq!(
                read(&format!(r#"{{"replay_minutes":{damaged}}}"#)),
                10,
                "{damaged}"
            );
        }
        let saved = VoiceSettings {
            replay_minutes: 20,
            ..VoiceSettings::default()
        };
        let text = serde_json::to_string(&saved).unwrap();
        assert_eq!(read(&text), 20);
    }

    #[test]
    fn share_settings_default_to_1080p30_with_audio_and_read_back() {
        let defaults = ShareSettings::default();
        let request = defaults.request(None);
        assert_eq!(
            request.resolution,
            semaphore_core::model::ShareResolution::P1080
        );
        assert_eq!(request.fps, 30);
        assert!(request.audio);
        assert_eq!(request.source_id, None);
        // An older file has no screen_share at all; a hand-edited one may have odd values.
        let old: VoiceSettings = serde_json::from_str(r#"{"auto_gain":true}"#).unwrap();
        assert_eq!(old.screen_share, defaults);
        assert!(old.openh264, "OpenH264 is on unless turned off");
        let off: VoiceSettings = serde_json::from_str(r#"{"openh264":false}"#).unwrap();
        assert!(!off.openh264);
        let edited: ShareSettings =
            serde_json::from_str(r#"{"resolution":"2160p","fps":7}"#).unwrap();
        assert_eq!(edited.resolution, ShareSize::P2160);
        assert_eq!(edited.request(Some("s".into())).fps, 30);
        assert_eq!(
            serde_json::to_value(ShareSize::Native).unwrap(),
            serde_json::json!("native")
        );
    }

    #[test]
    fn a_newer_file_written_after_loading_is_not_overwritten() {
        let dir = std::env::temp_dir().join(format!("semaphore-newer-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = SettingsStore::load(&dir);
        let newer = r#"{"version":999}"#;
        std::fs::write(dir.join(SETTINGS_FILE), newer).unwrap();
        assert!(matches!(store.save(), Err(SaveError::ReadOnly)));
        assert_eq!(
            std::fs::read_to_string(dir.join(SETTINGS_FILE)).unwrap(),
            newer
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn save_then_load_round_trips() {
        let dir = TempDir::new();
        let mut store = SettingsStore::load(&dir.0);
        store
            .update(|s| {
                s.voice.input_device = Some("mic".into());
                s.voice.input_mode = InputMode::PushToTalk;
                s.voice.push_to_talk_key = Some("f13".into());
                s.voice.mic_quality = MicQuality::Music;
                s.voice.camera_device = Some("cam-2".into());
                s.voice.openh264 = false;
                s.theme = Some("light-teal-balanced".into());
                s.voice.screen_share = ShareSettings {
                    resolution: ShareSize::P2160,
                    fps: 60,
                    audio: false,
                };
                s.close_to_tray = true;
                s.set_last_channel("https://a.example 1", "c1", Some("cc-general"));
                s.call_card = Some(StoredCallCard {
                    corner: "top-left".into(),
                    width: 400.,
                    minimised: true,
                });
                s.call_view = Some(StoredCallView {
                    layout: "spotlight".into(),
                    only_sharing: true,
                });
                s.window = Some(WindowState {
                    x: -5,
                    y: 10,
                    width: 1280,
                    height: 800,
                    maximized: true,
                });
            })
            .unwrap();
        let me = account("https://a.example", "me");
        store
            .update(|s| {
                s.set_user_volume_of(&me, "u1", 150);
                s.set_screen_share_volume_of(&me, "u1", 40);
            })
            .unwrap();
        let loaded = SettingsStore::load(&dir.0);
        assert_eq!(loaded.get(), store.get());
        assert_eq!(loaded.get().user_volumes_of(&me)["u1"], 150);
        assert_eq!(loaded.get().screen_share_volumes_of(&me)["u1"], 40);
    }

    #[test]
    fn unknown_fields_are_ignored() {
        let dir = TempDir::new();
        std::fs::write(
            dir.file(),
            r#"{"version":1,"close_to_tray":true,"from_the_future":{"a":1},"voice":{"auto_gain":false,"extra":3}}"#,
        )
        .unwrap();
        let store = SettingsStore::load(&dir.0);
        assert!(store.get().close_to_tray);
        assert!(!store.get().voice.auto_gain);
        assert!(
            store.get().voice.noise_suppression,
            "absent fields take defaults"
        );
    }

    /// The last channel of each community is kept per server and account across a restart; the old
    /// file's lone `last_channel` string (never read) and an entry that doesn't read both load
    /// without costing the rest.
    #[test]
    fn the_last_channels_survive_a_restart_and_stay_with_their_server_and_account() {
        let dir = TempDir::new();
        std::fs::write(
            dir.file(),
            r#"{"version":4,"close_to_tray":true,"last_channel":"cc-general"}"#,
        )
        .unwrap();
        let mut store = SettingsStore::load(&dir.0);
        assert!(store.get().close_to_tray, "an old file loads");
        assert!(store.get().last_channels.is_empty());
        let (a1, a2) = (
            last_channel_scope("https://a.example", "u1"),
            last_channel_scope("https://a.example", "u2"),
        );
        let b1 = last_channel_scope("https://b.example", "u1");
        store
            .update(|s| {
                assert!(s.set_last_channel(&a1, "c1", Some("general")));
                assert!(!s.set_last_channel(&a1, "c1", Some("general")), "no change");
                assert!(s.set_last_channel(&a1, "c2", Some("news")));
                assert!(s.set_last_channel(&a2, "c1", Some("random")));
                assert!(s.set_last_channel(&b1, "c1", Some("other")));
            })
            .unwrap();
        let again = SettingsStore::load(&dir.0);
        let get = |scope: &str, community: &str| {
            again.get().last_channels_for(scope).get(community).cloned()
        };
        assert_eq!(get(&a1, "c1").as_deref(), Some("general"));
        assert_eq!(get(&a1, "c2").as_deref(), Some("news"));
        assert_eq!(get(&a2, "c1").as_deref(), Some("random"), "another account");
        assert_eq!(get(&b1, "c1").as_deref(), Some("other"), "another server");
        assert_eq!(get(&a2, "c2"), None);
        let text = std::fs::read_to_string(dir.file()).unwrap();
        assert!(!text.contains("\"last_channel\""), "the old field is gone");
        // Forgetting one leaves the others, and the last one takes its scope with it.
        let mut settings = again.get().clone();
        assert!(settings.set_last_channel(&a1, "c1", None));
        assert!(!settings.set_last_channel(&a1, "c1", None));
        assert!(settings.last_channels_for(&a1).contains_key("c2"));
        assert!(settings.set_last_channel(&a1, "c2", None));
        assert!(!settings.last_channels.contains_key(&a1));
        // An entry that doesn't read is none, and the rest of the file stays.
        for bad in [r#""x""#, r#"{"s":"x"}"#, "7", "null"] {
            let dir = TempDir::new();
            std::fs::write(
                dir.file(),
                format!(r#"{{"version":4,"close_to_tray":true,"last_channels":{bad}}}"#),
            )
            .unwrap();
            let store = SettingsStore::load(&dir.0);
            assert!(store.get().close_to_tray, "{bad}");
            assert!(store.get().last_channels.is_empty(), "{bad}");
            assert!(!dir.0.join("settings.json.corrupt").exists(), "{bad}");
        }
    }

    /// `update_unsaved` changes memory only, so a burst of channel changes writes once, on `save`.
    #[test]
    fn an_unsaved_update_waits_for_the_save() {
        let dir = TempDir::new();
        let mut store = SettingsStore::load(&dir.0);
        store.update_unsaved(|s| {
            s.set_last_channel("s u", "c1", Some("general"));
        });
        assert!(!dir.file().exists(), "nothing written yet");
        assert_eq!(store.get().version, CURRENT_VERSION);
        store.save().unwrap();
        let again = SettingsStore::load(&dir.0);
        assert_eq!(
            again
                .get()
                .last_channels_for("s u")
                .get("c1")
                .map(String::as_str),
            Some("general")
        );
    }

    /// A call card entry missing its width, or with nulls, reads as the defaults; the rest of the
    /// file is kept and nothing is moved aside.
    #[test]
    fn a_partial_call_card_reads_as_defaults() {
        for card in [
            r#"{"corner":"top-left"}"#,
            r#"{"corner":"top-left","width":null}"#,
            r#"{"corner":null,"width":null}"#,
            r#"{}"#,
        ] {
            let dir = TempDir::new();
            let text = format!(r#"{{"version":4,"close_to_tray":false,"call_card":{card}}}"#);
            std::fs::write(dir.file(), text).unwrap();
            let store = SettingsStore::load(&dir.0);
            assert!(!store.get().close_to_tray, "{card}: the rest kept");
            let stored = store.get().call_card.clone().expect("read");
            assert!(stored.width == 320. || stored.width == 0., "{card}");
            assert!(!dir.0.join("settings.json.corrupt").exists(), "{card}");
        }
    }

    /// The server's name is saved with its address, for that address only; a file from before it
    /// existed, or with an entry that doesn't read, loads without one and keeps the rest.
    #[test]
    fn the_server_name_survives_a_restart_and_belongs_to_its_server() {
        let dir = TempDir::new();
        std::fs::write(dir.file(), r#"{"version":4,"close_to_tray":false}"#).unwrap();
        let mut store = SettingsStore::load(&dir.0);
        assert_eq!(store.get().server_name, None, "an old file has no name");
        assert!(!store.get().close_to_tray);
        store
            .update(|s| {
                s.server_name = Some(SavedServerName {
                    url: "https://chat.example.com".into(),
                    name: "Ladle".into(),
                })
            })
            .unwrap();
        let again = SettingsStore::load(&dir.0);
        assert_eq!(
            again.get().version,
            CURRENT_VERSION,
            "the version is the same"
        );
        assert_eq!(
            again.get().name_for("https://chat.example.com"),
            Some("Ladle"),
            "it survives a restart"
        );
        assert_eq!(
            again.get().name_for("https://other.example.org"),
            None,
            "a name for another address is ignored"
        );
        for bad in [r#"{"url":5}"#, r#""Ladle""#, "7", "null"] {
            std::fs::write(
                dir.file(),
                format!(r#"{{"version":4,"close_to_tray":false,"server_name":{bad}}}"#),
            )
            .unwrap();
            let store = SettingsStore::load(&dir.0);
            assert_eq!(store.get().server_name, None, "{bad}");
            assert!(!store.get().close_to_tray, "{bad}: the rest kept");
            assert!(!dir.0.join("settings.json.corrupt").exists(), "{bad}");
        }
    }

    /// A minimised flag and a call view entry that are missing, `null` or partial read as their
    /// defaults (expanded; the grid, everyone); the rest of the file is kept.
    #[test]
    fn a_partial_call_view_and_a_missing_minimised_read_as_defaults() {
        let read = |text: &str| {
            let dir = TempDir::new();
            std::fs::write(dir.file(), text).unwrap();
            let store = SettingsStore::load(&dir.0);
            assert!(!dir.0.join("settings.json.corrupt").exists(), "{text}");
            store.get().clone()
        };
        for card in [
            r#"{"corner":"top-left","width":400}"#,
            r#"{"corner":"top-left","width":400,"minimised":null}"#,
        ] {
            let text = format!(r#"{{"version":4,"close_to_tray":true,"call_card":{card}}}"#);
            let settings = read(&text);
            assert!(settings.close_to_tray, "{card}: the rest kept");
            assert!(!settings.call_card.expect("read").minimised, "{card}");
        }
        let text = r#"{"version":4,"call_card":{"minimised":true}}"#;
        assert!(read(text).call_card.expect("read").minimised);
        for (view, layout, only_sharing) in [
            (r#"{"layout":"sidebar"}"#, "sidebar", false),
            (r#"{"only_sharing":true}"#, "grid", true),
            // A null layout reads as empty, which the stage takes as the grid.
            (r#"{"layout":null,"only_sharing":null}"#, "", false),
            (r#"{}"#, "grid", false),
        ] {
            let text = format!(r#"{{"version":4,"close_to_tray":true,"call_view":{view}}}"#);
            let settings = read(&text);
            assert!(settings.close_to_tray, "{view}: the rest kept");
            let stored = settings.call_view.expect("read");
            assert_eq!(
                (stored.layout.as_str(), stored.only_sharing),
                (layout, only_sharing),
                "{view}"
            );
        }
        assert_eq!(read(r#"{"version":4}"#).call_view, None, "never chosen");
    }

    #[test]
    fn recent_emoji_survive_a_restart_per_account_and_a_damaged_list_costs_nothing_else() {
        let dir = TempDir::new();
        std::fs::write(dir.file(), r#"{"version":4,"close_to_tray":false}"#).unwrap();
        let mut store = SettingsStore::load(&dir.0);
        assert!(store.get().recent_emoji.is_empty(), "an old file has none");
        store
            .update(|s| {
                s.recent_emoji
                    .insert("https://a.example u1".into(), vec!["custom:e1".into()]);
                s.recent_emoji
                    .insert("https://a.example u2".into(), vec!["x".into()]);
            })
            .unwrap();
        let again = SettingsStore::load(&dir.0);
        assert_eq!(
            again.get().recent_emoji["https://a.example u1"],
            ["custom:e1"]
        );
        assert_eq!(again.get().recent_emoji["https://a.example u2"], ["x"]);

        let damaged = |value: &str| {
            std::fs::write(
                dir.file(),
                format!(r#"{{"version":4,"close_to_tray":false,"recent_emoji":{value}}}"#),
            )
            .unwrap();
            let store = SettingsStore::load(&dir.0);
            assert!(!store.get().close_to_tray, "{value}: the rest kept");
            assert!(!dir.0.join("settings.json.corrupt").exists(), "{value}");
            store.get().recent_emoji.clone()
        };
        for bad in ["null", "7", r#""x""#, "[]"] {
            assert!(damaged(bad).is_empty(), "{bad}");
        }
        let mixed = damaged(r#"{"a":"no","b":["x",5,"","x","y"]}"#);
        assert_eq!(mixed.len(), 1);
        assert_eq!(mixed["b"], ["x", "y"]);
        let long: Vec<String> = (0..40).map(|n| format!("e{n}")).collect();
        let kept = damaged(&serde_json::json!({ "a": long }).to_string());
        assert_eq!(kept["a"], long[..16]);
    }

    #[test]
    fn newer_version_is_left_untouched() {
        let dir = TempDir::new();
        let text = r#"{"version":99,"close_to_tray":true,"shiny":[1,2,3]}"#;
        std::fs::write(dir.file(), text).unwrap();
        let mut store = SettingsStore::load(&dir.0);
        assert_eq!(store.get(), &Settings::default(), "defaults in memory");
        assert!(store.is_read_only());
        assert!(matches!(
            store.update(|s| s.close_to_tray = false),
            Err(SaveError::ReadOnly)
        ));
        assert!(matches!(store.save(), Err(SaveError::ReadOnly)));
        assert_eq!(std::fs::read_to_string(dir.file()).unwrap(), text);
        assert!(!dir.0.join("settings.json.corrupt").exists());
    }

    #[test]
    fn soundboard_choices_default_clamp_and_survive_a_restart() {
        let dir = TempDir::new();
        std::fs::write(
            dir.file(),
            r#"{"version":4,"voice":{"echo_cancellation":false}}"#,
        )
        .unwrap();
        let mut store = SettingsStore::load(&dir.0);
        assert_eq!(store.get().voice.soundboard_volume, 100);
        assert!(store.get().soundboard_muted.is_empty());
        store
            .update(|s| {
                s.voice.soundboard_volume = 0;
                s.soundboard_muted.insert("u1".into());
            })
            .unwrap();
        let again = SettingsStore::load(&dir.0);
        assert_eq!(again.get().voice.soundboard_volume, 0);
        assert!(again.get().soundboard_muted.contains("u1"));
        std::fs::write(
            dir.file(),
            r#"{"version":4,"voice":{"soundboard_volume":250}}"#,
        )
        .unwrap();
        assert_eq!(
            SettingsStore::load(&dir.0).get().voice.soundboard_volume,
            100
        );
    }

    #[test]
    fn the_entrance_sounds_switch_is_on_by_default_and_survives_a_restart() {
        let dir = TempDir::new();
        let mut store = SettingsStore::load(&dir.0);
        assert!(store.get().voice.entrance_sounds);
        store.update(|s| s.voice.entrance_sounds = false).unwrap();
        assert!(!SettingsStore::load(&dir.0).get().voice.entrance_sounds);
        // A file from before the switch reads as on.
        std::fs::write(dir.file(), r#"{"version":4,"voice":{}}"#).unwrap();
        assert!(SettingsStore::load(&dir.0).get().voice.entrance_sounds);
    }

    #[test]
    fn corrupt_file_is_renamed_and_defaults_used() {
        let dir = TempDir::new();
        std::fs::write(dir.file(), "{ not json").unwrap();
        let mut store = SettingsStore::load(&dir.0);
        assert_eq!(store.get(), &Settings::default());
        assert!(!dir.file().exists());
        assert_eq!(
            std::fs::read_to_string(dir.0.join("settings.json.corrupt")).unwrap(),
            "{ not json"
        );
        store.update(|s| s.close_to_tray = true).unwrap();
        assert!(SettingsStore::load(&dir.0).get().close_to_tray);
    }

    #[test]
    fn wrong_types_count_as_corrupt() {
        let dir = TempDir::new();
        std::fs::write(dir.file(), r#"{"version":1,"close_to_tray":"yes"}"#).unwrap();
        let store = SettingsStore::load(&dir.0);
        assert_eq!(store.get(), &Settings::default());
        assert!(dir.0.join("settings.json.corrupt").exists());
    }

    #[test]
    fn volumes_are_clamped_on_set_and_on_load() {
        let dir = TempDir::new();
        let mut store = SettingsStore::load(&dir.0);
        let me = account("https://a.example", "me");
        store
            .update(|s| {
                s.set_user_volume_of(&me, "loud", 255);
                s.set_user_volume_of(&me, "zero", 0);
                s.set_screen_share_volume_of(&me, "loud", 255);
                s.set_screen_share_volume_of(&me, "zero", 0);
            })
            .unwrap();
        let volumes = store.get().user_volumes_of(&me);
        let shares = store.get().screen_share_volumes_of(&me);
        assert_eq!((volumes["loud"], volumes["zero"]), (200, 0));
        assert_eq!((shares["loud"], shares["zero"]), (200, 0));
        std::fs::write(
            dir.file(),
            r#"{"version":1,"user_volumes":{"a":250,"b":100},"screen_share_volumes":{"c":250,"d":100}}"#,
        )
        .unwrap();
        let loaded = SettingsStore::load(&dir.0);
        assert_eq!(loaded.get().user_volumes["a"], 200);
        assert_eq!(loaded.get().user_volumes["b"], 100);
        assert_eq!(loaded.get().screen_share_volumes["c"], 200);
        assert_eq!(loaded.get().screen_share_volumes["d"], 100);
    }

    #[test]
    fn sounds_default_to_full_volume_all_on_and_read_back() {
        let dir = TempDir::new();
        let mut store = SettingsStore::load(&dir.0);
        assert_eq!(store.get().sounds, SoundSettings::default());
        assert_eq!(store.get().sounds.model().volume, 100);
        store
            .update(|s| {
                s.sounds.volume = 40;
                s.sounds.off.insert("mic-muted".into());
                s.sounds.off.insert("from-a-newer-build".into());
            })
            .unwrap();
        let loaded = SettingsStore::load(&dir.0);
        let model = loaded.get().sounds.model();
        assert_eq!(model.volume, 40);
        // A key this build doesn't know is kept in the file and ignored.
        assert_eq!(
            model.off.into_iter().collect::<Vec<_>>(),
            [semaphore_ui::notifications::CueRow::MicMuted]
        );
        assert!(loaded.get().sounds.off.contains("from-a-newer-build"));
        // An older file has none: the defaults. A volume past 100 reads as 100.
        std::fs::write(dir.file(), r#"{"version":4,"sounds":{"volume":250}}"#).unwrap();
        assert_eq!(SettingsStore::load(&dir.0).get().sounds.volume, 100);
    }

    #[test]
    fn a_cue_switched_off_is_saved_and_stays_silent() {
        use semaphore_core::model::SoundCue;
        use semaphore_ui::notifications::CueRow;
        let dir = TempDir::new();
        let mut store = SettingsStore::load(&dir.0);
        assert!(
            store
                .get()
                .sounds
                .model()
                .plays(SoundCue::ScreenShareFailed)
        );
        store
            .update(|s| s.sounds.set_cue(CueRow::ShareFailed, false))
            .unwrap();
        // Saved: a fresh load has it, and core's cue for that row isn't played (the gate the
        // app's `CoreEvent::Sound` handler uses); its neighbours still are.
        let loaded = SettingsStore::load(&dir.0).get().sounds.model();
        assert!(!loaded.plays(SoundCue::ScreenShareFailed));
        assert!(loaded.plays(SoundCue::ScreenShareStarted));
        store
            .update(|s| s.sounds.set_cue(CueRow::ShareFailed, true))
            .unwrap();
        assert!(SettingsStore::load(&dir.0).get().sounds.off.is_empty());
    }

    #[test]
    fn save_is_atomic_and_leaves_no_temp_file() {
        let dir = TempDir::new();
        let mut store = SettingsStore::load(&dir.0);
        store.update(|s| s.close_to_tray = true).unwrap();
        store.update(|s| s.close_to_tray = false).unwrap();
        let names: Vec<String> = std::fs::read_dir(&dir.0)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, vec![SETTINGS_FILE.to_owned()]);
    }

    #[cfg(unix)]
    #[test]
    fn saved_file_is_private() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = TempDir::new();
        let mut store = SettingsStore::load(&dir.0);
        store.update(|s| s.close_to_tray = true).unwrap();
        let mode = std::fs::metadata(dir.file()).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn creates_the_data_dir_on_save() {
        let dir = TempDir::new();
        let nested = dir.0.join("a").join("b");
        let mut store = SettingsStore::load(&nested);
        store.update(|s| s.close_to_tray = true).unwrap();
        assert!(nested.join(SETTINGS_FILE).exists());
    }

    #[test]
    fn migrates_v0_to_v1() {
        let v0 = serde_json::json!({
            "input_device": "old-mic",
            "push_to_talk": true,
            "push_to_talk_key": "F13",
            "close_to_tray": true
        });
        let migrated = migrate_v0_to_v1(v0);
        assert_eq!(migrated["version"], 1);
        assert_eq!(migrated["voice"]["push_to_talk"], true);
        let settings: Settings = serde_json::from_value(migrate(1, migrated)).unwrap();
        assert_eq!(settings.version, CURRENT_VERSION);
        assert_eq!(settings.voice.input_device.as_deref(), Some("old-mic"));
        assert_eq!(settings.voice.input_mode, InputMode::PushToTalk);
        assert_eq!(settings.voice.push_to_talk_key.as_deref(), Some("F13"));
        assert!(settings.close_to_tray);
    }

    #[test]
    fn loading_a_v0_file_migrates_it() {
        let dir = TempDir::new();
        std::fs::write(
            dir.file(),
            r#"{"push_to_talk":true,"input_device":"old-mic"}"#,
        )
        .unwrap();
        let store = SettingsStore::load(&dir.0);
        assert_eq!(store.get().version, CURRENT_VERSION);
        assert_eq!(store.get().voice.input_mode, InputMode::PushToTalk);
        assert_eq!(store.get().voice.input_device.as_deref(), Some("old-mic"));
    }

    #[test]
    fn migrates_a_v1_file_to_v2() {
        let dir = TempDir::new();
        std::fs::write(
            dir.file(),
            r#"{"version":1,"close_to_tray":false,"voice":{"push_to_talk":true,"push_to_talk_key":"F13","auto_gain":false}}"#,
        )
        .unwrap();
        let mut store = SettingsStore::load(&dir.0);
        let voice = &store.get().voice;
        assert_eq!(voice.input_mode, InputMode::PushToTalk);
        assert_eq!(voice.push_to_talk_key.as_deref(), Some("f13"), "lowercased");
        assert!(!voice.auto_gain);
        assert_eq!(voice.mic_quality, MicQuality::High);
        assert_eq!(voice.camera_device, None);
        assert!(!store.get().close_to_tray);
        // Off in v1 is voice activity at the most sensitive threshold.
        let off = migrate(
            1,
            serde_json::json!({"version": 1, "voice": {"push_to_talk": false}}),
        );
        assert_eq!(
            off["voice"]["input_mode"],
            serde_json::json!({"mode": "voice_activity", "threshold": 0})
        );
        // Saved back as v2, with no v1 switch left.
        store
            .update(|s| s.voice.mic_quality = MicQuality::Standard)
            .unwrap();
        let saved: Value =
            serde_json::from_str(&std::fs::read_to_string(dir.file()).unwrap()).unwrap();
        assert_eq!(saved["version"], CURRENT_VERSION);
        assert_eq!(saved["voice"]["input_mode"]["mode"], "push_to_talk");
        assert_eq!(saved["voice"]["mic_quality"], "standard");
        assert!(saved["voice"].get("push_to_talk").is_none());
    }

    #[test]
    fn a_file_from_before_the_update_switch_loads_as_on() {
        let dir = TempDir::new();
        std::fs::write(dir.file(), r#"{"version":4,"close_to_tray":false}"#).unwrap();
        let mut store = SettingsStore::load(&dir.0);
        assert!(!store.get().close_to_tray, "an old file loads");
        assert!(store.get().auto_update);
        store.update(|s| s.auto_update = false).unwrap();
        assert!(!SettingsStore::load(&dir.0).get().auto_update);
    }

    #[test]
    fn a_v3_file_gets_no_dismissed_update() {
        let dir = TempDir::new();
        std::fs::write(
            dir.file(),
            r#"{"version":3,"close_to_tray":false,"third_party_media":true}"#,
        )
        .unwrap();
        let mut store = SettingsStore::load(&dir.0);
        assert_eq!(store.get().version, CURRENT_VERSION);
        assert!(!store.get().close_to_tray);
        assert_eq!(store.get().dismissed_update, None);

        // A dismissed version survives a save and a fresh load.
        store
            .update(|settings| settings.dismissed_update = Some("1.4.0".into()))
            .unwrap();
        let re_read = SettingsStore::load(&dir.0);
        assert_eq!(re_read.get().dismissed_update.as_deref(), Some("1.4.0"));
        let saved: Value =
            serde_json::from_str(&std::fs::read_to_string(dir.file()).unwrap()).unwrap();
        assert_eq!(saved["version"], CURRENT_VERSION);
        assert_eq!(saved["dismissed_update"], "1.4.0");
    }

    #[test]
    fn migrates_a_v2_file_dropping_the_old_pictures_switch() {
        let migrated = migrate(
            2,
            serde_json::json!({"version": 2, "link_preview_images": true}),
        );
        assert_eq!(migrated["version"], CURRENT_VERSION);
        assert!(migrated.get("link_preview_images").is_none());
        serde_json::from_value::<Settings>(migrated).unwrap();
    }

    #[test]
    fn migrating_current_version_changes_nothing() {
        let value = serde_json::to_value(Settings::default()).unwrap();
        assert_eq!(migrate(CURRENT_VERSION, value.clone()), value);
    }

    #[test]
    fn a_zoom_that_does_not_read_is_the_default_and_costs_nothing_else() {
        let read = |zoom: &str| {
            let dir = TempDir::new();
            let text = format!(r#"{{"close_to_tray": true{zoom}}}"#);
            std::fs::write(dir.file(), text).unwrap();
            let settings = SettingsStore::load(&dir.0).get().clone();
            assert!(settings.close_to_tray, "the other fields are kept: {zoom}");
            settings.zoom_percent
        };
        assert_eq!(read(""), 100);
        for bad in [r#""big""#, "null", "-5", "0"] {
            assert_eq!(read(&format!(r#", "zoom_percent": {bad}"#)), 100, "{bad}");
        }
        assert_eq!(read(r#", "zoom_percent": 103"#), 100);
        assert_eq!(read(r#", "zoom_percent": 300"#), 200);

        let dir = TempDir::new();
        let mut store = SettingsStore::load(&dir.0);
        store
            .update(|settings| settings.zoom_percent = 150)
            .unwrap();
        assert_eq!(SettingsStore::load(&dir.0).get().zoom_percent, 150);
    }

    fn account(server: &str, me: &str) -> Account {
        Account {
            scope: last_channel_scope(server, me),
        }
    }

    #[test]
    fn two_servers_with_the_same_ids_keep_their_own_volumes_and_mutes() {
        let a = account("https://a.example", "me");
        let b = account("https://b.example", "me");
        let mut settings = Settings::default();
        settings.set_user_volume_of(&a, "u1", 40);
        settings.set_screen_share_volume_of(&a, "u1", 50);
        settings.set_soundboard_muted_of(&a, "u1", true);
        assert!(settings.user_volumes_of(&b).is_empty());
        assert!(settings.screen_share_volumes_of(&b).is_empty());
        assert!(settings.soundboard_muted_of(&b).is_empty());

        settings.set_user_volume_of(&b, "u1", 160);
        settings.set_soundboard_muted_of(&b, "u1", false);
        assert_eq!(settings.user_volumes_of(&a)["u1"], 40);
        assert_eq!(settings.user_volumes_of(&b)["u1"], 160);
        assert!(settings.soundboard_muted_of(&a).contains("u1"));
        // Another account on the same server, whose id begins the same.
        let longer = account("https://a.example", "me2");
        assert!(settings.user_volumes_of(&longer).is_empty());
    }

    #[test]
    fn values_saved_before_keys_named_an_account_move_once_to_their_servers_account() {
        const A: &str = "https://a.example";
        let dir = TempDir::new();
        std::fs::write(
            dir.file(),
            r#"{"version":4,"user_volumes":{"u1":40,"u2":60},
                "screen_share_volumes":{"u1":30},"soundboard_muted":["u1"]}"#,
        )
        .unwrap();
        let mut store = SettingsStore::load(&dir.0);
        let (old, other) = (account(A, "me"), account("https://b.example", "me"));
        assert!(
            store.get().user_volumes_of(&old).is_empty(),
            "not read bare"
        );
        store
            .update(|settings| {
                settings.bare_server = Some(A.into());
                settings.move_bare_entries(&other, "https://b.example");
                settings.set_user_volume_of(&old, "u2", 150);
                settings.move_bare_entries(&old, A);
            })
            .unwrap();
        let mut again = SettingsStore::load(&dir.0);
        let kept = again.get();
        assert_eq!(kept.version, 4, "an older build still reads the file");
        assert!(kept.bare_moved);
        assert!(kept.user_volumes_of(&other).is_empty());
        assert!(kept.soundboard_muted_of(&other).is_empty());
        let both = [("u1".to_owned(), 40), ("u2".to_owned(), 150)].into();
        assert_eq!(kept.user_volumes_of(&old), both, "its own value wins");
        assert_eq!(kept.screen_share_volumes_of(&old)["u1"], 30);
        assert!(kept.soundboard_muted_of(&old).contains("u1"));
        assert_eq!(kept.user_volumes["u1"], 40, "kept for an older build");
        assert_eq!(kept.user_volumes["u2"], 60);
        assert!(kept.soundboard_muted.contains("u1"));

        // Back to the default, and unmuted: it stays so, and the bare entry is left alone.
        again
            .update(|settings| {
                settings.set_user_volume_of(&old, "u1", 100);
                settings.set_soundboard_muted_of(&old, "u1", false);
                settings.move_bare_entries(&old, A);
            })
            .unwrap();
        assert!(!again.get().user_volumes_of(&old).contains_key("u1"));
        assert!(again.get().soundboard_muted_of(&old).is_empty());
        assert_eq!(again.get().user_volumes["u1"], 40);

        // An older build saved the file without the new fields: moving again keeps what the
        // account has.
        again
            .update(|settings| {
                (settings.bare_moved, settings.bare_server) = (false, None);
                settings.set_user_volume_of(&old, "u2", 170);
                settings.move_bare_entries(&old, A);
            })
            .unwrap();
        assert_eq!(again.get().user_volumes_of(&old)["u2"], 170);
    }
}
