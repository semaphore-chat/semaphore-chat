//! WM: third-party pictures in the app: the "Load images from other sites" switch reaching core,
//! the settings store, the file store's third-party entry point (`files::third_party`) and the
//! conversation pane; the GIF picker's core events and its overlay. (The conversation pane's half
//! is `conversation/media.rs`; GIF and link-preview fetching and the frame budget are `files.rs`.)
//!
//! Hub file from the UI freeze: `root.rs` calls the functions below once each (core events,
//! navigation, the route's content, overlays), and nothing else in the app does.

use super::AppRoot;
use gpui_kit::*;
use semaphore_core::CoreEvent;
use semaphore_core::model::{AppearancePatch, LoadState, SessionState, ViewKey};
// The rules for pictures from other sites are core's, shared with the mobile hosts.
pub(crate) use semaphore_core::model::{PendingOff, pending_off_step, remote_content_allowed};
use semaphore_ui::nav::Route;

/// WM's state for one server. Gone with the session.
#[derive(Default)]
pub struct MediaArea {
    /// Whether the server offers GIFs, from WM's own read of its public settings: a restored
    /// session never probes the server, so nothing else tells core or the app.
    pub(super) gif_search: Option<bool>,
    /// That read is on its way.
    pub(super) probing: bool,
    /// A refused "off" kept on the device was saved again this session (`media_settle_pending_off`).
    pub(super) pending_off_resent: bool,
}

/// Whether the GIF button shows: what the sign-in probe learnt, else WM's own read. `None`: not
/// known yet (no button).
pub(crate) fn gif_search(signed_in_probe: Option<bool>, own_read: Option<bool>) -> Option<bool> {
    signed_in_probe.or(own_read)
}

impl AppRoot {
    /// The one third-party media switch ("Load pictures and previews from other sites") in
    /// effect (`remote_content_allowed`): the preview fetcher, core (whose views say whether GIFs
    /// may load) and the conversation pane's lists all follow it.
    ///
    /// Turning it off also drops every picture from another site already kept, so nothing is
    /// served again without a new fetch (`files::set_third_party`). It stores nothing:
    /// `media_set_third_party` saves a move, and `refresh_appearance` applies every answer.
    pub(super) fn media_apply_third_party(&mut self, on: bool, cx: &mut Context<Self>) {
        if let Some(media) = self.media(cx) {
            media.set_third_party(on);
        }
        if let Some(core) = self.core(cx) {
            core.set_third_party_media(on);
        }
        if let Some(pane) = self.pane(cx) {
            pane.update(cx, |pane, cx| pane.media_third_party(on, cx));
        }
        cx.refresh_windows();
    }

    /// The switch moved (the Privacy section, or a GIF picker's "Allow").
    ///
    /// Core shows the move at once and saves it, and `ViewChanged { Appearance }` brings each step
    /// to `refresh_appearance`. A refused "on" goes back to off; a refused "off" stays off for the
    /// session (fail closed).
    pub(super) fn media_set_third_party(&mut self, on: bool, cx: &mut Context<Self>) {
        let Some(core) = self.core(cx) else {
            return;
        };
        if core.appearance().state != LoadState::Ready {
            log::info!("the remote-content switch moved before the settings were read");
            return;
        }
        // A refused "off" must outlive this session: kept on the device until a save succeeds or
        // the user turns pictures back on.
        if let Some(key) = self.media_account_key(cx) {
            self.update_settings(cx, |settings| {
                if on {
                    settings.remote_off_pending.remove(&key);
                } else {
                    settings.remote_off_pending.insert(key);
                }
            });
        }
        self.media_save_remote_content(on, cx);
    }

    /// `"<server URL> <user id>"` for the signed-in account: the key of a refused "off" kept on
    /// the device.
    pub(super) fn media_account_key(&self, cx: &App) -> Option<String> {
        let core = self.core(cx)?;
        let SessionState::SignedIn { me } = core.session() else {
            return None;
        };
        let url = self.services(cx)?.backend.server_url()?;
        Some(semaphore_core::servers::account_key(&url, &me.id))
    }

    /// Whether a refused "off" for the signed-in account waits on the device.
    pub(super) fn media_pending_off(&self, cx: &App) -> bool {
        self.media_account_key(cx)
            .is_some_and(|key| self.settings.get().remote_off_pending.contains(&key))
    }

    /// Saves the switch through core; a saved "off" clears the account's pending one.
    fn media_save_remote_content(&mut self, on: bool, cx: &mut Context<Self>) {
        let (Some(core), Some(services), Some(key)) =
            (self.core(cx), self.services(cx), self.media_account_key(cx))
        else {
            return;
        };
        let save = services.exec.handle().spawn(async move {
            core.update_appearance(AppearancePatch {
                load_remote_content: Some(on),
                ..AppearancePatch::default()
            })
            .await
        });
        let server = self.server_id(cx);
        cx.spawn(async move |root, cx| {
            let answer = save.await;
            root.update(cx, |root, cx| {
                root.with_server(&server, cx, |root, cx| match answer {
                    Ok(Ok(())) => {
                        if !on {
                            root.update_settings(cx, |settings| {
                                settings.remote_off_pending.remove(&key);
                            });
                        }
                        root.refresh_appearance(cx);
                    }
                    Ok(Err(error)) => {
                        log::warn!("saving the remote-content setting failed: {error}")
                    }
                    Err(error) => log::warn!("saving the remote-content setting failed: {error}"),
                })
            })
            .ok();
        })
        .detach();
    }

    /// A refused "off" kept on the device, once the settings are read: saved again once a
    /// session, or dropped when the server already says off.
    pub(super) fn media_settle_pending_off(&mut self, cx: &mut Context<Self>) {
        let (Some(core), Some(key)) = (self.core(cx), self.media_account_key(cx)) else {
            return;
        };
        if !self.settings.get().remote_off_pending.contains(&key) {
            return;
        }
        match pending_off_step(
            &core.privacy(),
            self.server_root.read(cx).media_area.pending_off_resent,
        ) {
            PendingOff::Wait => {}
            PendingOff::Done => self.update_settings(cx, |settings| {
                settings.remote_off_pending.remove(&key);
            }),
            PendingOff::Resend => {
                self.server_root
                    .update(cx, |server, _| server.media_area.pending_off_resent = true);
                log::info!("saving a refused remote-content \"off\" again");
                self.media_save_remote_content(false, cx);
            }
        }
    }

    /// GIF results reach the conversation pane; the session decides whether the server's GIF
    /// service is known, and the pane's composers show the GIF button when it is on.
    pub(super) fn media_on_core(&mut self, event: &CoreEvent, cx: &mut Context<Self>) {
        let CoreEvent::ViewChanged { view } = event else {
            return;
        };
        if matches!(view, ViewKey::Session) {
            self.media_session_changed(cx);
        }
        if let ViewKey::Gifs { .. } | ViewKey::Appearance = view
            && let Some(pane) = self.pane(cx)
        {
            pane.update(cx, |pane, cx| pane.media_on_core(view, cx));
        }
        self.media_tell_pane(cx);
    }

    /// Signed in with nothing known about the GIF service: read the server's public settings once
    /// (`Core::probe_server`, which also tells core). Signed out: forget it.
    fn media_session_changed(&mut self, cx: &mut Context<Self>) {
        let Some(core) = self.core(cx) else {
            return;
        };
        if !matches!(core.session(), SessionState::SignedIn { .. }) {
            self.server_root
                .update(cx, |server, _| server.media_area = MediaArea::default());
            return;
        }
        let known = self.server_info.as_ref().map(|info| info.gif_search);
        let area = &self.server_root.read(cx).media_area;
        if gif_search(known, area.gif_search).is_some() || area.probing {
            return;
        }
        let Some(services) = self.services(cx) else {
            return;
        };
        let Some(url) = services.backend.server_url() else {
            return;
        };
        self.server_root
            .update(cx, |server, _| server.media_area.probing = true);
        let probe = services
            .exec
            .handle()
            .spawn(async move { core.probe_server(url).await });
        let server = self.server_id(cx);
        cx.spawn(async move |root, cx| {
            let answer = probe.await;
            root.update(cx, |root, cx| {
                root.with_server(&server, cx, |root, cx| {
                    root.server_root
                        .update(cx, |server, _| server.media_area.probing = false);
                    match answer {
                        Ok(Ok(info)) => root.server_root.update(cx, |server, _| {
                            server.media_area.gif_search = Some(info.gif_search)
                        }),
                        Ok(Err(error)) => log::info!("reading the server's GIF service: {error}"),
                        Err(error) => log::info!("reading the server's GIF service: {error}"),
                    }
                    root.media_tell_pane(cx);
                })
            })
            .ok();
        })
        .detach();
    }

    /// The pane's composers follow what is known about the GIF service.
    fn media_tell_pane(&mut self, cx: &mut Context<Self>) {
        let known = self.server_info.as_ref().map(|info| info.gif_search);
        let own = self.server_root.read(cx).media_area.gif_search;
        let enabled = gif_search(known, own).unwrap_or(false);
        let Some(pane) = self.pane(cx) else {
            return;
        };
        if pane.read(cx).gifs_enabled == enabled {
            return;
        }
        pane.update(cx, |pane, cx| pane.media_set_gifs_enabled(enabled, cx));
    }

    pub(super) fn media_navigated(
        &mut self,
        _route: &Route,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) {
    }

    /// The GIF picker, when a composer opened it.
    pub(super) fn media_overlays(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        self.pane(cx)
            .clone()
            .and_then(|pane| pane.update(cx, |pane, cx| pane.media_gif_overlay(cx)))
            .into_iter()
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::rust_2024::test;

    #[test]
    fn the_sign_in_probe_wins_then_wm_s_own_read() {
        assert_eq!(gif_search(None, None), None);
        assert_eq!(gif_search(Some(true), None), Some(true));
        assert_eq!(gif_search(None, Some(true)), Some(true));
        assert_eq!(gif_search(Some(false), Some(true)), Some(false));
        assert_eq!(gif_search(Some(true), Some(false)), Some(true));
    }
}
