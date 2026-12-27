//! Giving up an add, removals that don't go through, and what reaches which server.

use super::super::manage::ServerDialog;
use super::super::reopen_tests::app_over;
use super::manage::{act, keys, list, pending, remove, stored, third, type_address};
use super::*;
use crate::conversation::reopen_tests::common::{CHANNEL, Rig};
use crate::conversation::reopen_tests::fake_server_on;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{InputEvent as _, KeyDownEvent, KeyUpEvent, Keystroke};
use semaphore_core::model::RegisterForm;
use semaphore_fake_server::Record;
use semaphore_ui::auth::AuthEvent;
use semaphore_ui::shell::ServerAction;
use std::io::{Read as _, Write as _};

/// Only the first server is in the list; the second is one the app never had.
fn sole(two: &Two) {
    let mut list = ServerList::load(&two.dir, None);
    list.servers.truncate(1);
    std::fs::write(
        two.dir.join("servers.json"),
        serde_json::to_vec(&list).unwrap(),
    )
    .unwrap();
    let url = two.b.base_url();
    two.secrets
        .0
        .lock()
        .unwrap()
        .retain(|key, value| !key.contains(&url) && !value.contains(&url));
}

fn one_ready(cx: &mut TestAppContext, two: &Two) -> AppRig {
    let rig = launch(cx, two);
    let a = two.ids.0.clone();
    until(cx, &rig, "the one server", |root, cx| {
        root.shell.is_some() && super::listed(root, &a, cx)
    });
    rig
}

fn requests(server: &FakeServer) -> Vec<String> {
    server
        .requests()
        .iter()
        .filter_map(|record| match record {
            Record::Http { path, method, .. } => Some(format!("{method} {path}")),
            _ => None,
        })
        .collect()
}

fn logged_out(server: &FakeServer) -> bool {
    requests(server)
        .iter()
        .any(|request| request == "POST /api/auth/logout")
}

/// Lets whatever was on its way arrive.
fn wait(cx: &mut TestAppContext, rig: &AppRig, millis: u64) {
    let end = Instant::now() + Duration::from_millis(millis);
    while Instant::now() < end {
        settle(cx, rig);
    }
}

fn cancel(cx: &mut TestAppContext, rig: &AppRig) {
    cx.update_window(rig.window, |_, window, cx| {
        rig.root
            .update(cx, |root, cx| root.cancel_add_server(window, cx))
    })
    .expect("window");
    cx.run_until_parked();
}

fn open_add(cx: &mut TestAppContext, rig: &AppRig) {
    cx.update_window(rig.window, |_, window, cx| {
        rig.root
            .update(cx, |root, cx| root.open_add_server(None, None, window, cx))
    })
    .expect("window");
    cx.run_until_parked();
}

fn outside(cx: &mut TestAppContext, rig: &AppRig, raw: &str) {
    cx.update_window(rig.window, |_, window, cx| {
        rig.root.update(cx, |root, cx| {
            let link = semaphore_ui::nav::parse_deep_link(raw).expect("a link");
            root.open_outside_link(raw, link, window, cx);
        })
    })
    .expect("window");
    settle(cx, rig);
}

fn submit_password(cx: &mut TestAppContext, rig: &AppRig, url: &str) {
    rig.root.update(cx, |root, cx| {
        let auth = root.auth.clone().expect("the sign-in");
        let server_url = url.to_owned();
        auth.update(cx, |_, cx| {
            cx.emit(AuthEvent::SignIn {
                server_url,
                username: "me".into(),
                password: "pw".into(),
                number: 1,
            })
        });
    });
    cx.run_until_parked();
}

// ---- Cancel while a sign-in is under way. ----

#[gpui_kit::test]
fn cancel_during_a_password_sign_in_keeps_nothing_and_logs_out(cx: &mut TestAppContext) {
    let two = two();
    let rig = both_ready(cx, &two);
    let new = third(&two);
    let url = new.base_url();
    let before = keys(&two);
    type_address(cx, &rig, &url);
    pending(cx, &rig);
    new.hold_responses("AuthController_login", Some(Duration::from_millis(1200)));
    submit_password(cx, &rig, &url);
    wait(cx, &rig, 300);
    cancel(cx, &rig);
    wait(cx, &rig, 2500);
    assert_eq!(keys(&two), before);
    assert!(logged_out(&new), "{:?}", requests(&new));
}

#[gpui_kit::test]
fn cancel_during_a_registration_signs_in_nowhere(cx: &mut TestAppContext) {
    let two = two();
    let rig = both_ready(cx, &two);
    let new = third(&two);
    let before = keys(&two);
    type_address(cx, &rig, &new.base_url());
    let (_, core) = pending(cx, &rig);
    new.hold_responses("UserController_register", Some(Duration::from_millis(1200)));
    two.net.spawn(async move {
        let form = RegisterForm {
            username: "newcomer".into(),
            password: "password123".into(),
            email: None,
            invite_code: "abc123".into(),
        };
        let _ = core.register(form).await;
    });
    wait(cx, &rig, 300);
    cancel(cx, &rig);
    wait(cx, &rig, 2500);
    let seen = requests(&new);
    assert!(
        seen.iter().any(|request| request == "POST /api/users"),
        "{seen:?}"
    );
    assert!(
        !seen.iter().any(|request| request.ends_with("/auth/login")),
        "{seen:?}"
    );
    assert_eq!(keys(&two), before);
}

// ---- A link from outside while a server is being added. ----

#[gpui_kit::test]
fn an_outside_invite_or_reset_goes_to_the_one_saved_server(cx: &mut TestAppContext) {
    for raw in [
        "semaphore://join/secretcode1",
        "semaphore://reset-password?token=secretcode1",
    ] {
        let two = two();
        sole(&two);
        let a = two.ids.0.clone();
        let rig = one_ready(cx, &two);
        type_address(cx, &rig, &two.b.base_url());
        pending(cx, &rig);
        outside(cx, &rig, raw);
        wait(cx, &rig, 400);
        let seen = requests(&two.b);
        assert!(
            !seen.iter().any(|request| request.contains("secretcode1")),
            "{raw}: {seen:?}"
        );
        rig.root.update(cx, |root, cx| {
            assert_eq!(root.server_id(cx), a, "{raw}");
            assert!(root.several.adding.is_none(), "{raw}");
        });
    }
}

#[gpui_kit::test]
fn an_outside_invite_or_reset_asks_among_the_saved_servers(cx: &mut TestAppContext) {
    for raw in [
        "semaphore://join/secretcode1",
        "semaphore://reset-password?token=secretcode1",
    ] {
        let two = two();
        let rig = both_ready(cx, &two);
        let new = third(&two);
        type_address(cx, &rig, &new.base_url());
        let (id, _) = pending(cx, &rig);
        outside(cx, &rig, raw);
        let seen = requests(&new);
        assert!(
            !seen.iter().any(|request| request.contains("secretcode1")),
            "{raw}: {seen:?}"
        );
        rig.root.update(cx, |root, cx| {
            assert_eq!(root.server_id(cx), id, "{raw}: waits for the answer");
            assert!(
                matches!(root.several.dialog, Some(ServerDialog::Choose { .. })),
                "{raw}"
            );
        });
    }
}

#[gpui_kit::test]
fn an_invite_of_the_only_server_typed_as_the_address_opens_it(cx: &mut TestAppContext) {
    let two = two();
    sole(&two);
    let rig = one_ready(cx, &two);
    type_address(cx, &rig, &format!("{}/join/abc123", two.a.base_url()));
    until(cx, &rig, "the invite's page", |root, cx| {
        root.several.adding.is_none() && matches!(route(root, cx), Route::Invite { .. })
    });
}

#[gpui_kit::test]
fn a_link_for_the_server_on_screen_closes_the_add(cx: &mut TestAppContext) {
    let two = two();
    sole(&two);
    let rig = one_ready(cx, &two);
    open_add(cx, &rig);
    outside(cx, &rig, "semaphore://join/abc123");
    until(cx, &rig, "the invite's page", |root, cx| {
        root.several.adding.is_none() && matches!(route(root, cx), Route::Invite { .. })
    });
}

#[gpui_kit::test]
fn a_notification_for_the_server_on_screen_closes_the_add(cx: &mut TestAppContext) {
    let two = two();
    let rig = both_ready(cx, &two);
    let (a, _) = two.ids.clone();
    open_add(cx, &rig);
    cx.update_window(rig.window, |_, window, cx| {
        rig.root.update(cx, |root, cx| {
            root.open_notification(&scoped_tag(&a, "dm-1"), window, cx);
            assert!(root.several.adding.is_none());
        })
    })
    .expect("window");
}

#[gpui_kit::test]
fn a_link_waits_for_a_removal_under_way(cx: &mut TestAppContext) {
    let two = two();
    let rig = both_ready(cx, &two);
    let (_, b) = two.ids.clone();
    two.b
        .hold_responses("AuthController_logout", Some(Duration::from_millis(1200)));
    remove(cx, &rig, &b);
    outside(cx, &rig, "semaphore://join/abc123");
    rig.root.update(cx, |root, _| {
        assert!(matches!(
            root.several.dialog,
            Some(ServerDialog::Remove { .. })
        ));
    });
    until(cx, &rig, "the link, once removed", |root, cx| {
        root.servers_view(cx).is_none() && matches!(route(root, cx), Route::Invite { .. })
    });
}

// ---- Removals that don't go through. ----

#[gpui_kit::test]
fn a_store_that_refuses_keeps_the_removal_for_the_next_start(cx: &mut TestAppContext) {
    let two = two();
    let rig = both_ready(cx, &two);
    let (_, b) = two.ids.clone();
    let url = two.b.base_url();
    *two.secrets.1.lock().unwrap() = Some(format!("device-id:{url}"));
    remove(cx, &rig, &b);
    until(cx, &rig, "one server on screen", |root, cx| {
        root.servers_view(cx).is_none() && root.several.removing.is_none()
    });
    wait(cx, &rig, 1000);
    let entry = list(&two)
        .entry(&url)
        .cloned()
        .expect("still listed, to try again");
    assert!(entry.removing);
    assert!(!stored(&two, &url).is_empty());
    let start_again = || {
        let started = start(
            StartOptions {
                secrets: two.secrets.clone(),
                clock: Arc::new(TestClock),
                data_dir: two.dir.clone(),
                audio: Some(Arc::new(
                    semaphore_media_livekit::audio::virtual_io::VirtualIo::new(),
                )),
                heartbeat: Duration::from_secs(60),
                video_sources: None,
                screen_capture: None,
                system_audio: None,
                cache_dir: two.dir.join("cache"),
            },
            Arc::new(crate::runtime::Activity::default()),
        );
        let services = started.services.recv_blocking().expect("services");
        assert!(services.others.is_empty(), "not opened");
        services.shutdown();
    };
    start_again();
    assert!(list(&two).entry(&url).is_some(), "refused again");
    *two.secrets.1.lock().unwrap() = None;
    start_again();
    assert!(list(&two).entry(&url).is_none());
    assert!(stored(&two, &url).is_empty());
}

#[gpui_kit::test]
fn a_removal_of_the_last_shown_cut_short_keeps_the_others_ids(cx: &mut TestAppContext) {
    let two = two();
    let (a, b) = two.ids.clone();
    let new = third(&two);
    let c = ServerId::random().unwrap();
    {
        let backend = HttpBackend::new(two.secrets.clone(), ClientInfo::desktop());
        let (services, core) = crate::services::test_services(
            backend,
            Arc::new(TestClock),
            Arc::new(crate::runtime::Activity::default()),
        );
        two.net
            .block_on(core.sign_in(new.base_url(), "me".into(), "pw".into()))
            .unwrap();
        services.shutdown();
        semaphore_core::servers::add_server(&two.dir, &c, &new.base_url(), Some("Gamma"));
        semaphore_core::servers::record_entry_session(&two.dir, &core, &c);
    }
    semaphore_core::servers::record_removing(&two.dir, &a);
    let rig = launch(cx, &two);
    until(cx, &rig, "the others", |root, _| {
        root.shell.is_some() && list(&two).servers.len() == 2
    });
    settle(cx, &rig);
    rig.root.update(cx, |root, cx| {
        assert_eq!(root.server_id(cx), b);
        assert_eq!(root.servers_view(cx).expect("two").groups.len(), 2);
    });
}

#[gpui_kit::test]
fn after_a_changed_address_an_added_server_leaves_the_first_in_all(cx: &mut TestAppContext) {
    let two = two();
    sole(&two);
    let rig = one_ready(cx, &two);
    let first = rig.root.update(cx, |root, cx| root.core(cx).unwrap());
    two.net.block_on(first.sign_out()).expect("signed out");
    until(cx, &rig, "the sign-in screen", |root, _| {
        root.auth.is_some() && root.shell.is_none()
    });
    let to = two.b.base_url();
    cx.update_window(rig.window, |_, window, cx| {
        rig.root.update(cx, |root, cx| {
            let auth = root.auth.clone().unwrap();
            root.open_connect_step(&auth, window, cx);
            root.connect_server(&auth, to.clone(), None, window, cx);
        })
    })
    .expect("window");
    until(cx, &rig, "the new address", |root, _| {
        root.server.as_ref().is_some_and(|(url, _)| *url == to)
    });
    two.net
        .block_on(first.sign_in(to.clone(), "me".into(), "pw".into()))
        .expect("signed in");
    until(cx, &rig, "saved", |root, _| {
        root.shell.is_some() && list(&two).entry(&to).is_some_and(|e| e.account.is_some())
    });
    let new = third(&two);
    type_address(cx, &rig, &new.base_url());
    let (_, core) = pending(cx, &rig);
    two.net
        .block_on(core.sign_in(new.base_url(), "me".into(), "pw".into()))
        .expect("signed in");
    until(cx, &rig, "both in the list", |root, _| {
        root.several.adding.is_none() && root.shell.is_some() && list(&two).servers.len() == 2
    });
    rig.root.update(cx, |root, cx| {
        assert_eq!(root.servers_view(cx).expect("two").groups.len(), 2);
    });
}

#[gpui_kit::test]
fn a_server_that_never_answers_is_logged_out_and_removed(cx: &mut TestAppContext) {
    let two = two();
    let rig = both_ready(cx, &two);
    let b = two.ids.1.clone();
    let url = two.b.base_url();
    let (_, second) = cores(cx, &rig, &two);
    two.b.hold_responses(CONNECTION, Some(HELD));
    join(cx, &two, &rig, &second, false);
    two.b
        .hold_responses("VoicePresenceController_leavePresence", Some(HELD));
    remove(cx, &rig, &b);
    until(cx, &rig, "one server", |root, cx| {
        root.servers_view(cx).is_none() && stored(&two, &url).is_empty()
    });
    until(cx, &rig, "logged out", |_, _| logged_out(&two.b));
    assert!(second.voice().room.is_none());
}

#[gpui_kit::test]
fn two_entries_of_one_address_keep_what_is_stored_by_address(cx: &mut TestAppContext) {
    let two = two();
    let (_, b) = two.ids.clone();
    let url = two.b.base_url();
    let mut saved = list(&two);
    let mut other = saved.entry(&url).cloned().unwrap();
    other.id = ServerId::random().unwrap();
    other.account.as_mut().unwrap().user_id = "another".into();
    saved.servers.push(other);
    std::fs::write(
        two.dir.join("servers.json"),
        serde_json::to_vec(&saved).unwrap(),
    )
    .unwrap();
    let rig = both_ready(cx, &two);
    let key = format!("{url} me x");
    rig.root.update(cx, |root, cx| {
        root.update_settings(cx, |settings| {
            settings.user_volumes.insert(key.clone(), 40);
        })
    });
    remove(cx, &rig, &b);
    until(cx, &rig, "removed", |root, _| {
        root.several.removing.is_none() && list(&two).servers.len() == 2
    });
    wait(cx, &rig, 400);
    assert!(
        stored(&two, &url)
            .iter()
            .any(|key| key.starts_with("device-id:"))
    );
    rig.root.update(cx, |root, _| {
        assert!(root.settings.get().user_volumes.contains_key(&key));
    });
}

#[gpui_kit::test]
fn quitting_with_an_add_waiting_leaves_nothing(cx: &mut TestAppContext) {
    let two = two();
    let rig = both_ready(cx, &two);
    let new = third(&two);
    let url = new.base_url();
    let before = keys(&two);
    type_address(cx, &rig, &url);
    pending(cx, &rig);
    until(cx, &rig, "its device id", |_, _| {
        !stored(&two, &url).is_empty()
    });
    cx.update(|cx| rig.root.update(cx, |root, cx| root.shutdown(cx)));
    assert_eq!(keys(&two), before);
}

#[gpui_kit::test]
fn cancel_during_the_address_test_opens_nothing_and_frees_the_address(cx: &mut TestAppContext) {
    let two = two();
    let rig = both_ready(cx, &two);
    let new = third(&two);
    let url = new.base_url();
    let before = keys(&two);
    new.hold_responses(
        "InstanceController_getPublicSettings",
        Some(Duration::from_millis(1500)),
    );
    type_address(cx, &rig, &url);
    wait(cx, &rig, 500);
    cancel(cx, &rig);
    wait(cx, &rig, 1500);
    rig.root.update(cx, |root, cx| {
        assert!(root.several.adding.is_none() && root.auth.is_none());
        assert_eq!(root.cores(cx).len(), 2);
    });
    assert_eq!(keys(&two), before);
    // Cancelled again and typed again while the first test still runs: it is not "in use".
    type_address(cx, &rig, &url);
    wait(cx, &rig, 500);
    cancel(cx, &rig);
    type_address(cx, &rig, &url);
    pending(cx, &rig);
}

// ---- A ring, a key and the badge while an add is up. ----

/// A DM call rings on `id`'s server.
fn ring(cx: &mut TestAppContext, two: &Two, rig: &AppRig, id: &ServerId) -> Arc<Core> {
    let server = if *id == two.ids.0 { &two.a } else { &two.b };
    let core = rig.root.update(cx, |root, cx| core_of(root, id, cx));
    until(cx, rig, "its DMs", |_, _| !core.dm_list().rows.is_empty());
    let dm = core
        .dm_list()
        .rows
        .into_iter()
        .find(|dm| !dm.is_group)
        .expect("a one-to-one DM");
    assert!(server.dm_call_join(&dm.id, &dm.members[0].id));
    until(cx, rig, "the ring", |_, _| core.incoming_call().is_some());
    core
}

fn press(cx: &mut TestAppContext, rig: &AppRig, id: &str) {
    let id = gpui_kit::SharedString::from(id.to_owned());
    cx.update_window(rig.window, |_, window, cx| {
        window.render_frame(cx);
        window.click(id, cx)
    })
    .expect("window");
    settle(cx, rig);
}

#[gpui_kit::test]
fn a_ring_is_answered_from_each_screen_of_an_add(cx: &mut TestAppContext) {
    // (which server rings, how far the add is)
    for (on_screen, step) in [
        (false, "connect"),
        (true, "connect"),
        (false, "sign-in"),
        (false, "register"),
    ] {
        let two = two();
        let rig = both_ready(cx, &two);
        let (a, b) = two.ids.clone();
        let new = third(&two);
        if step == "connect" {
            open_add(cx, &rig);
        } else {
            type_address(cx, &rig, &new.base_url());
            pending(cx, &rig);
        }
        if step == "register" {
            cx.update_window(rig.window, |_, window, cx| {
                rig.root
                    .update(cx, |root, cx| root.open_register(None, window, cx))
            })
            .expect("window");
        }
        let id = if on_screen { &a } else { &b };
        two.a.hold_responses(CONNECTION, Some(HELD));
        two.b.hold_responses(CONNECTION, Some(HELD));
        let core = ring(cx, &two, &rig, id);
        press(cx, &rig, "incoming-accept");
        until(cx, &rig, step, |root, cx| {
            root.several.adding.is_none()
                && root.server_id(cx) == *id
                && core.voice().room.is_some()
        });
        rig.root
            .update(cx, |root, cx| assert_eq!(root.cores(cx).len(), 2, "{step}"));
    }
}

#[gpui_kit::test]
fn push_to_talk_works_on_the_connect_step_of_an_add(cx: &mut TestAppContext) {
    // One server with a connected call: the connect step is the same with any number. A real
    // start lends what opens a server, which the call rig has no use for otherwise.
    let two = two();
    let started = start(
        StartOptions {
            secrets: two.secrets.clone(),
            clock: Arc::new(TestClock),
            data_dir: two.dir.clone(),
            audio: Some(Arc::new(
                semaphore_media_livekit::audio::virtual_io::VirtualIo::new(),
            )),
            heartbeat: Duration::from_secs(60),
            video_sources: None,
            screen_capture: None,
            system_audio: None,
            cache_dir: two.dir.join("cache"),
        },
        Arc::new(crate::runtime::Activity::default()),
    );
    let lender = started.services.recv_blocking().expect("services");
    let builder = lender.builder.clone();
    let mut app = app_over(
        cx,
        900.,
        fake_server_on(Rig::with_media(), 10, 9, 0),
        Some("https://a.example"),
        |settings| settings.voice.input_mode = crate::settings::InputMode::PushToTalk,
        move |services| services.builder = builder,
    );
    app.core.core.channels("comm".into());
    app.pump(cx);
    app.runtime
        .block_on(app.core.core.join_voice(CHANNEL.into()))
        .expect("joined");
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
    cx.update_window(app.app.window, |_, window, cx| {
        app.app
            .root
            .update(cx, |root, cx| root.open_add_server(None, None, window, cx))
    })
    .expect("window");
    cx.run_until_parked();
    let engine = app
        .app
        .root
        .read_with(cx, |root, _| root.voice.as_ref().unwrap().engine.clone());
    let key = Keystroke::parse("f8").expect("a key");
    cx.update_window(app.app.window, |_, window, cx| {
        assert!(app.app.root.read(cx).several.adding.is_some());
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
    cx.update_window(app.app.window, |_, window, cx| {
        window.dispatch_event(KeyUpEvent { keystroke: key }.to_platform_input(), cx);
    })
    .expect("window");
    assert!(!engine.ptt_pressed(), "let go");
    lender.shutdown();
}

#[gpui_kit::test]
fn removing_a_ringing_server_stops_the_ring(cx: &mut TestAppContext) {
    for on_screen in [false, true] {
        let two = two();
        let rig = both_ready(cx, &two);
        let b = two.ids.1.clone();
        if on_screen {
            show(cx, &rig, &b);
        }
        ring(cx, &two, &rig, &b);
        until(cx, &rig, "its sound", |root, _| root.ringing());
        remove(cx, &rig, &b);
        until(cx, &rig, "one server, quiet", |root, cx| {
            root.servers_view(cx).is_none() && !root.ringing()
        });
    }
}

#[gpui_kit::test]
fn turning_one_servers_notifications_off_leaves_the_others_ring(cx: &mut TestAppContext) {
    let two = two();
    let rig = both_ready(cx, &two);
    let (a, b) = two.ids.clone();
    ring(cx, &two, &rig, &b);
    until(cx, &rig, "its sound", |root, _| root.ringing());
    act(cx, &rig, &a, ServerAction::ToggleNotifications);
    settle(cx, &rig);
    rig.root.update(cx, |root, _| assert!(root.ringing()));
    act(cx, &rig, &b, ServerAction::ToggleNotifications);
    until(cx, &rig, "quiet", |root, _| !root.ringing());
}

#[gpui_kit::test]
fn a_server_with_notifications_off_raises_no_notification_sound_or_ring(cx: &mut TestAppContext) {
    let two = two();
    let rig = both_ready(cx, &two);
    let b = two.ids.1.clone();
    act(cx, &rig, &b, ServerAction::ToggleNotifications);
    let notification = OsNotification {
        id: "n-1".into(),
        tag: "dm-1".into(),
        kind: NotificationKind::DirectMessage,
        title: "Aiko".into(),
        body: "hello".into(),
        link: MessageLink {
            community_id: None,
            conversation: Conversation::DirectMessage { id: "dm".into() },
            message_id: None,
        },
        parent_message_id: None,
        sound: Some(semaphore_core::model::NotifySound::Dm),
        sender: None,
        conversation_title: None,
        is_group: false,
        sent_at_ms: None,
    };
    let played = |root: &AppRoot| root.inbox.sounds().expect("sounds").played_notifications();
    let before = rig.root.update(cx, |root, _| played(root));
    cx.update(|cx| emit_core_event(&b, &CoreEvent::Notify { notification }, cx));
    cx.run_until_parked();
    assert_eq!(rig.notified(), Vec::<String>::new(), "no notification");
    rig.root
        .update(cx, |root, _| assert_eq!(played(root), before, "no sound"));
    ring(cx, &two, &rig, &b);
    wait(cx, &rig, 400);
    rig.root
        .update(cx, |root, _| assert!(!root.ringing(), "no ring"));
}

#[gpui_kit::test]
fn a_server_with_notifications_off_leaves_the_others_inbox_count_in_the_dock(
    cx: &mut TestAppContext,
) {
    let two = two();
    let rig = both_ready(cx, &two);
    let (a, b) = two.ids.clone();
    let of = |root: &AppRoot, id: &ServerId, cx: &App| {
        let unread = core_of(root, id, cx).inbox_unread();
        unread.direct_messages + unread.mentions
    };
    until(cx, &rig, "both have unread", |root, cx| {
        of(root, &a, cx) > 0 && of(root, &b, cx) > 0
    });
    for quiet in [&b, &a] {
        act(cx, &rig, quiet, ServerAction::ToggleNotifications);
        let other = if *quiet == a { &b } else { &a };
        for shown in [&a, &b] {
            show(cx, &rig, shown);
            settle(cx, &rig);
            rig.root.update(cx, |root, cx| {
                let view = root.servers_view(cx).expect("two");
                assert_eq!(view.inbox_count, of(root, other, cx));
            });
        }
        act(cx, &rig, quiet, ServerAction::ToggleNotifications);
    }
}

// ---- What a removal and an add do. ----

#[gpui_kit::test]
fn removing_a_server_takes_its_saved_volumes_only(cx: &mut TestAppContext) {
    let two = two();
    let rig = both_ready(cx, &two);
    let b = two.ids.1.clone();
    let (url_a, url_b) = (two.a.base_url(), two.b.base_url());
    rig.root.update(cx, |root, cx| {
        root.update_settings(cx, |settings| {
            settings.user_volumes.insert(format!("{url_a} me x"), 40);
            settings.user_volumes.insert(format!("{url_b} me x"), 60);
        })
    });
    remove(cx, &rig, &b);
    until(cx, &rig, "one server", |root, cx| {
        root.servers_view(cx).is_none()
    });
    rig.root.update(cx, |root, _| {
        let kept: Vec<_> = root.settings.get().user_volumes.keys().cloned().collect();
        assert_eq!(kept, [format!("{url_a} me x")]);
    });
}

#[gpui_kit::test]
fn a_removal_is_marked_signs_out_and_ends_the_socket(cx: &mut TestAppContext) {
    let two = two();
    let rig = both_ready(cx, &two);
    let b = two.ids.1.clone();
    let url = two.b.base_url();
    let (_, second) = cores(cx, &rig, &two);
    two.b.hold_responses(CONNECTION, Some(HELD));
    join(cx, &two, &rig, &second, false);
    two.b
        .hold_responses("AuthController_logout", Some(Duration::from_millis(1500)));
    remove(cx, &rig, &b);
    assert!(
        list(&two).entry(&url).is_some_and(|e| e.removing),
        "marked while the sign-out waits"
    );
    until(cx, &rig, "gone", |_, _| list(&two).entry(&url).is_none());
    until(cx, &rig, "logged out", |_, _| logged_out(&two.b));
    until(cx, &rig, "socket ended", |_, _| {
        two.b
            .requests()
            .iter()
            .any(|record| matches!(record, Record::Socket { event, .. } if event == "disconnect"))
    });
    // The sign-out left the call, which only it does.
    assert!(
        requests(&two.b)
            .iter()
            .any(|request| request.ends_with("/voice-presence/leave")),
        "{:?}",
        requests(&two.b)
    );
}

#[gpui_kit::test]
fn removing_a_server_stops_its_downloads_and_no_others(cx: &mut TestAppContext) {
    let two = two();
    let rig = both_ready(cx, &two);
    let (a, b) = two.ids.clone();
    let held = [Arc::new(()), Arc::new(())];
    std::fs::create_dir_all(two.dir.join("downloads")).unwrap();
    rig.root.update(cx, |root, cx| {
        let handle = root.services(cx).expect("open").exec.handle().clone();
        for (id, guard) in [&a, &b].into_iter().zip(&held) {
            let mut download = Download::new("file.bin", &format!("file-of-{id}"));
            download.server = Some(id.clone());
            let guard = guard.clone();
            root.start_download(
                download,
                Target::Downloads(two.dir.join("downloads")),
                two.dir.clone(),
                handle.clone(),
                move |_| async move {
                    let _guard = guard;
                    std::future::pending().await
                },
                cx,
            );
        }
    });
    wait(cx, &rig, 300);
    assert_eq!(held.each_ref().map(Arc::strong_count), [2, 2], "both run");
    remove(cx, &rig, &b);
    until(cx, &rig, "stopped", |_, _| Arc::strong_count(&held[1]) == 1);
    assert_eq!(Arc::strong_count(&held[0]), 2, "the other goes on");
}

#[gpui_kit::test]
fn nothing_names_the_added_server_as_last_before_its_sign_in(cx: &mut TestAppContext) {
    let two = two();
    let rig = both_ready(cx, &two);
    let new = third(&two);
    type_address(cx, &rig, &new.base_url());
    pending(cx, &rig);
    wait(cx, &rig, 500);
    let last = std::fs::read_to_string(two.dir.join("last-server")).unwrap();
    assert_eq!(last.trim(), two.a.base_url());
    assert!(list(&two).entry(&new.base_url()).is_none());
}

#[gpui_kit::test]
fn an_added_server_records_replays_and_hears_the_system(cx: &mut TestAppContext) {
    let two = two();
    let (rig, _, _) = both_recording(cx, &two);
    let new = third(&two);
    type_address(cx, &rig, &new.base_url());
    let (id, core) = pending(cx, &rig);
    assert!(off(&core), "attached: {:?}", core.local_replay());
    rig.root.update(cx, |root, _| {
        let heard = root.several.heard.lock().unwrap();
        assert!(heard.iter().any(|(known, _)| *known == id), "system events");
    });
}

/// Keeps every byte the client sent to `target`.
fn recorder(target: &str) -> (String, Arc<Mutex<Vec<u8>>>) {
    let target = target.trim_start_matches("http://").to_owned();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let seen: Arc<Mutex<Vec<u8>>> = Arc::default();
    let log = seen.clone();
    std::thread::spawn(move || {
        for client in listener.incoming().flatten() {
            let Ok(server) = std::net::TcpStream::connect(&target) else {
                continue;
            };
            let (mut from, mut to) = (client.try_clone().unwrap(), server.try_clone().unwrap());
            let log = log.clone();
            std::thread::spawn(move || {
                let mut buffer = [0u8; 8192];
                while let Ok(read) = from.read(&mut buffer) {
                    if read == 0 {
                        break;
                    }
                    log.lock().unwrap().extend_from_slice(&buffer[..read]);
                    if to.write_all(&buffer[..read]).is_err() {
                        break;
                    }
                }
                to.shutdown(std::net::Shutdown::Write).ok();
            });
            let (mut from, mut to) = (server, client);
            std::thread::spawn(move || {
                std::io::copy(&mut from, &mut to).ok();
                to.shutdown(std::net::Shutdown::Write).ok();
            });
        }
    });
    (url, seen)
}

/// Every byte the new server gets, from the address test to a session.
#[gpui_kit::test]
fn the_added_server_gets_nothing_of_the_others(cx: &mut TestAppContext) {
    let two = two();
    let rig = both_ready(cx, &two);
    let new = third(&two);
    new.tag_refresh_tokens("refresh-of-gamma");
    let (url, seen) = recorder(&new.base_url());
    let mut forbidden: Vec<String> = two.secrets.0.lock().unwrap().values().cloned().collect();
    assert!(forbidden.iter().any(|v| v.starts_with("refresh-of-alpha")));
    assert!(forbidden.iter().any(|v| v.starts_with("refresh-of-beta")));
    for server in [&two.a, &two.b] {
        forbidden.push(server.base_url().trim_start_matches("http://").to_owned());
    }
    forbidden.push(two.ids.0.to_string());
    forbidden.push(two.ids.1.to_string());
    type_address(cx, &rig, &url);
    let (id, core) = pending(cx, &rig);
    forbidden.push(id.to_string());
    two.net
        .block_on(core.sign_in(url.clone(), "me".into(), "pw".into()))
        .expect("signed in");
    until(cx, &rig, "a session", |root, cx| {
        root.several.adding.is_none() && root.shell.is_some() && super::listed(root, &id, cx)
    });
    let all = String::from_utf8_lossy(&seen.lock().unwrap()).into_owned();
    assert!(all.contains("/api/auth/login"), "recorded");
    let shared: Vec<_> = forbidden
        .iter()
        .filter(|text| text.len() > 6 && all.contains(text.as_str()))
        .collect();
    assert!(shared.is_empty(), "{shared:?}");
}
