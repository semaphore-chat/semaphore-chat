//! Two servers in one app (#1575), against two fake servers: the same ids, other words.

use super::AppRoot;
use super::inbox::tests::{AppRig, TestClock, app_rig};
use crate::services::{StartOptions, start};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{App, AppContext as _, TestAppContext};
use semaphore_core::model::{
    Conversation, LoadState, MessageLink, NotificationKind, OsNotification, SessionState, ViewKey,
};
use semaphore_core::platform::{CoreError, KeepAwake, SecretStore};
use semaphore_core::servers::{ServerEntry, ServerId, ServerList, record_session, scoped_tag};
use semaphore_core::{Core, CoreEvent};
use semaphore_fake_server::{FakeServer, ScenarioSource};
use semaphore_net::{ClientInfo, HttpBackend};
use semaphore_ui::kit::emit_core_event;
use semaphore_ui::nav::Route;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Default)]
struct Secrets(Mutex<HashMap<String, String>>);

impl SecretStore for Secrets {
    fn load(&self, key: String) -> Result<Option<String>, CoreError> {
        Ok(self.0.lock().unwrap().get(&key).cloned())
    }
    fn save(&self, key: String, value: String) -> Result<(), CoreError> {
        self.0.lock().unwrap().insert(key, value);
        Ok(())
    }
    fn delete(&self, key: String) -> Result<(), CoreError> {
        self.0.lock().unwrap().remove(&key);
        Ok(())
    }
}

fn folder() -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let dir = std::env::temp_dir().join(format!(
        "semaphore-app-several-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Two fake servers, both signed in to in an earlier run, the first the one last on screen.
struct Two {
    net: tokio::runtime::Runtime,
    a: FakeServer,
    b: FakeServer,
    dir: PathBuf,
    secrets: Arc<Secrets>,
    ids: (ServerId, ServerId),
}

fn two() -> Two {
    let net = crate::runtime::net_runtime();
    let fake = |source| {
        net.block_on(FakeServer::start(source))
            .expect("the scenario")
    };
    let a = fake(ScenarioSource::Named("showcase"));
    let b = fake(ScenarioSource::Second(Box::new(ScenarioSource::Named(
        "showcase",
    ))));
    let secrets = Arc::new(Secrets::default());
    let dir = folder();
    let session = |server: &FakeServer| {
        let url = server.base_url();
        let backend = HttpBackend::new(secrets.clone(), ClientInfo::desktop());
        let (services, core) = crate::services::test_services(
            backend,
            Arc::new(TestClock),
            Arc::new(crate::runtime::Activity::default()),
        );
        net.block_on(core.sign_in(url, "me".into(), "pw".into()))
            .expect("signed in");
        services.shutdown();
        core
    };
    let core_a = session(&a);
    let core_b = session(&b);
    let (url_a, url_b) = (a.base_url(), b.base_url());
    record_session(&dir, &core_a, &url_a, Some("Alpha"));
    std::fs::write(dir.join("last-server"), &url_a).unwrap();
    let mut list = ServerList::load(&dir, Some(&url_a));
    let id_a = list.servers[0].id.clone();
    let id_b = ServerId::random().expect("an id");
    let other = folder();
    record_session(&other, &core_b, &url_b, Some("Beta"));
    let mut second: ServerEntry = ServerList::load(&other, Some(&url_b)).servers.remove(0);
    second.id = id_b.clone();
    second.legacy = false;
    list.servers.push(second);
    std::fs::write(
        dir.join("servers.json"),
        serde_json::to_vec(&list).expect("serializes"),
    )
    .unwrap();
    Two {
        net,
        a,
        b,
        dir,
        secrets,
        ids: (id_a, id_b),
    }
}

/// The app as `AppRoot::new` starts it on that folder, through `services::start`.
fn launch(cx: &mut TestAppContext, two: &Two) -> AppRig {
    let rig = app_rig(cx, false);
    cx.executor().allow_parking();
    let activity = Arc::new(crate::runtime::Activity::default());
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
        },
        activity,
    );
    let services = started.services.recv_blocking().expect("services");
    cx.update_window(rig.window, |_, window, cx| {
        rig.root.update(cx, |root, cx| {
            root.update_settings(cx, |settings| settings.voice.openh264 = false);
            let id = super::server_id_of(&services.data_dir, root.settings.get());
            root.server_root
                .update(cx, |server, _| server.id = id.clone());
            // `AppRoot::new` subscribes and pumps under the id it starts with.
            let subscription = super::server_root::subscribe(&root.server_root, cx);
            root._subscriptions.push(subscription);
            super::several::pump_events(id, started.events, cx);
            root.started(services, window, cx)
        });
    })
    .expect("window");
    rig
}

fn until(
    cx: &mut TestAppContext,
    rig: &AppRig,
    what: &str,
    ready: impl Fn(&AppRoot, &App) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        rig.root.update(cx, |_, cx| cx.notify());
        cx.update_window(rig.window, |_, window, cx| window.render_frame(cx))
            .expect("window");
        cx.run_until_parked();
        if rig.root.update(cx, |root, cx| ready(root, cx)) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn core_of(root: &AppRoot, id: &ServerId, cx: &App) -> Arc<Core> {
    root.cores(cx)
        .into_iter()
        .find(|(known, _)| known == id)
        .expect("the server is open")
        .1
}

fn listed(root: &AppRoot, id: &ServerId, cx: &App) -> bool {
    let core = core_of(root, id, cx);
    matches!(core.session(), SessionState::SignedIn { .. })
        && core.load_state(ViewKey::Communities) == LoadState::Ready
}

/// Both signed in, their communities listed and the first one's screens up.
fn both_ready(cx: &mut TestAppContext, two: &Two) -> AppRig {
    let rig = launch(cx, two);
    let (a, b) = two.ids.clone();
    until(cx, &rig, "both servers", |root, cx| {
        root.shell.is_some() && listed(root, &a, cx) && listed(root, &b, cx)
    });
    rig
}

fn show(cx: &mut TestAppContext, rig: &AppRig, id: &ServerId) {
    cx.update_window(rig.window, |_, window, cx| {
        rig.root
            .update(cx, |root, cx| assert!(root.show_server(id, window, cx)));
    })
    .expect("window");
}

fn route(root: &AppRoot, cx: &App) -> Route {
    root.shell
        .as_ref()
        .expect("a shell")
        .read(cx)
        .nav()
        .current()
        .clone()
}

#[gpui_kit::test]
fn both_servers_are_open_and_the_dock_and_all_show_each_with_its_own(cx: &mut TestAppContext) {
    let two = two();
    let rig = both_ready(cx, &two);
    let (a, b) = two.ids.clone();
    until(cx, &rig, "both online", |root, cx| {
        root.servers_view(cx)
            .is_some_and(|view| view.groups.iter().all(|group| group.state.is_none()))
    });
    rig.root.update(cx, |root, cx| {
        let view = root.servers_view(cx).expect("two servers");
        assert_eq!(
            view.groups
                .iter()
                .map(|group| (group.mark.name.to_string(), group.username.is_some()))
                .collect::<Vec<_>>(),
            [("Alpha".to_owned(), true), ("Beta".to_owned(), true)]
        );
        let (first, second) = (&view.groups[0].communities, &view.groups[1].communities);
        assert_eq!(first[0].id, second[0].id, "the same ids on both");
        let keys: std::collections::HashSet<String> = view
            .pins
            .iter()
            .map(|pin| scoped_tag(&pin.server, &pin.community.id))
            .collect();
        assert_eq!(keys.len(), view.pins.len());
        assert!(view.pins.iter().any(|pin| pin.server == b));
        assert_eq!(view.pins[0].server, a);
        let sum: u32 = [&a, &b]
            .iter()
            .map(|id| {
                let unread = core_of(root, id, cx).inbox_unread();
                unread.direct_messages + unread.mentions
            })
            .sum();
        assert_eq!(view.inbox_count, sum);
    });
}

#[gpui_kit::test]
fn switching_keeps_each_servers_place(cx: &mut TestAppContext) {
    let two = two();
    let rig = both_ready(cx, &two);
    let (a, b) = two.ids.clone();
    rig.root
        .update(cx, |root, cx| root.navigate(Route::Friends, cx));
    cx.run_until_parked();
    let first = rig.root.update(cx, |root, _| root.shell.clone());

    show(cx, &rig, &b);
    until(cx, &rig, "the second's screens", |root, cx| {
        root.server_id(cx) == b && root.shell.is_some()
    });
    rig.root.update(cx, |root, cx| {
        assert_ne!(root.shell, first);
        assert_ne!(route(root, cx), Route::Friends);
    });
    until(cx, &rig, "last-server", |_, _| {
        std::fs::read_to_string(two.dir.join("last-server"))
            .is_ok_and(|url| url.trim() == two.b.base_url())
    });

    show(cx, &rig, &a);
    rig.root.update(cx, |root, cx| {
        assert_eq!(root.shell, first, "the same screens, not rebuilt");
        assert_eq!(route(root, cx), Route::Friends);
    });
}

#[gpui_kit::test]
fn an_unreachable_server_never_blocks_the_other(cx: &mut TestAppContext) {
    let mut two = two();
    // The second server is down.
    let spare = two
        .net
        .block_on(FakeServer::start(ScenarioSource::Named("showcase")))
        .expect("the scenario");
    drop(std::mem::replace(&mut two.b, spare));
    let rig = launch(cx, &two);
    let (a, b) = two.ids.clone();
    until(cx, &rig, "the first server", |root, cx| {
        root.shell.is_some() && listed(root, &a, cx)
    });
    until(cx, &rig, "the second as reconnecting", |root, cx| {
        root.servers_view(cx).is_some_and(|view| {
            view.groups
                .iter()
                .any(|group| group.server == b && group.state.as_deref() == Some("Reconnecting"))
        })
    });
    // Its community can't be opened yet, and pressing it keeps this server on screen.
    cx.update_window(rig.window, |_, window, cx| {
        rig.root.update(cx, |root, cx| {
            root.open_server_community(&b, "any".into(), window, cx);
            assert_eq!(root.server_id(cx), a);
        });
    })
    .expect("window");
    rig.root.update(cx, |root, cx| {
        assert!(listed(root, &a, cx));
        assert!(root.shell.is_some());
    });
}

#[gpui_kit::test]
fn one_server_signing_out_leaves_the_other_on_screen(cx: &mut TestAppContext) {
    let two = two();
    let rig = both_ready(cx, &two);
    let (a, b) = two.ids.clone();
    rig.root
        .update(cx, |root, cx| root.navigate(Route::Friends, cx));
    cx.run_until_parked();
    let (shell, other) = rig
        .root
        .update(cx, |root, cx| (root.shell.clone(), core_of(root, &b, cx)));
    two.net.block_on(other.sign_out()).expect("signed out");
    until(cx, &rig, "signed out in All", |root, cx| {
        root.servers_view(cx).is_some_and(|view| {
            view.groups.iter().any(|group| {
                group.server == b
                    && group.state.as_deref() == Some("Signed out")
                    && group.communities.is_empty()
            })
        })
    });
    rig.root.update(cx, |root, cx| {
        assert_eq!(root.server_id(cx), a);
        assert_eq!(root.shell, shell);
        assert_eq!(route(root, cx), Route::Friends);
        assert!(listed(root, &a, cx));
        assert!(root.auth.is_none());
    });
    until(cx, &rig, "the list", |_, _| {
        let list = ServerList::load(&two.dir, Some(&two.a.base_url()));
        list.servers.len() == 2
            && list.servers[0].account.is_some()
            && list.servers[1].account.is_none()
            && list.last.as_ref() == Some(&a)
    });
    // Shown, it asks to sign in; the way back leads to the other one.
    show(cx, &rig, &b);
    until(cx, &rig, "its sign-in screen", |root, _| {
        root.auth.is_some()
    });
    rig.root.update(cx, |root, cx| {
        assert_eq!(root.way_back(cx).map(|(id, _)| id), Some(a.clone()));
        assert!(listed(root, &a, cx));
    });
}

#[gpui_kit::test]
fn a_ring_on_the_server_not_on_screen_is_heard_and_answered_there(cx: &mut TestAppContext) {
    let two = two();
    let rig = both_ready(cx, &two);
    let (a, b) = two.ids.clone();
    let other = rig.root.update(cx, |root, cx| core_of(root, &b, cx));
    until(cx, &rig, "its DMs", |_, _| !other.dm_list().rows.is_empty());
    let dm = other
        .dm_list()
        .rows
        .into_iter()
        .find(|dm| !dm.is_group)
        .expect("a one-to-one DM");
    assert!(two.b.dm_call_join(&dm.id, &dm.members[0].id));
    until(cx, &rig, "the ring", |_, _| other.incoming_call().is_some());
    rig.root.update(cx, |root, cx| {
        assert_eq!(root.server_id(cx), a, "it doesn't take the screen");
        assert!(root.another_server_rings(cx));
    });
}

#[gpui_kit::test]
fn a_notification_of_the_other_server_opens_it_there(cx: &mut TestAppContext) {
    let two = two();
    let rig = both_ready(cx, &two);
    let (a, b) = two.ids.clone();
    let other = rig.root.update(cx, |root, cx| core_of(root, &b, cx));
    until(cx, &rig, "its DMs", |_, _| !other.dm_list().rows.is_empty());
    let dm = other.dm_list().rows.remove(0).id;
    let notification = OsNotification {
        id: "n-1".into(),
        tag: "dm-1".into(),
        kind: NotificationKind::DirectMessage,
        title: "Aiko".into(),
        body: "hello".into(),
        link: MessageLink {
            community_id: None,
            conversation: Conversation::DirectMessage { id: dm.clone() },
            message_id: None,
        },
        parent_message_id: None,
        sound: None,
        sender: None,
        conversation_title: None,
        is_group: false,
        sent_at_ms: None,
    };
    cx.update(|cx| emit_core_event(&b, &CoreEvent::Notify { notification }, cx));
    cx.run_until_parked();
    let tag = scoped_tag(&b, "dm-1");
    assert_ne!(tag, scoped_tag(&a, "dm-1"));
    cx.update_window(rig.window, |_, window, cx| {
        rig.root.update(cx, |root, cx| {
            root.open_notification(&tag, window, cx);
        });
    })
    .expect("window");
    until(cx, &rig, "the second server's DM", |root, cx| {
        root.server_id(cx) == b
            && root.shell.is_some()
            && route(root, cx)
                == Route::DirectMessage {
                    dm_group_id: dm.clone(),
                }
    });
}

#[derive(Default)]
struct Sets(Mutex<Vec<bool>>);

impl KeepAwake for Sets {
    fn set(&self, on: bool) -> Result<(), CoreError> {
        self.0.lock().unwrap().push(on);
        Ok(())
    }
}

#[test]
fn one_core_letting_go_does_not_end_the_others_keep_awake() {
    let sets = Arc::new(Sets::default());
    let awake = super::several::Awake::new(sets.clone());
    let (first, second) = (awake.holder(), awake.holder());
    first.set(true).unwrap();
    second.set(true).unwrap();
    first.set(false).unwrap();
    first.set(false).unwrap();
    assert_eq!(*sets.0.lock().unwrap(), [true]);
    second.set(false).unwrap();
    assert_eq!(*sets.0.lock().unwrap(), [true, false]);
}
