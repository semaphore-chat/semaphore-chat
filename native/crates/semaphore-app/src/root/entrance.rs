//! The "Entrance sound" dialog (the community menu, and the foot of the call's soundboard), on the
//! server the community belongs to: what it shows comes from `Core::entrance_sound`, a pick goes
//! to `Core::set_entrance_sound`, and Play previews the file on this device only, cut after
//! [`entrance::ENTRANCE_MAX_MS`]. The preview needs no call and leaves a running one alone.
//! It ends when the player says it has been heard (no clock here: the output opens when it
//! opens), or as soon as the dialog no longer offers what is playing.
//!
//! The dialog and its preview go on Close, when the user moves to another community or another
//! server, when the community is lost, and at sign-out.

use super::AppRoot;
use super::community::decode_preview;
use super::server_root::{ServerEvent, ServerRoot};
use gpui_kit::*;
use semaphore_core::model::{ViewKey, VoiceRoom};
use semaphore_core::{CoreEvent, entrance};
use semaphore_ui::shell::lounge::{EntranceDialogEvent, EntranceSoundDialog};
use tokio::sync::oneshot;

/// The open dialog.
pub(crate) struct EntranceOpen {
    community_id: String,
    view: Entity<EntranceSoundDialog>,
    _events: Subscription,
    /// The file being previewed, or on its way.
    previewing: Option<String>,
    /// Ends the preview's Stop when the sound does.
    ending: Option<Task<()>>,
}

/// The start of `samples` that an entrance lasts.
fn cut(rate: u32, mut samples: Vec<i16>) -> Vec<i16> {
    let most = u64::from(rate) * entrance::ENTRANCE_MAX_MS / 1_000;
    samples.truncate(usize::try_from(most).unwrap_or(usize::MAX));
    samples
}

impl ServerRoot {
    /// The dialog, for the rig and the overlays.
    pub(super) fn entrance_dialog(&self) -> Option<&Entity<EntranceSoundDialog>> {
        self.entrance.as_ref().map(|open| &open.view)
    }

    pub(super) fn entrance_overlays(&self) -> Option<AnyElement> {
        self.entrance_dialog()
            .map(|view| view.clone().into_any_element())
    }

    pub(super) fn open_entrance_sound(
        &mut self,
        community_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(core) = self.core() else {
            return;
        };
        self.close_entrance_sound(cx);
        core.clear_entrance_error(community_id.clone());
        let now = core.entrance_sound(community_id.clone());
        let view = cx.new(|cx| EntranceSoundDialog::new(now, window, cx));
        let events = cx.subscribe_in(&view, window, Self::on_entrance_dialog);
        self.entrance = Some(EntranceOpen {
            community_id,
            view,
            _events: events,
            previewing: None,
            ending: None,
        });
        cx.notify();
    }

    pub(super) fn close_entrance_sound(&mut self, cx: &mut Context<Self>) {
        if self.entrance.take().is_some() {
            self.stop_sound_preview(cx);
            cx.notify();
        }
    }

    /// The user is now in `community_id` (`None`: outside any): another community's dialog goes.
    pub(super) fn entrance_follows(&mut self, community_id: Option<&str>, cx: &mut Context<Self>) {
        if self
            .entrance
            .as_ref()
            .is_some_and(|open| community_id != Some(open.community_id.as_str()))
        {
            self.close_entrance_sound(cx);
        }
    }

    pub(super) fn entrance_on_core(&mut self, event: &CoreEvent, cx: &mut Context<Self>) {
        let Some(open) = &self.entrance else {
            return;
        };
        match event {
            CoreEvent::CommunityRemoved { community_id, .. }
                if *community_id == open.community_id =>
            {
                self.close_entrance_sound(cx);
            }
            CoreEvent::ViewChanged {
                view: ViewKey::EntranceSound { community_id },
            } if *community_id == open.community_id => self.feed_entrance(cx),
            // The note carries the community's name.
            CoreEvent::ViewChanged {
                view: ViewKey::Communities,
            } => self.feed_entrance(cx),
            _ => {}
        }
    }

    /// Reads core again, after the event being handled: the select needs a window.
    fn feed_entrance(&self, cx: &mut Context<Self>) {
        let (window, root) = (self.window, cx.entity().downgrade());
        cx.defer(move |cx| {
            window
                .update(cx, |_, window, cx| {
                    root.update(cx, |root, cx| {
                        let (Some(core), Some(open)) = (root.core(), &root.entrance) else {
                            return;
                        };
                        let now = core.entrance_sound(open.community_id.clone());
                        let view = open.view.clone();
                        view.update(cx, |view, cx| view.set_view(now, window, cx));
                        // What plays is no longer what the dialog offers: however that came.
                        let offered = view.read(cx).playable_file();
                        let stale = root.entrance.as_ref().is_some_and(|open| {
                            open.previewing.is_some() && open.previewing != offered
                        });
                        if stale {
                            root.stop_sound_preview(cx);
                        }
                    })
                    .ok();
                })
                .ok();
        });
    }

    fn on_entrance_dialog(
        &mut self,
        _: &Entity<EntranceSoundDialog>,
        event: &EntranceDialogEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event.clone() {
            EntranceDialogEvent::Pick(sound_id) => {
                self.stop_sound_preview(cx);
                let (Some(core), Some(services), Some(open)) =
                    (self.core(), self.services.clone(), &self.entrance)
                else {
                    return;
                };
                let community_id = open.community_id.clone();
                services.exec.fire(async move {
                    // A refusal shows in the dialog (`EntranceSoundView::error`).
                    if let Err(error) = core.set_entrance_sound(community_id, sound_id).await {
                        log::warn!("saving an entrance sound: {error}");
                    }
                });
            }
            EntranceDialogEvent::Play(file_id) => self.preview_entrance(file_id, window, cx),
            EntranceDialogEvent::Stop => self.stop_sound_preview(cx),
            EntranceDialogEvent::Retry => {
                if let Some(core) = self.core() {
                    core.retry_failed();
                }
            }
            EntranceDialogEvent::Close => self.close_entrance_sound(cx),
        }
    }

    /// The dialog's side of a preview's end: its button reads Play again. It stops no sound
    /// (`stop_sound_preview` does, and calls this).
    pub(super) fn entrance_preview_over(&mut self, cx: &mut Context<Self>) {
        if let Some(open) = &mut self.entrance {
            open.previewing = None;
            open.ending = None;
            open.view.update(cx, |view, cx| view.set_playing(false, cx));
        }
    }

    /// The app has started the preview: `ended` resolves when it can't be heard any more.
    pub(super) fn entrance_preview_ends(
        &mut self,
        ended: Option<oneshot::Receiver<()>>,
        cx: &mut Context<Self>,
    ) {
        let Some(open) = &mut self.entrance else {
            return;
        };
        open.ending = Some(cx.spawn(async move |root, cx| {
            if let Some(ended) = ended {
                // Only ever an error: the player drops its end.
                ended.await.ok();
            }
            root.update(cx, |root, cx| root.entrance_preview_over(cx))
                .ok();
        }));
    }

    /// Fetches and decodes the file, then has the app play it.
    fn preview_entrance(&mut self, file_id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.stop_sound_preview(cx);
        let (Some(core), Some(services), Some(open)) =
            (self.core(), self.services.clone(), &mut self.entrance)
        else {
            return;
        };
        open.previewing = Some(file_id.clone());
        let dialog = open.view.clone();
        dialog.update(cx, |view, cx| view.set_playing(true, cx));
        let number = self.community.preview;
        services.exec.run(
            window,
            cx,
            async move {
                let bytes = core
                    .file(file_id, false)
                    .await
                    .map_err(|error| error.to_string())?;
                tokio::task::spawn_blocking(move || decode_preview(&bytes))
                    .await
                    .map_err(|error| format!("decoding stopped: {error}"))?
            },
            move |root, decoded, _, cx| {
                let current =
                    root.community.preview == number && root.entrance_dialog() == Some(&dialog);
                if !current {
                    return;
                }
                let (rate, samples) = match decoded {
                    Ok(decoded) => decoded,
                    Err(error) => {
                        log::info!("previewing an entrance sound: {error}");
                        root.stop_sound_preview(cx);
                        return;
                    }
                };
                let samples = cut(rate, samples);
                cx.emit(ServerEvent::EntrancePreviewReady { rate, samples });
            },
        );
    }
}

impl AppRoot {
    /// The soundboard's "Entrance sound": the dialog of the call's community, whose soundboard is
    /// the on-screen server's.
    pub(super) fn open_call_entrance_sound(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(VoiceRoom::Channel {
            community_id: Some(community_id),
            ..
        }) = self.core(cx).and_then(|core| core.voice().room)
        else {
            return;
        };
        self.toggle_soundboard(false, cx);
        self.server_root.update(cx, |server, cx| {
            server.open_entrance_sound(community_id, window, cx)
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn a_preview_is_cut_where_an_entrance_ends() {
        assert_eq!(cut(48_000, vec![0; 48_000 * 10]).len(), 48_000 * 6);
        assert_eq!(cut(48_000, vec![0; 24_000]).len(), 24_000);
    }
}
