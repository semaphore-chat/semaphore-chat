//! The capture dialog over a recording on this computer (a fake engine's), in the app: what ends
//! it, and what a sign-out calls off.

use super::super::reopen_tests::{App, app_over};
use crate::conversation::reopen_tests::common::{CHANNEL, Rig};
use crate::conversation::reopen_tests::fake_server_on;
use crate::local_replays::LocalReplays;
use crate::local_replays::fake::{Fake, Folder, until};
use core::prelude::v1::test;
use gpui_kit::*;
use semaphore_core::model::{
    LocalShare, ParticipantView, ReplayMinutes, UserView, VoiceStatus, VoiceView,
};
use semaphore_ui::replay::model::BufferStatus;
use semaphore_ui::replay::{CaptureEvent, CaptureReplayDialog};
use std::sync::Arc;
use std::sync::atomic::Ordering;

struct Local {
    app: App,
    fake: Arc<Fake>,
    replays: Arc<LocalReplays>,
    cache: Folder,
    call: u64,
}

/// In a channel call of a community where my roles hold `actions`, sharing, with a recording of
/// three seconds.
fn sharing(cx: &mut TestAppContext, actions: &[&'static str]) -> Local {
    let rig = fake_server_on(Rig::with_media(), 10, 9, 0);
    rig.backend
        .channels
        .lock()
        .unwrap()
        .push(serde_json::json!({
            "id": CHANNEL, "name": "general", "communityId": "comm", "type": "VOICE",
            "position": 2, "slowmodeSeconds": 0, "preset": "PUBLIC", "isPrivate": false,
            "createdAt": "2026-09-22T18:00:00.000Z",
        }));
    *rig.backend.actions.role_actions.lock().unwrap() = actions.to_vec();
    rig.backend.w5b.answer(
        "my_roles comm",
        serde_json::json!({
            "userId": "me", "resourceId": "comm", "resourceType": "COMMUNITY",
            "roles": [{
                "id": "member", "name": "Member", "position": 100, "isDefault": true,
                "hoist": false, "createdAt": "2026-09-22T18:00:00Z", "actions": actions,
            }],
        }),
    );
    let fake = Fake::new();
    let cache = Folder::new();
    let (engine, folder) = (fake.clone(), cache.0.clone());
    let mut made = None;
    let mut app = app_over(
        cx,
        900.,
        rig,
        Some("https://a.example"),
        |_| {},
        |services| {
            let replays = LocalReplays::new(
                engine,
                &folder,
                services.exec.handle().clone(),
                Arc::default(),
            );
            replays.start(Arc::downgrade(&services.core));
            services.local_replays = Some(replays.clone());
            made = Some(replays);
        },
    );
    let replays = made.expect("made");
    app.core.core.channels("comm".into());
    app.pump(cx);
    app.runtime
        .block_on(app.core.core.join_voice(CHANNEL.into()))
        .expect("joined");
    let call = *app.core.media.last_call.lock().unwrap();
    let mut local = Local {
        app,
        fake,
        replays,
        cache,
        call,
    };
    local
        .app
        .runtime
        .block_on(local.app.core.core.start_screen_share(Default::default()))
        .expect("sharing");
    local.media(cx, LocalShare::On);
    local.fake.share(3);
    local.settle(cx);
    local
}

impl Local {
    fn media(&mut self, cx: &mut TestAppContext, screen: LocalShare) {
        let mut view = VoiceView {
            status: VoiceStatus::Connected,
            participants: vec![ParticipantView {
                identity: "u-zed".into(),
                user: UserView {
                    id: "u-zed".into(),
                    username: "zed".into(),
                    display_name: None,
                    avatar_file_id: None,
                },
                ..Default::default()
            }],
            ..Default::default()
        };
        view.local.screen = screen;
        self.app.core.core.ingest_media(self.call, view);
        self.app.pump(cx);
    }

    /// Lets the recording's task look, and the app follow.
    fn settle(&mut self, cx: &mut TestAppContext) {
        for _ in 0..3 {
            self.replays.wake();
            self.app.pump(cx);
        }
    }

    fn wait(&mut self, cx: &mut TestAppContext, what: &str, done: impl Fn(&Fake) -> bool) {
        let fake = self.fake.clone();
        until(what, || {
            self.settle(cx);
            done(&fake)
        });
    }

    fn open(&mut self, cx: &mut TestAppContext) {
        cx.update_window(self.app.app.window, |_, window, cx| {
            self.app
                .app
                .root
                .update(cx, |root, cx| root.open_capture(window, cx));
        })
        .expect("window");
        self.settle(cx);
    }

    fn dialog(&self, cx: &mut TestAppContext) -> Option<Entity<CaptureReplayDialog>> {
        self.app.app.root.read_with(cx, |root, cx| {
            let server = root.server_root.read(cx);
            server
                .replay
                .capture
                .as_ref()
                .map(|capture| capture.dialog.clone())
        })
    }

    fn status(&self, cx: &mut TestAppContext) -> BufferStatus {
        let dialog = self.dialog(cx).expect("the dialog");
        cx.read(|cx| dialog.read(cx).status(cx))
    }

    /// "Capture" with the last minute: the save window is asked for.
    fn capture(&mut self, cx: &mut TestAppContext) {
        let dialog = self.dialog(cx).expect("the dialog");
        cx.update(|cx| {
            dialog.update(cx, |_, cx| {
                cx.emit(CaptureEvent::DownloadOnly {
                    minutes: ReplayMinutes::One,
                    trim: None,
                    snapshot_id: None,
                })
            })
        });
        self.app.pump(cx);
    }

    fn sign_out(&mut self, cx: &mut TestAppContext) {
        self.app
            .runtime
            .block_on(self.app.core.core.sign_out())
            .expect("signed out");
        self.settle(cx);
    }
}

#[gpui_kit::test]
fn the_dialog_keeps_its_recording_when_the_share_ends_and_another_starts(cx: &mut TestAppContext) {
    let mut local = sharing(cx, &["CAPTURE_REPLAY"]);
    local.open(cx);
    assert_eq!(
        local.status(cx),
        BufferStatus::Recording { seconds: Some(3) }
    );

    local.fake.end_share();
    local.media(cx, LocalShare::Off);
    local.settle(cx);
    assert_eq!(local.status(cx), BufferStatus::Stopped { seconds: 3 });

    local.media(cx, LocalShare::On);
    local.fake.share(8);
    local.settle(cx);
    assert_eq!(local.status(cx), BufferStatus::Stopped { seconds: 3 });
}

#[gpui_kit::test]
fn leaving_the_call_closes_the_dialog(cx: &mut TestAppContext) {
    let mut local = sharing(cx, &["CAPTURE_REPLAY"]);
    local.open(cx);
    assert!(local.dialog(cx).is_some());
    local
        .app
        .runtime
        .block_on(local.app.core.core.leave_voice())
        .expect("left");
    local.settle(cx);
    assert!(local.dialog(cx).is_none());
}

#[gpui_kit::test]
fn a_member_without_the_right_records_nothing(cx: &mut TestAppContext) {
    let mut local = sharing(cx, &["READ_MEMBER"]);
    local.wait(cx, "the recording to be switched off", |fake| {
        !fake.recording_on()
    });
}

#[gpui_kit::test]
fn a_member_with_the_right_is_recorded(cx: &mut TestAppContext) {
    let mut local = sharing(cx, &["CAPTURE_REPLAY"]);
    local.settle(cx);
    assert!(local.fake.recording_on());
}

#[gpui_kit::test]
fn a_save_window_answered_after_sign_out_writes_nothing(cx: &mut TestAppContext) {
    let mut local = sharing(cx, &["CAPTURE_REPLAY"]);
    local.open(cx);
    local.capture(cx);
    assert!(cx.did_prompt_for_new_path(), "the save window");
    local.sign_out(cx);
    let path = local.cache.0.join("after.mp4");
    let chosen = path.clone();
    cx.simulate_new_path_selection(move |_| Some(chosen));
    // Long enough for a save to have run.
    for _ in 0..40 {
        local.settle(cx);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(local.fake.writes.load(Ordering::SeqCst), 0);
    assert!(!path.exists());
}

#[gpui_kit::test]
fn a_sign_out_calls_off_a_save_being_written(cx: &mut TestAppContext) {
    let mut local = sharing(cx, &["CAPTURE_REPLAY"]);
    local.open(cx);
    local.fake.slow_writer.store(true, Ordering::SeqCst);
    local.capture(cx);
    let path = local.cache.0.join("during.mp4");
    let chosen = path.clone();
    cx.simulate_new_path_selection(move |_| Some(chosen));
    local.wait(cx, "the writer", |fake| {
        fake.writes.load(Ordering::SeqCst) == 1
    });
    local.sign_out(cx);
    local.wait(cx, "the writer to stop", |fake| {
        fake.called_off.load(Ordering::SeqCst) == 1
    });
    assert!(!path.exists());
}

#[gpui_kit::test]
fn quitting_closes_the_recorder(cx: &mut TestAppContext) {
    let local = sharing(cx, &["CAPTURE_REPLAY"]);
    assert!(local.fake.recording_on());
    let services = local
        .app
        .app
        .root
        .read_with(cx, |root, cx| root.server_root.read(cx).services.clone());
    services.expect("services").shutdown();
    assert!(!local.fake.recording_on());
}
