//! Each way of quitting, over the real root and core: asks while a file is on its way, and only
//! then. The socket is down, so the send, and its file, wait.

use super::AppRoot;
use super::inbox::tests::test_config;
use super::quit::{Quits, preparing};
use super::reopen_tests::{App, app, talking_call};
use crate::conversation::reopen_tests::common::{CHANNEL, dropped};
use crate::desktop::{close_or_hide, close_step, handle, test_hide, test_shell};
use core::prelude::v1::test;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::*;
use semaphore_core::model::{Conversation, FileBody, MessageDraft, OutgoingFile};
use semaphore_platform_desktop::DesktopEvent;
use semaphore_platform_desktop::update::{ReadyAction, UpdateState};
use semaphore_ui::kit::on_core_event;
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

fn quitting_app(cx: &mut TestAppContext) -> App {
    let app = app(cx, 900.);
    cx.update(|cx| {
        crate::menu::init(cx);
        test_shell(&app.app.root, app.app.window, cx);
    });
    // What `AppRoot::new` wires and the rig's root leaves out.
    app.app.root.update(cx, |_, cx| {
        crate::menu::target(cx);
        let server = semaphore_ui::kit::story_server();
        on_core_event(&server, cx.entity().downgrade(), AppRoot::on_core, cx);
    });
    app
}

fn upload(app: &mut App, cx: &mut TestAppContext) {
    let draft = MessageDraft {
        files: vec![OutgoingFile {
            name: "a.txt".into(),
            mime_type: "text/plain".into(),
            body: FileBody::Bytes(vec![0; 10]),
        }],
        ..MessageDraft::default()
    };
    // With the socket down the send waits for it, so the file stays on its way.
    app.core.core.ingest(dropped());
    let channel = Conversation::Channel { id: CHANNEL.into() };
    app.runtime
        .block_on(app.core.core.send_message(channel, draft))
        .expect("the send starts");
    app.pump(cx);
    assert_eq!(app.core.core.outgoing().files.len(), 1);
}

fn quits(cx: &mut TestAppContext) -> usize {
    cx.update(|cx| cx.try_global::<Quits>().map_or(0, |quits| quits.0))
}

fn asks(app: &mut App, cx: &mut TestAppContext) -> bool {
    app.pump(cx);
    cx.update_window(app.app.window, |_, window, _| {
        window.try_find("quit-anyway").is_some()
    })
    .expect("window")
}

fn press(app: &mut App, cx: &mut TestAppContext, id: &'static str) {
    cx.update_window(app.app.window, |_, window, cx| window.click(id, cx))
        .expect("window");
    app.pump(cx);
}

fn menu_quit(app: &App, cx: &mut TestAppContext) {
    cx.update_window(app.app.window, |_, window, cx| {
        window.dispatch_action(Box::new(crate::menu::Quit), cx)
    })
    .expect("window");
    cx.run_until_parked();
}

fn tray_quit(cx: &mut TestAppContext) {
    cx.update(|cx| handle(DesktopEvent::Quit, cx));
}

/// The title bar's close, with nothing that could hide the window: true when it may close.
fn close(app: &App, cx: &mut TestAppContext) -> bool {
    let root = app.app.root.downgrade();
    cx.update_window(app.app.window, |_, window, cx| {
        close_or_hide(&root, None, &Cell::new(false), window, cx)
    })
    .expect("window")
}

/// An update ready to restart into; the count is how often the restart ran.
fn ready_update(app: &App, cx: &mut TestAppContext) -> Rc<Cell<usize>> {
    let restarts = Rc::new(Cell::new(0));
    let ran = restarts.clone();
    app.app.root.update(cx, |root, _| {
        let mut config = test_config(Arc::new(super::inbox::tests::RecordingNotifier::default()));
        config.restart = Some(Rc::new(move |_, _| {
            ran.set(ran.get() + 1);
            Ok(())
        }));
        root.config = Rc::new(config);
        root.updates.state = UpdateState::Ready {
            version: "9.0.0".parse().expect("a version"),
            action: ReadyAction::Restart {
                path: "/nowhere/app".into(),
            },
        };
    });
    restarts
}

fn restart(app: &App, cx: &mut TestAppContext) {
    app.app
        .root
        .update(cx, |root, cx| root.restart_to_update(false, cx));
    cx.run_until_parked();
}

#[gpui_kit::test]
fn with_nothing_uploading_nothing_asks(cx: &mut TestAppContext) {
    let mut app = quitting_app(cx);
    let restarts = ready_update(&app, cx);
    menu_quit(&app, cx);
    assert_eq!(quits(cx), 1);
    tray_quit(cx);
    assert_eq!(quits(cx), 2);
    assert!(close(&app, cx));
    restart(&app, cx);
    assert_eq!(restarts.get(), 1);
    assert!(!asks(&mut app, cx));
}

#[gpui_kit::test]
fn every_way_of_quitting_asks_while_a_file_is_on_its_way(cx: &mut TestAppContext) {
    let mut app = quitting_app(cx);
    let restarts = ready_update(&app, cx);
    upload(&mut app, cx);
    for way in ["menu", "tray", "close", "restart"] {
        match way {
            "menu" => menu_quit(&app, cx),
            "tray" => tray_quit(cx),
            "close" => assert!(!close(&app, cx), "the window stays"),
            _ => restart(&app, cx),
        }
        assert!(asks(&mut app, cx), "{way}");
        press(&mut app, cx, "quit-keep");
        assert!(!asks(&mut app, cx), "{way}: kept open");
    }
    assert_eq!(quits(cx), 0);
    assert_eq!(restarts.get(), 0);
    assert_eq!(app.core.core.outgoing().files.len(), 1, "still uploading");
}

#[gpui_kit::test]
fn quit_anyway_does_what_was_asked_for(cx: &mut TestAppContext) {
    let mut app = quitting_app(cx);
    let restarts = ready_update(&app, cx);
    upload(&mut app, cx);
    tray_quit(cx);
    assert!(asks(&mut app, cx));
    press(&mut app, cx, "quit-anyway");
    assert_eq!((quits(cx), restarts.get()), (1, 0));
    restart(&app, cx);
    assert!(asks(&mut app, cx));
    press(&mut app, cx, "quit-anyway");
    assert_eq!((quits(cx), restarts.get()), (1, 1));
}

#[gpui_kit::test]
fn escape_keeps_the_app_and_asking_twice_makes_one_dialog(cx: &mut TestAppContext) {
    let mut app = quitting_app(cx);
    upload(&mut app, cx);
    menu_quit(&app, cx);
    assert!(asks(&mut app, cx));
    tray_quit(cx);
    assert!(asks(&mut app, cx));
    cx.simulate_keystrokes(app.app.window, "escape");
    assert!(!asks(&mut app, cx), "one Escape closes all there is");
    assert_eq!(quits(cx), 0);
    // Enter lands on the first button.
    menu_quit(&app, cx);
    assert!(asks(&mut app, cx));
    cx.simulate_keystrokes(app.app.window, "enter");
    // GPUI presses a control on the key's release.
    cx.update_window(app.app.window, |_, window, cx| {
        let keystroke = Keystroke::parse("enter").expect("a key");
        window.dispatch_event(KeyUpEvent { keystroke }.to_platform_input(), cx);
    })
    .expect("window");
    assert!(!asks(&mut app, cx));
    assert_eq!(quits(cx), 0);
}

#[gpui_kit::test]
fn closing_to_the_tray_does_not_ask(cx: &mut TestAppContext) {
    let mut app = quitting_app(cx);
    upload(&mut app, cx);
    let root = app.app.root.downgrade();
    let hidden = Cell::new(false);
    let closes = cx
        .update_window(app.app.window, |_, window, cx| {
            close_step(&root, true, |_| true, &hidden, window, cx)
        })
        .expect("window");
    assert!(!closes && hidden.get());
    assert!(!asks(&mut app, cx));
    // A window that can't hide would quit instead: that asks.
    let closes = cx
        .update_window(app.app.window, |_, window, cx| {
            close_step(&root, true, |_| false, &hidden, window, cx)
        })
        .expect("window");
    assert!(!closes);
    assert!(asks(&mut app, cx));
}

#[gpui_kit::test]
fn the_question_goes_when_the_upload_does(cx: &mut TestAppContext) {
    let mut app = quitting_app(cx);
    upload(&mut app, cx);
    tray_quit(cx);
    assert!(asks(&mut app, cx));
    let ids = app
        .core
        .core
        .outgoing()
        .files
        .iter()
        .map(|f| f.upload_id)
        .collect();
    app.runtime
        .block_on(app.core.core.cancel_uploads(ids))
        .expect("cancelled");
    assert!(!asks(&mut app, cx));
    assert_eq!(quits(cx), 0, "the app stays open");
}

#[gpui_kit::test]
fn files_the_app_is_still_reading_count(cx: &mut TestAppContext) {
    let mut app = quitting_app(cx);
    let reading = cx.update(preparing);
    tray_quit(cx);
    assert!(asks(&mut app, cx));
    press(&mut app, cx, "quit-keep");
    drop(reading);
    tray_quit(cx);
    assert_eq!(quits(cx), 1);
}

/// The question is inside the root's key handlers: the release still closes the microphone.
#[gpui_kit::test]
fn push_to_talk_is_released_while_asked(cx: &mut TestAppContext) {
    let mut app = talking_call(cx);
    cx.update(|cx| {
        crate::menu::init(cx);
        test_shell(&app.app.root, app.app.window, cx);
    });
    app.app.root.update(cx, |root, cx| {
        root.update_settings(cx, |settings| {
            settings.voice.push_to_talk_key = Some("f8".into());
        });
    });
    app.pump(cx);
    let call = *app.core.media.last_call.lock().unwrap();
    app.core.core.ingest_media(
        call,
        semaphore_core::model::VoiceView {
            status: semaphore_core::model::VoiceStatus::Connected,
            local: semaphore_core::model::LocalMediaView {
                may_speak: true,
                ..Default::default()
            },
            ..Default::default()
        },
    );
    app.app.root.update(cx, |root, cx| root.refresh_stage(cx));
    let engine = app
        .app
        .root
        .read_with(cx, |root, _| root.voice.as_ref().unwrap().engine.clone());
    let key = Keystroke::parse("f8").expect("a key");
    // Out of the composer, where a key types.
    cx.update_window(app.app.window, |_, window, cx| {
        let focus = app.app.root.read(cx).root_focus.clone();
        window.focus(&focus, cx);
        window.render_frame(cx);
        let keystroke = key.clone();
        window.dispatch_event(
            KeyDownEvent {
                keystroke,
                is_held: false,
                prefer_character_input: false,
            }
            .to_platform_input(),
            cx,
        );
    })
    .expect("window");
    assert!(engine.ptt_pressed(), "held");
    let _reading = cx.update(preparing);
    tray_quit(cx);
    assert!(asks(&mut app, cx));
    cx.update_window(app.app.window, |_, window, cx| {
        window.dispatch_event(KeyUpEvent { keystroke: key }.to_platform_input(), cx);
    })
    .expect("window");
    assert!(!engine.ptt_pressed(), "let go");
}

/// The window couldn't be brought up: the tray must still be able to end the app.
#[gpui_kit::test]
fn a_second_quit_behind_another_window_goes_through(cx: &mut TestAppContext) {
    let mut app = quitting_app(cx);
    let _reading = cx.update(preparing);
    tray_quit(cx);
    assert!(asks(&mut app, cx));
    tray_quit(cx);
    assert_eq!(quits(cx), 0, "the question is in front");
    VisualTestContext::from_window(app.app.window, cx).deactivate_window();
    tray_quit(cx);
    assert_eq!(quits(cx), 1);
}

#[gpui_kit::test]
fn a_hidden_window_that_cannot_be_shown_quits(cx: &mut TestAppContext) {
    let mut app = quitting_app(cx);
    let _reading = cx.update(preparing);
    cx.update(test_hide);
    tray_quit(cx);
    app.pump(cx);
    assert_eq!(quits(cx), 1);
}

/// With no event from core, and no pane to hear the send's answer.
#[gpui_kit::test]
fn the_question_goes_when_reading_the_files_ends(cx: &mut TestAppContext) {
    let mut app = quitting_app(cx);
    let reading = cx.update(preparing);
    tray_quit(cx);
    assert!(asks(&mut app, cx));
    drop(reading);
    cx.run_until_parked();
    app.app
        .root
        .read_with(cx, |root, _| assert!(root.quit_question.is_none()));
    assert_eq!(quits(cx), 0, "the app stays open");
}

/// Dropdowns are drawn above dialogs: they close for the question.
#[gpui_kit::test]
fn an_open_dropdown_closes_for_the_question(cx: &mut TestAppContext) {
    let mut app = quitting_app(cx);
    let _reading = cx.update(preparing);
    let open = |app: &mut App, cx: &mut TestAppContext| {
        app.pump(cx);
        cx.update_window(app.app.window, |_, window, _| {
            window.try_find("account-menu").is_some()
        })
        .expect("window")
    };
    press(&mut app, cx, "user-card-menu");
    assert!(open(&mut app, cx));
    tray_quit(cx);
    assert!(asks(&mut app, cx));
    assert!(!open(&mut app, cx));
    // And the focus is the question's: Escape closes it.
    cx.simulate_keystrokes(app.app.window, "escape");
    assert!(!asks(&mut app, cx));
}

#[gpui_kit::test]
fn the_question_is_over_a_dialog_that_was_open(cx: &mut TestAppContext) {
    let mut app = quitting_app(cx);
    upload(&mut app, cx);
    let root = app.app.root.clone();
    cx.update_window(app.app.window, |_, window, cx| {
        root.update(cx, |root, cx| root.open_about(window, cx))
    })
    .expect("window");
    app.pump(cx);
    menu_quit(&app, cx);
    assert!(asks(&mut app, cx));
    // A real press at the button's place: it goes to whatever is on top there.
    press(&mut app, cx, "quit-keep");
    assert!(!asks(&mut app, cx), "the press reached the question");
    assert!(app.app.root.read_with(cx, |root, _| root.about.is_some()));
    assert_eq!(quits(cx), 0);
}
