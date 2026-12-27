//! What a [`ServerRoot`](super::server_root::ServerRoot) asks of the app, and what a sign-out
//! leaves of its screens.

use super::inbox::tests::{AppRig, app_rig};
use super::server_root::{ServerEvent, ServerRoot};
use crate::sounds::Sounds;
use gpui_kit::{AppContext as _, Context, TestAppContext, Window};
use semaphore_core::CoreEvent;
use semaphore_core::backend::SessionBackend as _;
use semaphore_core::model::AdminPage;
use semaphore_core::platform::{Clock, CoreError, SecretStore};
use semaphore_fake_server::{FakeServer, ScenarioSource};
use semaphore_ui::community_settings::CommunityTab;
use semaphore_ui::home::{HomeEvent, InviteEvent};
use semaphore_ui::nav::Route;
use semaphore_ui::notifications::NotificationCenter;
use std::rc::Rc;
use std::sync::Arc;

/// Runs `act` on the rig's server, in its window, and lets what it emitted arrive.
fn on_server<R>(
    rig: &AppRig,
    cx: &mut TestAppContext,
    act: impl FnOnce(&mut ServerRoot, &mut Window, &mut Context<ServerRoot>) -> R,
) -> R {
    let result = cx
        .update_window(rig.window, |_, window, cx| {
            let server = rig.root.read(cx).server_root.clone();
            server.update(cx, |server, cx| act(server, window, cx))
        })
        .expect("window");
    cx.run_until_parked();
    result
}

#[gpui_kit::test]
fn a_decoded_sound_preview_plays_and_stops_on_the_apps_sounds(cx: &mut TestAppContext) {
    let rig = app_rig(cx, false);
    let sounds = Sounds::start(Arc::new(
        semaphore_media_livekit::audio::virtual_io::VirtualIo::new(),
    ));
    rig.root
        .update(cx, |root, _| root.inbox.sounds = Some(sounds));
    on_server(&rig, cx, |_, _, cx| {
        cx.emit(ServerEvent::SoundPreviewReady {
            rate: 48_000,
            samples: vec![0; 48_000],
        })
    });
    let preview = |cx: &mut TestAppContext| rig.root.read_with(cx, |root, _| root.sound_preview());
    assert_eq!(preview(cx), (true, 1));
    on_server(&rig, cx, |server, _, cx| server.drop_community(cx));
    assert_eq!(preview(cx), (false, 1));
}

#[gpui_kit::test]
fn dismissing_the_invite_card_is_saved_on_this_device(cx: &mut TestAppContext) {
    let rig = app_rig(cx, false);
    let dismissed = |cx: &mut TestAppContext| {
        rig.root
            .read_with(cx, |root, _| root.settings().home_invite_dismissed)
    };
    assert!(!dismissed(cx));
    on_server(&rig, cx, |server, window, cx| {
        server.on_invite_card(InviteEvent::Dismiss, window, cx)
    });
    assert!(dismissed(cx));
}

#[gpui_kit::test]
fn homes_notifications_link_opens_the_servers_centre(cx: &mut TestAppContext) {
    let rig = app_rig(cx, true);
    let open = |cx: &mut TestAppContext| rig.root.read_with(cx, |root, cx| root.centre_open(cx));
    assert!(!open(cx));
    on_server(&rig, cx, |server, window, cx| {
        server.inbox.centre = Some(cx.new(NotificationCenter::new));
        let from = cx.entity();
        server.on_home(&from, &HomeEvent::OpenNotifications, window, cx)
    });
    assert!(open(cx));
}

#[gpui_kit::test]
fn a_clips_download_asks_the_app_where_to_save_it(cx: &mut TestAppContext) {
    let rig = app_rig(cx, false);
    let asked = Rc::new(std::cell::RefCell::new(Vec::new()));
    let seen = asked.clone();
    cx.update(|cx| {
        cx.set_global(crate::Seams {
            pick_files: Rc::new(|_, _| gpui_kit::Task::ready(None)),
            save_path: Rc::new(move |name, _| {
                seen.borrow_mut().push(name.to_owned());
                gpui_kit::Task::ready(Ok(None))
            }),
            open_url: Rc::new(|_, _| {}),
            open_path: Rc::new(|_, _| {}),
        })
    });
    on_server(&rig, cx, |_, _, cx| {
        cx.emit(ServerEvent::ClipDownload(super::downloads::Download::new(
            "clip.mp4", "file-1",
        )))
    });
    assert_eq!(*asked.borrow(), ["clip.mp4"]);
}

struct NoSecrets;
impl SecretStore for NoSecrets {
    fn load(&self, _: String) -> Result<Option<String>, CoreError> {
        Ok(None)
    }
    fn save(&self, _: String, _: String) -> Result<(), CoreError> {
        Ok(())
    }
    fn delete(&self, _: String) -> Result<(), CoreError> {
        Ok(())
    }
}

struct Now;
impl Clock for Now {
    fn now_ms(&self) -> u64 {
        1_000_000
    }
}

/// What of the server's account, community, roles, moderation and admin screens is open: each
/// thing's name, while it is.
fn open_things(rig: &AppRig, cx: &mut TestAppContext) -> Vec<&'static str> {
    let server = rig.root.read_with(cx, |root, _| root.server_root.clone());
    let overlays = server.update(cx, |server, cx| {
        [
            ("account dialogs", server.account_overlays(cx).len()),
            ("role assignment", server.roles_overlays(cx).len()),
            ("moderation menu", server.moderation_overlays(cx).len()),
        ]
    });
    rig.root.read_with(cx, |root, cx| {
        let mut open: Vec<&'static str> = overlays
            .iter()
            .filter(|(_, count)| *count > 0)
            .map(|(name, _)| *name)
            .collect();
        let others = [
            ("profile card", root.profile_open(cx).is_some()),
            ("new sign-in banner", root.desktop_sign_in(cx).is_some()),
            (
                "community settings",
                root.community_settings_open(cx).is_some(),
            ),
            ("admin page", root.admin_open(cx).is_some()),
        ];
        open.extend(others.iter().filter(|(_, on)| *on).map(|(name, _)| *name));
        open
    })
}

#[gpui_kit::test]
fn a_sign_out_clears_the_servers_screens(cx: &mut TestAppContext) {
    let net = crate::runtime::net_runtime();
    let fake = net
        .block_on(FakeServer::start(ScenarioSource::Named("showcase")))
        .expect("the scenario loads");
    let backend =
        semaphore_net::HttpBackend::new(Arc::new(NoSecrets), semaphore_net::ClientInfo::desktop());
    backend.set_server_url(fake.base_url());
    let (services, core) = crate::services::test_services(
        backend,
        Arc::new(Now),
        Arc::new(crate::runtime::Activity::default()),
    );
    net.block_on(core.sign_in(fake.base_url(), "me".into(), "pw".into()))
        .expect("signed in");
    let rig = app_rig(cx, false);
    // The rig has no file store for a pane: hold the app's drawing at its loader.
    rig.root
        .update(cx, |root, _| root.restore = super::Restore::Running);
    let community = "c1".to_owned();
    on_server(&rig, cx, |server, window, cx| {
        server.services = Some(Rc::new(services));
        server.community_navigated(
            &Route::CommunitySettings {
                community_id: community.clone(),
                tab: CommunityTab::default(),
            },
            None,
            window,
            cx,
        );
        server.admin_navigated(
            &Route::Admin {
                page: AdminPage::Dashboard,
            },
            window,
            cx,
        );
        server.open_role_assignment(community.clone(), "u1".into(), window, cx);
        server.open_member_menu(community.clone(), "u1".into(), None, window, cx);
        server.open_profile(
            "u1".into(),
            super::account::ProfileFrom::Nowhere,
            window,
            cx,
        );
        server.open_create_community(window, cx);
        server.account_on_core(
            &CoreEvent::DesktopSignedIn {
                user_id: "me".into(),
                ip_address: None,
                at_ms: 1,
                provider_linked: false,
            },
            cx,
        );
    });
    assert_eq!(
        open_things(&rig, cx),
        [
            "account dialogs",
            "role assignment",
            "moderation menu",
            "profile card",
            "new sign-in banner",
            "community settings",
            "admin page",
        ]
    );
    // The account signs out, and the app takes it from there.
    net.block_on(core.sign_out()).expect("signed out");
    cx.update_window(rig.window, |_, window, cx| {
        rig.root.update(cx, |root, cx| {
            root.restore = super::Restore::Idle;
            root.reconcile(window, cx);
        })
    })
    .expect("window");
    assert_eq!(open_things(&rig, cx), Vec::<&str>::new());
}

#[gpui_kit::test]
fn a_later_sign_in_keeps_the_provider_warning(cx: &mut TestAppContext) {
    let rig = app_rig(cx, false);
    for provider_linked in [true, false] {
        on_server(&rig, cx, |server, _, cx| {
            server.account_on_core(
                &CoreEvent::DesktopSignedIn {
                    user_id: "me".into(),
                    ip_address: None,
                    at_ms: 1,
                    provider_linked,
                },
                cx,
            );
        });
    }
    let linked = cx.update(|cx| {
        let root = rig.root.read(cx);
        root.desktop_sign_in(cx).map(|shown| shown.provider_linked)
    });
    assert_eq!(linked, Some(true));
}

#[gpui_kit::test]
fn the_app_redraws_when_the_server_changes(cx: &mut TestAppContext) {
    let rig = app_rig(cx, false);
    let told = Rc::new(std::cell::Cell::new(0));
    let _told = cx.update(|cx| {
        let told = told.clone();
        cx.observe(&rig.root, move |_, _| told.set(told.get() + 1))
    });
    cx.run_until_parked();
    let before = told.get();
    on_server(&rig, cx, |_, _, cx| cx.notify());
    assert!(told.get() > before);
}
