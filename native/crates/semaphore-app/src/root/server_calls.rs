//! The part of calls that is one server's (#1575): its ring's timer, and the moderation a
//! participant menu asks of it (server mute, remove from call, timeout).

use super::calls::{MenuRoom, RETRY_EARLY};
use super::server_root::ServerRoot;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::model::{TimeoutRequest, UserView, VoiceRoom};
use semaphore_core::platform::CoreError;
use semaphore_ui::kit::ToastRequest;
use semaphore_ui::moderation::format::duration_label;
use semaphore_ui::voice::{
    ParticipantMenu, RemoveDialogClosed, RemoveFromCallDialog, RemoveRun, remove_error,
};
use std::rc::Rc;
use std::time::Duration;

/// The voice menu's Timeout toast (with Undo) and what follows it, under one id.
const VOICE_MODERATION_TOAST: &str = "voice-moderation";

/// `what`, and after it the line the user may see about `error`, if there is one.
fn after(what: String, error: &CoreError) -> String {
    match error.line_or("") {
        line if line.is_empty() => what,
        line => format!("{what}: {line}"),
    }
}

/// The open "Remove from call" confirm.
pub(super) struct Removal {
    identity: String,
    /// The room it was asked in.
    channel_id: String,
    pub(super) view: Entity<RemoveFromCallDialog>,
    _closed: Subscription,
}

/// One server's calls state: its ring's timer and the participant menu it moderates from.
/// Rebuilt empty on sign-out (`drop_server_calls`).
#[derive(Default)]
pub(super) struct ServerCalls {
    /// The ring's expiry this timer is for, and the timer.
    pub(super) ring_timer: Option<(u64, Task<()>)>,
    /// Accept was pressed and the join hasn't finished.
    pub(super) accepting: bool,
    pub(super) menu: Option<(Entity<ParticipantMenu>, Subscription)>,
    /// The room a channel-list menu is for; `None` for a call tile's.
    pub(super) menu_room: Option<MenuRoom>,
    /// The "Remove from call" confirm, on whom.
    pub(super) removal: Option<Removal>,
}

impl ServerRoot {
    /// Signed out: no ring timer, menu or confirm of this session stays.
    pub(super) fn drop_server_calls(&mut self) {
        self.calls = ServerCalls::default();
    }

    // ---- The ring. ----

    /// One timer for the ring's expiry, by core's clock. See the module docs.
    pub(super) fn arm_ring_timer(&mut self, cx: &mut Context<Self>) {
        let Some(core) = self.core() else {
            return;
        };
        let Some(call) = core.incoming_call() else {
            self.calls.ring_timer = None;
            self.calls.accepting = false;
            return;
        };
        if self
            .calls
            .ring_timer
            .as_ref()
            .is_some_and(|(at, _)| *at == call.expires_at_ms)
        {
            return;
        }
        let now = self.clock.now_ms();
        let delay = Duration::from_millis(call.expires_at_ms.saturating_sub(now));
        let expires = call.expires_at_ms;
        let task = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(delay).await;
            this.update(cx, |this, cx| this.ring_due(expires, cx)).ok();
        });
        self.calls.ring_timer = Some((expires, task));
    }

    fn ring_due(&mut self, expires: u64, cx: &mut Context<Self>) {
        let Some(core) = self.core() else {
            return;
        };
        core.expire_incoming_call();
        // Still ringing with this expiry: core's clock says it's early. Again shortly.
        if core
            .incoming_call()
            .is_some_and(|call| call.expires_at_ms == expires)
        {
            let task = cx.spawn(async move |this, cx| {
                cx.background_executor().timer(RETRY_EARLY).await;
                this.update(cx, |this, cx| this.ring_due(expires, cx)).ok();
            });
            self.calls.ring_timer = Some((expires, task));
        }
    }

    /// The menu's Server Mute or Unmute. The menu has closed, so a refusal is a toast.
    pub(super) fn voice_menu_server_mute(
        &mut self,
        identity: String,
        mute: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(core), Some(exec)) = (
            self.core(),
            self.services.as_ref().map(|services| services.exec.clone()),
        ) else {
            return;
        };
        let name = core
            .voice()
            .participants
            .iter()
            .find(|p| p.identity == identity)
            .map_or_else(
                || "them".to_owned(),
                |p| semaphore_ui::dms::names::user_name(&p.user),
            );
        let work = async move { core.server_mute(identity, mute).await };
        exec.run(window, cx, work, move |this, result, _, cx| {
            let Err(error) = result else {
                return;
            };
            log::warn!("server mute: {error}");
            let verb = if mute { "mute" } else { "unmute" };
            let message = match error {
                CoreError::Refused { message, .. } => message,
                _ => format!("Couldn't {verb} {name}"),
            };
            let request = ToastRequest::new(message)
                .id(VOICE_MODERATION_TOAST)
                .danger();
            this.toasts().show(request, cx);
        });
    }

    /// The menu's "Remove from call": the confirm comes up.
    pub(super) fn ask_remove_from_call(
        &mut self,
        identity: String,
        name: String,
        cx: &mut Context<Self>,
    ) {
        let (Some(core), Some(exec)) = (
            self.core(),
            self.services.as_ref().map(|services| services.exec.clone()),
        ) else {
            return;
        };
        let Some(VoiceRoom::Channel { channel_id, .. }) = core.voice().room else {
            return;
        };
        let (who, fallback) = (identity.clone(), remove_error(&name));
        let run: RemoveRun = Rc::new(move |_, cx| {
            let (core, who, fallback) = (core.clone(), who.clone(), fallback.clone());
            exec.task(cx, async move {
                core.remove_from_call(who)
                    .await
                    .map_err(|error| match error {
                        CoreError::Refused { message, .. } => message,
                        error => {
                            log::warn!("remove from call: {error}");
                            fallback
                        }
                    })
            })
        });
        let view = cx.new(|_| RemoveFromCallDialog::new(name, run));
        let closed = cx.subscribe(&view, |this, _, _: &RemoveDialogClosed, cx| {
            this.calls.removal = None;
            cx.notify();
        });
        self.calls.removal = Some(Removal {
            identity,
            channel_id,
            view,
            _closed: closed,
        });
        cx.notify();
    }

    /// The confirm goes once the call leaves the room it was asked in; unanswered, also once they
    /// left the call or you may no longer remove them. A refusal stays to be read.
    pub(super) fn check_removal(&mut self, cx: &mut Context<Self>) {
        let (Some(removal), Some(core)) = (&self.calls.removal, self.core()) else {
            return;
        };
        if removal.view.read(cx).working() {
            return;
        }
        let voice = core.voice();
        let same_room = matches!(&voice.room,
            Some(VoiceRoom::Channel { channel_id, .. }) if *channel_id == removal.channel_id);
        let allowed = same_room
            && (removal.view.read(cx).refused()
                || core
                    .voice_moderation_caps(removal.channel_id.clone())
                    .can_server_mute
                    && voice
                        .participants
                        .iter()
                        .any(|p| p.identity == removal.identity && p.may_moderate()));
        if !allowed {
            self.calls.removal = None;
            cx.notify();
        }
    }

    /// The menu's Timeout: applied at once, then a toast whose Undo lifts it again.
    pub(super) fn voice_menu_timeout(
        &mut self,
        community_id: String,
        user: UserView,
        seconds: u32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(core), Some(exec)) = (
            self.core(),
            self.services.as_ref().map(|services| services.exec.clone()),
        ) else {
            return;
        };
        let request = TimeoutRequest {
            seconds,
            reason: None,
        };
        let (c, id) = (community_id.clone(), user.id.clone());
        let work = async move { core.timeout_member(c, id, request).await };
        exec.run(window, cx, work, move |this, result, _, cx| {
            let name = semaphore_ui::dms::names::user_name(&user);
            match result {
                Ok(()) => {
                    let message = format!("Timed out {name} for {}", duration_label(seconds));
                    let this_handle = cx.entity().downgrade();
                    let (c, user) = (community_id.clone(), user.clone());
                    let request = ToastRequest::new(message)
                        .id(VOICE_MODERATION_TOAST)
                        .action("Undo", move |window, cx| {
                            let (c, user) = (c.clone(), user.clone());
                            let _ = this_handle.update(cx, |this, cx| {
                                this.voice_menu_lift_timeout(c, user, window, cx)
                            });
                        });
                    this.toasts().show(request, cx);
                }
                Err(error) => {
                    log::warn!("timing out from the call: {error}");
                    let request =
                        ToastRequest::new(after(format!("Couldn't time out {name}"), &error))
                            .id(VOICE_MODERATION_TOAST)
                            .danger();
                    this.toasts().show(request, cx);
                }
            }
        });
    }

    /// Lifts a timeout: the menu's Remove Timeout and the Timeout toast's Undo.
    pub(super) fn voice_menu_lift_timeout(
        &mut self,
        community_id: String,
        user: UserView,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(core), Some(exec)) = (
            self.core(),
            self.services.as_ref().map(|services| services.exec.clone()),
        ) else {
            return;
        };
        let id = user.id.clone();
        let work = async move { core.remove_timeout(community_id, id, None).await };
        exec.run(window, cx, work, move |this, result, _, cx| {
            let name = semaphore_ui::dms::names::user_name(&user);
            let request = match result {
                Ok(()) => {
                    ToastRequest::new(format!("Lifted {name}'s timeout")).id(VOICE_MODERATION_TOAST)
                }
                Err(error) => {
                    log::warn!("lifting a timeout from the call: {error}");
                    ToastRequest::new(after(format!("Couldn't lift {name}'s timeout"), &error))
                        .id(VOICE_MODERATION_TOAST)
                        .danger()
                }
            };
            this.toasts().show(request, cx);
        });
    }
}
