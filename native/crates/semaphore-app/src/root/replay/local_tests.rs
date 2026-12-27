//! The capture dialog over a recording on this computer (a fake engine's), in the app: what ends
//! it, and what a sign-out calls off.

use super::super::reopen_tests::{App, app_over};
use crate::conversation::reopen_tests::common::Rig;
use crate::conversation::reopen_tests::common::w3::appearance_json;
use crate::conversation::reopen_tests::fake_server_on;
use crate::local_replays::LocalReplays;
use crate::local_replays::fake::{Fake, Folder, until};
use core::prelude::v1::test;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::*;
use semaphore_core::backend::BackendError;
use semaphore_core::lifecycle::NetworkState;
use semaphore_core::model::{
    LocalShare, ParticipantView, ReplayMinutes, UserView, VoiceStatus, VoiceView,
};
use semaphore_core::wording;
use semaphore_replay::Track;
use semaphore_ui::kit::RowAction;
use semaphore_ui::replay::model::BufferStatus;
use semaphore_ui::replay::{CaptureEvent, CaptureReplayDialog, SoundChoices, SoundNotes};
use semaphore_wire::enums::ErrorCode;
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
    sharing_with(cx, actions, true)
}

/// [`sharing`]; `switched_on` false is the app without replays of its own.
fn sharing_with(cx: &mut TestAppContext, actions: &[&'static str], switched_on: bool) -> Local {
    sharing_as(cx, actions, switched_on, |_| {}, |_| {})
}

/// [`sharing`] on a server that answers the first word about voices with `status`.
fn sharing_refused(cx: &mut TestAppContext, status: u16) -> Local {
    let refuse = |rig: &Rig| {
        rig.backend
            .replay_voice_errors
            .lock()
            .unwrap()
            .push_back(BackendError {
                status,
                code: ErrorCode::Unknown("NO".into()),
                message: "no such route".into(),
                retryable: false,
                retry_after_ms: None,
            });
    };
    sharing_as(cx, &["CAPTURE_REPLAY"], true, refuse, |_| {})
}

/// [`sharing`] with settings saved before.
fn sharing_saved(
    cx: &mut TestAppContext,
    saved: impl FnOnce(&mut crate::settings::Settings),
) -> Local {
    sharing_as(cx, &["CAPTURE_REPLAY"], true, |_| {}, saved)
}

fn sharing_as(
    cx: &mut TestAppContext,
    actions: &[&'static str],
    switched_on: bool,
    set_up: impl FnOnce(&Rig),
    saved: impl FnOnce(&mut crate::settings::Settings),
) -> Local {
    let rig = fake_server_on(Rig::with_media(), 10, 9, 0);
    // Someone already in the call whose app keeps its voices.
    *rig.backend.voice_users.lock().unwrap() = vec![serde_json::json!({
        "id": "u-zed", "username": "zed", "displayName": "Zed", "avatarUrl": null,
        "joinedAt": "2026-09-22T18:00:00.000Z", "isDeafened": false, "isServerMuted": false,
        "recordsVoices": true, "voiceInReplays": true,
    })];
    set_up(&rig);
    let mut settings = appearance_json("dark", "blue", "balanced");
    settings["keepVoiceOutOfReplays"] = serde_json::json!(false);
    rig.backend.w3.answer("appearance", settings);
    rig.backend
        .channels
        .lock()
        .unwrap()
        .push(serde_json::json!({
            "id": VOICE_CHANNEL, "name": "general", "communityId": "comm", "type": "VOICE",
            "position": 2, "slowmodeSeconds": 0, "preset": "PUBLIC", "isPrivate": false,
            "createdAt": "2026-09-22T18:00:00.000Z",
        }));
    rig.backend
        .channels
        .lock()
        .unwrap()
        .push(serde_json::json!({
            "id": "00000000-0000-4000-8000-0000000000c2", "name": "other",
            "communityId": "comm", "type": "VOICE", "position": 3, "slowmodeSeconds": 0,
            "preset": "PUBLIC", "isPrivate": false, "createdAt": "2026-09-22T18:00:00.000Z",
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
        saved,
        |services| {
            let replays = LocalReplays::new(
                engine,
                &folder,
                services.exec.handle().clone(),
                Arc::default(),
            );
            replays.start(Arc::downgrade(&services.core));
            services.local_replays = switched_on.then(|| replays.clone());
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
            self.app.app.root.update(cx, |root, cx| {
                root.open_capture(window, cx);
                // No preview: its player runs on a thread of its own, which the test
                // scheduler refuses.
                let server = root.server_root.read(cx);
                if let Some(capture) = &server.replay.capture {
                    let dialog = capture.dialog.clone();
                    dialog.update(cx, |dialog, cx| dialog.set_players(None, cx));
                }
            });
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

    /// What the server was told of keeping voices, in order.
    fn told(&self) -> Vec<bool> {
        let told = self.app.core.backend.replay_voices.lock().unwrap();
        told.iter()
            .map(|(room, recording)| {
                assert_eq!(room, VOICE_CHANNEL);
                *recording
            })
            .collect()
    }

    fn eventually_told(&mut self, cx: &mut TestAppContext, told: &[bool]) {
        let backend = self.app.core.backend.clone();
        let want = told.to_vec();
        until("the server to be told", || {
            self.settle(cx);
            let told = backend.replay_voices.lock().unwrap();
            told.iter().map(|(_, on)| *on).eq(want.iter().copied())
        });
    }

    fn keeps(&self) -> bool {
        self.replays.keeps_any()
    }

    fn set_voices(&mut self, cx: &mut TestAppContext, record_voices: bool) {
        self.replays
            .apply_settings(&crate::settings::VoiceSettings {
                record_voices,
                ..Default::default()
            });
        self.settle(cx);
    }

    fn share_ends(&mut self, cx: &mut TestAppContext) {
        self.fake.end_share();
        self.media(cx, LocalShare::Off);
        self.settle(cx);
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
    assert_eq!(local.clip_files(), 1, "kept");
    local.download(cx, "large.mp4");
    local.eventually(cx, "the clip let go", |local, _| local.clip_files() == 0);
    assert!(local.cache.0.join("large.mp4").exists());
    assert!(local.app.core.core.clip_uploads().is_empty());
    assert_eq!(local.uploads(), 0);
}

fn broke(status: u16, code: ErrorCode) -> BackendError {
    BackendError {
        status,
        code,
        message: "broke".into(),
        retryable: true,
        retry_after_ms: None,
    }
}

impl Local {
    /// The only clip has stopped.
    fn stopped(&mut self, cx: &mut TestAppContext) -> u64 {
        self.eventually(cx, "the failure", |local, _| {
            local
                .app
                .core
                .core
                .clip_uploads()
                .iter()
                .any(|clip| clip.failed.is_some())
        });
        self.app.core.core.clip_uploads()[0].id
    }

    fn notice(&self, cx: &mut TestAppContext, id: u64) -> Option<String> {
        self.app.app.root.read_with(cx, |root, cx| {
            let toasts = root.server_root.read(cx).toasts();
            toasts.message_of(&format!("clip-upload-{id}"), cx)
        })
    }

    fn press(&mut self, cx: &mut TestAppContext, id: u64, action: RowAction) {
        cx.update_window(self.app.app.window, |_, window, cx| {
            let server = self.app.app.root.read(cx).server_root.clone();
            server.update(cx, |server, cx| server.stopped_clip(id, action, window, cx));
        })
        .expect("window");
        self.settle(cx);
    }

    /// "Download instead" on the only clip, saved as `name` in the cache folder.
    fn download(&mut self, cx: &mut TestAppContext, name: &str) {
        let id = self.app.core.core.clip_uploads()[0].id;
        self.press(cx, id, RowAction::Download);
        assert!(cx.did_prompt_for_new_path(), "the save window");
        let chosen = self.cache.0.join(name);
        cx.simulate_new_path_selection(move |_| Some(chosen));
        self.settle(cx);
    }

    /// A clip whose upload stops with `error`, with its dialog closed.
    fn send_and_stop(&mut self, cx: &mut TestAppContext, error: BackendError) -> u64 {
        *self.app.core.backend.upload_error.lock().unwrap() = Some(error);
        let release = self.hold_upload();
        self.open(cx);
        self.send(cx, ClipDestination::Library);
        self.eventually(cx, "the upload", |local, _| local.uploads() >= 1);
        self.close_dialog(cx);
        release.send(()).unwrap();
        self.stopped(cx)
    }
}

#[gpui_kit::test]
fn a_stopped_clip_stays_a_row_holds_quit_and_leaves_the_next_capture_free(cx: &mut TestAppContext) {
    let mut local = sharing(cx, &["CAPTURE_REPLAY"]);
    let id = local.send_and_stop(cx, broke(500, ErrorCode::Unknown("INTERNAL".into())));
    assert_eq!(local.rows(cx), 1);
    assert!(local.notice(cx, id).is_some());
    assert!(local.holds_quit(cx), "quitting would delete it");
    // Hide leaves it: the row is the way back.
    local.app.app.root.update(cx, |root, cx| {
        root.server_root
            .update(cx, |server, _| server.hide_clip_rows())
    });
    assert_eq!(local.rows(cx), 1);
    // A new capture, with the old one still waiting.
    local.open(cx);
    local.send(cx, ClipDestination::Library);
    local.eventually(cx, "the second saved", |local, cx| {
        local.has(cx, "capture-saved")
    });
    assert_eq!((local.uploads(), local.registers()), (2, 1));
    assert_eq!(local.rows(cx), 1);
    local.press(cx, id, RowAction::Retry);
    local.eventually(cx, "the first saved", |local, _| local.registers() == 2);
    local.eventually(cx, "the row gone", |local, cx| local.rows(cx) == 0);
    assert_eq!(local.notice(cx, id), None);
    assert!(!local.holds_quit(cx));
}

#[gpui_kit::test]
fn the_notice_goes_when_the_clip_is_discarded_or_the_session_ends(cx: &mut TestAppContext) {
    let mut local = sharing(cx, &["CAPTURE_REPLAY"]);
    let id = local.send_and_stop(cx, broke(500, ErrorCode::Unknown("INTERNAL".into())));
    local.press(cx, id, RowAction::Discard);
    local.eventually(cx, "the row gone", |local, cx| local.rows(cx) == 0);
    assert_eq!(local.notice(cx, id), None);

    let id = local.send_and_stop(cx, broke(500, ErrorCode::Unknown("INTERNAL".into())));
    assert!(local.notice(cx, id).is_some());
    local.sign_out(cx);
    assert_eq!(local.notice(cx, id), None);
}

#[gpui_kit::test]
fn the_notice_goes_when_the_network_saves_the_clip_by_itself(cx: &mut TestAppContext) {
    let mut local = sharing(cx, &["CAPTURE_REPLAY"]);
    let id = local.send_and_stop(cx, broke(0, ErrorCode::Unknown("NETWORK".into())));
    assert!(local.notice(cx, id).is_some());
    local.app.core.core.network_changed(NetworkState::Available);
    local.eventually(cx, "the register", |local, _| local.registers() == 1);
    local.eventually(cx, "the row gone", |local, cx| local.rows(cx) == 0);
    assert_eq!(local.notice(cx, id), None);
}

#[gpui_kit::test]
fn a_clip_is_registered_for_the_channel_or_dm_chosen(cx: &mut TestAppContext) {
    let mut local = sharing(cx, &["CAPTURE_REPLAY"]);
    let chosen = uuid::Uuid::from_u128(7);
    for destination in [
        ClipDestination::Channel {
            channel_id: chosen.to_string(),
        },
        ClipDestination::Dm {
            dm_group_id: chosen.to_string(),
        },
    ] {
        let before = local.registers();
        local.open(cx);
        local.send(cx, destination.clone());
        local.eventually(cx, "the register", |local, _| {
            local.registers() == before + 1
        });
        local.eventually(cx, "the saved dialog", |local, cx| {
            local.has(cx, "capture-saved")
        });
        let body = local.app.core.backend.clip_registers.lock().unwrap()[before].clone();
        let channel = matches!(destination, ClipDestination::Channel { .. });
        assert_eq!(body.target_channel_id, channel.then_some(chosen));
        assert_eq!(
            body.target_direct_message_group_id,
            (!channel).then_some(chosen)
        );
        local.close_dialog(cx);
    }
}

#[gpui_kit::test]
fn a_second_register_still_says_the_clip_has_voices(cx: &mut TestAppContext) {
    let mut local = sharing(cx, &["CAPTURE_REPLAY"]);
    local.fake.voices_in_clip.store(true, Ordering::SeqCst);
    local
        .app
        .core
        .backend
        .register_errors
        .lock()
        .unwrap()
        .push(broke(502, ErrorCode::Unknown("INTERNAL".into())));
    local.open(cx);
    local.send(cx, ClipDestination::Library);
    let id = local.stopped(cx);
    assert!(local.has(cx, "capture-maybe-saved"));
    local.press(cx, id, RowAction::Retry);
    local.eventually(cx, "the second register", |local, _| local.registers() == 2);
    assert!(local.app.core.backend.clip_registers.lock().unwrap()[1].has_voices);
}

#[gpui_kit::test]
fn a_dialog_opened_after_the_server_was_updated_takes_clips_again(cx: &mut TestAppContext) {
    let mut local = sharing(cx, &["CAPTURE_REPLAY"]);
    local.app.core.backend.w3.answer(
        "public_settings",
        serde_json::json!({
            "name": "n", "maxFileSizeBytes": 1000000, "appBrowserLogin": false, "apiLevel": 2,
            "attachmentTypeCaps": { "imageBytes": 1, "videoBytes": 1, "audioBytes": 1,
                "documentBytes": 1 },
            "maxMessageLength": 4000, "passwordResetEnabled": false,
            "registrationMode": "OPEN", "desktopBrowserLogin": true, "gifSearchEnabled": false,
        }),
    );
    let mut old = broke(404, ErrorCode::NotFound);
    old.message = "Cannot POST /api/livekit/clips".into();
    local
        .app
        .core
        .backend
        .register_errors
        .lock()
        .unwrap()
        .push(old);
    local.open(cx);
    local.send(cx, ClipDestination::Library);
    let id = local.stopped(cx);
    assert!(!local.app.core.core.takes_clip_uploads());
    local.close_dialog(cx);
    local.press(cx, id, RowAction::Discard);
    local.open(cx);
    local.eventually(cx, "the server asked again", |local, _| {
        local.app.core.core.takes_clip_uploads()
    });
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

impl Local {
    fn shows(&mut self, cx: &mut TestAppContext, id: &str) -> bool {
        let id = id.to_owned();
        self.settle(cx);
        cx.update_window(self.app.app.window, |_, window, cx| {
            window.render_frame(cx);
            window.try_find(id).is_some()
        })
        .expect("window")
    }

    fn click(&mut self, cx: &mut TestAppContext, id: &str) {
        let id = id.to_owned();
        cx.update_window(self.app.app.window, |_, window, cx| {
            window.render_frame(cx);
            window.click(id, cx);
        })
        .expect("window");
        self.settle(cx);
    }
}

#[gpui_kit::test]
fn someone_keeping_voices_is_said_and_their_notice_stays_closed(cx: &mut TestAppContext) {
    let mut local = sharing(cx, &["CAPTURE_REPLAY"]);
    assert!(local.shows(cx, "replay-notice"));
    let role = cx
        .update_window(local.app.app.window, |_, window, _| {
            window.find("replay-notice-alert").role()
        })
        .expect("window");
    assert_eq!(role, Some(Role::Status), "a screen reader says it");
    local.click(cx, "replay-notice-alert-dismiss");
    assert!(!local.shows(cx, "replay-notice"));
}

#[gpui_kit::test]
fn the_notices_settings_leads_to_the_switch_that_keeps_my_voice_out(cx: &mut TestAppContext) {
    let mut local = sharing(cx, &["CAPTURE_REPLAY"]);
    local.click(cx, "replay-notice-alert-action");
    assert!(local.shows(cx, "privacy-keep-voice-out"));
}

#[gpui_kit::test]
fn an_app_without_replays_of_its_own_shows_neither(cx: &mut TestAppContext) {
    let mut local = sharing_with(cx, &["CAPTURE_REPLAY"], false);
    assert!(!local.app.core.core.voice().replay_notices.is_empty());
    assert!(!local.shows(cx, "replay-notice"));
    local.app.app.root.update(cx, |root, cx| {
        root.open_settings(semaphore_ui::settings::SettingsTab::Privacy, cx)
    });
    local.settle(cx);
    assert!(local.shows(cx, "privacy-remote-content"));
    assert!(!local.shows(cx, "privacy-keep-voice-out"));
}

#[gpui_kit::test]
fn a_reread_that_fails_keeps_other_sites_pictures_and_the_privacy_rows(cx: &mut TestAppContext) {
    let mut local = sharing(cx, &["CAPTURE_REPLAY"]);
    let allowed = |local: &Local, cx: &mut TestAppContext| {
        local.app.app.root.read_with(cx, |root, cx| {
            root.media(cx).map(|media| media.previews.allowed())
        })
    };
    assert_eq!(allowed(&local, cx), Some(true));
    local.app.core.backend.w3.fail_always(
        "appearance",
        BackendError {
            status: 502,
            code: ErrorCode::Unknown("BAD_GATEWAY".into()),
            message: "BAD_GATEWAY".into(),
            retryable: false,
            retry_after_ms: None,
        },
    );
    local.app.app.root.update(cx, |root, cx| {
        root.open_settings(semaphore_ui::settings::SettingsTab::Privacy, cx)
    });
    local.settle(cx);
    assert_eq!(allowed(&local, cx), Some(true));
    assert!(local.shows(cx, "privacy-remote-content"));
    assert!(local.shows(cx, "privacy-keep-voice-out"));
}

// --- The length kept ---

#[gpui_kit::test]
fn an_open_dialog_follows_the_length_and_cuts_to_the_preset(cx: &mut TestAppContext) {
    let mut local = sharing(cx, &["CAPTURE_REPLAY"]);
    local.fake.share(700);
    local.settle(cx);
    local.open(cx);
    assert_eq!(
        local.status(cx),
        BufferStatus::Recording { seconds: Some(600) }
    );
    let keep = |local: &mut Local, cx: &mut TestAppContext, replay_minutes: u32| {
        local
            .replays
            .apply_settings(&crate::settings::VoiceSettings {
                replay_minutes,
                ..Default::default()
            });
        local.settle(cx);
    };
    let dialog = local.dialog(cx).expect("the dialog");

    keep(&mut local, cx, 20);
    local.fake.record_until(701, 1500);
    local.settle(cx);
    assert_eq!(
        local.status(cx),
        BufferStatus::Recording {
            seconds: Some(1200)
        }
    );
    cx.update(|cx| dialog.update(cx, |dialog, cx| dialog.set_preset(20, cx)));

    // "Download only" cuts the whole length.
    local.capture(cx);
    let path = local.cache.0.join("long.mp4");
    let chosen = path.clone();
    cx.simulate_new_path_selection(move |_| Some(chosen));
    local.wait(cx, "the writer", |fake| {
        fake.writes.load(Ordering::SeqCst) == 1
    });
    assert_eq!(
        local.fake.clip_start.load(Ordering::SeqCst),
        (1500 - 1200) * 1_000_000
    );

    local.open(cx);
    let dialog = local.dialog(cx).expect("the dialog");
    cx.update(|cx| dialog.update(cx, |dialog, cx| dialog.set_preset(20, cx)));
    keep(&mut local, cx, 5);
    assert_eq!(
        local.status(cx),
        BufferStatus::Recording { seconds: Some(300) }
    );
    assert_eq!(cx.read(|cx| dialog.read(cx).minutes()), 5);
}

#[gpui_kit::test]
fn with_no_preview_a_capture_takes_the_last_thirty_seconds(cx: &mut TestAppContext) {
    let mut local = sharing(cx, &["CAPTURE_REPLAY"]);
    local.fake.share(700);
    local.settle(cx);
    local.open(cx);
    local.capture(cx);
    let path = local.cache.0.join("short.mp4");
    cx.simulate_new_path_selection(move |_| Some(path));
    local.wait(cx, "the writer", |fake| {
        fake.writes.load(Ordering::SeqCst) == 1
    });
    assert_eq!(
        local.fake.clip_start.load(Ordering::SeqCst),
        (700 - 30) * 1_000_000
    );
}

/// The length the engine was last told, in seconds.
fn kept(fake: &Fake) -> Option<u64> {
    fake.limits().map(|limits| limits.keep.as_secs())
}

#[gpui_kit::test]
fn a_saved_length_is_in_force_from_the_start(cx: &mut TestAppContext) {
    let fake = Fake::new();
    let cache = Folder::new();
    let (engine, folder) = (fake.clone(), cache.0.clone());
    let mut made = None;
    let _app = app_over(
        cx,
        900.,
        fake_server_on(Rig::with_media(), 10, 9, 0),
        Some("https://a.example"),
        |settings| settings.voice.replay_minutes = 20,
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
    assert_eq!(made.expect("made").minutes(), 20);
    assert_eq!(kept(&fake), Some(1200));
}

#[gpui_kit::test]
fn a_length_picked_in_settings_is_saved_and_reaches_the_recording(cx: &mut TestAppContext) {
    use semaphore_ui::settings::{SettingsTab, VoiceSettingsEvent};
    let mut local = sharing(cx, &["CAPTURE_REPLAY"]);
    local.app.app.root.update(cx, |root, cx| {
        root.open_settings(SettingsTab::VoiceVideo, cx)
    });
    local.settle(cx);
    let tab = local
        .app
        .app
        .root
        .read_with(cx, |root, cx| root.voice_tab(cx))
        .expect("the voice tab");
    let mut state = tab.read_with(cx, |tab, _| tab.state().clone());
    state.replay_minutes = 20;
    tab.update(cx, |_, cx| cx.emit(VoiceSettingsEvent::Changed(state)));
    local.settle(cx);
    let saved = local
        .app
        .app
        .root
        .read_with(cx, |root, _| root.settings.get().voice.replay_minutes);
    assert_eq!(saved, 20);
    assert_eq!(kept(&local.fake), Some(1200));
    local.fake.record_until(4, 900);
    assert_eq!(local.fake.recorded_seconds(), 900);
}

#[gpui_kit::test]
fn the_share_dialogs_sound_switch_reaches_the_estimate(cx: &mut TestAppContext) {
    let mut local = sharing(cx, &["CAPTURE_REPLAY"]);
    let with_sound = local.replays.share_bits(None).expect("a set size");
    cx.update_window(local.app.app.window, |_, window, cx| {
        local.app.app.root.update(cx, |root, cx| {
            let kind = semaphore_core::platform::PickerKind::System;
            root.voice_request(
                crate::voice::VoiceRequest::OpenShareDialog(kind),
                window,
                cx,
            );
            root.share
                .as_mut()
                .expect("the share dialog")
                .set_audio(false);
            root.persist_share_settings(cx);
        });
    })
    .expect("window");
    local.settle(cx);
    assert_eq!(local.replays.share_bits(None), Some(with_sound - 128_000));
}

// --- The trimmer's film strip ---

#[cfg(feature = "player")]
mod film {
    use super::*;
    use crate::replay_overview::{NEXT_PROBE, Probe, ReplayOverviewUpdate};
    use semaphore_replay::Snapshot;
    use std::sync::Weak;
    use std::sync::atomic::AtomicUsize;
    use std::sync::mpsc::{self, RecvTimeoutError};
    use std::time::Duration;

    /// The dialog's (stills, loudness values) drawn.
    fn counts(local: &Local, cx: &mut TestAppContext) -> (usize, usize) {
        let dialog = local.dialog(cx).expect("the dialog");
        cx.read(|cx| dialog.read(cx).trim().read(cx).overview_counts())
    }

    /// The snapshot the trim is on: its id, and its files to see when they are let go.
    fn snapshot(local: &Local, cx: &mut TestAppContext) -> Option<(String, Weak<Snapshot>)> {
        local.app.app.root.read_with(cx, |root, cx| {
            let server = root.server_root.read(cx);
            let trim = server.local_capture()?.trim.as_ref()?;
            Some((trim.id.clone(), Arc::downgrade(trim.files.snapshot())))
        })
    }

    /// Settles, with time for the next batch, until `done`.
    fn settle_until(
        local: &mut Local,
        cx: &mut TestAppContext,
        what: &str,
        done: impl Fn(&Local, &mut TestAppContext) -> bool,
    ) {
        until(what, || {
            cx.executor().advance_clock(Duration::from_millis(100));
            local.settle(cx);
            done(local, cx)
        });
    }

    fn with_a_strip(cx: &mut TestAppContext) -> Local {
        let mut local = sharing(cx, &["CAPTURE_REPLAY"]);
        local.fake.share_decodable(30);
        local.settle(cx);
        local.open(cx);
        settle_until(&mut local, cx, "the strip", |local, cx| {
            // No sound was recorded: flat bars.
            counts(local, cx) == (24, 0)
        });
        local
    }

    #[gpui_kit::test]
    fn the_dialog_gets_its_strip(cx: &mut TestAppContext) {
        with_a_strip(cx);
    }

    #[gpui_kit::test]
    fn pictures_that_do_not_decode_leave_the_plain_strip(cx: &mut TestAppContext) {
        // The fake's usual pictures are not real H.264.
        let mut local = sharing(cx, &["CAPTURE_REPLAY"]);
        local.open(cx);
        settle_until(&mut local, cx, "the snapshot", |local, cx| {
            snapshot(local, cx).is_some()
        });
        for _ in 0..20 {
            cx.executor().advance_clock(Duration::from_millis(100));
            local.settle(cx);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(counts(&local, cx), (0, 0));
        let dialog = local.dialog(cx).expect("the dialog");
        let clip = cx.read(|cx| dialog.read(cx).trim().read(cx).clip());
        assert!(clip.is_some(), "the trimmer works");
    }

    #[gpui_kit::test]
    fn a_newer_snapshot_starts_over_without_emptying_the_strip(cx: &mut TestAppContext) {
        let mut local = with_a_strip(cx);
        let (first, _) = snapshot(&local, cx).expect("a snapshot");
        let dialog = local.dialog(cx).expect("the dialog");
        let trim = cx.read(|cx| dialog.read(cx).trim().clone());
        cx.update(|cx| trim.update(cx, |trim, cx| trim.renew_snapshot(cx)));
        settle_until(&mut local, cx, "the next snapshot", |local, cx| {
            assert!(counts(local, cx).0 >= 24, "it went empty");
            snapshot(local, cx).is_some_and(|(id, _)| id != first)
        });
        settle_until(&mut local, cx, "its stills", |local, cx| {
            counts(local, cx) == (24, 0)
        });
    }

    /// Opens the dialog with its strip's worker held after the first still, runs `end`, lets
    /// the worker go on, and expects it to make nothing more and the files to be let go.
    fn ends_while_held(cx: &mut TestAppContext, end: fn(&mut Local, &mut TestAppContext)) {
        let (reached, held) = mpsc::channel();
        let (release, released) = mpsc::channel::<()>();
        let tries = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&tries);
        let mut local = sharing(cx, &["CAPTURE_REPLAY"]);
        local.fake.share_decodable(30);
        local.settle(cx);
        NEXT_PROBE.set(Some(Probe {
            before_still: Some(Box::new(move || {
                if counted.fetch_add(1, Ordering::SeqCst) == 1 {
                    let _ = reached.send(());
                    let _ = released.recv_timeout(Duration::from_secs(10));
                }
            })),
            no_decoder: false,
        }));
        local.open(cx);
        settle_until(&mut local, cx, "the second still", |_, _| {
            held.try_recv().is_ok()
        });
        let (_, files) = snapshot(&local, cx).expect("a snapshot");
        end(&mut local, cx);
        settle_until(&mut local, cx, "the dialog to go", |local, cx| {
            local.dialog(cx).is_none()
        });
        assert!(files.upgrade().is_some(), "the held worker has them");
        drop(release);
        // The worker drops its probe when it ends.
        assert_eq!(
            held.recv_timeout(Duration::from_secs(10)),
            Err(RecvTimeoutError::Disconnected)
        );
        assert_eq!(tries.load(Ordering::SeqCst), 2, "a still after the end");
        settle_until(&mut local, cx, "the files to go", |_, _| {
            files.upgrade().is_none()
        });
    }

    fn lane(local: &Local, cx: &mut TestAppContext) -> crate::replay_overview::Lane {
        local.app.app.root.read_with(cx, |root, cx| {
            root.server_root.read(cx).replay.film_lane.clone()
        })
    }

    /// The share ends and the dialog closes while a worker still waits for its turn.
    fn a_worker_holds_on(local: &mut Local, cx: &mut TestAppContext) {
        local.share_ends(cx);
        local.close_dialog(cx);
        local.pass_for(cx, 1_200);
        assert!(local.fake.voice_files() > 0 && local.keeps());
        // A "no" still reaches what it holds.
        let files = local.fake.voice_files();
        local.fake.refuse("u-ana");
        assert_eq!(local.fake.voice_files(), files - 1);
    }

    #[gpui_kit::test]
    fn the_strips_worker_keeps_the_notice_until_it_ends(cx: &mut TestAppContext) {
        let mut local = everyone(cx);
        local.fake.push_sound(person("u-ana"), 3);
        let lane = lane(&local, cx);
        let turn = lane.lock().expect("the lane");
        local.open(cx);
        settle_until(&mut local, cx, "the snapshot", |local, cx| {
            snapshot(local, cx).is_some()
        });
        a_worker_holds_on(&mut local, cx);
        drop(turn);
        local.pass_until(cx, "nothing held", |local| !local.keeps());
    }

    #[gpui_kit::test]
    fn the_loudness_worker_keeps_the_notice_until_it_ends(cx: &mut TestAppContext) {
        let mut local = everyone(cx);
        local.fake.push_sound(Track::Mic, 3);
        local.fake.push_sound(person("u-ana"), 3);
        local.open(cx);
        settle_until(&mut local, cx, "the first loudness", |local, cx| {
            counts(local, cx).1 > 0
        });
        let lane = lane(&local, cx);
        let turn = lane.lock().expect("the lane");
        local.switch(cx, "microphone");
        a_worker_holds_on(&mut local, cx);
        drop(turn);
        local.pass_until(cx, "nothing held", |local| !local.keeps());
    }

    #[gpui_kit::test]
    fn a_loudness_line_of_the_sound_before_is_not_drawn(cx: &mut TestAppContext) {
        let mut local = everyone(cx);
        local.fake.push_sound(Track::Mic, 3);
        local.open(cx);
        settle_until(&mut local, cx, "the first loudness", |local, cx| {
            counts(local, cx).1 > 0
        });
        // The next line waits, so only what the test hands over arrives.
        let lane = lane(&local, cx);
        let _turn = lane.lock().expect("the lane");
        local.switch(cx, "microphone");
        let hand = |local: &Local, cx: &mut TestAppContext, sound: u64| {
            local.app.app.root.update(cx, |root, cx| {
                root.server_root.update(cx, |server, cx| {
                    let line = ReplayOverviewUpdate::Loudness(vec![0.5; 7]);
                    server.take_film(vec![line], sound, cx);
                })
            })
        };
        hand(&local, cx, 0);
        assert_ne!(counts(&local, cx).1, 7);
        hand(&local, cx, 1);
        assert_eq!(counts(&local, cx).1, 7);
    }

    #[gpui_kit::test]
    fn closing_the_dialog_ends_the_strip_and_lets_the_files_go(cx: &mut TestAppContext) {
        ends_while_held(cx, |local, cx| local.close_dialog(cx));
    }

    #[gpui_kit::test]
    fn leaving_the_call_ends_the_strip_and_lets_the_files_go(cx: &mut TestAppContext) {
        ends_while_held(cx, |local, _| {
            local
                .app
                .runtime
                .block_on(local.app.core.core.leave_voice())
                .expect("left");
        });
    }

    #[gpui_kit::test]
    fn a_sign_out_ends_the_strip_and_lets_the_files_go(cx: &mut TestAppContext) {
        ends_while_held(cx, |local, cx| local.sign_out(cx));
    }
}

// ---- Voices: the engine's switches and what the server is told. ----

#[gpui_kit::test]
fn the_notice_is_on_while_sharing_and_off_once_the_share_ends(cx: &mut TestAppContext) {
    let mut local = sharing(cx, &["CAPTURE_REPLAY"]);
    local.eventually_told(cx, &[true]);
    assert!(local.keeps());
    assert_eq!(local.fake.voices_asked(), [true], "on by default");
    local.share_ends(cx);
    local.eventually_told(cx, &[true, false]);
    assert!(!local.keeps());
}

#[gpui_kit::test]
fn a_dialog_holding_the_recording_keeps_the_notice_until_it_closes(cx: &mut TestAppContext) {
    let mut local = sharing(cx, &["CAPTURE_REPLAY"]);
    local.open(cx);
    local.eventually_told(cx, &[true]);
    local.share_ends(cx);
    assert!(local.keeps(), "its voices are held");
    assert_eq!(local.told(), [true]);
    local.close_dialog(cx);
    local.eventually_told(cx, &[true, false]);
    assert!(!local.keeps());
}

#[gpui_kit::test]
fn leaving_the_call_takes_the_notice_back(cx: &mut TestAppContext) {
    let mut local = sharing(cx, &["CAPTURE_REPLAY"]);
    local.open(cx);
    local.eventually_told(cx, &[true]);
    local
        .app
        .runtime
        .block_on(local.app.core.core.leave_voice())
        .expect("left");
    local.fake.end_share();
    local.settle(cx);
    local.eventually_told(cx, &[true, false]);
    assert!(local.dialog(cx).is_none());
    local.eventually(cx, "nothing held", |local, _| !local.keeps());
}

#[gpui_kit::test]
fn signing_out_takes_the_notice_back(cx: &mut TestAppContext) {
    let mut local = sharing(cx, &["CAPTURE_REPLAY"]);
    local.open(cx);
    local.eventually_told(cx, &[true]);
    local.sign_out(cx);
    local.fake.end_share();
    local.eventually(cx, "nothing held", |local, _| !local.keeps());
    assert_eq!(local.told().last(), Some(&false));
}

#[gpui_kit::test]
fn the_switch_mid_share_takes_the_notice_after_the_voices_and_gives_it_before(
    cx: &mut TestAppContext,
) {
    let mut local = sharing(cx, &["CAPTURE_REPLAY"]);
    local.eventually_told(cx, &[true]);
    let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
    let watch = |local: &Local| {
        let replays = local.replays.clone();
        let seen = seen.clone();
        *local.fake.as_voices_are_set.lock().unwrap() = Some(Box::new(move || {
            seen.lock().unwrap().push(replays.keeps_any());
        }));
    };

    watch(&local);
    local.set_voices(cx, false);
    local.wait(cx, "off", |fake| fake.voices_asked() == [true, false]);
    local.eventually_told(cx, &[true, false]);
    assert!(!local.keeps());

    watch(&local);
    local.set_voices(cx, true);
    local.wait(cx, "on", |fake| fake.voices_asked() == [true, false, true]);
    local.eventually_told(cx, &[true, false, true]);
    // Off: still told while the engine deletes. On: told before the engine records.
    assert_eq!(*seen.lock().unwrap(), [true, true]);
}

#[gpui_kit::test]
fn voices_switched_off_under_a_dialog_leave_it_without_the_notice(cx: &mut TestAppContext) {
    let mut local = sharing(cx, &["CAPTURE_REPLAY"]);
    local.open(cx);
    local.eventually_told(cx, &[true]);
    local.share_ends(cx);
    local.set_voices(cx, false);
    local.eventually_told(cx, &[true, false]);
    // On again: the ended recording has no voices to tell of.
    local.set_voices(cx, true);
    local.wait(cx, "on", |fake| fake.voices_asked() == [true, false, true]);
    local.settle(cx);
    assert!(!local.keeps());
    assert_eq!(local.told(), [true, false]);
}

#[gpui_kit::test]
fn a_server_that_cannot_pass_on_the_notice_has_nobody_recorded_but_me(cx: &mut TestAppContext) {
    // Refused before the call's first word to the server.
    let mut local = sharing_refused(cx, 404);
    local.eventually_told(cx, &[true]);
    local.settle(cx);
    let rules = local.app.core.core.replay_voice_rules();
    assert!(!rules.accepted && rules.people.is_empty());
    assert_eq!(local.fake.voices_asked(), [true], "our own mic still is");
}

#[gpui_kit::test]
fn the_voices_switch_in_settings_is_saved_and_reaches_the_engine(cx: &mut TestAppContext) {
    use semaphore_ui::settings::{SettingsTab, VoiceSettingsEvent};
    let mut local = sharing(cx, &["CAPTURE_REPLAY"]);
    local.app.app.root.update(cx, |root, cx| {
        root.open_settings(SettingsTab::VoiceVideo, cx)
    });
    local.settle(cx);
    let tab = local
        .app
        .app
        .root
        .read_with(cx, |root, cx| root.voice_tab(cx))
        .expect("the voice tab");
    let mut state = tab.read_with(cx, |tab, _| tab.state().clone());
    assert!(state.record_voices);
    state.record_voices = false;
    tab.update(cx, |_, cx| cx.emit(VoiceSettingsEvent::Changed(state)));
    local.settle(cx);
    let saved = local
        .app
        .app
        .root
        .read_with(cx, |root, _| root.settings.get().voice.record_voices);
    assert!(!saved);
    local.wait(cx, "off", |fake| fake.voices_asked() == [true, false]);
}

#[gpui_kit::test]
fn voices_saved_as_off_are_never_switched_on_or_told(cx: &mut TestAppContext) {
    let mut local = sharing_saved(cx, |settings| settings.voice.record_voices = false);
    local.settle(cx);
    assert!(local.fake.voices_asked().is_empty());
    assert!(local.told().is_empty());
}

#[gpui_kit::test]
fn an_uploaded_clip_says_the_voices_its_file_holds(cx: &mut TestAppContext) {
    let mut local = sharing(cx, &["CAPTURE_REPLAY"]);
    local.fake.real_writer.store(true, Ordering::SeqCst);
    local.fake.push_sound(Track::Mic, 3);
    local.open(cx);
    local.send(cx, ClipDestination::Library);
    local.eventually(cx, "the register", |local, _| local.registers() == 1);
    assert!(local.app.core.backend.clip_registers.lock().unwrap()[0].has_voices);
}

#[gpui_kit::test]
fn quitting_takes_the_notice_back(cx: &mut TestAppContext) {
    let mut local = sharing(cx, &["CAPTURE_REPLAY"]);
    local.open(cx);
    local.eventually_told(cx, &[true]);
    local.replays.close();
    assert!(!local.keeps());
    local.eventually_told(cx, &[true, false]);
}

// ---- "Sound in the clip": the switches, their reasons and names, and voices that go. ----

/// [`sharing`] a call with these others in it, each allowing voices in replays or not.
fn sharing_among(cx: &mut TestAppContext, people: &[(&str, &str, bool)]) -> Local {
    let users: Vec<serde_json::Value> = people
        .iter()
        .map(|(id, name, allows)| {
            serde_json::json!({
                "id": id, "username": id, "displayName": name, "avatarUrl": null,
                "joinedAt": "2026-09-22T18:00:00.000Z", "isDeafened": false,
                "isServerMuted": false, "recordsVoices": false, "voiceInReplays": allows,
            })
        })
        .collect();
    sharing_as(
        cx,
        &["CAPTURE_REPLAY"],
        true,
        move |rig| *rig.backend.voice_users.lock().unwrap() = users,
        |_| {},
    )
}

fn everyone(cx: &mut TestAppContext) -> Local {
    sharing_among(
        cx,
        &[
            ("u-ana", "Ana", true),
            ("u-ben", "Ben", true),
            ("u-cam", "Cam", false),
        ],
    )
}

fn person(id: &str) -> Track {
    Track::Person(id.to_owned())
}

impl Local {
    /// A minute-long share in place of the running one.
    fn share_a_minute(&mut self, cx: &mut TestAppContext) {
        self.fake.share(60);
        self.settle(cx);
    }

    fn notes(&self, cx: &mut TestAppContext) -> SoundNotes {
        let dialog = self.dialog(cx).expect("the dialog");
        cx.read(|cx| dialog.read(cx).sound_notes().clone())
    }

    fn removed(&self, cx: &mut TestAppContext) -> Option<String> {
        let dialog = self.dialog(cx).expect("the dialog");
        cx.read(|cx| dialog.read(cx).voices_removed().map(str::to_owned))
    }

    fn sound(&self, cx: &mut TestAppContext) -> Option<SoundChoices> {
        let dialog = self.dialog(cx).expect("the dialog");
        cx.read(|cx| dialog.read(cx).sound())
    }

    /// Time passes, so the dialog looks at the recording again, until `done`.
    fn look_until(
        &mut self,
        cx: &mut TestAppContext,
        what: &str,
        done: impl Fn(&Local, &mut TestAppContext) -> bool,
    ) {
        until(what, || {
            cx.executor()
                .advance_clock(std::time::Duration::from_millis(500));
            self.settle(cx);
            done(self, cx)
        });
    }

    fn look_for_names(&mut self, cx: &mut TestAppContext, names: &str) {
        self.look_until(cx, names, |local, cx| {
            local.notes(cx).voices.as_deref() == Some(names)
        });
    }

    /// The preview's id, and whether a voice is in it.
    fn preview(&self, cx: &mut TestAppContext) -> (String, bool) {
        let dialog = self.dialog(cx).expect("the dialog");
        let id = cx.read(|cx| {
            let trim = dialog.read(cx).trim().read(cx);
            trim.snapshot_id().expect("a snapshot").to_owned()
        });
        let preview = self
            .replays
            .open_preview(&id)
            .expect("held")
            .expect("opens");
        (id, preview.info().has_voices)
    }

    /// Moves the trim's start to `seconds` into the replay.
    fn start_at(&mut self, cx: &mut TestAppContext, seconds: f64) {
        use semaphore_core::trimmer::End;
        let dialog = self.dialog(cx).expect("the dialog");
        let trim = cx.read(|cx| dialog.read(cx).trim().clone());
        cx.update(|cx| trim.update(cx, |trim, cx| trim.set_handle(End::Start, seconds, cx)));
        self.settle(cx);
    }

    fn switch(&mut self, cx: &mut TestAppContext, row: &str) {
        self.click(cx, &format!("capture-sound-{row}"));
    }
}

#[gpui_kit::test]
fn the_switches_are_on_the_first_time_and_remember_each_choice(cx: &mut TestAppContext) {
    let mut local = everyone(cx);
    local.fake.push_sound(Track::ShareSound, 3);
    local.fake.push_sound(Track::Mic, 3);
    local.fake.push_sound(person("u-ana"), 3);
    // What core's rules tell the engine.
    local.fake.leave_out("u-cam");
    local.open(cx);
    let all = SoundChoices {
        system: true,
        microphone: true,
        voices: true,
    };
    assert_eq!(local.sound(cx), Some(all));
    local.look_for_names(cx, "Ana\nNot included: Cam");
    local.switch(cx, "voices");
    let saved = local
        .app
        .app
        .root
        .read_with(cx, |root, _| root.settings.get().voice.clone());
    assert_eq!(
        (
            saved.clip_system_audio,
            saved.clip_microphone,
            saved.clip_voices
        ),
        (true, true, false)
    );
    // "Record voices too" is another thing: it stays, and nothing is deleted.
    assert!(saved.record_voices);
    assert_eq!(local.fake.voices_asked(), [true]);
    local.close_dialog(cx);
    local.open(cx);
    assert_eq!(
        local.sound(cx),
        Some(SoundChoices {
            voices: false,
            ..all
        })
    );
}

#[gpui_kit::test]
fn the_servers_recorder_has_no_switches(cx: &mut TestAppContext) {
    let mut local = sharing_with(cx, &["CAPTURE_REPLAY"], false);
    local.open(cx);
    assert_eq!(local.sound(cx), None);
    assert!(!local.shows(cx, "capture-sound"));
}

#[gpui_kit::test]
fn a_saved_choice_is_in_force_from_the_start(cx: &mut TestAppContext) {
    let mut local = sharing_saved(cx, |settings| {
        settings.voice.clip_microphone = false;
    });
    local.open(cx);
    assert_eq!(local.sound(cx).map(|s| s.microphone), Some(false));
    assert!(!local.replays.clip_sound().mic);
}

#[gpui_kit::test]
fn a_sound_that_was_not_recorded_says_why_and_keeps_its_choice(cx: &mut TestAppContext) {
    let mut local = everyone(cx);
    local.fake.push_sound(Track::ShareSound, 3);
    local.open(cx);
    local.look_until(cx, "nobody", |local, cx| {
        local.notes(cx).voices_off.is_some()
    });
    assert_eq!(
        local.notes(cx),
        SoundNotes {
            microphone_off: Some(wording::NO_MICROPHONE_SOUND),
            voices_off: Some(wording::NOBODY_ELSE_RECORDED),
            ..SoundNotes::default()
        }
    );
    // Disabled: a press changes nothing.
    local.switch(cx, "voices");
    assert_eq!(local.sound(cx).map(|s| s.voices), Some(true));
}

#[gpui_kit::test]
fn a_share_with_no_sound_says_so(cx: &mut TestAppContext) {
    let mut local = everyone(cx);
    local.fake.push_sound(Track::Mic, 3);
    local.open(cx);
    local.look_until(cx, "no system audio", |local, cx| {
        local.notes(cx).system_off == Some(wording::NO_SYSTEM_SOUND)
    });
    assert_eq!(local.notes(cx).microphone_off, None);
}

#[gpui_kit::test]
fn a_share_recorded_without_voices_says_so_for_both(cx: &mut TestAppContext) {
    let mut local = sharing_saved(cx, |settings| settings.voice.record_voices = false);
    local.open(cx);
    local.look_until(cx, "not recorded", |local, cx| {
        local.notes(cx).voices_off == Some(wording::VOICES_NOT_RECORDED)
    });
    assert_eq!(
        local.notes(cx).microphone_off,
        Some(wording::VOICES_NOT_RECORDED)
    );
}

#[gpui_kit::test]
fn a_server_too_old_to_tell_people_is_why_nobody_else_is_recorded(cx: &mut TestAppContext) {
    let mut local = sharing_refused(cx, 404);
    local.fake.push_sound(Track::Mic, 3);
    local.open(cx);
    local.look_until(cx, "too old", |local, cx| {
        local.notes(cx).voices_off == Some(wording::VOICES_SERVER_TOO_OLD)
    });
    // Our own microphone needs no server.
    assert_eq!(local.notes(cx).microphone_off, None);
}

#[gpui_kit::test]
fn the_names_are_those_heard_in_the_chosen_range(cx: &mut TestAppContext) {
    let mut local = everyone(cx);
    local.share_a_minute(cx);
    local.fake.push_sound_from(person("u-ana"), 1, 5);
    local.fake.push_sound_from(person("u-ben"), 45, 5);
    local.fake.leave_out("u-cam");
    local.open(cx);
    // The last 30 seconds, as the dialog opens.
    local.look_for_names(cx, "Ben\nNot included: Cam");
    local.start_at(cx, 0.);
    local.look_for_names(cx, "Ana and Ben\nNot included: Cam");
    local.start_at(cx, 50.);
    local.look_until(cx, "nobody in the last ten seconds", |local, cx| {
        local.notes(cx).voices_off == Some(wording::NOBODY_ELSE_RECORDED)
    });
    // A range is not a removal.
    assert_eq!(local.removed(cx), None);
}

#[gpui_kit::test]
fn a_voice_that_goes_while_the_dialog_is_open_is_said_and_leaves_the_preview(
    cx: &mut TestAppContext,
) {
    let mut local = everyone(cx);
    local.fake.push_sound(person("u-ana"), 3);
    local.fake.push_sound(person("u-ben"), 3);
    local.open(cx);
    local.look_for_names(cx, "Ana and Ben");
    let (before, voices) = local.preview(cx);
    assert!(voices);
    local.fake.refuse("u-ben");
    local.look_until(cx, "the line", |local, cx| local.removed(cx).is_some());
    assert_eq!(
        local.removed(cx).as_deref(),
        Some("Ben's voice was removed from this replay.")
    );
    local.look_for_names(cx, "Ana\nNot included: Ben");
    let (after, _) = local.preview(cx);
    assert_ne!(before, after, "opened again");
    assert!(local.replays.open_preview(&before).is_none());
    local.fake.refuse("u-ana");
    local.look_until(cx, "both", |local, cx| {
        local.removed(cx).as_deref()
            == Some("The voices of Ana and Ben were removed from this replay.")
    });
    assert!(!local.preview(cx).1);
}

#[gpui_kit::test]
fn switching_voices_off_under_the_dialog_says_they_went(cx: &mut TestAppContext) {
    let mut local = everyone(cx);
    local.fake.push_sound(Track::Mic, 3);
    local.fake.push_sound(person("u-ana"), 3);
    local.open(cx);
    local.look_for_names(cx, "Ana");
    local.share_ends(cx);
    local.set_voices(cx, false);
    local.look_until(cx, "the line", |local, cx| {
        local.removed(cx).as_deref() == Some(wording::VOICES_REMOVED)
    });
    local.look_until(cx, "the reasons", |local, cx| {
        local.notes(cx).voices_off == Some(wording::VOICES_NOT_RECORDED)
            && local.notes(cx).microphone_off == Some(wording::VOICES_NOT_RECORDED)
    });
    assert!(!local.preview(cx).1);
}

#[gpui_kit::test]
fn the_preview_and_the_clip_hold_what_the_switches_say(cx: &mut TestAppContext) {
    let mut local = everyone(cx);
    local.fake.real_writer.store(true, Ordering::SeqCst);
    local.fake.push_sound(Track::Mic, 3);
    local.fake.push_sound(person("u-ana"), 3);
    local.open(cx);
    local.look_for_names(cx, "Ana");
    let (first, voices) = local.preview(cx);
    assert!(voices);
    local.switch(cx, "microphone");
    local.switch(cx, "voices");
    let (second, voices) = local.preview(cx);
    assert!(!voices && first != second);
    local.send(cx, ClipDestination::Library);
    local.eventually(cx, "the register", |local, _| local.registers() == 1);
    assert!(!local.app.core.backend.clip_registers.lock().unwrap()[0].has_voices);
}

#[gpui_kit::test]
fn a_save_asks_for_the_sounds_switched_on(cx: &mut TestAppContext) {
    let mut local = everyone(cx);
    local.fake.push_sound(Track::ShareSound, 3);
    local.fake.push_sound(Track::Mic, 3);
    local.open(cx);
    local.look_until(cx, "looked", |local, cx| {
        local.notes(cx).voices_off.is_some()
    });
    local.switch(cx, "system");
    local.capture(cx);
    let out = local.cache.0.join("out.mp4");
    let chosen = out.clone();
    cx.simulate_new_path_selection(move |_| Some(chosen));
    local.eventually(cx, "written", |_, _| out.exists());
    let asked = local
        .fake
        .clip_asked
        .lock()
        .unwrap()
        .clone()
        .expect("asked");
    assert_eq!(
        (asked.0.system, asked.0.mic, asked.0.others),
        (false, true, true)
    );
}

#[gpui_kit::test]
fn a_voice_deleted_while_the_clip_is_written_is_not_in_it(cx: &mut TestAppContext) {
    let mut local = everyone(cx);
    local.fake.real_writer.store(true, Ordering::SeqCst);
    local.fake.push_sound(person("u-ana"), 3);
    local.open(cx);
    local.look_for_names(cx, "Ana");
    // The writer fails a clip whose voice goes under it (semaphore-replay's own test); the
    // app writes it again, from files that no longer hold that voice.
    local.fake.forgotten_writes.store(1, Ordering::SeqCst);
    let fake = local.fake.clone();
    *local.fake.as_clip_is_written.lock().unwrap() = Some(Box::new(move || fake.refuse("u-ana")));
    local.send(cx, ClipDestination::Library);
    local.eventually(cx, "the register", |local, _| local.registers() == 1);
    assert_eq!(local.fake.writes.load(Ordering::SeqCst), 2);
    assert!(!local.app.core.backend.clip_registers.lock().unwrap()[0].has_voices);
}

#[gpui_kit::test]
fn the_notice_stays_until_an_ended_recording_is_closed(cx: &mut TestAppContext) {
    let mut local = sharing(cx, &["CAPTURE_REPLAY"]);
    local.eventually_told(cx, &[true]);
    local.fake.ending.store(true, Ordering::SeqCst);
    local.share_ends(cx);
    for _ in 0..3 {
        local.settle(cx);
    }
    assert!(local.keeps(), "its files may still be there");
    assert_eq!(local.told(), [true]);
    local.fake.ending.store(false, Ordering::SeqCst);
    local.eventually_told(cx, &[true, false]);
    assert!(!local.keeps());
}

// ---- The notice's steps: nobody wakes the recording's task for them. ----

impl Local {
    /// Lets time pass for the recording's task, without waking it as [`Self::settle`] does.
    fn pass(&mut self, cx: &mut TestAppContext) {
        let a_while = std::time::Duration::from_millis(20);
        self.app
            .runtime
            .block_on(async { tokio::time::sleep(a_while).await });
        self.app.pump(cx);
    }

    fn pass_for(&mut self, cx: &mut TestAppContext, millis: u64) {
        let until = std::time::Instant::now() + std::time::Duration::from_millis(millis);
        while std::time::Instant::now() < until {
            self.pass(cx);
        }
    }

    fn pass_until(&mut self, cx: &mut TestAppContext, what: &str, done: impl Fn(&Local) -> bool) {
        until(what, || {
            self.pass(cx);
            done(self)
        });
    }

    fn leave(&mut self) {
        self.app
            .runtime
            .block_on(self.app.core.core.leave_voice())
            .expect("left");
    }

    /// A preview's player on the open dialog's replay.
    fn player(&self, cx: &mut TestAppContext) -> crate::local_replays::HeldPreview {
        let dialog = self.dialog(cx).expect("the dialog");
        let id = cx.read(|cx| {
            let trim = dialog.read(cx).trim().read(cx);
            trim.snapshot_id().expect("a snapshot").to_owned()
        });
        self.replays
            .open_preview(&id)
            .expect("held")
            .expect("opens")
    }
}

/// [`everyone`], told of, with a voice recorded.
fn recording_ana(cx: &mut TestAppContext) -> Local {
    let mut local = everyone(cx);
    local.eventually_told(cx, &[true]);
    local.fake.push_sound(person("u-ana"), 3);
    local
}

#[gpui_kit::test]
fn a_recording_that_stopped_on_an_error_keeps_the_notice_while_its_share_lasts(
    cx: &mut TestAppContext,
) {
    let mut local = recording_ana(cx);
    local.fake.fail();
    local.pass_for(cx, 1_200);
    assert!(local.fake.voice_files() > 0);
    assert!(local.keeps());
    assert_eq!(local.told(), [true]);
    local.fake.end_share();
    local.pass_until(cx, "nothing held", |local| !local.keeps());
}

#[gpui_kit::test]
fn a_recording_stopped_by_a_full_disk_keeps_the_notice_while_its_share_lasts(
    cx: &mut TestAppContext,
) {
    let mut local = recording_ana(cx);
    local.fake.fill_disk();
    local.pass_for(cx, 1_200);
    assert!(local.keeps());
    assert_eq!(local.told(), [true]);
    local.fake.end_share();
    local.pass_until(cx, "nothing held", |local| !local.keeps());
}

#[gpui_kit::test]
fn a_recording_that_ends_after_its_call_is_seen_to_end(cx: &mut TestAppContext) {
    let mut local = recording_ana(cx);
    local.leave();
    local.pass_for(cx, 700);
    local.fake.end_share();
    local.pass_until(cx, "nothing held", |local| !local.keeps());
}

#[gpui_kit::test]
fn a_recording_still_being_closed_after_its_call_is_followed_to_the_end(cx: &mut TestAppContext) {
    let mut local = recording_ana(cx);
    local.fake.ending.store(true, Ordering::SeqCst);
    local.leave();
    local.fake.end_share();
    local.pass_for(cx, 1_200);
    assert!(local.keeps(), "its files may still be there");
    local.fake.ending.store(false, Ordering::SeqCst);
    local.pass_until(cx, "nothing held", |local| !local.keeps());
}

#[gpui_kit::test]
fn a_player_keeps_the_notice_and_its_end_takes_it_back(cx: &mut TestAppContext) {
    let mut local = recording_ana(cx);
    local.open(cx);
    let player = local.player(cx);
    local.share_ends(cx);
    local.leave();
    local.pass_for(cx, 1_500);
    assert!(local.dialog(cx).is_none());
    assert!(local.fake.voice_files() > 0 && local.keeps());
    // A "no" still reaches what it holds.
    local.fake.refuse("u-ana");
    assert_eq!(local.fake.voice_files(), 0);
    drop(player);
    local.pass_until(cx, "nothing held", |local| !local.keeps());
}

#[gpui_kit::test]
fn a_call_in_another_room_is_not_told_of_the_voices_held_from_the_last(cx: &mut TestAppContext) {
    const OTHER: &str = "00000000-0000-4000-8000-0000000000c2";
    let mut local = recording_ana(cx);
    local.open(cx);
    let player = local.player(cx);
    local.share_ends(cx);
    local.leave();
    local.pass_for(cx, 700);
    local
        .app
        .runtime
        .block_on(local.app.core.core.join_voice(OTHER.into()))
        .expect("joined");
    local.call = *local.app.core.media.last_call.lock().unwrap();
    local.media(cx, LocalShare::Off);
    local.pass_for(cx, 1_200);
    assert!(local.keeps(), "the player still has them");
    // `told` also fails for any other room.
    assert_eq!(local.told(), [true, false]);
    drop(player);
    local.pass_until(cx, "nothing held", |local| !local.keeps());
}

#[gpui_kit::test]
fn a_range_moved_while_the_files_are_looked_at_is_looked_at_again(cx: &mut TestAppContext) {
    let mut local = everyone(cx);
    local.share_a_minute(cx);
    local.fake.push_sound_from(person("u-ana"), 1, 5);
    local.fake.push_sound_from(person("u-ben"), 45, 5);
    local.fake.leave_out("u-cam");
    local.open(cx);
    local.look_for_names(cx, "Ben\nNot included: Cam");
    let (reached, held) = std::sync::mpsc::channel();
    let (release, released) = std::sync::mpsc::channel::<()>();
    *local.fake.as_looked.lock().unwrap() = Some(Box::new(move || {
        let _ = reached.send(());
        let _ = released.recv_timeout(std::time::Duration::from_secs(10));
    }));
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(500));
    until("a look under way", || {
        local.settle(cx);
        held.try_recv().is_ok()
    });
    local.start_at(cx, 0.);
    drop(release);
    // No time passes here: only the look asked for again can bring the names.
    until("the names of the new range", || {
        local.settle(cx);
        local.notes(cx).voices.as_deref() == Some("Ana and Ben\nNot included: Cam")
    });
}

#[gpui_kit::test]
fn a_server_that_took_the_word_is_not_blamed_once_the_call_reconnects(cx: &mut TestAppContext) {
    let mut local = everyone(cx);
    local.fake.push_sound(Track::Mic, 3);
    local.open(cx);
    let nobody = |local: &Local, cx: &mut TestAppContext| {
        local.notes(cx).voices_off == Some(wording::NOBODY_ELSE_RECORDED)
    };
    local.look_until(cx, "nobody", nobody);
    let view = VoiceView {
        status: VoiceStatus::Reconnecting,
        ..Default::default()
    };
    local.app.core.core.ingest_media(local.call, view);
    local.app.pump(cx);
    assert!(!local.app.core.core.replay_voice_rules().accepted);
    for _ in 0..4 {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(500));
        local.settle(cx);
    }
    assert!(nobody(&local, cx), "{:?}", local.notes(cx));
}

#[gpui_kit::test]
fn a_server_not_told_yet_is_not_called_an_old_one(cx: &mut TestAppContext) {
    let mut local = sharing_saved(cx, |settings| settings.voice.record_voices = false);
    // The call reconnects as voices are switched on: the server can't be told now.
    let view = VoiceView {
        status: VoiceStatus::Reconnecting,
        ..Default::default()
    };
    local.app.core.core.ingest_media(local.call, view);
    local.app.pump(cx);
    local.set_voices(cx, true);
    local.wait(cx, "on", |fake| fake.voices_asked() == [true]);
    local.fake.share(3);
    local.settle(cx);
    local.fake.push_sound(Track::Mic, 3);
    local.open(cx);
    local.look_until(cx, "a reason", |local, cx| {
        local.notes(cx).voices_off.is_some()
    });
    assert_eq!(
        local.notes(cx).voices_off,
        Some(wording::VOICES_SERVER_NOT_TOLD)
    );
    assert!(local.told().is_empty());
}

#[gpui_kit::test]
fn voices_off_and_on_between_two_looks_are_said_and_the_preview_reopens(cx: &mut TestAppContext) {
    let mut local = everyone(cx);
    local.fake.push_sound(Track::Mic, 3);
    local.fake.push_sound(person("u-ana"), 3);
    local.open(cx);
    local.look_for_names(cx, "Ana");
    let (before, _) = local.preview(cx);
    local.set_voices(cx, false);
    local.wait(cx, "off", |fake| fake.voices_asked() == [true, false]);
    local.set_voices(cx, true);
    local.wait(cx, "on", |fake| fake.voices_asked() == [true, false, true]);
    local.look_until(cx, "the line", |local, cx| {
        local.removed(cx).as_deref() == Some(wording::VOICES_REMOVED)
    });
    let (after, voices) = local.preview(cx);
    assert!(before != after && !voices);
}

#[gpui_kit::test]
fn a_clip_that_keeps_losing_voices_fails_and_leaves_nothing(cx: &mut TestAppContext) {
    let mut local = everyone(cx);
    local.fake.real_writer.store(true, Ordering::SeqCst);
    local.fake.push_sound(person("u-ana"), 3);
    local.open(cx);
    local.look_for_names(cx, "Ana");
    local.fake.forgotten_writes.store(10, Ordering::SeqCst);
    local.send(cx, ClipDestination::Library);
    local.wait(cx, "the tries", |fake| {
        fake.writes.load(Ordering::SeqCst) >= 4
    });
    for _ in 0..50 {
        local.settle(cx);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(local.fake.writes.load(Ordering::SeqCst), 4);
    assert_eq!((local.registers(), local.uploads()), (0, 0));
    assert_eq!(local.clip_files(), 0);
}
