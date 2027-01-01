//! Two servers in one app (#1575), against two fake servers: the same ids, other words.

// The one inbox, the friends page, "New message" and the settings groups.
mod combined;
// Each server's encrypted chats.
mod e2ee;
mod manage;
// Giving up an add, removals that don't go through, and what reaches which server.
mod giving_up;

use super::AppRoot;
use super::downloads::{Download, Target};
use super::inbox::tests::{AppRig, TestClock, app_rig};
use super::manage::ServerDialog;
use crate::local_replays::LocalReplays;
use crate::local_replays::fake::Fake;
use crate::services::{Services, StartOptions, start};
use crate::settings::SavedCall;
use crate::voice::VoiceRequest;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{App, AppContext as _, Entity, Task, TestAppContext};
use semaphore_core::model::{
    ChannelKind, ClipDestination, ClipUpload, Conversation, JoinFailureClass, LoadState,
    LocalReplayStatus, MessageLink, NotificationKind, OsNotification, ReplayMinutes, SessionState,
    ViewKey, VoiceJoinOptions, VoiceRoom, VoiceStatus,
};
use semaphore_core::platform::{CoreError, KeepAwake, SecretStore};
use semaphore_core::servers::{
    ServerEntry, ServerId, ServerList, account_key, record_session, scoped_tag,
};
use semaphore_core::{Core, CoreEvent};
use semaphore_fake_server::{FakeServer, Record, ScenarioSource};
use semaphore_net::{ClientInfo, HttpBackend};
use semaphore_ui::auth::AuthStep;
use semaphore_ui::friends::FriendsEvent;
use semaphore_ui::kit::RowAction;
use semaphore_ui::kit::emit_core_event;
use semaphore_ui::nav::Route;
use semaphore_ui::replay::CaptureEvent;
use semaphore_ui::settings::SettingsTab;
use semaphore_ui::shell::lounge::{EntranceDialogEvent, EntranceSoundDialog};
use semaphore_ui::voice::{StreamKind, Watch};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

#[derive(Default)]
struct Secrets(
    Mutex<HashMap<String, String>>,
    /// Deletes of keys containing this are refused.
    Mutex<Option<String>>,
);

impl SecretStore for Secrets {
    fn load(&self, key: String) -> Result<Option<String>, CoreError> {
        Ok(self.0.lock().unwrap().get(&key).cloned())
    }
    fn save(&self, key: String, value: String) -> Result<(), CoreError> {
        self.0.lock().unwrap().insert(key, value);
        Ok(())
    }
    fn delete(&self, key: String) -> Result<(), CoreError> {
        let refused = self.1.lock().unwrap().clone();
        if refused.is_some_and(|part| key.contains(&part)) {
            return Err(CoreError::Unavailable {
                what: "the store".into(),
            });
        }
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
    _turn: MutexGuard<'static, ()>,
}

fn two() -> Two {
    let showcase = || ScenarioSource::Named("showcase");
    two_of(showcase(), ScenarioSource::Second(Box::new(showcase())))
}

/// [`two`], each server with its own data.
fn two_of(first: ScenarioSource, second_source: ScenarioSource) -> Two {
    // One two-server test at a time. Side by side they slow each other past the client's read
    // limit, which ends a join a test holds open.
    static TURN: Mutex<()> = Mutex::new(());
    let turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
    let net = crate::runtime::net_runtime();
    let fake = |source| {
        net.block_on(FakeServer::start(source))
            .expect("the scenario")
    };
    let a = fake(first);
    let b = fake(second_source);
    a.tag_refresh_tokens("refresh-of-alpha");
    b.tag_refresh_tokens("refresh-of-beta");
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
        _turn: turn,
    }
}

/// The app as `AppRoot::new` starts it on that folder, through `services::start`.
fn launch(cx: &mut TestAppContext, two: &Two) -> AppRig {
    launch_with(cx, two, |_| {})
}

fn launch_with(cx: &mut TestAppContext, two: &Two, set_up: impl FnOnce(&mut Services)) -> AppRig {
    let rig = app_rig(cx, false);
    cx.executor().allow_parking();
    // As `AppRoot::new`: the id is read before the start thread finishes a removal.
    let id = rig.root.update(cx, |root, _| {
        super::server_id_of(&two.dir, root.settings.get())
    });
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
            system_audio: None,
            cache_dir: two.dir.join("cache"),
        },
        activity,
    );
    let mut services = started.services.recv_blocking().expect("services");
    set_up(&mut services);
    cx.update_window(rig.window, |_, window, cx| {
        rig.root.update(cx, |root, cx| {
            root.update_settings(cx, |settings| settings.voice.openh264 = false);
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

/// What a platform frame does: the callbacks waiting for it, then a draw.
fn frame(cx: &mut TestAppContext, rig: &AppRig) {
    cx.update_window(rig.window, |_, window, cx| {
        window.simulate_next_frame(cx);
        window.render_frame(cx)
    })
    .expect("window");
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
        frame(cx, rig);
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
    let port = port_of(&two.b);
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
    // And it is taken in once it is back.
    let _back = two
        .net
        .block_on(FakeServer::start_on(
            ScenarioSource::Second(Box::new(ScenarioSource::Named("showcase"))),
            port,
        ))
        .expect("the server again");
    tick_until(cx, &rig, "the second is back", |root, cx| {
        listed(root, &b, cx)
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
    until(cx, &rig, "its sound", |root, _| root.ringing());
    rig.root.update(cx, |root, cx| {
        assert_eq!(root.server_id(cx), a, "it doesn't take the screen");
        assert!(root.another_server_rings(cx));
    });
    two.b.hold_responses(CONNECTION, Some(HELD));
    show(cx, &rig, &b);
    rig.root.update(cx, |root, cx| {
        root.accept_call(cx);
        assert!(root.answering(&b, cx));
        assert!(!root.answering(&a, cx));
    });
    until(cx, &rig, "answered on the second", |_, _| {
        other.voice().room.is_some()
    });
    rig.root.update(cx, |root, cx| {
        let first = core_of(root, &a, cx);
        assert!(first.voice().room.is_none());
    });
    until(cx, &rig, "quiet", |root, _| !root.ringing());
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

// ---- One server's doing never lands on another. ----

/// A fake server answers this late, so a join stays "connecting" for a whole test.
const HELD: Duration = Duration::from_secs(20);
/// Past every wait here, so that an upload held this long stays on its way.
const STALLED: Duration = Duration::from_secs(600);
const CONNECTION: &str = "LivekitController_getConnectionInfo";

fn port_of(server: &FakeServer) -> u16 {
    let url = server.base_url();
    let port = url.trim_end_matches('/').rsplit(':').next();
    port.and_then(|port| port.parse().ok()).expect("a port")
}

/// [`until`] with the app's clock moving, so that retry timers fire.
fn tick_until(
    cx: &mut TestAppContext,
    rig: &AppRig,
    what: &str,
    ready: impl Fn(&AppRoot, &App) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        cx.executor().advance_clock(Duration::from_millis(500));
        rig.root.update(cx, |_, cx| cx.notify());
        frame(cx, rig);
        cx.run_until_parked();
        if rig.root.update(cx, |root, cx| ready(root, cx)) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn settle(cx: &mut TestAppContext, rig: &AppRig) {
    let end = Instant::now() + Duration::from_millis(400);
    while Instant::now() < end {
        rig.root.update(cx, |_, cx| cx.notify());
        frame(cx, rig);
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn cores(cx: &mut TestAppContext, rig: &AppRig, two: &Two) -> (Arc<Core>, Arc<Core>) {
    let (a, b) = two.ids.clone();
    rig.root.update(cx, |root, cx| {
        (core_of(root, &a, cx), core_of(root, &b, cx))
    })
}

/// The first voice channel: its community and id.
fn voice_channel(cx: &mut TestAppContext, rig: &AppRig, core: &Arc<Core>) -> (String, String) {
    let find = |core: &Core| {
        core.communities().into_iter().find_map(|community| {
            core.channels(community.id.clone())
                .into_iter()
                .find(|channel| channel.kind == ChannelKind::Voice)
                .map(|channel| (community.id.clone(), channel.id))
        })
    };
    until(cx, rig, "a voice channel", |_, _| find(core).is_some());
    find(core).expect("found")
}

/// Joins `core`'s first voice channel, and waits for the call to be held.
fn join(cx: &mut TestAppContext, two: &Two, rig: &AppRig, core: &Arc<Core>, muted: bool) {
    let (_, channel) = voice_channel(cx, rig, core);
    let joining = core.clone();
    two.net.spawn(async move {
        let options = VoiceJoinOptions {
            muted,
            deafened: false,
            room_muted: false,
        };
        let _ = joining.join_voice_with(channel, options).await;
    });
    until(cx, rig, "the call", |_, _| core.voice().room.is_some());
    settle(cx, rig);
}

fn voice_changed(cx: &mut TestAppContext, id: &ServerId) {
    let event = CoreEvent::ViewChanged {
        view: ViewKey::Voice,
    };
    cx.update(|cx| emit_core_event(id, &event, cx));
    cx.run_until_parked();
}

#[gpui_kit::test]
fn the_server_fallen_back_from_comes_back(cx: &mut TestAppContext) {
    let mut two = two();
    let port = port_of(&two.a);
    let spare = two
        .net
        .block_on(FakeServer::start(ScenarioSource::Named("showcase")))
        .expect("the scenario");
    drop(std::mem::replace(&mut two.a, spare));
    let rig = launch(cx, &two);
    let (a, b) = two.ids.clone();
    until(cx, &rig, "fallen back", |root, cx| {
        root.server_id(cx) == b && root.shell.is_some()
    });
    let _back = two
        .net
        .block_on(FakeServer::start_on(
            ScenarioSource::Named("showcase"),
            port,
        ))
        .expect("the server again");
    tick_until(cx, &rig, "the first is back", |root, cx| {
        listed(root, &a, cx)
    });
}

#[gpui_kit::test]
fn signing_out_leaves_a_way_to_a_server_not_shown_yet(cx: &mut TestAppContext) {
    let two = two();
    let rig = both_ready(cx, &two);
    let (_, b) = two.ids.clone();
    let (first, _) = cores(cx, &rig, &two);
    two.net.block_on(first.sign_out()).expect("signed out");
    until(cx, &rig, "the sign-in screen", |root, _| {
        root.auth.is_some() && root.shell.is_none()
    });
    rig.root.update(cx, |root, cx| {
        assert_eq!(root.way_back(cx).map(|(id, _)| id), Some(b.clone()));
    });
}

#[gpui_kit::test]
fn retry_joins_the_room_on_its_own_server(cx: &mut TestAppContext) {
    let two = two();
    two.a.hold_responses(CONNECTION, Some(HELD));
    two.b.hold_responses(CONNECTION, Some(HELD));
    let rig = both_ready(cx, &two);
    let (a, b) = two.ids.clone();
    let (first, second) = cores(cx, &rig, &two);
    let (community, channel) = voice_channel(cx, &rig, &first);
    rig.root.update(cx, |root, cx| {
        let room = VoiceRoom::Channel {
            channel_id: channel,
            community_id: Some(community),
        };
        let class = JoinFailureClass::Unknown;
        root.show_join_failed(room, VoiceJoinOptions::default(), class, cx)
    });
    show(cx, &rig, &b);
    cx.update_window(rig.window, |_, window, cx| {
        rig.root.update(cx, |root, cx| root.press_retry(window, cx));
    })
    .expect("window");
    until(cx, &rig, "joined", |_, _| {
        first.voice().room.is_some() || second.voice().room.is_some()
    });
    assert!(second.voice().room.is_none(), "A's room was joined on B");
    rig.root
        .update(cx, |root, cx| assert_eq!(root.server_id(cx), a));
}

#[gpui_kit::test]
fn looking_at_a_server_does_not_rejoin_over_another_servers_call(cx: &mut TestAppContext) {
    let two = two();
    two.a.hold_responses(CONNECTION, Some(HELD));
    two.b.hold_responses(CONNECTION, Some(HELD));
    let rig = both_ready(cx, &two);
    let (_, b) = two.ids.clone();
    let (first, second) = cores(cx, &rig, &two);
    let (community, channel) = voice_channel(cx, &rig, &second);
    let SessionState::SignedIn { me } = second.session() else {
        panic!("signed in");
    };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("a time")
        .as_millis() as u64;
    let scope = account_key(&two.b.base_url(), &me.id);
    let saved = SavedCall {
        room_id: channel,
        community_id: Some(community),
        dm: false,
        muted: false,
        deafened: false,
        seen_at_ms: now - 60_000,
        rejoined_at_ms: None,
    };
    rig.root.update(cx, |root, cx| {
        root.update_settings(cx, |settings| {
            settings.saved_calls.insert(scope.clone(), saved);
        })
    });
    join(cx, &two, &rig, &first, true);
    show(cx, &rig, &b);
    settle(cx, &rig);
    assert_eq!(second.voice().status, VoiceStatus::Disconnected);
    assert!(first.voice().room.is_some(), "the call stays");
    rig.root.update(cx, |root, _| {
        assert!(
            !root.settings.get().saved_calls.contains_key(&scope),
            "dropped"
        );
    });
}

#[gpui_kit::test]
fn answering_on_the_other_server_keeps_me_muted(cx: &mut TestAppContext) {
    let two = two();
    two.a.hold_responses(CONNECTION, Some(HELD));
    two.b.hold_responses(CONNECTION, Some(HELD));
    let rig = both_ready(cx, &two);
    let (_, b) = two.ids.clone();
    let (first, second) = cores(cx, &rig, &two);
    join(cx, &two, &rig, &first, true);
    until(cx, &rig, "its DMs", |_, _| {
        !second.dm_list().rows.is_empty()
    });
    let dm = second.dm_list().rows.into_iter().find(|dm| !dm.is_group);
    let dm = dm.expect("a one-to-one DM");
    assert!(two.b.dm_call_join(&dm.id, &dm.members[0].id));
    until(cx, &rig, "the ring", |_, _| {
        second.incoming_call().is_some()
    });
    show(cx, &rig, &b);
    rig.root.update(cx, |root, cx| root.accept_call(cx));
    until(cx, &rig, "answered", |_, _| second.voice().room.is_some());
    settle(cx, &rig);
    assert!(second.voice().muted, "joined with an open microphone");
}

#[gpui_kit::test]
fn joining_on_the_other_server_keeps_me_muted_and_deafened(cx: &mut TestAppContext) {
    let two = two();
    two.a.hold_responses(CONNECTION, Some(HELD));
    two.b.hold_responses(CONNECTION, Some(HELD));
    let rig = both_ready(cx, &two);
    let (_, b) = two.ids.clone();
    let (first, second) = cores(cx, &rig, &two);
    join(cx, &two, &rig, &first, true);
    two.net
        .block_on(first.set_deafened(true))
        .expect("deafened");
    let (_, channel) = voice_channel(cx, &rig, &second);
    show(cx, &rig, &b);
    cx.update_window(rig.window, |_, window, cx| {
        rig.root
            .update(cx, |root, cx| root.join_from_card(channel, window, cx));
    })
    .expect("window");
    until(cx, &rig, "joined", |_, _| second.voice().room.is_some());
    settle(cx, &rig);
    assert!(second.voice().muted && second.voice().deafened);
}

#[gpui_kit::test]
fn a_save_asked_on_one_server_reads_that_server(cx: &mut TestAppContext) {
    let two = two();
    for (server, words) in [(&two.a, "from A"), (&two.b, "from B")] {
        server.put_file(
            "asked-file",
            "x.bin",
            "application/octet-stream",
            "USER_AVATAR",
            words.as_bytes().to_vec(),
        );
    }
    let rig = both_ready(cx, &two);
    let (_, b) = two.ids.clone();
    // Not in the app's data folder, which a download is never saved into.
    let out = folder().join("saved.bin");
    // The save window stays open until the answer is sent.
    let (answer, asked) = async_channel::bounded::<()>(1);
    let to = out.clone();
    cx.update(|cx| {
        cx.set_global(crate::Seams {
            pick_files: crate::system_pick_files(),
            save_path: std::rc::Rc::new(move |_: &str, cx: &mut App| {
                let (asked, to) = (asked.clone(), to.clone());
                cx.spawn(async move |_| {
                    asked.recv().await.ok();
                    Ok(Some(to))
                })
            }),
            open_url: std::rc::Rc::new(|_: &str, _: &mut App| {}),
            open_path: std::rc::Rc::new(|_: &std::path::Path, _: &mut App| {}),
        })
    });
    rig.root.update(cx, |root, cx| {
        root.download(Download::new("x.bin", "asked-file"), cx)
    });
    cx.run_until_parked();
    show(cx, &rig, &b);
    answer.try_send(()).expect("the window waits");
    until(cx, &rig, "the file", |_, _| out.exists());
    assert_eq!(std::fs::read_to_string(&out).expect("saved"), "from A");
}

#[gpui_kit::test]
fn signing_out_stops_only_that_servers_downloads_and_saves(cx: &mut TestAppContext) {
    let two = two();
    let rig = both_ready(cx, &two);
    let (a, b) = two.ids.clone();
    let done = Arc::new(AtomicBool::new(false));
    let finished = done.clone();
    let out = folder().join("slow.bin");
    let (release, held) = tokio::sync::oneshot::channel::<()>();
    let quiet_a = two.net.spawn(std::future::pending::<()>());
    let quiet_b = two.net.spawn(std::future::pending::<()>());
    rig.root.update(cx, |root, cx| {
        let handle = root.services(cx).expect("services").exec.handle().clone();
        root.start_download(
            Download::new("slow.bin", "f"),
            Target::Chosen(out.clone()),
            two.dir.clone(),
            handle,
            move |_| async move {
                let _ = held.await;
                finished.store(true, Ordering::SeqCst);
                Ok(())
            },
            cx,
        );
        root.downloads
            .stop_on_sign_out(a.clone(), quiet_a.abort_handle());
        root.downloads
            .stop_on_sign_out(b.clone(), quiet_b.abort_handle());
    });
    show(cx, &rig, &b);
    rig.root.update(cx, |root, cx| root.sign_out(cx));
    until(cx, &rig, "signed out", |root, _| root.shell.is_none());
    assert!(
        two.net
            .block_on(quiet_b)
            .expect_err("stopped")
            .is_cancelled()
    );
    assert!(!quiet_a.is_finished(), "B's sign-out stopped A's save");
    let _ = release.send(());
    until(cx, &rig, "A's download", |_, _| done.load(Ordering::SeqCst));
    quiet_a.abort();
}

#[gpui_kit::test]
fn an_answer_lands_on_the_server_that_was_asked(cx: &mut TestAppContext) {
    let two = two();
    let rig = both_ready(cx, &two);
    let (a, b) = two.ids.clone();
    let (first, _) = cores(cx, &rig, &two);
    until(cx, &rig, "its DMs", |_, _| !first.dm_list().rows.is_empty());
    let dm = first.dm_list().rows.into_iter().find(|dm| !dm.is_group);
    let friend = dm.expect("a one-to-one DM").members[0].id.clone();
    show(cx, &rig, &b);
    settle(cx, &rig);
    let before = rig.root.update(cx, |root, cx| route(root, cx));
    show(cx, &rig, &a);
    two.a.hold_responses(
        "DirectMessagesController_createDmGroup",
        Some(Duration::from_millis(500)),
    );
    let page = cx
        .update_window(rig.window, |_, _, cx| {
            cx.new(semaphore_ui::friends::FriendsPanel::new)
        })
        .expect("window");
    cx.update_window(rig.window, |_, window, cx| {
        rig.root.update(cx, |root, cx| {
            let event = FriendsEvent::Message { user_id: friend };
            root.u9_on_friends(&page, &event, window, cx)
        })
    })
    .expect("window");
    show(cx, &rig, &b);
    std::thread::sleep(Duration::from_millis(700));
    settle(cx, &rig);
    rig.root
        .update(cx, |root, cx| assert_eq!(route(root, cx), before));
    // Back on the first, its conversation is what was opened.
    show(cx, &rig, &a);
    until(cx, &rig, "the DM", |root, cx| {
        matches!(route(root, cx), Route::DirectMessage { .. })
    });
}

#[gpui_kit::test]
fn another_servers_voice_events_leave_the_watched_streams(cx: &mut TestAppContext) {
    let two = two();
    two.a.hold_responses(CONNECTION, Some(HELD));
    let rig = both_ready(cx, &two);
    let (a, b) = two.ids.clone();
    let (first, _) = cores(cx, &rig, &two);
    join(cx, &two, &rig, &first, false);
    rig.root.update(cx, |root, cx| {
        root.set_watching(Watch::new("someone", StreamKind::Screen), true, cx)
    });
    show(cx, &rig, &b);
    voice_changed(cx, &b);
    voice_changed(cx, &a);
    rig.root
        .update(cx, |root, _| assert_eq!(root.watched_streams().len(), 1));
}

#[gpui_kit::test]
fn a_shares_volume_is_kept_for_the_calls_server(cx: &mut TestAppContext) {
    let two = two();
    two.a.hold_responses(CONNECTION, Some(HELD));
    let rig = both_ready(cx, &two);
    let (_, b) = two.ids.clone();
    let (first, _) = cores(cx, &rig, &two);
    join(cx, &two, &rig, &first, false);
    show(cx, &rig, &b);
    rig.root.update(cx, |root, cx| {
        root.set_screen_share_volume("u-9".into(), 30, cx);
        let keys = format!("{:?}", root.settings.get().screen_share_volumes);
        assert!(keys.contains(&two.a.base_url()), "{keys}");
        assert!(!keys.contains(&two.b.base_url()), "{keys}");
    });
}

#[gpui_kit::test]
fn change_server_on_the_sign_in_screen_asks_to_remove_that_server(cx: &mut TestAppContext) {
    let two = two();
    let rig = both_ready(cx, &two);
    let (first, _) = cores(cx, &rig, &two);
    two.net.block_on(first.sign_out()).expect("signed out");
    until(cx, &rig, "the sign-in screen", |root, _| {
        root.auth.is_some() && root.shell.is_none()
    });
    cx.update_window(rig.window, |_, window, cx| {
        rig.root.update(cx, |root, cx| {
            assert!(root.refuse_change_server(window, cx));
            let auth = root.auth.clone().expect("the screen");
            root.open_connect_step(&auth, window, cx);
        })
    })
    .expect("window");
    settle(cx, &rig);
    rig.root.update(cx, |root, cx| {
        let step = root.auth.as_ref().expect("still").read(cx).step().clone();
        assert!(!matches!(step, AuthStep::ServerUrl { .. }), "{step:?}");
        assert!(matches!(
            &root.several.dialog,
            Some(ServerDialog::Remove { .. })
        ));
    });
}

#[gpui_kit::test]
fn a_typed_name_survives_showing_the_server(cx: &mut TestAppContext) {
    let two = two();
    let rig = both_ready(cx, &two);
    let (_, b) = two.ids.clone();
    show(cx, &rig, &b);
    // The list is written off the main thread: once `last-server` is, the name is too.
    until(cx, &rig, "the list written", |_, _| {
        std::fs::read_to_string(two.dir.join("last-server"))
            .is_ok_and(|url| url.trim() == two.b.base_url())
    });
    let list = ServerList::load(&two.dir, None);
    let entry = list.servers.iter().find(|entry| entry.id == b);
    assert_eq!(entry.expect("listed").name.as_deref(), Some("Beta"));
}

#[gpui_kit::test]
fn signing_out_of_another_server_leaves_the_calls_timer(cx: &mut TestAppContext) {
    let two = two();
    two.a.hold_responses(CONNECTION, Some(HELD));
    let rig = both_ready(cx, &two);
    let (_, b) = two.ids.clone();
    let (first, _) = cores(cx, &rig, &two);
    join(cx, &two, &rig, &first, false);
    rig.root.update(cx, |root, cx| {
        root.call_refresh = Some(Task::ready(()));
        root.with_server(&b, cx, |root, cx| root.forget_call(cx));
        assert!(root.call_refresh.is_some());
    });
}

// ---- Replays recorded on this computer: one recording, the call's server's. ----

/// [`both_ready`] with replays recorded here, through a fake engine.
fn both_recording(cx: &mut TestAppContext, two: &Two) -> (AppRig, Arc<Fake>, Arc<LocalReplays>) {
    let fake = Fake::new();
    let engine = fake.clone();
    let mut made = None;
    let rig = launch_with(cx, two, |services| {
        let replays = LocalReplays::new(
            engine,
            &two.dir.join("cache"),
            services.exec.handle().clone(),
            Arc::default(),
        );
        services.record_replays(replays.clone());
        made = Some(replays);
    });
    let (a, b) = two.ids.clone();
    until(cx, &rig, "both servers", |root, cx| {
        root.shell.is_some() && listed(root, &a, cx) && listed(root, &b, cx)
    });
    (rig, fake, made.expect("made"))
}

fn recording(core: &Core) -> bool {
    matches!(
        core.local_replay(),
        Some(LocalReplayStatus::Recording { .. })
    )
}

fn off(core: &Core) -> bool {
    core.local_replay() == Some(LocalReplayStatus::Off)
}

fn capture_open(root: &AppRoot, id: &ServerId, cx: &App) -> bool {
    root.server_root_of(id, cx)
        .is_some_and(|server| server.read(cx).capture_dialog().is_some())
}

/// A finished clip given to `id`'s server and followed by the app, as after "Capture".
fn send_clip(cx: &mut TestAppContext, rig: &AppRig, id: &ServerId, core: &Arc<Core>) -> u64 {
    let path = folder().join("clip.mp4");
    std::fs::write(&path, [7u8; 64]).expect("a clip");
    send_clip_at(cx, rig, id, core, path)
}

/// [`send_clip`] whose file is gone, so it stops.
fn send_stopped_clip(
    cx: &mut TestAppContext,
    rig: &AppRig,
    id: &ServerId,
    core: &Arc<Core>,
) -> u64 {
    send_clip_at(cx, rig, id, core, folder().join("gone.mp4"))
}

fn send_clip_at(
    cx: &mut TestAppContext,
    rig: &AppRig,
    id: &ServerId,
    core: &Arc<Core>,
    path: PathBuf,
) -> u64 {
    let clip = ClipUpload {
        path,
        size_bytes: 64,
        title: "Ace".into(),
        name: None,
        channel_id: None,
        has_voices: false,
        destination: ClipDestination::Library,
    };
    let number = core
        .add_clip_upload(clip, core.clip_session())
        .expect("taken");
    cx.update_window(rig.window, |_, window, cx| {
        let server = rig.root.read(cx).server_root_of(id, cx).expect("open");
        server.update(cx, |server, cx| {
            server.follow_clip(number, gpui_kit::WeakEntity::new_invalid(), window, cx)
        });
    })
    .expect("window");
    number
}

fn holds_quit(cx: &mut TestAppContext, rig: &AppRig) -> bool {
    rig.root.update(cx, |root, cx| {
        let held = root.hold_quit(super::quit::QuitThen::Quit, cx);
        root.quit_question = None;
        held
    })
}

#[gpui_kit::test]
fn one_recording_serves_every_server_and_follows_the_call(cx: &mut TestAppContext) {
    let two = two();
    two.a.hold_responses(CONNECTION, Some(HELD));
    two.b.hold_responses(CONNECTION, Some(HELD));
    let (rig, fake, replays) = both_recording(cx, &two);
    let (a, b) = two.ids.clone();
    let (first, second) = cores(cx, &rig, &two);
    rig.root.update(cx, |root, cx| {
        for id in [&a, &b] {
            let services = root.services_of(id, cx).expect("open");
            let held = services.local_replays.as_ref().expect("switched on");
            assert!(Arc::ptr_eq(held, &replays), "one for the process");
        }
    });
    // Neither asks its server to buffer a share.
    assert!(off(&first) && off(&second));

    join(cx, &two, &rig, &first, false);
    fake.share(3);
    replays.wake();
    until(cx, &rig, "told to the first", |_, _| recording(&first));
    assert!(off(&second));

    // The call moves: the first holds it until the second has taken it over.
    join(cx, &two, &rig, &second, false);
    assert!(recording(&first) && off(&second));
    // Not waited for, here and below: the join a leave ends is one the server still holds.
    let leaving = first.clone();
    two.net.spawn(async move { leaving.leave_voice().await });
    until(cx, &rig, "told to the second", |_, _| {
        recording(&second) && off(&first)
    });

    let leaving = second.clone();
    two.net.spawn(async move { leaving.leave_voice().await });
    until(cx, &rig, "over", |_, _| off(&second) && off(&first));

    cx.update(|cx| rig.root.update(cx, |root, cx| root.shutdown(cx)));
    assert!(!fake.recording_on(), "closed");
}

#[gpui_kit::test]
fn capture_from_another_servers_screen_saves_the_calls_recording(cx: &mut TestAppContext) {
    let two = two();
    two.a.hold_responses(CONNECTION, Some(HELD));
    let (rig, fake, replays) = both_recording(cx, &two);
    let (a, b) = two.ids.clone();
    let (first, second) = cores(cx, &rig, &two);
    join(cx, &two, &rig, &first, false);
    fake.share(3);
    replays.wake();
    until(cx, &rig, "recording", |_, _| recording(&first));
    // The save window stays open until answered.
    let out = folder().join("replay.mp4");
    let (answer, asked) = async_channel::bounded::<()>(1);
    let to = out.clone();
    cx.update(|cx| {
        cx.set_global(crate::Seams {
            pick_files: crate::system_pick_files(),
            save_path: std::rc::Rc::new(move |_: &str, cx: &mut App| {
                let (asked, to) = (asked.clone(), to.clone());
                cx.spawn(async move |_| {
                    asked.recv().await.ok();
                    Ok(Some(to))
                })
            }),
            open_url: std::rc::Rc::new(|_: &str, _: &mut App| {}),
            open_path: std::rc::Rc::new(|_: &std::path::Path, _: &mut App| {}),
        })
    });
    show(cx, &rig, &b);
    cx.update_window(rig.window, |_, window, cx| {
        rig.root.update(cx, |root, cx| {
            root.voice_request(VoiceRequest::OpenCapture, window, cx)
        });
    })
    .expect("window");
    until(cx, &rig, "the call's server's dialog", |root, cx| {
        root.server_id(cx) == a && capture_open(root, &a, cx)
    });
    assert!(!rig.root.update(cx, |root, cx| capture_open(root, &b, cx)));
    settle(cx, &rig);
    let dialog = rig.root.update(cx, |root, cx| {
        root.server_root.read(cx).capture_dialog().expect("open")
    });
    cx.update(|cx| {
        dialog.update(cx, |_, cx| {
            cx.emit(CaptureEvent::DownloadOnly {
                minutes: ReplayMinutes::One,
                trim: None,
                snapshot_id: None,
            })
        })
    });
    cx.run_until_parked();
    // Another server on screen, and signed out of: the first's recording and save are its own.
    show(cx, &rig, &b);
    rig.root.update(cx, |root, cx| root.sign_out(cx));
    until(cx, &rig, "signed out of the second", |_, _| {
        second.session() == SessionState::SignedOut
    });
    settle(cx, &rig);
    assert!(fake.recording_on() && recording(&first));
    assert!(rig.root.update(cx, |root, cx| capture_open(root, &a, cx)));
    answer.try_send(()).expect("the window waits");
    until(cx, &rig, "the clip saved", |_, _| out.exists());
}

#[gpui_kit::test]
fn a_clip_of_a_server_not_on_screen_keeps_its_row_and_asks_before_quitting(
    cx: &mut TestAppContext,
) {
    let two = two();
    two.a
        .hold_responses("FileUploadController_uploadFile", Some(STALLED));
    let rig = both_ready(cx, &two);
    let (a, b) = two.ids.clone();
    let (first, second) = cores(cx, &rig, &two);
    show(cx, &rig, &b);
    let number = send_clip(cx, &rig, &a, &first);
    until(cx, &rig, "its row in the stack", |root, cx| {
        root.transfer_rows(cx) == 1
    });
    assert!(second.clip_uploads().is_empty());
    assert!(holds_quit(cx, &rig));
    // Cancel on its row, from the other server's screen.
    rig.root.update(cx, |root, cx| {
        root.cancel_transfer(super::replay::CLIP_ROW | number, cx)
    });
    until(cx, &rig, "cancelled on its own server", |root, cx| {
        first.clip_uploads().is_empty() && root.transfer_rows(cx) == 0
    });
    assert!(!holds_quit(cx, &rig));
}

#[gpui_kit::test]
fn a_stopped_clip_stays_with_its_server_and_account(cx: &mut TestAppContext) {
    let two = two();
    two.a
        .hold_responses("FileUploadController_uploadFile", Some(STALLED));
    let rig = both_ready(cx, &two);
    let (a, b) = two.ids.clone();
    let (first, second) = cores(cx, &rig, &two);
    show(cx, &rig, &b);
    let number = send_clip(cx, &rig, &a, &first);
    // A file that is gone stops it.
    let gone = send_stopped_clip(cx, &rig, &a, &first);
    until(cx, &rig, "stopped", |_, _| {
        first
            .clip_uploads()
            .iter()
            .any(|clip| clip.failed.is_some())
    });
    until(cx, &rig, "both rows", |root, cx| {
        root.transfer_rows(cx) == 2
    });
    // Signing out of the other server leaves them.
    rig.root.update(cx, |root, cx| root.sign_out(cx));
    until(cx, &rig, "signed out of the second", |_, _| {
        second.session() == SessionState::SignedOut
    });
    settle(cx, &rig);
    assert_eq!(first.clip_uploads().len(), 2);
    rig.root
        .update(cx, |root, cx| assert_eq!(root.transfer_rows(cx), 2));
    // With nothing on its way, the stopped clip alone is asked about.
    assert!(first.cancel_clip_upload(number));
    until(cx, &rig, "one left", |root, cx| root.transfer_rows(cx) == 1);
    rig.root.update(cx, |root, cx| {
        assert!(root.hold_quit(super::quit::QuitThen::Quit, cx));
    });
    // Its row's Discard, from another server's screen, takes the question with it.
    cx.update_window(rig.window, |_, window, cx| {
        rig.root.update(cx, |root, cx| {
            let row = super::replay::CLIP_ROW | gone;
            root.stopped_clip_row(row, RowAction::Discard, window, cx)
        });
    })
    .expect("window");
    until(cx, &rig, "discarded", |root, cx| {
        first.clip_uploads().is_empty()
            && root.transfer_rows(cx) == 0
            && root.quit_question.is_none()
    });
    // Signing out of its own server takes what waits there, and its row.
    send_stopped_clip(cx, &rig, &a, &first);
    until(cx, &rig, "stopped again", |root, cx| {
        root.transfer_rows(cx) == 1
    });
    two.net.block_on(first.sign_out()).expect("signed out");
    until(cx, &rig, "all gone", |root, cx| root.transfer_rows(cx) == 0);
}

#[gpui_kit::test]
fn a_kept_invite_survives_a_look_at_another_server(cx: &mut TestAppContext) {
    let two = two();
    let rig = both_ready(cx, &two);
    let (a, b) = two.ids.clone();
    show(cx, &rig, &b);
    let core = rig.root.update(cx, |root, cx| core_of(root, &b, cx));
    let community = semaphore_fake_server::entity_uuid("c-couch");
    two.net
        .block_on(core.set_custom_link(community, "our-name".into()))
        .expect("set");
    two.net.block_on(core.sign_out()).expect("signed out");
    until(cx, &rig, "signed out", |root, _| {
        root.shell.is_none() && root.auth.is_some()
    });
    cx.update_window(rig.window, |_, _, cx| {
        rig.root.update(cx, |root, cx| {
            root.route_link(
                semaphore_ui::nav::DeepLink::Invite {
                    invite_code: "our-name".into(),
                },
                cx,
            )
        })
    })
    .expect("window");
    let deadline = Instant::now() + Duration::from_secs(20);
    while !cx
        .update_window(rig.window, |_, window, cx| {
            window.render_frame(cx);
            window.try_find("invite-sign-in").is_some()
        })
        .expect("window")
    {
        assert!(Instant::now() < deadline, "timed out: the invite");
        std::thread::sleep(Duration::from_millis(5));
        cx.run_until_parked();
    }
    cx.update_window(rig.window, |_, window, cx| {
        window.click("invite-sign-in", cx)
    })
    .expect("window");
    cx.run_until_parked();

    show(cx, &rig, &a);
    show(cx, &rig, &b);
    two.net
        .block_on(core.sign_in(two.b.base_url(), "me".into(), "pw".into()))
        .expect("signed in");
    until(cx, &rig, "the invite again", |root, cx| {
        root.shell.is_some()
            && route(root, cx)
                == Route::Invite {
                    invite_code: "our-name".into(),
                }
    });
}

#[gpui_kit::test]
fn each_server_is_told_of_the_voices_held_from_its_own_call(cx: &mut TestAppContext) {
    let two = two();
    two.a.hold_responses(CONNECTION, Some(HELD));
    two.b.hold_responses(CONNECTION, Some(HELD));
    let (rig, fake, replays) = both_recording(cx, &two);
    let (a, _) = two.ids.clone();
    let (first, second) = cores(cx, &rig, &two);
    join(cx, &two, &rig, &first, false);
    fake.share(3);
    replays.wake();
    until(cx, &rig, "told to the first", |_, _| replays.keeps(&first));
    assert!(!replays.keeps(&second));

    // A save that waits for its window holds the first call's voices.
    let out = folder().join("held.mp4");
    let (answer, asked) = async_channel::bounded::<()>(1);
    let to = out.clone();
    cx.update(|cx| {
        cx.set_global(crate::Seams {
            pick_files: crate::system_pick_files(),
            save_path: std::rc::Rc::new(move |_: &str, cx: &mut App| {
                let (asked, to) = (asked.clone(), to.clone());
                cx.spawn(async move |_| {
                    asked.recv().await.ok();
                    Ok(Some(to))
                })
            }),
            open_url: std::rc::Rc::new(|_: &str, _: &mut App| {}),
            open_path: std::rc::Rc::new(|_: &std::path::Path, _: &mut App| {}),
        })
    });
    cx.update_window(rig.window, |_, window, cx| {
        rig.root.update(cx, |root, cx| {
            root.voice_request(VoiceRequest::OpenCapture, window, cx)
        });
    })
    .expect("window");
    until(cx, &rig, "the dialog", |root, cx| {
        capture_open(root, &a, cx)
    });
    settle(cx, &rig);
    let dialog = rig.root.update(cx, |root, cx| {
        root.server_root.read(cx).capture_dialog().expect("open")
    });
    cx.update(|cx| {
        dialog.update(cx, |_, cx| {
            cx.emit(CaptureEvent::DownloadOnly {
                minutes: ReplayMinutes::One,
                trim: None,
                snapshot_id: None,
            })
        })
    });
    // Its preview's player holds the files too, and goes with the dialog.
    drop(dialog);
    cx.run_until_parked();

    // The other server takes the call and records its own share.
    join(cx, &two, &rig, &second, false);
    let leaving = first.clone();
    two.net.spawn(async move { leaving.leave_voice().await });
    until(cx, &rig, "the call moved", |_, _| off(&first));
    fake.share(3);
    replays.wake();
    until(cx, &rig, "both held", |_, _| {
        replays.keeps(&second) && replays.keeps(&first)
    });

    answer.try_send(()).expect("the window waits");
    until(cx, &rig, "the first let go", |_, _| !replays.keeps(&first));
    assert!(replays.keeps(&second));
    until(cx, &rig, "saved", |_, _| out.exists());
}

#[gpui_kit::test]
fn a_dialog_names_and_loses_voices_by_its_own_servers_call(cx: &mut TestAppContext) {
    let two = two();
    two.a.hold_responses(CONNECTION, Some(HELD));
    two.b.hold_responses(CONNECTION, Some(HELD));
    let (rig, fake, replays) = both_recording(cx, &two);
    let (a, b) = two.ids.clone();
    let (first, second) = cores(cx, &rig, &two);
    join(cx, &two, &rig, &first, false);
    fake.share(3);
    replays.wake();
    until(cx, &rig, "told to the first", |_, _| replays.keeps(&first));
    // Someone the first server's call has. The second server has no call to name them from.
    until(cx, &rig, "someone", |_, _| {
        !first.voice().participants.is_empty()
    });
    let person = first.voice().participants.remove(0);
    let name = person.user.display_name.unwrap_or(person.user.username);
    fake.push_sound(semaphore_replay::Track::Person(person.identity.clone()), 3);
    assert!(second.voice().participants.is_empty());

    cx.update_window(rig.window, |_, window, cx| {
        rig.root.update(cx, |root, cx| {
            root.voice_request(VoiceRequest::OpenCapture, window, cx)
        });
    })
    .expect("window");
    until(cx, &rig, "the dialog", |root, cx| {
        capture_open(root, &a, cx)
    });
    let dialog = rig.root.update(cx, |root, cx| {
        root.server_root.read(cx).capture_dialog().expect("open")
    });
    // No preview player: it runs on a thread of its own.
    cx.update(|cx| dialog.update(cx, |dialog, cx| dialog.set_players(None, cx)));
    // The dialog looks every half second: time passes until it says `done`.
    let look_until =
        |cx: &mut TestAppContext,
         what: &str,
         done: &dyn Fn(&semaphore_ui::replay::CaptureReplayDialog) -> bool| {
            let deadline = Instant::now() + Duration::from_secs(20);
            while !cx.update(|cx| done(dialog.read(cx))) {
                assert!(Instant::now() < deadline, "timed out: {what}");
                cx.executor().advance_clock(Duration::from_millis(500));
                settle(cx, &rig);
            }
        };
    look_until(cx, "their name", &|dialog| {
        dialog.sound_notes().voices.as_deref() == Some(name.as_str())
    });

    // Looking at the other server changes nothing about whose call it is.
    show(cx, &rig, &b);
    fake.refuse(&person.identity);
    let line = semaphore_core::wording::voices_removed(&[name.as_str()]);
    look_until(cx, "the line", &|dialog| {
        dialog.voices_removed() == Some(line.as_str())
    });
}

/// The listener's switch is this computer's: every signed-in server's core hears it. An entrance
/// sound dialog is its server's, and goes when another server is shown.
#[gpui_kit::test]
fn entrance_sounds_reach_every_server_and_the_dialog_stays_with_its_own(cx: &mut TestAppContext) {
    let two = two();
    let rig = both_ready(cx, &two);
    let (a, b) = two.ids.clone();
    let (core_a, core_b) = cores(cx, &rig, &two);
    assert!(core_a.entrance_sounds_on() && core_b.entrance_sounds_on());
    let (community, _) = voice_channel(cx, &rig, &core_a);
    let first = rig.root.read_with(cx, |root, _| root.server_root.clone());
    cx.update_window(rig.window, |_, window, cx| {
        first.update(cx, |server, cx| {
            server.open_entrance_sound(community.clone(), window, cx)
        })
    })
    .expect("window");
    assert!(first.read_with(cx, |server, _| server.entrance_dialog().is_some()));

    show(cx, &rig, &b);
    until(cx, &rig, "the second's screens", |root, cx| {
        root.server_id(cx) == b && root.shell.is_some()
    });
    assert!(first.read_with(cx, |server, _| server.entrance_dialog().is_none()));

    rig.root.update(cx, |root, cx| {
        root.open_settings(SettingsTab::VoiceVideo, cx)
    });
    until(cx, &rig, "the settings", |root, _| {
        root.account.settings.is_some()
    });
    let voice = rig.root.read_with(cx, |root, cx| {
        root.account
            .settings
            .as_ref()
            .expect("settings")
            .read(cx)
            .voice()
    });
    let mut state = voice.read_with(cx, |voice, _| voice.state().clone());
    state.entrance_sounds = false;
    voice.update(cx, |_, cx| {
        cx.emit(semaphore_ui::settings::VoiceSettingsEvent::Changed(state))
    });
    cx.run_until_parked();
    assert!(!core_a.entrance_sounds_on() && !core_b.entrance_sounds_on());
    assert_ne!(a, b);
}

/// The dialog is its community's server's: what it saves and previews goes there alone.
#[gpui_kit::test]
fn an_entrance_sound_is_saved_and_previewed_on_the_communitys_server(cx: &mut TestAppContext) {
    let two = two();
    let rig = both_ready(cx, &two);
    let (a, b) = two.ids.clone();
    let (core_a, core_b) = cores(cx, &rig, &two);
    for (id, core, own, other) in [(&a, &core_a, &two.a, &two.b), (&b, &core_b, &two.b, &two.a)] {
        show(cx, &rig, id);
        until(cx, &rig, "its screens", |root, cx| {
            root.server_id(cx) == *id && root.shell.is_some()
        });
        let (community, _) = voice_channel(cx, &rig, core);
        let (dialog, sound, file) = open_entrance(cx, &rig, core, &community);
        // Only this sound's: a server's pictures arrive when they like.
        let fetches = |server| {
            let paths = downloads(server);
            paths.iter().filter(|path| path.contains(&file)).count()
        };
        let before = (saves(other), fetches(other));
        let (saved, fetched) = (saves(own), fetches(own));
        pick(cx, &rig, &dialog, &sound);
        let previews = rig.root.read_with(cx, |root, _| root.sound_preview().1);
        cx.update(|cx| dialog.update(cx, |_, cx| cx.emit(EntranceDialogEvent::Play(file.clone()))));
        until(cx, &rig, "the save and the preview", |root, _| {
            saves(own) == saved + 1 && root.sound_preview().1 > previews
        });
        assert!(fetches(own) > fetched);
        settle(cx, &rig);
        assert_eq!((saves(other), fetches(other)), before, "the other server");
    }
}

/// "Remove this server" with its dialog open and a preview playing.
#[gpui_kit::test]
fn removing_the_server_closes_its_entrance_dialog_and_preview(cx: &mut TestAppContext) {
    let two = two();
    let rig = both_ready(cx, &two);
    let (_, b) = two.ids.clone();
    let (_, core_b) = cores(cx, &rig, &two);
    show(cx, &rig, &b);
    until(cx, &rig, "its screens", |root, cx| {
        root.server_id(cx) == b && root.shell.is_some()
    });
    // It plays until something stops it: nothing pulls its samples.
    let speaker = Arc::new(super::entrance_tests::Speaker::default());
    rig.root.update(cx, |root, _| {
        root.inbox.sounds = Some(crate::sounds::Sounds::start(speaker.clone()))
    });
    let (community, _) = voice_channel(cx, &rig, &core_b);
    let server = rig.root.read_with(cx, |root, _| root.server_root.clone());
    let (dialog, sound, file) = open_entrance(cx, &rig, &core_b, &community);
    pick(cx, &rig, &dialog, &sound);
    until(cx, &rig, "saved", |_, _| saves(&two.b) == 1);
    cx.update(|cx| dialog.update(cx, |_, cx| cx.emit(EntranceDialogEvent::Play(file))));
    until(cx, &rig, "the preview", |root, _| root.sound_preview().0);

    manage::remove(cx, &rig, &b);
    until(cx, &rig, "one server", |root, cx| {
        root.several.dialog.is_none() && root.servers_view(cx).is_none()
    });
    assert!(server.read_with(cx, |server, _| server.entrance_dialog().is_none()));
    assert!(!rig.root.read_with(cx, |root, _| root.sound_preview().0));
    // A dialog that is gone saves nothing, whatever it still says.
    cx.update(|cx| dialog.update(cx, |_, cx| cx.emit(EntranceDialogEvent::Pick(Some(sound)))));
    settle(cx, &rig);
    assert_eq!(saves(&two.b), 1, "only the pick made while it was there");
}

/// The same with no word from the server first: its screens go in the update that leaves it.
#[gpui_kit::test]
fn a_server_gone_as_it_is_left_takes_its_preview_with_it(cx: &mut TestAppContext) {
    let two = two();
    let rig = both_ready(cx, &two);
    let (a, b) = two.ids.clone();
    let (_, core_b) = cores(cx, &rig, &two);
    show(cx, &rig, &b);
    until(cx, &rig, "its screens", |root, cx| {
        root.server_id(cx) == b && root.shell.is_some()
    });
    let speaker = Arc::new(super::entrance_tests::Speaker::default());
    rig.root.update(cx, |root, _| {
        root.inbox.sounds = Some(crate::sounds::Sounds::start(speaker.clone()))
    });
    let (community, _) = voice_channel(cx, &rig, &core_b);
    let (dialog, sound, file) = open_entrance(cx, &rig, &core_b, &community);
    pick(cx, &rig, &dialog, &sound);
    cx.update(|cx| dialog.update(cx, |_, cx| cx.emit(EntranceDialogEvent::Play(file))));
    until(cx, &rig, "the preview", |root, _| root.sound_preview().0);

    cx.update_window(rig.window, |_, window, cx| {
        rig.root.update(cx, |root, cx| {
            assert!(root.show_server(&a, window, cx));
            assert!(root.take_server(&b, cx).is_some());
        })
    })
    .expect("window");
    cx.run_until_parked();
    assert!(!rig.root.read_with(cx, |root, _| root.sound_preview().0));
}

fn http(fake: &FakeServer) -> Vec<(String, String)> {
    fake.requests()
        .into_iter()
        .filter_map(|record| match record {
            Record::Http { method, path, .. } => Some((method, path)),
            Record::Socket { .. } => None,
        })
        .collect()
}

fn saves(fake: &FakeServer) -> usize {
    http(fake)
        .iter()
        .filter(|(method, path)| method == "PUT" && path.ends_with("/entrance"))
        .count()
}

fn downloads(fake: &FakeServer) -> Vec<String> {
    http(fake)
        .into_iter()
        .filter(|(method, path)| method == "GET" && path.starts_with("/api/file/"))
        .map(|(_, path)| path)
        .collect()
}

/// Picks `sound` and waits for the dialog to show it, as the Play button needs.
fn pick(cx: &mut TestAppContext, rig: &AppRig, dialog: &Entity<EntranceSoundDialog>, sound: &str) {
    let chosen = Some(sound.to_owned());
    cx.update(|cx| {
        dialog.update(cx, |_, cx| {
            cx.emit(EntranceDialogEvent::Pick(Some(sound.to_owned())))
        })
    });
    until(cx, rig, "the pick", |_, cx| {
        dialog.read(cx).view().selected == chosen
    });
}

/// Opens the community's dialog on the server on screen: it, and the WAV sound it lists (the
/// others need the players).
fn open_entrance(
    cx: &mut TestAppContext,
    rig: &AppRig,
    core: &Arc<Core>,
    community: &str,
) -> (Entity<EntranceSoundDialog>, String, String) {
    let server = rig.root.read_with(cx, |root, _| root.server_root.clone());
    cx.update_window(rig.window, |_, window, cx| {
        server.update(cx, |server, cx| {
            server.open_entrance_sound(community.to_owned(), window, cx)
        })
    })
    .expect("window");
    until(cx, rig, "its sounds", |_, _| {
        !core.entrance_sound(community.to_owned()).sounds.is_empty()
    });
    settle(cx, rig);
    let dialog = server
        .read_with(cx, |server, _| server.entrance_dialog().cloned())
        .expect("the dialog");
    let sound = core
        .entrance_sound(community.to_owned())
        .sounds
        .into_iter()
        .find(|sound| sound.name == "Silence")
        .expect("the WAV sound");
    (dialog, sound.id, sound.file_id)
}
