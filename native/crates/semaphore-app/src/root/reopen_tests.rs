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

struct App {
    core: Rig,
    app: AppRig,
    /// The runtime core's commands are queued on: they run when `pump` polls it.
    runtime: tokio::runtime::Runtime,
}

/// Signed in, with the app's own pane and shell, on the channel.
fn app(cx: &mut TestAppContext, width: f32) -> App {
    app_over(cx, width, fake_server(10, 9, 0), |_| {})
}

/// [`app`] over `rig`, started with `saved` already in the settings.
fn app_over(
    cx: &mut TestAppContext,
    width: f32,
    rig: Rig,
    saved: impl FnOnce(&mut crate::settings::Settings),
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
    services.core = Arc::new(core.core.clone());
    services.exec = Exec::new(runtime.handle().clone(), activity);
    // Nothing a test writes lands in the source tree.
    services.data_dir = std::env::temp_dir().join("semaphore-app-reopen-tests");
    cx.update_window(app.window, |_, window, cx| {
        app.root.update(cx, |root, cx| {
            // A test never reaches outside: started as it is, the app would fetch OpenH264.
            root.update_settings(|settings| {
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
    fn pump(&mut self, cx: &mut TestAppContext) {
        for _ in 0..6 {
            self.runtime.block_on(async {
                for _ in 0..16 {
                    tokio::task::yield_now().await;
                }
                self.core.core.run_until_idle().await;
            });
            cx.run_until_parked();
            for event in self.core.events.take() {
                cx.update(|cx| semaphore_ui::kit::emit_core_event(&event, cx));
            }
            cx.update_window(self.app.window, |_, window, cx| window.render_frame(cx))
                .expect("window");
            cx.run_until_parked();
        }
    }

    fn go(&mut self, cx: &mut TestAppContext, path: &str) {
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
    use crate::conversation::PickFor;
    use semaphore_core::backend::SessionBackend as _;

    let mut app = app(cx, 900.);
    app.app.root.read_with(cx, |root, _| {
        let backend = &root.services.as_ref().expect("services").backend;
        backend.set_server_url("https://a.example".into());
    });
    let pick = |app: &mut App, cx: &mut TestAppContext, keys: &[&str]| {
        cx.update_window(app.app.window, |_, window, cx| {
            let pane = app.app.root.read(cx).pane.clone().expect("the pane");
            pane.update(cx, |pane, cx| {
                let what = PickFor::React {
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
        app.pump(cx);
    };
    // The second of "Frequently Used", then the first again from there.
    pick(&mut app, cx, &["right", "enter"]);
    let kept = app.app.root.read_with(cx, |root, _| root.recent_emoji());
    assert_eq!(kept, ["\u{1F44E}"]);
    // The keyboard now starts on it, in "Recently used".
    pick(&mut app, cx, &["enter"]);
    pick(&mut app, cx, &["down", "enter"]);
    let kept = app.app.root.read_with(cx, |root, _| root.recent_emoji());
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
                let pane = root.build_pane(window, cx);
                pane.read(cx).recent_emoji.clone()
            })
        })
        .expect("window");
    assert_eq!(next, kept);
}

/// An app whose core has an engine that records what it's asked.
fn sound_app(cx: &mut TestAppContext, saved: impl FnOnce(&mut crate::settings::Settings)) -> App {
    app_over(cx, 900., fake_server_on(Rig::with_media(), 10, 9, 0), saved)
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
                root.calls.menu.as_ref().expect("the menu").0.clone()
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
        let saved = app.app.root.read_with(cx, |root, _| {
            root.settings.get().soundboard_muted.contains("u-ann")
        });
        assert_eq!(saved, muted);
        assert_eq!(app.core.core.soundboard_muted().contains("u-ann"), muted);
        assert_eq!(
            asked(&app, "board-muted").last(),
            Some(&format!("board-muted u-ann {muted}"))
        );
    }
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
