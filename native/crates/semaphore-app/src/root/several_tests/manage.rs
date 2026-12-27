//! Adding and removing a server while the app runs, and what a server's menu does.

use super::super::manage::ServerDialog;
use super::*;
use gpui_kit::test::TestWindowExt as _;
use semaphore_ui::auth::AuthEvent;
use semaphore_ui::settings::{ChooseServerEvent, RemoveServerEvent};
use semaphore_ui::shell::ServerAction;

pub(super) fn list(two: &Two) -> ServerList {
    ServerList::load(
        &two.dir,
        std::fs::read_to_string(two.dir.join("last-server"))
            .ok()
            .as_deref()
            .map(str::trim),
    )
}

pub(super) fn stored(two: &Two, url: &str) -> Vec<String> {
    let secrets = two.secrets.0.lock().unwrap();
    secrets
        .iter()
        .filter(|(key, value)| key.contains(url) || value.contains(url))
        .map(|(key, _)| key.clone())
        .collect()
}

pub(super) fn keys(two: &Two) -> Vec<String> {
    let mut keys: Vec<String> = two.secrets.0.lock().unwrap().keys().cloned().collect();
    keys.sort();
    keys
}

pub(super) fn act(cx: &mut TestAppContext, rig: &AppRig, id: &ServerId, action: ServerAction) {
    cx.update_window(rig.window, |_, window, cx| {
        rig.root
            .update(cx, |root, cx| root.server_action(id, action, window, cx))
    })
    .expect("window");
    cx.run_until_parked();
}

/// Asks to remove `id` and says yes.
pub(super) fn remove(cx: &mut TestAppContext, rig: &AppRig, id: &ServerId) {
    act(cx, rig, id, ServerAction::Remove);
    rig.root.update(cx, |root, cx| {
        let Some(ServerDialog::Remove { dialog, .. }) = &root.several.dialog else {
            panic!("asked first");
        };
        dialog
            .clone()
            .update(cx, |_, cx| cx.emit(RemoveServerEvent::Remove));
    });
    cx.run_until_parked();
}

/// "Add a server", then this address typed into the connect step.
pub(super) fn type_address(cx: &mut TestAppContext, rig: &AppRig, url: &str) {
    cx.update_window(rig.window, |_, window, cx| {
        rig.root
            .update(cx, |root, cx| root.open_add_server(None, None, window, cx))
    })
    .expect("window");
    let url = url.to_owned();
    rig.root.update(cx, |root, cx| {
        let screen = root.several.adding.as_ref().expect("adding").screen.clone();
        screen.update(cx, |_, cx| {
            cx.emit(AuthEvent::ConnectServer { url, name: None })
        });
    });
    cx.run_until_parked();
}

pub(super) fn third(two: &Two) -> FakeServer {
    let source = ScenarioSource::Second(Box::new(ScenarioSource::Named("showcase")));
    two.net
        .block_on(FakeServer::start(source))
        .expect("the scenario")
}

/// The server waiting for its sign-in, and its core.
pub(super) fn pending(cx: &mut TestAppContext, rig: &AppRig) -> (ServerId, Arc<Core>) {
    until(cx, rig, "the new server's sign-in", |root, _| {
        root.pending_add().is_some() && root.auth.is_some()
    });
    rig.root.update(cx, |root, cx| {
        let id = root.pending_add().expect("pending").clone();
        let core = core_of(root, &id, cx);
        (id, core)
    })
}

#[gpui_kit::test]
fn an_added_server_is_kept_only_once_signed_in(cx: &mut TestAppContext) {
    let two = two();
    let rig = both_ready(cx, &two);
    let new = third(&two);
    let before = std::fs::read_to_string(two.dir.join("servers.json")).unwrap();
    type_address(cx, &rig, &new.base_url());
    let (id, core) = pending(cx, &rig);
    assert_eq!(
        std::fs::read_to_string(two.dir.join("servers.json")).unwrap(),
        before,
        "nothing is written before the sign-in"
    );
    two.net
        .block_on(core.sign_in(new.base_url(), "me".into(), "pw".into()))
        .expect("signed in");
    until(cx, &rig, "the new server in the list", |root, _| {
        root.several.adding.is_none() && root.shell.is_some() && list(&two).servers.len() == 3
    });
    let entry = list(&two).entry(&new.base_url()).cloned().expect("listed");
    assert_eq!(entry.id, id, "the list and the app call it the same");
    assert!(!entry.legacy);
    rig.root.update(cx, |root, cx| {
        assert_eq!(root.server_id(cx), id);
        assert_eq!(root.servers_view(cx).expect("several").groups.len(), 3);
    });
}

#[gpui_kit::test]
fn cancelling_an_add_leaves_nothing_behind(cx: &mut TestAppContext) {
    let two = two();
    let rig = both_ready(cx, &two);
    let (a, _) = two.ids.clone();
    let new = third(&two);
    let before = (
        std::fs::read_to_string(two.dir.join("servers.json")).unwrap(),
        keys(&two),
    );
    type_address(cx, &rig, &new.base_url());
    let (id, _) = pending(cx, &rig);
    cx.update_window(rig.window, |_, window, cx| {
        rig.root
            .update(cx, |root, cx| root.cancel_add_server(window, cx))
    })
    .expect("window");
    settle(cx, &rig);
    rig.root.update(cx, |root, cx| {
        assert_eq!(root.server_id(cx), a, "back where it was");
        assert!(root.several.adding.is_none());
        assert!(root.cores(cx).iter().all(|(known, _)| *known != id));
    });
    assert_eq!(
        std::fs::read_to_string(two.dir.join("servers.json")).unwrap(),
        before.0
    );
    assert_eq!(keys(&two), before.1);
    assert!(!two.dir.join("servers").join(id.to_string()).exists());
}

#[gpui_kit::test]
fn an_address_already_there_opens_that_server(cx: &mut TestAppContext) {
    let two = two();
    let rig = both_ready(cx, &two);
    let (_, b) = two.ids.clone();
    type_address(cx, &rig, &format!("{}/", two.b.base_url()));
    until(cx, &rig, "the second on screen", |root, cx| {
        root.several.adding.is_none() && root.server_id(cx) == b
    });
    assert_eq!(list(&two).servers.len(), 2);
}

#[gpui_kit::test]
fn removing_a_server_leaves_nothing_of_it(cx: &mut TestAppContext) {
    let two = two();
    let rig = both_ready(cx, &two);
    let (a, b) = two.ids.clone();
    let url = two.b.base_url();
    assert!(
        !stored(&two, &url).is_empty(),
        "there was something to take"
    );
    remove(cx, &rig, &b);
    until(cx, &rig, "one server", |root, cx| {
        root.several.dialog.is_none()
            && root.servers_view(cx).is_none()
            && list(&two).servers.len() == 1
            && stored(&two, &url).is_empty()
    });
    let text = std::fs::read_to_string(two.dir.join("servers.json")).unwrap();
    assert!(
        !text.contains(&url) && !text.contains(&b.to_string()),
        "{text}"
    );
    for folder in ["servers", "open"] {
        assert!(!two.dir.join(folder).join(b.to_string()).exists());
    }
    rig.root.update(cx, |root, cx| {
        assert_eq!(root.server_id(cx), a);
        let settings = serde_json::to_string(root.settings.get()).expect("settings");
        assert!(!settings.contains(&url), "{settings}");
    });
    assert!(
        !stored(&two, &two.a.base_url()).is_empty(),
        "the other stays"
    );
}

#[gpui_kit::test]
fn removing_the_one_on_screen_shows_another_and_the_last_the_connect_step(cx: &mut TestAppContext) {
    let two = two();
    let rig = both_ready(cx, &two);
    let (a, b) = two.ids.clone();
    remove(cx, &rig, &a);
    until(cx, &rig, "the other on screen", |root, cx| {
        root.server_id(cx) == b && root.shell.is_some() && list(&two).servers.len() == 1
    });
    assert_eq!(
        std::fs::read_to_string(two.dir.join("last-server"))
            .unwrap()
            .trim(),
        two.b.base_url()
    );
    remove(cx, &rig, &b);
    until(cx, &rig, "the connect step", |root, cx| {
        list(&two).servers.is_empty()
            && root.shell.is_none()
            && root
                .auth
                .as_ref()
                .is_some_and(|auth| matches!(auth.read(cx).step(), AuthStep::ServerUrl { .. }))
    });
    assert!(!two.dir.join("last-server").exists());
    assert!(stored(&two, &two.a.base_url()).is_empty());
    assert!(stored(&two, &two.b.base_url()).is_empty());
}

#[gpui_kit::test]
fn an_unreachable_server_is_still_removed(cx: &mut TestAppContext) {
    let mut two = two();
    let url = two.b.base_url();
    let rig = both_ready(cx, &two);
    let (_, b) = two.ids.clone();
    let spare = third(&two);
    drop(std::mem::replace(&mut two.b, spare));
    remove(cx, &rig, &b);
    until(cx, &rig, "one server", |root, cx| {
        root.servers_view(cx).is_none()
            && list(&two).servers.len() == 1
            && stored(&two, &url).is_empty()
    });
}

#[gpui_kit::test]
fn a_removal_cut_short_is_finished_at_the_next_start(cx: &mut TestAppContext) {
    let two = two();
    let (a, b) = two.ids.clone();
    let url = two.b.base_url();
    let folder = two.dir.join("servers").join(b.to_string());
    std::fs::create_dir_all(&folder).unwrap();
    semaphore_core::servers::record_removing(&two.dir, &b);
    let rig = launch(cx, &two);
    until(cx, &rig, "the first server alone", |root, cx| {
        root.shell.is_some() && listed(root, &a, cx)
    });
    rig.root.update(cx, |root, cx| {
        assert!(root.servers_view(cx).is_none());
        assert_eq!(root.cores(cx).len(), 1);
    });
    assert_eq!(list(&two).servers.len(), 1);
    assert!(stored(&two, &url).is_empty());
    assert!(!folder.exists());
}

#[gpui_kit::test]
fn notifications_off_is_saved_for_that_server_and_leaves_its_badge_out(cx: &mut TestAppContext) {
    let two = two();
    let rig = both_ready(cx, &two);
    let (a, b) = two.ids.clone();
    until(cx, &rig, "unread on both servers", |root, cx| {
        [&a, &b]
            .into_iter()
            .all(|id| core_of(root, id, cx).inbox_unread().total > 0)
    });
    let both = rig
        .root
        .update(cx, |root, cx| root.combined_unread(cx).total);
    act(cx, &rig, &b, ServerAction::ToggleNotifications);
    until(cx, &rig, "saved", |_, _| {
        !list(&two).entry(&two.b.base_url()).unwrap().notifications
    });
    assert!(list(&two).entry(&two.a.base_url()).unwrap().notifications);
    rig.root.update(cx, |root, cx| {
        let alone = core_of(root, &a, cx).inbox_unread().total;
        assert_eq!(root.combined_unread(cx).total, alone);
        assert!(alone < both);
        let view = root.servers_view(cx).expect("still two");
        assert!(view.groups[0].notifications && !view.groups[1].notifications);
    });
}

#[gpui_kit::test]
fn pins_are_kept_across_servers_and_move(cx: &mut TestAppContext) {
    let two = two();
    let rig = both_ready(cx, &two);
    let keys = |root: &AppRoot, cx: &App| -> Vec<String> {
        root.servers_view(cx)
            .expect("several")
            .pins
            .iter()
            .map(|pin| scoped_tag(&pin.server, &pin.community.id))
            .collect()
    };
    let before = rig.root.update(cx, |root, cx| keys(root, cx));
    assert!(before.len() >= 2);
    rig.root.update(cx, |root, cx| {
        root.move_pin(&before[1], &before[0], cx);
        assert_eq!(keys(root, cx)[0], before[1]);
        let community = before[0].split_once('/').expect("a tag").1.to_owned();
        root.pin_community(&community, false, cx);
        assert!(!keys(root, cx).contains(&before[0]));
    });
    until(cx, &rig, "saved", |_, _| {
        list(&two).pins.len() == before.len() - 1
    });
}

#[gpui_kit::test]
fn an_invite_from_outside_asks_which_server(cx: &mut TestAppContext) {
    let two = two();
    let rig = both_ready(cx, &two);
    let (a, b) = two.ids.clone();
    cx.update_window(rig.window, |_, window, cx| {
        rig.root.update(cx, |root, cx| {
            let raw = "semaphore://join/abc123";
            let link = semaphore_ui::nav::parse_deep_link(raw).expect("a link");
            root.open_outside_link(raw, link, window, cx);
            assert_eq!(root.server_id(cx), a, "nothing happens before the answer");
        })
    })
    .expect("window");
    rig.root.update(cx, |root, cx| {
        let Some(ServerDialog::Choose { dialog, .. }) = &root.several.dialog else {
            panic!("asks");
        };
        let chosen = ChooseServerEvent::Chosen(b.clone());
        dialog.clone().update(cx, |_, cx| cx.emit(chosen));
    });
    until(cx, &rig, "the chosen server", |root, cx| {
        root.several.dialog.is_none() && root.server_id(cx) == b
    });
}

/// The press itself, through what is on screen: a menu drawn under the sheet would not get it.
#[gpui_kit::test]
fn the_server_menu_in_all_opens_over_the_sheet_and_takes_the_press(cx: &mut TestAppContext) {
    let two = two();
    let rig = both_ready(cx, &two);
    let (_, b) = two.ids.clone();
    let click = |cx: &mut TestAppContext, id: String| {
        cx.update_window(rig.window, |_, window, cx| {
            window.render_frame(cx);
            window.click(gpui_kit::SharedString::from(id), cx)
        })
        .expect("window");
        settle(cx, &rig);
    };
    settle(cx, &rig);
    click(cx, "dock-all".into());
    click(cx, format!("server-menu-{b}"));
    click(cx, "server-remove".into());
    rig.root.update(cx, |root, _| {
        assert!(matches!(
            &root.several.dialog,
            Some(ServerDialog::Remove { id, .. }) if *id == b
        ));
    });
}
