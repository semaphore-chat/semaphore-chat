//! The entrance sound dialog through the app: opening it, a pick, the preview and each way it
//! stops, and the listener's switch. Over core's fake server, as `reopen_tests`.

use super::reopen_tests::{App, app_over};
use crate::conversation::reopen_tests::common::{self, CHANNEL, Rig};
use crate::conversation::reopen_tests::fake_server_on;
use crate::sounds::Sounds;
use core::prelude::v1::test;
use gpui_kit::*;
use semaphore_core::model::{EntranceState, VoiceStatus, VoiceView};
use semaphore_core::{CoreEvent, model::RemovalCause};
use semaphore_ui::nav::Route;
use semaphore_ui::settings::{SettingsTab, VoiceSettingsEvent};
use semaphore_ui::shell::ShellEvent;
use semaphore_ui::shell::lounge::EntranceDialogEvent;
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;

const S1: &str = "00000000-0000-4000-8000-0000000000a1";

fn choice(sound: Option<&str>) -> Value {
    json!({ "communityId": "comm", "soundId": sound, "soundDeleted": false })
}

/// `seconds` of silence as a WAV file.
fn wav(seconds: u32) -> Vec<u8> {
    let (rate, data) = (8_000u32, vec![0u8; 8_000 * 2 * seconds as usize]);
    let mut out = b"RIFF".to_vec();
    out.extend((36 + data.len() as u32).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend(rate.to_le_bytes());
    out.extend((rate * 2).to_le_bytes());
    out.extend(2u16.to_le_bytes());
    out.extend(16u16.to_le_bytes());
    out.extend(b"data");
    out.extend((data.len() as u32).to_le_bytes());
    out.extend(data);
    out
}

fn entrance_app(
    cx: &mut TestAppContext,
    saved: impl FnOnce(&mut crate::settings::Settings),
) -> App {
    use common::w4::sound_json;
    use common::w5b::{role_json, user_roles_json};
    let rig = fake_server_on(Rig::with_media(), 10, 9, 0);
    rig.backend.w4.answer("entrance", choice(Some(S1)));
    rig.backend
        .w4
        .answer("sounds", json!([sound_json(S1, "f1")]));
    rig.backend.w5b.answer(
        "my_roles comm",
        user_roles_json(
            common::ME,
            "comm",
            &[role_json("member", 1, &["READ_SOUNDBOARD_SOUND", "SPEAK"])],
        ),
    );
    rig.backend
        .files
        .lock()
        .unwrap()
        .insert("f1".into(), wav(8));
    let app = app_over(cx, 900., rig, Some("https://a.example"), saved, |_| {});
    app.app.root.update(cx, |root, _| {
        root.inbox.sounds = Some(Sounds::start(Arc::new(
            semaphore_media_livekit::audio::virtual_io::VirtualIo::new(),
        )))
    });
    app
}

/// Pumps until `done`; the preview decodes on a thread of its own.
fn until(
    app: &mut App,
    cx: &mut TestAppContext,
    what: &str,
    done: impl Fn(&App, &mut TestAppContext) -> bool,
) {
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    while !done(app, cx) {
        assert!(std::time::Instant::now() < deadline, "no {what}");
        app.pump(cx);
    }
}

/// What the dialog shows: the state and the pick. `None` while it's closed.
fn dialog(app: &App, cx: &mut TestAppContext) -> Option<(EntranceState, Option<String>, bool)> {
    app.app.root.read_with(cx, |root, cx| {
        let view = root.server_root.read(cx).entrance_dialog()?.read(cx);
        Some((
            view.view().state,
            view.view().selected.clone(),
            view.playing(),
        ))
    })
}

fn press(app: &mut App, cx: &mut TestAppContext, event: EntranceDialogEvent) {
    let view = app.app.root.read_with(cx, |root, cx| {
        root.server_root
            .read(cx)
            .entrance_dialog()
            .expect("the dialog")
            .clone()
    });
    view.update(cx, |_, cx| cx.emit(event));
    app.pump(cx);
}

fn shell_event(app: &mut App, cx: &mut TestAppContext, event: ShellEvent) {
    let shell = app
        .app
        .root
        .read_with(cx, |root, _| root.shell.clone())
        .expect("the shell");
    shell.update(cx, |_, cx| cx.emit(event));
    app.pump(cx);
}

fn open(app: &mut App, cx: &mut TestAppContext) {
    let community_id = "comm".into();
    shell_event(app, cx, ShellEvent::OpenEntranceSound { community_id });
    until(app, cx, "the dialog's sounds", |app, cx| {
        dialog(app, cx).is_some_and(|(state, ..)| state == EntranceState::Ready)
    });
}

fn previewing(app: &App, cx: &mut TestAppContext) -> bool {
    app.app.root.read_with(cx, |root, _| root.sound_preview().0)
}

/// Presses Play and waits for the sound to start.
fn play(app: &mut App, cx: &mut TestAppContext) {
    let before = app.app.root.read_with(cx, |root, _| root.sound_preview().1);
    press(app, cx, EntranceDialogEvent::Play("f1".into()));
    until(app, cx, "a preview", |app, cx| {
        app.app.root.read_with(cx, |root, _| root.sound_preview().1) > before
    });
    assert!(previewing(app, cx));
}

fn stopped(app: &App, cx: &mut TestAppContext) {
    assert!(!previewing(app, cx), "the preview still plays");
    assert!(dialog(app, cx).is_none_or(|(.., playing)| !playing));
}

#[gpui_kit::test]
fn a_pick_is_saved_and_a_refused_one_goes_back(cx: &mut TestAppContext) {
    let mut app = entrance_app(cx, |_| {});
    open(&mut app, cx);
    assert_eq!(dialog(&app, cx).unwrap().1.as_deref(), Some(S1));
    app.core.backend.w4.answer("set_entrance", choice(None));
    // What the server answers from now on.
    app.core.backend.w4.answer("entrance", choice(None));
    press(&mut app, cx, EntranceDialogEvent::Pick(None));
    until(&mut app, cx, "the save", |app, _| {
        app.core.backend.w4.count("set_entrance") == 1
    });
    assert_eq!(dialog(&app, cx).unwrap().1, None);

    app.core.backend.w4.script_error(
        "set_entrance",
        common::api_error(
            403,
            semaphore_wire::enums::ErrorCode::Unknown("FORBIDDEN".into()),
            "no",
        ),
    );
    press(&mut app, cx, EntranceDialogEvent::Pick(Some(S1.into())));
    until(&mut app, cx, "the refusal", |app, cx| {
        app.app.root.read_with(cx, |root, cx| {
            let view = root.server_root.read(cx).entrance_dialog().unwrap();
            view.read(cx).view().error.is_some()
        })
    });
    assert_eq!(dialog(&app, cx).unwrap().1, None, "back to the old value");
}

#[gpui_kit::test]
fn the_preview_lasts_an_entrance_and_stops_on_a_pick_and_on_close(cx: &mut TestAppContext) {
    let mut app = entrance_app(cx, |_| {});
    open(&mut app, cx);

    play(&mut app, cx);
    cx.executor().advance_clock(Duration::from_millis(5_900));
    app.pump(cx);
    assert!(previewing(&app, cx), "not cut before six seconds");
    cx.executor().advance_clock(Duration::from_millis(200));
    app.pump(cx);
    stopped(&app, cx);

    play(&mut app, cx);
    press(&mut app, cx, EntranceDialogEvent::Stop);
    stopped(&app, cx);

    play(&mut app, cx);
    app.core.backend.w4.answer("set_entrance", choice(None));
    press(&mut app, cx, EntranceDialogEvent::Pick(None));
    stopped(&app, cx);

    play(&mut app, cx);
    press(&mut app, cx, EntranceDialogEvent::Close);
    assert!(dialog(&app, cx).is_none());
    stopped(&app, cx);
}

#[gpui_kit::test]
fn another_community_and_a_lost_one_close_the_dialog_and_its_preview(cx: &mut TestAppContext) {
    let mut app = entrance_app(cx, |_| {});
    open(&mut app, cx);
    play(&mut app, cx);
    shell_event(&mut app, cx, ShellEvent::Navigated(Route::Friends));
    assert!(dialog(&app, cx).is_none());
    stopped(&app, cx);

    open(&mut app, cx);
    play(&mut app, cx);
    let server = app
        .app
        .root
        .read_with(cx, |root, _| root.server_root.clone());
    server.update(cx, |server, cx| {
        server.entrance_on_core(
            &CoreEvent::CommunityRemoved {
                community_id: "comm".into(),
                name: "Comm".into(),
                cause: RemovalCause::Left,
            },
            cx,
        )
    });
    app.pump(cx);
    assert!(dialog(&app, cx).is_none());
    stopped(&app, cx);
}

#[gpui_kit::test]
fn the_soundboards_button_opens_it_for_the_calls_community(cx: &mut TestAppContext) {
    let mut app = entrance_app(cx, |_| {});
    app.core.core.channels("comm".into());
    app.pump(cx);
    app.runtime
        .block_on(app.core.core.join_voice(CHANNEL.into()))
        .expect("joined");
    let call = *app.core.media.last_call.lock().unwrap();
    app.core.core.ingest_media(
        call,
        VoiceView {
            status: VoiceStatus::Connected,
            ..Default::default()
        },
    );
    app.pump(cx);
    cx.update_window(app.app.window, |_, window, cx| {
        app.app.root.update(cx, |root, cx| {
            root.toggle_soundboard(true, cx);
            assert!(root.soundboard_bar(cx).entrance);
            root.open_call_entrance_sound(window, cx);
            assert!(!root.soundboard_bar(cx).open, "the board closes");
        })
    })
    .expect("window");
    app.pump(cx);
    assert!(dialog(&app, cx).is_some());
    assert_eq!(app.core.core.voice().status, VoiceStatus::Connected);
}

#[gpui_kit::test]
fn the_listeners_switch_is_saved_and_reaches_core(cx: &mut TestAppContext) {
    let mut app = entrance_app(cx, |settings| settings.voice.entrance_sounds = false);
    assert!(!app.core.core.entrance_sounds_on(), "handed over at start");
    app.app.root.update(cx, |root, cx| {
        root.open_settings(SettingsTab::VoiceVideo, cx)
    });
    app.pump(cx);
    let voice = app.app.root.read_with(cx, |root, cx| {
        let screen = root.account.settings.as_ref().expect("settings");
        screen.read(cx).voice()
    });
    let mut state = voice.read_with(cx, |voice, _| voice.state().clone());
    assert!(!state.entrance_sounds);
    state.entrance_sounds = true;
    voice.update(cx, |_, cx| cx.emit(VoiceSettingsEvent::Changed(state)));
    app.pump(cx);
    let saved = app
        .app
        .root
        .read_with(cx, |root, _| root.settings.get().voice.entrance_sounds);
    assert!(saved);
    assert!(app.core.core.entrance_sounds_on());
}
