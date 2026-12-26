//! This account's sessions and appearance settings. Unit W3-core.
//!
//! The server sends no event when the sessions list changes, so it's read again after each revoke
//! here, when a desktop app signs in (`desktopSignIn`), and when shown and older than
//! [`SESSIONS_STALE_MS`]. A revoke isn't shown before the server agrees: its row is `busy`
//! meanwhile. Appearance changes show at once as overlays numbered by the change, as W2's
//! notification settings do; a failure takes away only its own.

use std::collections::HashMap;

use crate::cache::{CacheValue, keys};
use crate::client::{Core, State};
use crate::model::{
    AccentColor, Appearance, AppearancePatch, AppearanceView, CustomLook, CustomPick, ErrorView,
    InstancePermissionsView, LoadState, PrivacyView, ProfileUpload, Rgb, SessionRow, SessionsView,
    SignInMethodsView, ThemeIntensity, ThemeMode, ThemePick, ThemeSettings, ViewKey,
};
use crate::platform::CoreError;
use crate::wording;
use semaphore_wire::enums::RbacAction;
use semaphore_wire::enums::{
    AccentColor as WireAccent, ThemeIntensity as WireIntensity, ThemeMode as WireMode,
};
use semaphore_wire::types as wire;

/// Sessions read longer ago than this are read again when shown: nothing says they changed.
pub const SESSIONS_STALE_MS: u64 = 30_000;

/// W3's state of one session.
#[derive(Default)]
pub struct W3State {
    /// Profile edits on their way, with the text each shows meanwhile.
    pub(crate) profile_overlays: Vec<(u64, super::profile::ProfileText)>,
    /// The newest edit whose answer is in the cache.
    pub(crate) profile_applied: u64,
    pub(crate) edits_running: u32,
    pub(crate) edit_upload: Option<ProfileUpload>,
    /// The edit `edit_upload` belongs to.
    pub(crate) edit_upload_change: u64,
    pub(crate) edit_error: Option<ErrorView>,
    /// Sessions being revoked, with the number of the revoke.
    pub(crate) busy_sessions: HashMap<String, u64>,
    pub(crate) revoking_others: u32,
    pub(crate) appearance_overlays: Vec<(u64, AppearancePatch)>,
    pub(crate) appearance_applied: u64,
    /// The newest change of mode or look, if its save failed.
    pub(crate) failed_look: Option<(u64, AppearancePatch)>,
    /// Privacy saves on their way, and whether the last one failed.
    pub(crate) privacy_saving: u32,
    pub(crate) privacy_failed: bool,
    /// A save of "off" failed: pictures from other sites stay off for this session (fail closed),
    /// until a later save of the switch succeeds. Gone with the session, like the rest of W3.
    pub(crate) remote_off_held: bool,
}

fn mode(raw: &str) -> ThemeMode {
    match raw {
        "light" => ThemeMode::Light,
        _ => ThemeMode::Dark,
    }
}

fn intensity(raw: &str) -> ThemeIntensity {
    match raw {
        "balanced" => ThemeIntensity::Balanced,
        "vibrant" => ThemeIntensity::Vibrant,
        _ => ThemeIntensity::Minimal,
    }
}

fn wire_mode(mode: ThemeMode) -> WireMode {
    match mode {
        ThemeMode::Dark => WireMode::Dark,
        ThemeMode::Light => WireMode::Light,
    }
}

fn wire_accent(accent: AccentColor) -> WireAccent {
    match accent {
        AccentColor::Teal => WireAccent::Teal,
        AccentColor::Blue => WireAccent::Blue,
        AccentColor::Indigo => WireAccent::Indigo,
        AccentColor::Purple => WireAccent::Purple,
        AccentColor::Rose => WireAccent::Rose,
        AccentColor::Red => WireAccent::Red,
        AccentColor::Orange => WireAccent::Orange,
        AccentColor::Amber => WireAccent::Amber,
        AccentColor::Lime => WireAccent::Lime,
        AccentColor::Emerald => WireAccent::Emerald,
        AccentColor::Cyan => WireAccent::Cyan,
        AccentColor::Slate => WireAccent::Slate,
    }
}

fn wire_intensity(intensity: ThemeIntensity) -> WireIntensity {
    match intensity {
        ThemeIntensity::Minimal => WireIntensity::Minimal,
        ThemeIntensity::Balanced => WireIntensity::Balanced,
        ThemeIntensity::Vibrant => WireIntensity::Vibrant,
    }
}

/// A page of the server's web app, which routes in the fragment.
pub(crate) fn web_url(server_url: &str, path: &str) -> String {
    format!("{}/#{path}", server_url.trim_end_matches('/'))
}

fn session_row(session: &wire::SessionInfoDto, busy: bool) -> SessionRow {
    SessionRow {
        id: session.id.clone(),
        device_name: Some(session.device_name.clone()).filter(|name| !name.trim().is_empty()),
        ip_address: session.ip_address.clone().filter(|ip| !ip.is_empty()),
        created_at_ms: session.created_at.as_millisecond(),
        last_used_at_ms: session.last_used_at.as_millisecond(),
        expires_at_ms: session.expires_at.as_millisecond(),
        is_current: session.is_current,
        busy,
    }
}

fn wire_look(look: &CustomLook) -> wire::CustomLookDto {
    let hex = |colour: Rgb| colour.to_hex();
    wire::CustomLookDto {
        accent: hex(look.accent)
            .try_into()
            .expect("`Rgb::to_hex` writes #rrggbb"),
        base: hex(look.base)
            .try_into()
            .expect("`Rgb::to_hex` writes #rrggbb"),
        shade: look.shade.clone(),
        tint: look.tint(),
    }
}

/// `None` for a look with an unreadable color.
fn look_of(dto: &wire::CustomLookDto) -> Option<CustomLook> {
    Some(CustomLook {
        base: Rgb::parse(&dto.base)?,
        accent: Rgb::parse(&dto.accent)?,
        tint_hundredths: (dto.tint.clamp(1., 6.) * 100.).round() as u16,
        shade: dto.shade.clone(),
    })
}

/// A server that answers `customBaseColor` knows themes; one that doesn't drops what it would
/// be sent.
fn themes_of(dto: &wire::AppearanceSettingsResponseDto, base: Rgb) -> Option<ThemeSettings> {
    let own = dto.custom_base_color.as_deref()?;
    Some(ThemeSettings {
        dark: dto.dark_theme.clone(),
        light: dto.light_theme.clone(),
        custom_base: Rgb::parse(own).unwrap_or(base),
        custom_intensity: intensity(dto.custom_intensity.as_deref().unwrap_or(&dto.intensity)),
        custom_dark: dto.custom_dark.as_ref().and_then(look_of),
        custom_light: dto.custom_light.as_ref().and_then(look_of),
    })
}

/// What is sent for `patch`, given what is shown now. With themes, every change of a look carries
/// one of their fields, so the server never takes this for an older app: a lone color, accent or
/// intensity (an app that doesn't pick themes yet) becomes the custom color of both modes, as the
/// server reads one from an older app, unless it only repeats what is shown.
fn normalize(mut patch: AppearancePatch, now: &Appearance) -> AppearancePatch {
    if now.themes.is_none() {
        patch.dark_theme = None;
        patch.light_theme = None;
        patch.custom_dark = None;
        patch.custom_light = None;
        return patch;
    }
    if patch.custom_dark.is_some() {
        patch.dark_theme.get_or_insert(ThemePick::Custom);
    }
    if patch.custom_light.is_some() {
        patch.light_theme.get_or_insert(ThemePick::Custom);
    }
    let accent = patch.accent.take().filter(|accent| *accent != now.accent);
    let base = patch
        .base
        .take()
        .or_else(|| accent.map(AccentColor::primary))
        .filter(|base| *base != now.base);
    let intensity = patch.intensity.take().filter(|i| *i != now.intensity);
    if base.is_some() || intensity.is_some() {
        patch.base = Some(base.unwrap_or(now.base));
        patch.intensity = Some(intensity.unwrap_or(now.intensity));
        patch.dark_theme.get_or_insert(ThemePick::Custom);
        patch.light_theme.get_or_insert(ThemePick::Custom);
        patch.custom_dark.get_or_insert(CustomPick::Reset);
        patch.custom_light.get_or_insert(CustomPick::Reset);
    }
    patch
}

/// The request of a [`normalize`]d patch. `themed`: the server has themes, so the color and
/// intensity are the person's own.
fn update_body(patch: &AppearancePatch, themed: bool) -> wire::UpdateAppearanceSettingsDto {
    let hex = patch.base.map(Rgb::to_hex);
    fn theme(pick: &ThemePick) -> Option<&str> {
        match pick {
            ThemePick::Custom => None,
            ThemePick::Named { id } => Some(id),
        }
    }
    let look = |pick: &CustomPick| match pick {
        CustomPick::Reset => None,
        CustomPick::Look { look } => Some(wire_look(look)),
    };
    let mut body = wire::UpdateAppearanceSettingsDto {
        load_remote_content: patch.load_remote_content,
        match_system: patch.match_system,
        theme_mode: patch.mode.map(wire_mode),
        // An id the contract's pattern refuses is not one of ours: left out.
        dark_theme: patch
            .dark_theme
            .as_ref()
            .and_then(|pick| theme(pick).map(str::parse).transpose().ok()),
        // An id the contract's pattern refuses is not one of ours: left out.
        light_theme: patch
            .light_theme
            .as_ref()
            .and_then(|pick| theme(pick).map(str::parse).transpose().ok()),
        custom_dark: patch.custom_dark.as_ref().map(look),
        custom_light: patch.custom_light.as_ref().map(look),
        ..Default::default()
    };
    if themed {
        body.custom_base_color = hex.map(|hex| hex.try_into().expect("#rrggbb"));
        body.custom_intensity = patch.intensity.map(wire_intensity);
    } else {
        // A base wins over an accent beside it: the server derives the accent from it.
        body.accent_color = patch.accent.map(wire_accent);
        body.base_color = hex.map(|hex| hex.try_into().expect("#rrggbb"));
        body.intensity = patch.intensity.map(wire_intensity);
    }
    body
}

/// A [`normalize`]d patch over `appearance`, as the server will answer it.
fn overlay(appearance: &mut Appearance, patch: &AppearancePatch) {
    if let Some(mode) = patch.mode {
        appearance.mode = mode;
    }
    if let Some(match_system) = patch.match_system {
        appearance.match_system = match_system;
    }
    if let Some(load_remote_content) = patch.load_remote_content {
        appearance.load_remote_content = load_remote_content;
    }
    if let Some(themes) = &mut appearance.themes {
        let id = |pick: &ThemePick| match pick {
            ThemePick::Custom => None,
            ThemePick::Named { id } => Some(id.clone()),
        };
        let look = |pick: &CustomPick| match pick {
            CustomPick::Reset => None,
            CustomPick::Look { look } => Some(look.clone()),
        };
        if let Some(pick) = &patch.dark_theme {
            themes.dark = id(pick);
        }
        if let Some(pick) = &patch.light_theme {
            themes.light = id(pick);
        }
        if let Some(pick) = &patch.custom_dark {
            themes.custom_dark = look(pick);
        }
        if let Some(pick) = &patch.custom_light {
            themes.custom_light = look(pick);
        }
        if let Some(base) = patch.base {
            themes.custom_base = base;
        }
        if let Some(intensity) = patch.intensity {
            themes.custom_intensity = intensity;
        }
        let changes_colors = patch.mode.is_some()
            || patch.base.is_some()
            || patch.intensity.is_some()
            || patch.dark_theme.is_some()
            || patch.light_theme.is_some()
            || patch.custom_dark.is_some()
            || patch.custom_light.is_some();
        if changes_colors && let Some((base, intensity)) = themes.served(appearance.mode) {
            appearance.base = base;
            appearance.intensity = intensity;
            appearance.accent = AccentColor::nearest_to(base);
        }
        return;
    }
    if let Some(intensity) = patch.intensity {
        appearance.intensity = intensity;
    }
    // The server's `updateUserSettings` rules, so the pair shown now is the pair it will answer
    // with: a base wins (the request drops an accent beside it) and derives the nearest accent, a
    // *changed* accent derives its primary, and an echo changes neither.
    if let Some(base) = patch.base {
        appearance.base = base;
        appearance.accent = AccentColor::nearest_to(base);
    } else if let Some(accent) = patch.accent
        && appearance.accent != accent
    {
        appearance.accent = accent;
        appearance.base = accent.primary();
    }
}

/// The server's row as the model shows it. An unreadable base colour falls back to the accent's
/// primary, as the web's `useThemeSync`.
fn appearance_of(dto: &wire::AppearanceSettingsResponseDto) -> Appearance {
    let accent = AccentColor::parse(&dto.accent_color).unwrap_or_default();
    Appearance {
        mode: mode(&dto.theme_mode),
        accent,
        intensity: intensity(&dto.intensity),
        base: Rgb::parse(&dto.base_color).unwrap_or_else(|| accent.primary()),
        match_system: dto.match_system,
        load_remote_content: dto.load_remote_content,
        themes: themes_of(
            dto,
            Rgb::parse(&dto.base_color).unwrap_or_else(|| accent.primary()),
        ),
    }
}

impl State {
    /// The server's appearance, or its defaults, with the changes on their way over it.
    fn effective_appearance(&self) -> Appearance {
        let mut appearance = self
            .cache
            .appearance(&keys::op(keys::APPEARANCE))
            .map(|dto| appearance_of(dto))
            .unwrap_or_default();
        for (_, patch) in &self.w3.appearance_overlays {
            overlay(&mut appearance, patch);
        }
        if self.w3.remote_off_held {
            appearance.load_remote_content = false;
        }
        appearance
    }

    /// The sessions changed here: read them again.
    fn sessions_touched(&mut self) {
        let key = keys::op(keys::SESSIONS);
        self.failed_queries.remove(&key);
        if self.invalidate(&key).is_empty() {
            self.ensure_query(key);
        }
        self.view_changed(ViewKey::Sessions);
    }
}

impl Core {
    /// This account's sessions, most recently used first. `ViewKey::Sessions` says when to read
    /// again.
    pub fn sessions(&self) -> SessionsView {
        self.write(|state, now| {
            let key = keys::op(keys::SESSIONS);
            let old = state.cache.get(&key).is_some_and(|entry| {
                !entry.stale && now.saturating_sub(entry.fetched_at_ms) > SESSIONS_STALE_MS
            });
            if old {
                state.invalidate(&key);
            }
            state.ensure_query(key.clone());
            let mut sessions: Vec<SessionRow> = state
                .cache
                .sessions(&key)
                .map(|list| {
                    list.iter()
                        .map(|session| {
                            session_row(session, state.w3.busy_sessions.contains_key(&session.id))
                        })
                        .collect()
                })
                .unwrap_or_default();
            sessions.sort_by(|a, b| {
                b.is_current
                    .cmp(&a.is_current)
                    .then(b.last_used_at_ms.cmp(&a.last_used_at_ms))
            });
            SessionsView {
                state: state.query_load_state(&key),
                sessions,
                revoking_others: state.w3.revoking_others > 0,
            }
        })
    }

    /// How this account can sign in, for Settings > Sessions. Changing it is the web page's job
    /// (`change_url`). `ViewKey::Sessions` says when to read again.
    pub fn sign_in_methods(&self) -> SignInMethodsView {
        self.write(|state, now| {
            let Some(server) = state.auth.server_info.clone() else {
                return SignInMethodsView::default();
            };
            if server.provider.is_none() {
                return SignInMethodsView::default();
            }
            let key = keys::op(keys::SIGN_IN_METHODS);
            let old = state.cache.get(&key).is_some_and(|entry| {
                !entry.stale && now.saturating_sub(entry.fetched_at_ms) > SESSIONS_STALE_MS
            });
            if old {
                state.invalidate(&key);
            }
            state.ensure_query(key.clone());
            let loading = SignInMethodsView {
                shown: true,
                state: state.query_load_state(&key),
                ..Default::default()
            };
            let Some(methods) = state.cache.sign_in_methods(&key) else {
                return loading;
            };
            let Some(provider) = methods.provider.as_ref() else {
                return SignInMethodsView::default();
            };
            let (linked, has_password, passwords) = (
                provider.linked,
                methods.has_password,
                methods.password_sign_in,
            );
            SignInMethodsView {
                password_line: wording::password_line(has_password, passwords).to_owned(),
                provider_line: if linked {
                    wording::connected_line(provider.label.as_deref())
                } else {
                    wording::NOT_CONNECTED.to_owned()
                },
                connected: linked,
                note: wording::sign_in_methods_note(linked, has_password, passwords)
                    .map(str::to_owned),
                // As the web offers its button: connecting and disconnecting ask for the
                // password, and disconnecting needs passwords on.
                change_url: (has_password && (!linked || passwords))
                    .then(|| web_url(&server.url, "/settings/sessions")),
                ..loading
            }
        })
    }

    /// Signs another device out. Its row shows `busy` until the server answers. This client's own
    /// session is refused: that's `sign_out`.
    pub async fn revoke_session(&self, session_id: String) -> Result<(), CoreError> {
        let (services, epoch) = self.begin("sessions")?;
        let number = self.write(|state, _| {
            let current = state
                .cache
                .sessions(&keys::op(keys::SESSIONS))
                .is_some_and(|list| {
                    list.iter()
                        .any(|session| session.id == session_id && session.is_current)
                });
            if current {
                return Err(CoreError::Failed {
                    message: "This is this device's own session: sign out instead.".into(),
                });
            }
            let number = state.next_change();
            state.w3.busy_sessions.insert(session_id.clone(), number);
            state.view_changed(ViewKey::Sessions);
            Ok(number)
        })?;
        let result = services
            .backend
            .auth_controller_revoke_session(session_id.clone())
            .await
            .map(|_| ())
            .map_err(|error| self.backend_failed(error));
        self.write(|state, _| {
            if state.session_epoch != epoch {
                return;
            }
            if state.w3.busy_sessions.get(&session_id) == Some(&number) {
                state.w3.busy_sessions.remove(&session_id);
            }
            if result.is_ok() {
                let key = keys::op(keys::SESSIONS);
                state.note_direct_update(&key);
                if let Some(list) = state.cache.sessions_mut(&key) {
                    list.retain(|session| session.id != session_id);
                }
            }
            state.sessions_touched();
        });
        self.same_session(epoch)?;
        result
    }

    /// Signs every other device out, never this one: the server keeps the session of the token
    /// that asks. Returns how many it ended.
    ///
    /// A refusal doesn't sign this client out, even a 401: the server answers 401 when it can't tell
    /// which session is asking, which says nothing about whether this one still stands.
    pub async fn revoke_other_sessions(&self) -> Result<u32, CoreError> {
        let (services, epoch) = self.begin("sessions")?;
        self.write(|state, _| {
            state.w3.revoking_others += 1;
            state.view_changed(ViewKey::Sessions);
        });
        let result = services
            .backend
            .auth_controller_revoke_all_other_sessions()
            .await;
        self.write(|state, _| {
            if state.session_epoch != epoch {
                return;
            }
            state.w3.revoking_others = state.w3.revoking_others.saturating_sub(1);
            if result.is_ok() {
                let key = keys::op(keys::SESSIONS);
                state.note_direct_update(&key);
                if let Some(list) = state.cache.sessions_mut(&key) {
                    list.retain(|session| session.is_current);
                }
            }
            state.sessions_touched();
        });
        self.same_session(epoch)?;
        match result {
            Ok(answer) => Ok(u32::try_from(answer.revoked_count.max(0)).unwrap_or(u32::MAX)),
            Err(error) => Err(crate::resync::failed(error)),
        }
    }

    /// What this user may do on the instance. An owner may do everything without their roles.
    pub fn instance_permissions(&self) -> InstancePermissionsView {
        self.write(|state, _| {
            let key = keys::op(keys::INSTANCE_ROLES);
            if state.is_instance_owner() {
                return InstancePermissionsView {
                    state: LoadState::Ready,
                    can_create_community: true,
                    can_create_invite: true,
                    can_delete_invite: true,
                    admin: state.instance_admin_caps(),
                };
            }
            state.ensure_query(key.clone());
            let has = |action: RbacAction| {
                state.cache.instance_roles(&key).is_some_and(|roles| {
                    roles
                        .roles
                        .iter()
                        .any(|role| role.actions.contains(&action))
                })
            };
            InstancePermissionsView {
                can_create_community: has(RbacAction::CreateCommunity),
                can_create_invite: has(RbacAction::CreateInstanceInvite),
                can_delete_invite: has(RbacAction::DeleteInstanceInvite),
                admin: state.instance_admin_caps(),
                state: state.query_load_state(&key),
            }
        })
    }

    /// The theme the server keeps for this account, or its defaults while it loads.
    /// `ViewKey::Appearance` says when to read again.
    pub fn appearance(&self) -> AppearanceView {
        self.write(|state, _| {
            let key = keys::op(keys::APPEARANCE);
            state.ensure_query(key.clone());
            AppearanceView {
                state: state.query_load_state(&key),
                appearance: state.effective_appearance(),
                save_failed: state.w3.failed_look.is_some(),
            }
        })
    }

    /// The Privacy section's switch: `loadRemoteContent` from the appearance settings it shares a
    /// query with. `ViewKey::Appearance` says when to read again.
    pub fn privacy(&self) -> PrivacyView {
        self.write(|state, _| {
            let key = keys::op(keys::APPEARANCE);
            state.ensure_query(key.clone());
            let load = state.query_load_state(&key);
            let appearance = state.effective_appearance();
            PrivacyView {
                // Off until the server has answered: nothing from another site loads meanwhile.
                load_remote_content: load == LoadState::Ready && appearance.load_remote_content,
                state: load,
                saving: state.w3.privacy_saving > 0,
                save_failed: state.w3.privacy_failed,
                held_off: state.w3.remote_off_held,
            }
        })
    }

    /// Sends the refused change again (`AppearanceView::save_failed`).
    pub async fn retry_appearance_save(&self) -> Result<(), CoreError> {
        match self.write(|state, _| state.w3.failed_look.take()) {
            Some((_, patch)) => self.update_appearance(patch).await,
            None => Ok(()),
        }
    }

    /// Changes the fields the patch sets. Shown at once; back if the server refuses, except a
    /// refused "off" for `load_remote_content`, which stays off for the session (`held_off`).
    pub async fn update_appearance(&self, patch: AppearancePatch) -> Result<(), CoreError> {
        let (services, epoch) = self.begin("appearance settings")?;
        let privacy = patch.load_remote_content;
        // The Privacy switch has its own line for a failed save.
        let look = privacy.is_none() && patch != AppearancePatch::default();
        let asked = patch.clone();
        let (change, body) = self.write(|state, _| {
            let patch = normalize(patch, &state.effective_appearance());
            let change = state.next_change();
            if privacy.is_some() {
                state.w3.privacy_saving += 1;
                state.w3.privacy_failed = false;
            }
            let body = update_body(&patch, state.effective_appearance().themes.is_some());
            if look {
                state.w3.failed_look = None;
            }
            state.w3.appearance_overlays.push((change, patch));
            state.view_changed(ViewKey::Appearance);
            (change, body)
        });
        let result = services
            .backend
            .appearance_settings_controller_update_settings(body)
            .await
            .map_err(|error| self.backend_failed(error));
        self.write(|state, now| {
            if state.session_epoch != epoch {
                return;
            }
            state
                .w3
                .appearance_overlays
                .retain(|(overlay, _)| *overlay != change);
            if look && result.is_err() && change > state.w3.appearance_applied {
                state.w3.failed_look = Some((change, asked));
            }
            if let Some(on) = privacy {
                state.w3.privacy_saving = state.w3.privacy_saving.saturating_sub(1);
                match &result {
                    Err(_) => {
                        state.w3.privacy_failed = true;
                        // Fail closed: a refused "off" keeps pictures from other sites off here.
                        if !on {
                            state.w3.remote_off_held = true;
                        }
                    }
                    Ok(_) => state.w3.remote_off_held = false,
                }
            }
            if let Ok(dto) = &result {
                let key = keys::op(keys::APPEARANCE);
                let cached = state.cache.appearance(&key).cloned();
                // `loadRemoteContent` comes only from an answer to a request that sent it: the
                // server may answer a theme change, processed before a privacy save it sent
                // after, with the old value, and that must never undo the user's newer choice.
                let mut answer = dto.clone();
                if privacy.is_none()
                    && let Some(cached) = &cached
                {
                    answer.load_remote_content = cached.load_remote_content;
                }
                if change > state.w3.appearance_applied {
                    state.w3.appearance_applied = change;
                    // A newer save that landed: an older failure is no longer news.
                    if state
                        .w3
                        .failed_look
                        .as_ref()
                        .is_some_and(|(failed, _)| *failed < change)
                    {
                        state.w3.failed_look = None;
                    }
                    state.note_direct_update(&key);
                    state
                        .cache
                        .set(key, CacheValue::Appearance(Box::new(answer)), now);
                } else if privacy.is_some()
                    && let Some(mut cached) = cached
                {
                    // An older privacy save answered after a newer theme change: its own field
                    // still lands.
                    cached.load_remote_content = answer.load_remote_content;
                    state.note_direct_update(&key);
                    state.cache.set(key, CacheValue::Appearance(cached), now);
                }
            }
            state.view_changed(ViewKey::Appearance);
        });
        self.same_session(epoch)?;
        result.map(|_| ())
    }
}
