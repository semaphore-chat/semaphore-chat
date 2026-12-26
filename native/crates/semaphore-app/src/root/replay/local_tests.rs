//! The capture dialog over a recording on this computer (a fake engine's), in the app: what ends
//! it, and what a sign-out calls off.

use super::super::reopen_tests::{App, app_over};
use crate::conversation::reopen_tests::common::Rig;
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

/// The call's voice channel: an id as the server's are, which a saved clip is filed under.
const VOICE_CHANNEL: &str = "00000000-0000-4000-8000-0000000000c1";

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
            "id": VOICE_CHANNEL, "name": "general", "communityId": "comm", "type": "VOICE",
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
        .block_on(app.core.core.join_voice(VOICE_CHANNEL.into()))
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

// --- Sending a clip to the server ---

use semaphore_core::model::{CaptureRequest, ClipDestination};

impl Local {
    /// "Capture" with the last minute, to `destination`.
    fn send(&mut self, cx: &mut TestAppContext, destination: ClipDestination) {
        let dialog = self.dialog(cx).expect("the dialog");
        cx.update(|cx| {
            dialog.update(cx, |_, cx| {
                cx.emit(CaptureEvent::Capture(CaptureRequest {
                    minutes: ReplayMinutes::One,
                    trim: None,
                    destination,
                    snapshot_id: None,
                    name: Some("Ace".into()),
                }))
            })
        });
        self.app.pump(cx);
    }

    fn eventually(
        &mut self,
        cx: &mut TestAppContext,
        what: &str,
        done: impl Fn(&Self, &mut TestAppContext) -> bool,
    ) {
        for _ in 0..60 {
            self.settle(cx);
            if done(self, cx) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        panic!("never: {what}");
    }

    fn registers(&self) -> usize {
        self.app.core.backend.clip_registers.lock().unwrap().len()
    }

    fn uploads(&self) -> usize {
        self.app.core.backend.uploads.lock().unwrap().len()
    }

    fn has(&self, cx: &mut TestAppContext, id: &str) -> bool {
        let id = SharedString::from(id.to_owned());
        cx.update_window(self.app.app.window, |_, window, _| {
            gpui_kit::test::TestWindowExt::try_find(window, id).is_some()
        })
        .expect("window")
    }

    /// Clips left in this run's clips folder.
    fn clip_files(&self) -> usize {
        std::fs::read_dir(
            self.cache
                .0
                .join("replay-clips")
                .join(std::process::id().to_string()),
        )
        .map_or(0, |entries| {
            entries
                .flatten()
                .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "mp4"))
                .count()
        })
    }

    fn close_dialog(&mut self, cx: &mut TestAppContext) {
        let dialog = self.dialog(cx).expect("the dialog");
        cx.update(|cx| dialog.update(cx, |_, cx| cx.emit(CaptureEvent::Close)));
        self.settle(cx);
    }

    fn holds_quit(&mut self, cx: &mut TestAppContext) -> bool {
        let held = self.app.app.root.update(cx, |root, cx| {
            let held = root.hold_quit(crate::root::quit::QuitThen::Quit, cx);
            root.quit_question = None;
            held
        });
        self.settle(cx);
        held
    }

    fn rows(&self, cx: &mut TestAppContext) -> usize {
        self.app
            .app
            .root
            .read_with(cx, |root, cx| root.server_root.read(cx).clip_rows().len())
    }

    fn hold_upload(&self) -> tokio::sync::oneshot::Sender<()> {
        let (release, gate) = tokio::sync::oneshot::channel();
        *self.app.core.backend.upload_gate.lock().unwrap() = Some(gate);
        release
    }
}

#[gpui_kit::test]
fn a_capture_to_the_library_is_uploaded_registered_and_shown_saved(cx: &mut TestAppContext) {
    let mut local = sharing(cx, &["CAPTURE_REPLAY"]);
    local.open(cx);
    local.send(cx, ClipDestination::Library);
    local.eventually(cx, "the saved dialog", |local, cx| {
        local.has(cx, "capture-saved")
    });
    assert_eq!((local.uploads(), local.registers()), (1, 1));
    let body = local.app.core.backend.clip_registers.lock().unwrap()[0].clone();
    assert_eq!(
        body.channel_id.map(|id| id.to_string()).as_deref(),
        Some(VOICE_CHANNEL)
    );
    assert!(!body.has_voices);
    assert_eq!(local.clip_files(), 0);
}

#[gpui_kit::test]
fn whether_a_clip_has_voices_is_what_its_writer_says(cx: &mut TestAppContext) {
    let mut local = sharing(cx, &["CAPTURE_REPLAY"]);
    local.fake.voices_in_clip.store(true, Ordering::SeqCst);
    local.open(cx);
    local.send(cx, ClipDestination::Library);
    local.eventually(cx, "the register", |local, _| local.registers() == 1);
    assert!(local.app.core.backend.clip_registers.lock().unwrap()[0].has_voices);
}

#[gpui_kit::test]
fn a_message_that_did_not_go_is_said_on_the_saved_clip(cx: &mut TestAppContext) {
    let mut local = sharing(cx, &["CAPTURE_REPLAY"]);
    *local.app.core.backend.clip_not_posted.lock().unwrap() = Some("Slow mode is on.".into());
    local.open(cx);
    local.send(
        cx,
        ClipDestination::Channel {
            channel_id: uuid::Uuid::from_u128(7).to_string(),
        },
    );
    local.eventually(cx, "the note", |local, cx| {
        local.has(cx, "capture-not-posted")
    });
}

#[gpui_kit::test]
fn closing_the_dialog_and_leaving_the_call_keep_the_upload_and_quitting_asks(
    cx: &mut TestAppContext,
) {
    let mut local = sharing(cx, &["CAPTURE_REPLAY"]);
    local.open(cx);
    let release = local.hold_upload();
    local.send(cx, ClipDestination::Library);
    local.eventually(cx, "the upload", |local, _| local.uploads() == 1);
    assert_eq!(local.rows(cx), 0, "the dialog shows it");
    assert!(local.holds_quit(cx));
    local.close_dialog(cx);
    assert_eq!(local.rows(cx), 1, "a transfer row, with Cancel");
    local
        .app
        .runtime
        .block_on(local.app.core.core.leave_voice())
        .expect("left");
    local.fake.end_share();
    local.settle(cx);
    assert!(local.holds_quit(cx));
    release.send(()).unwrap();
    local.eventually(cx, "the register", |local, _| local.registers() == 1);
    local.eventually(cx, "the row gone", |local, cx| local.rows(cx) == 0);
    assert!(!local.holds_quit(cx));
    assert_eq!(local.clip_files(), 0);
}

#[gpui_kit::test]
fn a_clip_over_the_servers_limit_is_not_uploaded_and_download_is_offered(cx: &mut TestAppContext) {
    let mut local = sharing(cx, &["CAPTURE_REPLAY"]);
    local.app.core.backend.w3.answer(
        "public_settings",
        serde_json::json!({
            "name": "n", "maxFileSizeBytes": 1, "appBrowserLogin": false, "apiLevel": 2,
            "attachmentTypeCaps": { "imageBytes": 1, "videoBytes": 1, "audioBytes": 1,
                "documentBytes": 1 },
            "maxMessageLength": 4000, "passwordResetEnabled": false,
            "registrationMode": "OPEN", "desktopBrowserLogin": true, "gifSearchEnabled": false,
        }),
    );
    local
        .app
        .runtime
        .block_on(local.app.core.core.probe_server("https://a.example".into()))
        .expect("probed");
    local.open(cx);
    local.send(cx, ClipDestination::Library);
    local.eventually(cx, "the offer", |local, cx| {
        local.has(cx, "capture-download-instead")
    });
    assert_eq!(local.uploads(), 0);
    assert_eq!(local.clip_files(), 0);
}

#[gpui_kit::test]
fn a_stopped_upload_with_no_dialog_is_taken_up_by_the_next_one(cx: &mut TestAppContext) {
    let mut local = sharing(cx, &["CAPTURE_REPLAY"]);
    *local.app.core.backend.upload_error.lock().unwrap() =
        Some(semaphore_core::backend::BackendError {
            status: 500,
            code: semaphore_wire::enums::ErrorCode::Unknown("INTERNAL".into()),
            message: "broke".into(),
            retryable: true,
            retry_after_ms: None,
        });
    let release = local.hold_upload();
    local.open(cx);
    local.send(cx, ClipDestination::Library);
    local.eventually(cx, "the upload", |local, _| local.uploads() == 1);
    local.close_dialog(cx);
    release.send(()).unwrap();
    local.eventually(cx, "the failure", |local, _| {
        local
            .app
            .core
            .core
            .clip_uploads()
            .iter()
            .any(|clip| clip.failed.is_some())
    });
    assert!(!local.holds_quit(cx), "a stopped upload holds nothing up");
    local.open(cx);
    let dialog = local.dialog(cx).expect("the dialog");
    assert!(cx.read(|cx| {
        dialog
            .read(cx)
            .upload()
            .is_some_and(|clip| clip.failed.is_some())
    }));
    let id = cx.read(|cx| dialog.read(cx).upload().unwrap().id);
    cx.update(|cx| dialog.update(cx, |_, cx| cx.emit(CaptureEvent::RetryUpload(id))));
    local.eventually(cx, "the register", |local, _| local.registers() == 1);
}

#[gpui_kit::test]
fn a_sign_out_while_the_clip_is_made_sends_nothing(cx: &mut TestAppContext) {
    let mut local = sharing(cx, &["CAPTURE_REPLAY"]);
    local.open(cx);
    local.fake.slow_writer.store(true, Ordering::SeqCst);
    local.send(cx, ClipDestination::Library);
    local.wait(cx, "the writer", |fake| {
        fake.writes.load(Ordering::SeqCst) == 1
    });
    local.sign_out(cx);
    local.wait(cx, "the writer to stop", |fake| {
        fake.called_off.load(Ordering::SeqCst) == 1
    });
    assert_eq!((local.uploads(), local.registers()), (0, 0));
}
