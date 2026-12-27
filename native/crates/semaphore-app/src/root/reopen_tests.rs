//! #1415 through the app: what the shell draws in the middle column decides what core reads. The
//! session is the real one (`started`), over core's fake server.

use super::inbox::tests::{AppRig, app_rig_sized};
use super::server::tests::{TestClock, TestSecrets};
use crate::conversation::reopen_tests::common::{CHANNEL, Rig, history, new_message};
use crate::conversation::reopen_tests::{fake_server, fake_server_on, marks, ready};
use crate::runtime::Exec;
use core::prelude::v1::test;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::*;
use semaphore_net::{ClientInfo, HttpBackend};
use std::sync::Arc;

pub(super) struct App {
    pub(super) core: Rig,
    pub(super) app: AppRig,
    /// The runtime core's commands are queued on: they run when `pump` polls it.
    pub(super) runtime: tokio::runtime::Runtime,
}

/// Signed in, with the app's own pane and shell, on the channel.
pub(super) fn app(cx: &mut TestAppContext, width: f32) -> App {
    app_over(cx, width, fake_server(10, 9, 0), None, |_| {}, |_| {})
}

/// [`app`] over `rig`, started with `saved` already in the settings.
pub(super) fn app_over(
    cx: &mut TestAppContext,
    width: f32,
    rig: Rig,
    server_url: Option<&str>,
    saved: impl FnOnce(&mut crate::settings::Settings),
    served: impl FnOnce(&mut crate::services::Services),
) -> App {
    rig.backend.set_messages(history("m", 10));
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("the exec runtime");
    let core = runtime.block_on(ready(rig));
    let app = app_rig_sized(cx, size(px(width), px(800.)), false);
    let activity = Arc::new(crate::runtime::Activity::default());
    let (mut services, _) = crate::services::test_services(
        HttpBackend::new(Arc::new(TestSecrets), ClientInfo::desktop()),
        Arc::new(TestClock),
        activity.clone(),
    );
    if let Some(url) = server_url {
        use semaphore_core::backend::SessionBackend as _;
        services.backend.set_server_url(url.into());
    }
    services.core = Arc::new(core.core.clone());
    services.exec = Exec::new(runtime.handle().clone(), activity);
    // Nothing a test writes lands in the source tree.
    services.data_dir = std::env::temp_dir().join("semaphore-app-reopen-tests");
    served(&mut services);
    cx.update_window(app.window, |_, window, cx| {
        app.root.update(cx, |root, cx| {
            // A test never reaches outside: started as it is, the app would fetch OpenH264.
            root.update_settings(cx, |settings| {
                settings.voice.openh264 = false;
                saved(settings);
            });
            root.started(services, window, cx)
        });
    })
    .expect("window");
    let mut app = App { core, app, runtime };
    app.pump(cx);
    // As the window's activation observer does in the app.
    app.core.core.set_focused(true);
    app.go(cx, &format!("/community/comm/channel/{CHANNEL}"));
    app
}

impl App {
    pub(super) fn pump(&mut self, cx: &mut TestAppContext) {
        for _ in 0..6 {
            self.runtime.block_on(async {
                for _ in 0..16 {
                    tokio::task::yield_now().await;
                }
                self.core.core.run_until_idle().await;
            });
            cx.run_until_parked();
            for event in self.core.events.take() {
                let server = semaphore_ui::kit::story_server();
                cx.update(|cx| semaphore_ui::kit::emit_core_event(&server, &event, cx));
            }
            cx.update_window(self.app.window, |_, window, cx| window.render_frame(cx))
                .expect("window");
            cx.run_until_parked();
        }
    }

    pub(super) fn go(&mut self, cx: &mut TestAppContext, path: &str) {
        let route = semaphore_ui::nav::Route::parse(path);
        let shell = self.app.root.read_with(cx, |root, _| root.shell.clone());
        shell
            .expect("the shell")
            .update(cx, |shell, cx| shell.navigate(route, cx));
        self.pump(cx);
    }

    fn arrives(&mut self, cx: &mut TestAppContext, id: &str) {
        self.core.core.ingest(new_message(id, "someone", id));
        self.pump(cx);
    }
}

#[gpui_kit::test]
fn a_screen_drawn_over_the_channel_reads_nothing(cx: &mut TestAppContext) {
    for path in ["/settings", "/friends"] {
        let mut app = app(cx, 900.);
        assert_eq!(
            marks(&app.core),
            ["m-9"],
            "{path}: the channel is on screen"
        );
        app.go(cx, path);
        app.arrives(cx, "new-1");
        assert_eq!(marks(&app.core), ["m-9"], "{path}");
    }
}

#[gpui_kit::test]
fn a_phones_channel_list_reads_nothing(cx: &mut TestAppContext) {
    let mut app = app(cx, 390.);
    assert_eq!(marks(&app.core), ["m-9"]);
    cx.update_window(app.app.window, |_, window, cx| {
        window.click("phone-back", cx)
    })
    .expect("window");
    app.pump(cx);
    app.arrives(cx, "new-1");
    assert_eq!(marks(&app.core), ["m-9"]);
}

/// #1243: a pick from the app's picker is kept for this server and account, and the next pane
/// (after a restart or a sign-in) starts with it.
#[gpui_kit::test]
fn a_picked_emoji_is_recently_used_in_the_settings_and_in_the_next_pane(cx: &mut TestAppContext) {
    use semaphore_core::backend::SessionBackend as _;

    let mut app = app(cx, 900.);
    app.app.root.read_with(cx, |root, cx| {
        let backend = root.services(cx).expect("services").backend.clone();
        backend.set_server_url("https://a.example".into());
    });
    // The second of "Frequently Used", then the first again from there.
    app.pick(cx, &["right", "enter"]);
    let kept = app.app.root.read_with(cx, |root, cx| root.recent_emoji(cx));
    assert_eq!(kept, ["\u{1F44E}"]);
    // The keyboard now starts on it, in "Recently used".
    app.pick(cx, &["enter"]);
    app.pick(cx, &["down", "enter"]);
    let kept = app.app.root.read_with(cx, |root, cx| root.recent_emoji(cx));
    assert_eq!(kept, ["\u{1F44D}", "\u{1F44E}"]);
    app.app.root.read_with(cx, |root, _| {
        assert_eq!(
            root.settings().recent_emoji.values().collect::<Vec<_>>(),
            [&kept]
        );
    });
    let next = cx
        .update_window(app.app.window, |_, window, cx| {
            app.app.root.update(cx, |root, cx| {
                root.build_pane(window, cx);
                let pane = root.pane(cx).expect("the pane");
                pane.read(cx).recent_emoji.clone()
            })
        })
        .expect("window");
    assert_eq!(next, kept);
}

impl App {
    /// Opens the reaction picker, presses `keys` in it.
    fn pick(&mut self, cx: &mut TestAppContext, keys: &[&str]) {
        cx.update_window(self.app.window, |_, window, cx| {
            let pane = self.app.root.read(cx).pane(cx).expect("the pane");
            pane.update(cx, |pane, cx| {
                let what = crate::conversation::PickFor::React {
                    message_id: "m-9".into(),
                };
                pane.open_picker(what, point(px(100.), px(100.)), window, cx)
            });
            window.render_frame(cx);
            for key in keys {
                window.press(key, cx);
                window.render_frame(cx);
            }
        })
        .expect("window");
        self.pump(cx);
    }
}

/// An app signed in to a server, keeping its settings in a fresh directory of its own.
fn saving_app(cx: &mut TestAppContext, name: &str) -> (App, std::path::PathBuf) {
    use semaphore_core::backend::SessionBackend as _;

    let dir = std::env::temp_dir().join(format!("semaphore-recent-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let app = app(cx, 900.);
    app.app.root.update(cx, |root, cx| {
        let backend = root.services(cx).expect("services").backend.clone();
        backend.set_server_url("https://a.example".into());
        root.settings = crate::settings::SettingsStore::load(&dir);
    });
    (app, dir.join(crate::settings::SETTINGS_FILE))
}

/// The recent lists in the settings file, if one was written.
fn written(file: &std::path::Path) -> Vec<Vec<String>> {
    let store = crate::settings::SettingsStore::load(file.parent().unwrap());
    store.get().recent_emoji.values().cloned().collect()
}

/// Past the debounced save's wait.
fn save_timer_runs(cx: &mut TestAppContext) {
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(3));
    cx.run_until_parked();
}

#[gpui_kit::test]
fn a_pick_is_saved_later_and_one_still_waiting_is_saved_at_quit(cx: &mut TestAppContext) {
    let (mut app, file) = saving_app(cx, "quit");
    app.pick(cx, &["enter"]);
    assert!(!file.exists(), "not written as the pick is made");
    app.app.root.update(cx, |root, cx| root.shutdown(cx));
    assert_eq!(written(&file), [["\u{1F44D}"]]);
}

#[gpui_kit::test]
fn a_waiting_recent_emoji_save_outlives_a_sign_out(cx: &mut TestAppContext) {
    let (mut app, file) = saving_app(cx, "sign-out");
    app.pick(cx, &["enter"]);
    assert!(!file.exists(), "not written as the pick is made");
    app.runtime
        .block_on(app.core.core.sign_out())
        .expect("signed out");
    app.pump(cx);
    save_timer_runs(cx);
    assert_eq!(written(&file), [["\u{1F44D}"]]);
}

#[gpui_kit::test]
fn a_pick_that_changes_nothing_writes_nothing(cx: &mut TestAppContext) {
    let (mut app, file) = saving_app(cx, "unchanged");
    app.pick(cx, &["enter"]);
    save_timer_runs(cx);
    std::fs::remove_file(&file).expect("written after the wait");
    // The first of "Recently used" again.
    app.pick(cx, &["enter"]);
    save_timer_runs(cx);
    app.app.root.update(cx, |root, cx| root.shutdown(cx));
    assert!(!file.exists());
}

/// Avatars are looked up by server and file: another server's same file id is not this one's.
#[gpui_kit::test]
fn an_avatar_is_the_drawn_servers_file(cx: &mut TestAppContext) {
    use semaphore_core::servers::ServerId;
    let _app = app(cx, 900.);
    let here = semaphore_ui::kit::story_server();
    let there = ServerId::try_from("00000000000000b0".to_owned()).unwrap();
    let store = crate::files::store();
    let path = crate::files::file_path(&here, "avatar-of-two", false);
    let mut png = Vec::new();
    image::RgbaImage::new(1, 1)
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
    assert!(store.begin(&path));
    assert_eq!(store.finish(&path, Ok(png)), crate::files::Stored::Kept);
    cx.update(|cx| {
        let images = cx.global::<semaphore_ui::kit::AvatarImages>();
        assert_eq!(
            images.get("avatar-of-two"),
            Some(Resource::Embedded(path.clone().into()))
        );
        assert_eq!((images.resolve)(&there, "avatar-of-two"), None);
    });
}

/// An app whose core has an engine that records what it's asked.
fn sound_app(cx: &mut TestAppContext, saved: impl FnOnce(&mut crate::settings::Settings)) -> App {
    let rig = fake_server_on(Rig::with_media(), 10, 9, 0);
    app_over(cx, 900., rig, Some("https://a.example"), saved, |_| {})
}

fn asked(app: &App, prefix: &str) -> Vec<String> {
    let calls = app.core.media.calls.lock().unwrap();
    calls
        .iter()
        .filter(|call| call.starts_with(prefix))
        .cloned()
        .collect()
}

/// #1309: what was saved on this device reaches core, and its engine, at start.
#[gpui_kit::test]
fn the_saved_soundboard_choices_reach_core_at_start(cx: &mut TestAppContext) {
    let app = sound_app(cx, |settings| {
        settings.voice.soundboard_volume = 40;
        settings.soundboard_muted.insert("u-ann".into());
    });
    assert!(app.core.core.soundboard_muted().contains("u-ann"));
    assert_eq!(asked(&app, "board-muted"), ["board-muted u-ann true"]);
    assert_eq!(asked(&app, "board-volume"), ["board-volume 40"]);
}

#[gpui_kit::test]
fn the_menus_mute_soundboard_is_saved_and_reaches_core(cx: &mut TestAppContext) {
    use semaphore_ui::voice::ParticipantMenuEvent;
    let mut app = sound_app(cx, |_| {});
    app.core.core.channels("comm".into());
    app.pump(cx);
    app.runtime
        .block_on(app.core.core.join_voice(CHANNEL.into()))
        .expect("joined");
    let call = *app.core.media.last_call.lock().unwrap();
    app.core.core.ingest_media(
        call,
        semaphore_core::model::VoiceView {
            status: semaphore_core::model::VoiceStatus::Connected,
            participants: vec![semaphore_core::model::ParticipantView {
                identity: "u-ann".into(),
                user: semaphore_core::model::UserView {
                    id: "u-ann".into(),
                    username: "ann".into(),
                    display_name: None,
                    avatar_file_id: None,
                },
                ..Default::default()
            }],
            ..Default::default()
        },
    );
    app.pump(cx);
    let menu = cx
        .update_window(app.app.window, |_, window, cx| {
            app.app.root.update(cx, |root, cx| {
                root.open_participant_menu("u-ann".into(), Point::default(), window, cx);
                let server = root.server_root.read(cx);
                server.calls.menu.as_ref().expect("the menu").0.clone()
            })
        })
        .expect("window");
    for muted in [true, false] {
        cx.update(|cx| {
            menu.update(cx, |_, cx| {
                cx.emit(ParticipantMenuEvent::MuteSoundboard {
                    user_id: "u-ann".into(),
                    muted,
                })
            })
        });
        app.pump(cx);
        let saved = app.app.root.read_with(cx, |root, cx| {
            let account = root.people(cx).expect("signed in");
            assert!(account.scope.starts_with("https://a.example "));
            root.settings
                .get()
                .soundboard_muted_of(&account)
                .contains("u-ann")
        });
        assert_eq!(saved, muted);
        assert_eq!(app.core.core.soundboard_muted().contains("u-ann"), muted);
        assert_eq!(
            asked(&app, "board-muted").last(),
            Some(&format!("board-muted u-ann {muted}"))
        );
    }
}

/// A join the engine drops for a reason it names is an ending with its own words, not a failed
/// join.
#[gpui_kit::test]
fn a_join_dropped_for_a_named_reason_shows_that_endings_notice(cx: &mut TestAppContext) {
    let mut app = sound_app(cx, |_| {});
    app.core.core.channels("comm".into());
    app.pump(cx);
    *app.core.media.report_during_connect.lock().unwrap() =
        Some(semaphore_core::model::VoiceView {
            status: semaphore_core::model::VoiceStatus::Disconnected,
            error: Some("DuplicateIdentity".into()),
            ..Default::default()
        });
    cx.update_window(app.app.window, |_, window, cx| {
        app.app.root.update(cx, |root, cx| {
            root.join_from_card(CHANNEL.into(), window, cx)
        })
    })
    .expect("window");
    app.pump(cx);
    assert_eq!(
        app.app
            .root
            .read_with(cx, |root, _| root.voice_notice())
            .as_deref(),
        Some("You joined from another device")
    );
}

/// Core keeps no timer: the app draws the call again when my timeout's time passes.
#[gpui_kit::test]
fn the_call_is_drawn_again_when_my_timeout_passes(cx: &mut TestAppContext) {
    let rig = fake_server_on(Rig::with_media(), 10, 9, 0);
    // The rig's clock starts at 1 000 s.
    *rig.backend.capabilities.lock().unwrap() = Some(serde_json::json!({
        "communityId": "comm",
        "channels": [{
            "channelId": CHANNEL, "view": true, "post": true, "attach": true, "react": true,
            "threadReply": true, "connect": true, "speak": false, "video": true, "share": true,
            "managePermissions": false, "postingRoleNames": [],
            "pin": true, "deleteAny": true, "seeRemoved": true, "restricted": false,
            "timedOutUntil": "1970-01-01T00:20:00.000Z",
        }],
    }));
    let mut app = app_over(cx, 900., rig, None, |_| {}, |_| {});
    let clock = app.core.clock.clone();
    app.core.core.channels("comm".into());
    app.pump(cx);
    app.runtime
        .block_on(app.core.core.join_voice(CHANNEL.into()))
        .expect("joined");
    app.pump(cx);
    app.app.root.update(cx, |root, cx| root.refresh_stage(cx));
    // The call view's copy of the call: only a refresh changes it.
    let shown = |app: &App, cx: &mut TestAppContext| {
        app.app.root.read_with(cx, |root, cx| {
            let stage = root.stage.as_ref().expect("the call view");
            stage.read(cx).model().timed_out_until.clone()
        })
    };
    assert!(shown(&app, cx).is_some(), "the timeout runs");

    clock.advance(200_000);
    // The app's test clock reads 0, so its timer is set for the whole 1 200 s.
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(1_200));
    cx.run_until_parked();
    assert_eq!(shown(&app, cx), None, "drawn again, with nothing from core");
}

/// A connected call with push to talk on, in the app.
pub(super) fn talking_call(cx: &mut TestAppContext) -> App {
    let mut app = sound_app(cx, |settings| {
        settings.voice.input_mode = crate::settings::InputMode::PushToTalk;
    });
    app.core.core.channels("comm".into());
    app.pump(cx);
    app.runtime
        .block_on(app.core.core.join_voice(CHANNEL.into()))
        .expect("joined");
    app.pump(cx);
    app.app.root.update(cx, |root, cx| root.refresh_stage(cx));
    app
}

/// What the call view's mic button does now.
fn mic_of(app: &App, cx: &mut TestAppContext) -> semaphore_core::model::CallControl {
    app.app.root.read_with(cx, |root, cx| {
        let stage = root.stage.as_ref().expect("the call view");
        stage.read(cx).model().controls().expect("a call").mic
    })
}

/// A rejoin keeps push to talk's button: a press must not mute.
#[gpui_kit::test]
fn rejoining_with_push_to_talk_the_mic_stays_a_hold_button(cx: &mut TestAppContext) {
    let app = talking_call(cx);
    let call = *app.core.media.last_call.lock().unwrap();
    app.core.core.ingest_media(
        call,
        semaphore_core::model::VoiceView {
            status: semaphore_core::model::VoiceStatus::Reconnecting,
            ..Default::default()
        },
    );
    app.app.root.update(cx, |root, cx| root.refresh_stage(cx));
    let mic = mic_of(&app, cx);
    assert_eq!(mic.action, semaphore_core::model::ControlAction::Hold);
    assert_eq!(
        mic.reason_text.as_deref(),
        Some("Reconnecting voice\u{2026}")
    );
}

/// The engine is left holding nothing when the button stops being a hold under a hold.
#[gpui_kit::test]
fn a_device_lost_during_a_hold_releases_it(cx: &mut TestAppContext) {
    let app = talking_call(cx);
    let engine = app
        .app
        .root
        .read_with(cx, |root, _| root.voice.as_ref().unwrap().engine.clone());
    // The call view's mouse hold goes straight to the engine.
    engine.set_ptt_pressed(true);
    for error in [Some("microphone: gone".to_owned()), None] {
        app.app.root.update(cx, |root, cx| {
            root.test_audio_error = error.clone();
            root.refresh_stage(cx);
        });
        assert!(!engine.ptt_pressed(), "{error:?}");
    }
}

/// #1270: the menu's "Remove from call" asks first, then takes them out; the confirm goes when
/// they leave the call unanswered (#1274: and when they turn out to be out of reach).
#[gpui_kit::test]
fn the_menus_remove_from_call_asks_first(cx: &mut TestAppContext) {
    use semaphore_ui::voice::ParticipantMenuEvent;
    let mut app = sound_app(cx, |_| {});
    *app.core.backend.actions.role_actions.lock().unwrap() = vec!["MUTE_PARTICIPANT"];
    // The open channel already read your roles.
    app.core
        .core
        .ingest(semaphore_core::realtime::RealtimeEvent::Event {
            name: "roleUpdated".into(),
            payload: serde_json::json!({ "communityId": "comm", "roleId": "r1", "roleName": "r" }),
        });
    app.core.core.channels("comm".into());
    app.pump(cx);
    app.runtime
        .block_on(app.core.core.join_voice(CHANNEL.into()))
        .expect("joined");
    let call = *app.core.media.last_call.lock().unwrap();
    let zed = semaphore_core::model::ParticipantView {
        identity: "u-zed".into(),
        user: semaphore_core::model::UserView {
            id: "u-zed".into(),
            username: "zed".into(),
            display_name: None,
            avatar_file_id: None,
        },
        ..Default::default()
    };
    let report =
        |people: Vec<semaphore_core::model::ParticipantView>| semaphore_core::model::VoiceView {
            status: semaphore_core::model::VoiceStatus::Connected,
            participants: people,
            ..Default::default()
        };
    app.core.core.ingest_media(call, report(vec![zed.clone()]));
    app.core.core.voice_moderation_caps(CHANNEL.into());
    app.pump(cx);

    let ask = |app: &mut App, cx: &mut TestAppContext| {
        cx.update_window(app.app.window, |_, window, cx| {
            app.app.root.update(cx, |root, cx| {
                root.open_participant_menu("u-zed".into(), Point::default(), window, cx);
                let server = root.server_root.read(cx);
                let menu = server.calls.menu.as_ref().expect("the menu").0.clone();
                menu.update(cx, |_, cx| {
                    cx.emit(ParticipantMenuEvent::RemoveFromCall {
                        identity: "u-zed".into(),
                        name: "zed".into(),
                    })
                });
            })
        })
        .expect("window");
        app.pump(cx);
    };
    let open = |app: &App, cx: &mut TestAppContext| {
        app.app.root.read_with(cx, |root, cx| {
            root.server_root.read(cx).calls.removal.is_some()
        })
    };
    let removed = |app: &App| {
        let calls = app.core.backend.w4.calls();
        calls.iter().filter(|c| c.starts_with("remove ")).count()
    };

    ask(&mut app, cx);
    assert!(open(&app, cx));
    assert_eq!(removed(&app), 0, "nothing before the confirm");
    // They leave on their own: the question goes with them.

    app.core.core.ingest_media(call, report(Vec::new()));
    app.pump(cx);
    assert!(!open(&app, cx));

    app.core.core.ingest_media(call, report(vec![zed.clone()]));
    app.pump(cx);
    ask(&mut app, cx);
    cx.update_window(app.app.window, |_, window, cx| {
        window.render_frame(cx);
        window.click("confirm-run", cx);
    })
    .expect("window");
    app.pump(cx);
    assert_eq!(removed(&app), 1);
    assert!(!open(&app, cx));

    // The server refuses: the question stays with the reason, even once the reread of presence
    // says they're out of reach.
    let press = |app: &mut App, cx: &mut TestAppContext| {
        cx.update_window(app.app.window, |_, window, cx| {
            window.render_frame(cx);
            window.click("confirm-run", cx);
        })
        .expect("window");
        app.pump(cx);
    };
    app.core.backend.w4.fail_next(
        "remove",
        semaphore_core::backend::BackendError {
            status: 403,
            code: semaphore_wire::enums::ErrorCode::Unknown("FORBIDDEN".into()),
            message: "You can only remove someone you outrank".into(),
            retryable: false,
            retry_after_ms: None,
        },
    );
    ask(&mut app, cx);
    press(&mut app, cx);
    app.core.core.ingest_media(call, report(Vec::new()));
    app.pump(cx);
    assert!(open(&app, cx), "a refusal is kept until it is read");
    cx.update_window(app.app.window, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("confirm-error").is_some());
        window.click("confirm-cancel", cx);
    })
    .expect("window");
    app.pump(cx);
    assert!(!open(&app, cx));

    // An unanswered question goes once the right does.
    app.core.core.ingest_media(call, report(vec![zed.clone()]));
    app.pump(cx);
    ask(&mut app, cx);
    *app.core.backend.actions.role_actions.lock().unwrap() = Vec::new();
    app.core
        .core
        .ingest(semaphore_core::realtime::RealtimeEvent::Event {
            name: "roleUpdated".into(),
            payload: serde_json::json!({ "communityId": "comm", "roleId": "r1", "roleName": "r" }),
        });
    app.pump(cx);
    app.pump(cx);
    assert!(!open(&app, cx), "the right is gone");

    // The question is for the room it was asked in.
    *app.core.backend.actions.role_actions.lock().unwrap() = vec!["MUTE_PARTICIPANT"];
    app.core
        .core
        .ingest(semaphore_core::realtime::RealtimeEvent::Event {
            name: "roleUpdated".into(),
            payload: serde_json::json!({ "communityId": "comm", "roleId": "r1", "roleName": "r" }),
        });
    app.runtime
        .block_on(app.core.core.join_voice(CHANNEL.into()))
        .expect("joined");
    let call = *app.core.media.last_call.lock().unwrap();
    app.core.core.ingest_media(call, report(vec![zed.clone()]));
    app.core.core.voice_moderation_caps(CHANNEL.into());
    app.pump(cx);
    ask(&mut app, cx);
    assert!(open(&app, cx));
    app.runtime
        .block_on(app.core.core.join_voice("vc-other".into()))
        .expect("joined the other room");
    let call = *app.core.media.last_call.lock().unwrap();
    app.core.core.ingest_media(call, report(vec![zed]));
    app.core.core.voice_moderation_caps("vc-other".into());
    app.pump(cx);
    assert!(!open(&app, cx), "the call changed rooms");
}

/// A sign-out during a call, with a capture dialog, a "Remove from call" question and a voice
/// channel's pre-join up: none of it is left for the next session.
#[gpui_kit::test]
fn a_sign_out_clears_the_call_capture_and_pre_join(cx: &mut TestAppContext) {
    use semaphore_ui::voice::ParticipantMenuEvent;
    let rig = fake_server_on(Rig::with_media(), 10, 9, 0);
    rig.backend
        .channels
        .lock()
        .unwrap()
        .push(serde_json::json!({
            "id": "lounge", "name": "lounge", "communityId": "comm", "type": "VOICE", "position": 2,
            "slowmodeSeconds": 0, "preset": "PUBLIC", "isPrivate": false,
            "createdAt": "2026-09-22T18:00:00.000Z",
        }));
    let mut app = app_over(cx, 900., rig, Some("https://a.example"), |_| {}, |_| {});
    *app.core.backend.actions.role_actions.lock().unwrap() = vec!["MUTE_PARTICIPANT"];
    app.core
        .core
        .ingest(semaphore_core::realtime::RealtimeEvent::Event {
            name: "roleUpdated".into(),
            payload: serde_json::json!({ "communityId": "comm", "roleId": "r1", "roleName": "r" }),
        });
    app.core.core.channels("comm".into());
    app.pump(cx);
    app.runtime
        .block_on(app.core.core.join_voice(CHANNEL.into()))
        .expect("joined");
    let call = *app.core.media.last_call.lock().unwrap();
    app.core.core.ingest_media(
        call,
        semaphore_core::model::VoiceView {
            status: semaphore_core::model::VoiceStatus::Connected,
            participants: vec![semaphore_core::model::ParticipantView {
                identity: "u-zed".into(),
                user: semaphore_core::model::UserView {
                    id: "u-zed".into(),
                    username: "zed".into(),
                    display_name: None,
                    avatar_file_id: None,
                },
                ..Default::default()
            }],
            ..Default::default()
        },
    );
    app.core.core.voice_moderation_caps(CHANNEL.into());
    app.pump(cx);
    app.go(cx, "/community/comm/channel/lounge");
    let menu = cx
        .update_window(app.app.window, |_, window, cx| {
            app.app.root.update(cx, |root, cx| {
                root.open_capture(window, cx);
                root.open_participant_menu("u-zed".into(), Point::default(), window, cx);
                let server = root.server_root.read(cx);
                server.calls.menu.as_ref().expect("the menu").0.clone()
            })
        })
        .expect("window");
    cx.update(|cx| {
        menu.update(cx, |_, cx| {
            cx.emit(ParticipantMenuEvent::RemoveFromCall {
                identity: "u-zed".into(),
                name: "zed".into(),
            })
        })
    });
    app.pump(cx);
    cx.update_window(app.app.window, |_, window, cx| {
        app.app.root.update(cx, |root, cx| {
            root.open_participant_menu("u-zed".into(), Point::default(), window, cx)
        })
    })
    .expect("window");
    app.pump(cx);

    let left = |app: &App, cx: &mut TestAppContext| {
        app.app.root.read_with(cx, |root, cx| {
            let server = root.server_root.read(cx);
            [
                ("menu", server.calls.menu.is_some()),
                ("removal", server.calls.removal.is_some()),
                ("capture", !server.replay_overlays().is_empty()),
                ("pre-join", server.prejoin.room().is_some()),
            ]
            .into_iter()
            .filter_map(|(name, on)| on.then_some(name))
            .collect::<Vec<_>>()
        })
    };
    assert_eq!(left(&app, cx), ["menu", "removal", "capture", "pre-join"]);

    app.runtime
        .block_on(app.core.core.sign_out())
        .expect("signed out");
    app.pump(cx);
    assert_eq!(left(&app, cx), Vec::<&str>::new());
}

/// #1274 from HTTP: the server's `canModerate` reaches the menu. A moderator of the same rank as
/// one person in the room and above the other gets the rows on the second only.
#[test]
fn the_servers_can_moderate_reaches_the_menu() {
    use crate::conversation::reopen_tests::common::FakeMedia;
    use semaphore_core::backend::SessionBackend as _;
    use semaphore_fake_server::{FakeServer, ScenarioSource, entity_uuid};
    let net = crate::runtime::net_runtime();
    let server = net
        .block_on(FakeServer::start(ScenarioSource::Named("showcase")))
        .expect("the scenario loads");
    // `mods`, as dropbear is; pri is a plain member.
    server.sign_in_as("grace", &entity_uuid("u-grace"));
    let backend = HttpBackend::new(Arc::new(TestSecrets), ClientInfo::desktop());
    backend.set_server_url(server.base_url());
    let realtime = semaphore_net::SocketRealtime::new(
        semaphore_net::socket::SocketConfig::new("unused"),
        backend.clone(),
    );
    let core = semaphore_core::Core::with_services(
        Arc::new(TestClock),
        Arc::new(Quiet),
        semaphore_core::Services {
            backend: Arc::new(backend),
            realtime: realtime.clone(),
            media: Some(Arc::new(FakeMedia::default())),
        },
    );
    realtime.attach(core.clone());
    let driver = core.clone();
    net.spawn(async move { driver.drive().await });
    net.block_on(core.sign_in(server.base_url(), "grace".into(), "pw".into()))
        .expect("signed in");
    let channel = entity_uuid("vc-squad");
    let community = entity_uuid("c-couch");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    // The room's community comes from its channel list: read it before joining.
    while core.channels(community.clone()).is_empty() {
        assert!(std::time::Instant::now() < deadline, "no channels");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    net.block_on(core.join_voice(channel.clone()))
        .expect("joined");

    let (equal, below) = (entity_uuid("u-marcus"), entity_uuid("u-priya"));
    let menu = |who: &str| super::calls::call_menu_model(&core, &core.voice(), who, 0);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    // Presence, the rights and the roles arrive one by one.
    loop {
        // What opening a menu does.
        core.reread_voice_presence(channel.clone());
        let (marcus, priya) = (menu(&equal), menu(&below));
        if let (Some(marcus), Some(priya)) = (&marcus, &priya)
            && marcus.participant.can_moderate == Some(false)
            && priya.participant.can_moderate == Some(true)
            && priya.shows_server_mute()
            && priya.shows_remove_from_call()
            && priya.shows_kick()
        {
            assert!(!marcus.shows_server_mute());
            assert!(!marcus.shows_remove_from_call());
            assert!(!marcus.shows_kick());
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "marcus {marcus:?}\npriya {priya:?}"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

struct Quiet;
impl semaphore_core::platform::EventSink for Quiet {
    fn on_event(&self, _: semaphore_core::CoreEvent) {}
}

#[gpui_kit::test]
fn the_soundboard_volume_in_settings_is_saved_and_reaches_core(cx: &mut TestAppContext) {
    use semaphore_ui::settings::{SettingsTab, VoiceSettingsEvent};
    let mut app = sound_app(cx, |_| {});
    app.app.root.update(cx, |root, cx| {
        root.open_settings(SettingsTab::VoiceVideo, cx)
    });
    app.pump(cx);
    let voice = app.app.root.read_with(cx, |root, cx| {
        let screen = root.account.settings.as_ref().expect("settings");
        screen.read(cx).voice()
    });
    let mut state = voice.read_with(cx, |voice, _| voice.state().clone());
    state.soundboard_volume = 25;
    voice.update(cx, |_, cx| cx.emit(VoiceSettingsEvent::Changed(state)));
    app.pump(cx);
    let saved = app
        .app
        .root
        .read_with(cx, |root, _| root.settings.get().voice.soundboard_volume);
    assert_eq!(saved, 25);
    assert_eq!(
        asked(&app, "board-volume").last(),
        Some(&"board-volume 25".to_owned())
    );
}

/// With the shell up, the notice is in the frame's banner row.
#[gpui_kit::test]
fn the_shell_says_that_settings_were_not_saved(cx: &mut TestAppContext) {
    let (app, file) = saving_app(cx, "notice");
    let dir = file.parent().unwrap().to_owned();
    // Every write fails: a file where the settings' directory was.
    std::fs::remove_dir_all(&dir).unwrap();
    std::fs::write(&dir, "in the way").unwrap();
    app.app.root.update(cx, |root, cx| {
        root.update_settings(cx, |settings| settings.close_to_tray = false)
    });
    save_timer_runs(cx);
    cx.update_window(app.app.window, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("app-frame-banner").is_some());
        assert!(window.try_find("settings-notice").is_some());
        window.click("settings-alert-dismiss", cx);
        window.render_frame(cx);
        assert!(window.try_find("settings-notice").is_none());
    })
    .expect("window");
    let _ = std::fs::remove_file(&dir);
}

/// A system picker with a choice it can repeat (#1034), counting what it's told to forget.
#[derive(Default)]
struct RepeatingPicker {
    nothing_to_repeat: bool,
    forgotten: std::sync::atomic::AtomicUsize,
}

impl semaphore_core::platform::ScreenCapture for RepeatingPicker {
    fn picker(&self) -> semaphore_core::platform::PickerKind {
        semaphore_core::platform::PickerKind::System
    }
    fn sources(
        &self,
        _thumbnail_px: u32,
    ) -> Result<Vec<semaphore_core::platform::CaptureSource>, semaphore_core::platform::CoreError>
    {
        Ok(Vec::new())
    }
    fn can_repeat(&self) -> bool {
        !self.nothing_to_repeat
    }
    fn forget_pick(&self) {
        self.forgotten
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }
}

fn picking_app(cx: &mut TestAppContext, picker: Arc<RepeatingPicker>) -> App {
    let app = app(cx, 900.);
    app.app.root.update(cx, |root, cx| {
        root.server_root.update(cx, |server, _| {
            let services = server.services.as_mut().expect("services");
            std::rc::Rc::get_mut(services)
                .expect("no other holder")
                .screens = picker;
        });
    });
    app
}

/// What the share dialog offers to repeat, opened as the bar's button asks for it.
fn offered(app: &App, cx: &mut TestAppContext) -> Option<bool> {
    cx.update_window(app.app.window, |_, window, cx| {
        app.app.root.update(cx, |root, cx| {
            let kind = semaphore_core::platform::PickerKind::System;
            root.voice_request(
                crate::voice::VoiceRequest::OpenShareDialog(kind),
                window,
                cx,
            );
            root.share.as_ref().expect("the share dialog").portal_again
        })
    })
    .expect("window")
}

#[gpui_kit::test]
fn the_share_dialog_offers_the_last_system_choice_only_when_there_is_one(cx: &mut TestAppContext) {
    let app = picking_app(cx, Arc::default());
    assert_eq!(offered(&app, cx), Some(true));
    let app = picking_app(
        cx,
        Arc::new(RepeatingPicker {
            nothing_to_repeat: true,
            ..Default::default()
        }),
    );
    assert_eq!(offered(&app, cx), None);
}

#[gpui_kit::test]
fn signing_out_forgets_the_system_choice(cx: &mut TestAppContext) {
    let picker = Arc::new(RepeatingPicker::default());
    let mut app = picking_app(cx, picker.clone());
    let forgotten = || picker.forgotten.load(std::sync::atomic::Ordering::SeqCst);
    assert_eq!(forgotten(), 0);
    app.runtime
        .block_on(app.core.core.sign_out())
        .expect("signed out");
    app.pump(cx);
    assert!(forgotten() >= 1);
}

/// Signs out, and in again as `user` on the same address.
fn change_account(app: &mut App, cx: &mut TestAppContext, user: &str) {
    app.runtime
        .block_on(app.core.core.sign_out())
        .expect("signed out");
    app.pump(cx);
    app.core.backend.w3.answer(
        "profile",
        crate::conversation::reopen_tests::common::user_json(user),
    );
    app.runtime
        .block_on(
            app.core
                .core
                .sign_in("http://server".into(), user.into(), "pw".into()),
        )
        .expect("signed in");
    app.pump(cx);
}

/// What the engine was last told about `identity`, of the orders that start with `what`.
fn engine_has(app: &App, what: &str, identity: &str) -> Option<String> {
    asked(app, &format!("{what} {identity} ")).pop()
}

#[gpui_kit::test]
fn the_next_account_hears_none_of_the_last_ones_volumes_or_mutes(cx: &mut TestAppContext) {
    // Saved by an older build: the first account's from its first sign-in, and nobody else's.
    let mut app = sound_app(cx, |settings| {
        settings.user_volumes.insert("u-bob".into(), 40);
        settings.screen_share_volumes.insert("u-bob".into(), 30);
        settings.soundboard_muted.insert("u-ann".into());
    });
    let join = |app: &App, cx: &mut TestAppContext| {
        app.app.root.update(cx, |root, cx| root.prepare_join(cx));
    };
    join(&app, cx);
    let has = |app: &App| {
        [
            engine_has(app, "volume", "u-bob"),
            engine_has(app, "share-volume", "u-bob"),
            engine_has(app, "board-muted", "u-ann"),
        ]
        .map(Option::unwrap)
    };
    assert_eq!(
        has(&app),
        [
            "volume u-bob 40",
            "share-volume u-bob 30",
            "board-muted u-ann true"
        ]
    );
    let lifted = [
        "volume u-bob 100",
        "share-volume u-bob 100",
        "board-muted u-ann false",
    ];

    change_account(&mut app, cx, "u-two");
    join(&app, cx);
    assert_eq!(has(&app), lifted);
    assert!(app.core.core.soundboard_muted().is_empty());
    app.app.root.read_with(cx, |root, cx| {
        let account = root.people(cx).expect("signed in");
        assert!(account.scope.ends_with(" u-two"), "{}", account.scope);
        let settings = root.settings.get();
        assert!(settings.user_volumes_of(&account).is_empty());
        assert_eq!(settings.user_volumes["u-bob"], 40);
    });
}

/// A view that draws one picture from the cache.
struct Probe(Entity<semaphore_ui::messages::LruImageCache>);

impl Render for Probe {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let resource = Resource::Embedded("semaphore-file/none".into());
        img(ImageSource::Resource(resource))
            .image_cache(&self.0)
            .size(px(10.))
    }
}

/// A change of server in one run keeps the run's id: no decoded picture stays under it.
#[gpui_kit::test]
fn a_sign_out_releases_the_avatar_pictures(cx: &mut TestAppContext) {
    let mut app = sound_app(cx, |_| {});
    let cache = cx.update(|cx| cx.global::<semaphore_ui::kit::AvatarImages>().cache.clone());
    let (_, probe) = cx.add_window_view(|_, _| Probe(cache.clone()));
    probe.run_until_parked();
    assert_eq!(cache.read_with(probe, |cache, _| cache.entries()), 1);
    // Gone, or a redraw would load the picture again.
    probe.update(|window, _| window.remove_window());
    probe.run_until_parked();
    app.runtime
        .block_on(app.core.core.sign_out())
        .expect("signed out");
    app.pump(cx);
    assert_eq!(cache.read_with(cx, |cache, _| cache.entries()), 0);
}

/// A download on its way when its server's files are cleared is not put back.
#[gpui_kit::test]
fn a_file_that_lands_after_a_sign_out_is_dropped(cx: &mut TestAppContext) {
    use semaphore_ui::messages::MediaSource as _;
    let mut app = sound_app(cx, |_| {});
    // A store of this test's own: other tests clear the process's.
    let media = app.app.root.read_with(cx, |root, cx| {
        let media = root.media(cx).expect("the media");
        crate::files::AppMedia {
            server: media.server.clone(),
            core: media.core.clone(),
            exec: media.exec.clone(),
            store: Default::default(),
            previews: media.previews.clone(),
            arrived: media.arrived.clone(),
            community: Default::default(),
            upload_previews: Default::default(),
        }
    });
    let path = crate::files::file_path(&media.server, "late", false);
    media.avatar("late");
    assert_eq!(media.store.fetching(), 1);
    media.store.clear(&media.server);
    app.pump(cx);
    assert_eq!(media.store.have(&path), crate::files::Have::Nothing);
}

/// The session's end takes every part of this server's calls state with it.
#[gpui_kit::test]
fn ending_a_session_drops_the_ring_the_menu_and_the_removal(cx: &mut TestAppContext) {
    use semaphore_ui::voice::ParticipantMenuEvent;
    let mut app = sound_app(cx, |_| {});
    *app.core.backend.actions.role_actions.lock().unwrap() = vec!["MUTE_PARTICIPANT"];
    app.core
        .core
        .ingest(semaphore_core::realtime::RealtimeEvent::Event {
            name: "roleUpdated".into(),
            payload: serde_json::json!({ "communityId": "comm", "roleId": "r1", "roleName": "r" }),
        });
    app.core.core.channels("comm".into());
    app.pump(cx);
    app.runtime
        .block_on(app.core.core.join_voice(CHANNEL.into()))
        .expect("joined");
    let call = *app.core.media.last_call.lock().unwrap();
    app.core.core.ingest_media(
        call,
        semaphore_core::model::VoiceView {
            status: semaphore_core::model::VoiceStatus::Connected,
            participants: vec![semaphore_core::model::ParticipantView {
                identity: "u-zed".into(),
                user: semaphore_core::model::UserView {
                    id: "u-zed".into(),
                    username: "zed".into(),
                    display_name: None,
                    avatar_file_id: None,
                },
                ..Default::default()
            }],
            ..Default::default()
        },
    );
    app.core.core.voice_moderation_caps(CHANNEL.into());
    app.pump(cx);

    let open_menu = |app: &mut App, cx: &mut TestAppContext| {
        let menu = cx
            .update_window(app.app.window, |_, window, cx| {
                app.app.root.update(cx, |root, cx| {
                    root.open_participant_menu("u-zed".into(), Point::default(), window, cx);
                    let server = root.server_root.read(cx);
                    server.calls.menu.as_ref().expect("the menu").0.clone()
                })
            })
            .expect("window");
        app.pump(cx);
        menu
    };
    let menu = open_menu(&mut app, cx);
    cx.update(|cx| {
        menu.update(cx, |_, cx| {
            cx.emit(ParticipantMenuEvent::RemoveFromCall {
                identity: "u-zed".into(),
                name: "zed".into(),
            })
        })
    });
    app.pump(cx);
    open_menu(&mut app, cx);

    let server = app
        .app
        .root
        .read_with(cx, |root, _| root.server_root.clone());
    server.update(cx, |server, _| {
        server.calls.accepting = true;
        server.calls.ring_timer = Some((1, Task::ready(())));
    });
    let left = |cx: &mut TestAppContext| {
        server.read_with(cx, |server, _| {
            [
                ("accepting", server.calls.accepting),
                ("ring timer", server.calls.ring_timer.is_some()),
                ("menu", server.calls.menu.is_some()),
                ("removal", server.calls.removal.is_some()),
            ]
            .into_iter()
            .filter_map(|(name, on)| on.then_some(name))
            .collect::<Vec<_>>()
        })
    };
    assert_eq!(left(cx), ["accepting", "ring timer", "menu", "removal"]);
    server.update(cx, |server, cx| server.end_session(cx));
    assert_eq!(left(cx), Vec::<&str>::new());
}

/// The app's ring timer gives the ring up at its expiry by core's clock, trying again if it is
/// early.
#[gpui_kit::test]
fn a_ring_is_given_up_by_the_servers_timer(cx: &mut TestAppContext) {
    let rig = fake_server_on(Rig::with_media(), 10, 9, 0);
    let mut app = app_over(cx, 900., rig, None, |_| {}, |_| {});
    let user = serde_json::json!({
        "id": "bob", "username": "bob", "displayName": "bob", "avatarUrl": null,
        "joinedAt": "2026-09-22T18:00:00.000Z", "isDeafened": false, "isServerMuted": false,
    });
    app.core
        .backend
        .w4
        .answer("dm_users", serde_json::json!([user]));
    let clock: Arc<dyn semaphore_core::platform::Clock> = app.core.clock.clone();
    let server = app
        .app
        .root
        .read_with(cx, |root, _| root.server_root.clone());
    server.update(cx, |server, _| server.clock = clock);
    app.core
        .core
        .ingest(semaphore_core::realtime::RealtimeEvent::Event {
            name: "dmVoiceCallStarted".into(),
            payload: serde_json::json!({ "dmGroupId": "dm-1", "startedBy": "bob", "starter": user }),
        });
    app.pump(cx);
    assert!(app.core.core.incoming_call().is_some(), "ringing");
    let ms = semaphore_core::model::RING_MS;
    // The app's timer is a moment early by core's clock: it tries again.
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(ms));
    app.pump(cx);
    assert!(
        app.core.core.incoming_call().is_some(),
        "early by core's clock"
    );
    app.core.clock.advance(ms);
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(60));
    app.pump(cx);
    assert!(app.core.core.incoming_call().is_none(), "given up");
    let left = server.read_with(cx, |server, _| server.calls.ring_timer.is_some());
    assert!(!left, "no timer left");
}

/// A replay event the app gets reaches this server's capture dialog.
#[gpui_kit::test]
fn a_replay_event_reaches_the_capture_dialog(cx: &mut TestAppContext) {
    let app = sound_app(cx, |_| {});
    cx.update_window(app.app.window, |_, window, cx| {
        app.app
            .root
            .update(cx, |root, cx| root.open_capture(window, cx));
        window.render_frame(cx);
        assert!(window.try_find("capture-body").is_some(), "the dialog");
        assert!(window.try_find("capture-busy-note").is_none());
        app.app.root.update(cx, |root, cx| {
            root.on_core(&semaphore_core::CoreEvent::ReplayBusy { busy: true }, cx)
        });
        window.render_frame(cx);
        assert!(window.try_find("capture-busy-note").is_some());
    })
    .expect("window");
}

/// The app listens to the pre-join panel it made: its Join starts the join.
#[gpui_kit::test]
fn pressing_join_on_the_pre_join_panel_joins(cx: &mut TestAppContext) {
    let rig = fake_server_on(Rig::with_media(), 10, 9, 0);
    rig.backend
        .channels
        .lock()
        .unwrap()
        .push(serde_json::json!({
            "id": "lounge", "name": "lounge", "communityId": "comm", "type": "VOICE", "position": 2,
            "slowmodeSeconds": 0, "preset": "PUBLIC", "isPrivate": false,
            "createdAt": "2026-09-22T18:00:00.000Z",
        }));
    let mut app = app_over(cx, 900., rig, Some("https://a.example"), |_| {}, |_| {});
    app.core.core.channels("comm".into());
    app.pump(cx);
    app.go(cx, "/community/comm/channel/lounge");
    assert!(app.core.core.voice().room.is_none());
    cx.update_window(app.app.window, |_, window, cx| {
        window.render_frame(cx);
        window.click("voice-prejoin-join", cx);
    })
    .expect("window");
    app.pump(cx);
    let room = app.core.core.voice().room;
    assert!(
        matches!(
            &room,
            Some(semaphore_core::model::VoiceRoom::Channel { channel_id, .. })
                if channel_id == "lounge"
        ),
        "{room:?}"
    );
}

/// A clip's row on my profile says it is downloading once its save starts.
#[gpui_kit::test]
fn a_clips_download_marks_its_row(cx: &mut TestAppContext) {
    let mut app = sound_app(cx, |_| {});
    app.core.backend.w4.answer(
        "clips",
        serde_json::json!([crate::conversation::reopen_tests::common::w4::clip_json(
            "c1", false
        )]),
    );
    let semaphore_core::model::SessionState::SignedIn { me } = app.core.core.session() else {
        panic!("signed in");
    };
    let target = std::env::temp_dir().join("semaphore-app-reopen-tests-clip.mp4");
    cx.update(|cx| {
        cx.set_global(crate::Seams {
            pick_files: std::rc::Rc::new(|_, _| Task::ready(None)),
            save_path: std::rc::Rc::new(move |_, _| Task::ready(Ok(Some(target.clone())))),
            open_url: std::rc::Rc::new(|_, _| {}),
            open_path: std::rc::Rc::new(|_, _| {}),
        })
    });
    // Tall enough for the card's buttons to be on screen.
    cx.simulate_window_resize(app.app.window, size(px(900.), px(2000.)));
    app.go(cx, &format!("/profile/{}", me.id));
    cx.update_window(app.app.window, |_, window, cx| {
        window.render_frame(cx);
        window.click("clip-download-c1", cx);
    })
    .expect("window");
    // The fetch waits for the runtime, which only `pump` runs: the download is still on its way.
    cx.run_until_parked();
    cx.update_window(app.app.window, |_, window, cx| {
        window.render_frame(cx);
        // The spinner takes the button's place.
        assert!(window.try_find("clip-download-c1").is_none());
    })
    .expect("window");
}
