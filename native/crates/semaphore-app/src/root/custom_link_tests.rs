//! A community's custom link through the app, over the fake server: set, taken and turned off in
//! its settings, and a signed-out reader who signs in from its page and comes back to it.

use super::inbox::tests::{AppRig, app_rig_sized};
use super::server::tests::{TestClock, TestSecrets};
use core::prelude::v1::test;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, TestAppContext, px, size};
use semaphore_core::{Core, CoreEvent};
use semaphore_fake_server::{FakeServer, ScenarioSource, entity_uuid};
use semaphore_net::{ClientInfo, HttpBackend};
use semaphore_ui::community_settings::CommunityTab;
use semaphore_ui::nav::{DeepLink, Route};
use std::sync::Arc;
use std::time::{Duration, Instant};

struct App {
    rig: AppRig,
    core: Arc<Core>,
    events: async_channel::Receiver<CoreEvent>,
    server: FakeServer,
    net: tokio::runtime::Runtime,
}

/// The app signed in as the showcase's owner, with what core announces reaching its screens.
fn app(cx: &mut TestAppContext) -> App {
    let net = crate::runtime::net_runtime();
    let server = net
        .block_on(FakeServer::start(ScenarioSource::Named("showcase")))
        .expect("the scenario loads");
    server.set_public_setting("registrationMode", "INVITE_ONLY".into());
    let rig = app_rig_sized(cx, size(px(1200.), px(900.)), false);
    let backend = HttpBackend::new(Arc::new(TestSecrets), ClientInfo::desktop());
    let activity = Arc::new(crate::runtime::Activity::default());
    let (mut services, core, events) =
        crate::services::test_services_heard(backend, Arc::new(TestClock), activity.clone());
    services.exec = crate::runtime::Exec::new(services.exec.handle().clone(), activity);
    cx.executor().allow_parking();
    let driver = core.clone();
    services
        .exec
        .handle()
        .spawn(async move { driver.drive().await });
    services.data_dir =
        std::env::temp_dir().join(format!("semaphore-app-link-{}", std::process::id()));
    net.block_on(core.sign_in(server.base_url(), "alexk".into(), "hunter2".into()))
        .expect("signed in");
    cx.update_window(rig.window, |_, window, cx| {
        rig.root.update(cx, |root, cx| {
            root.update_settings(cx, |settings| settings.voice.openh264 = false);
            root.started(services, window, cx)
        });
    })
    .expect("window");
    let app = App {
        rig,
        core,
        events,
        server,
        net,
    };
    app.until(cx, "the shell", |app, cx| {
        app.rig.root.read_with(cx, |root, _| root.shell.is_some())
    });
    app
}

impl App {
    fn pump(&self, cx: &mut TestAppContext) {
        cx.run_until_parked();
        let of = self
            .rig
            .root
            .update(cx, |root, cx| root.server_root.read(cx).id.clone());
        while let Ok(event) = self.events.try_recv() {
            cx.update(|cx| semaphore_ui::kit::emit_core_event(&of, &event, cx));
        }
        cx.update_window(self.rig.window, |_, window, cx| window.render_frame(cx))
            .expect("window");
        cx.run_until_parked();
    }

    fn until(
        &self,
        cx: &mut TestAppContext,
        what: &str,
        ready: impl Fn(&Self, &mut TestAppContext) -> bool,
    ) {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            self.pump(cx);
            if ready(self, cx) {
                return;
            }
            assert!(Instant::now() < deadline, "timed out: {what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn has(&self, cx: &mut TestAppContext, id: &str) -> bool {
        let id = id.to_owned();
        cx.update_window(self.rig.window, |_, window, _| {
            window.try_find(id).is_some()
        })
        .expect("window")
    }

    fn click(&self, cx: &mut TestAppContext, id: &str) {
        self.until(cx, id, |app, cx| app.has(cx, id));
        let id = id.to_owned();
        cx.update_window(self.rig.window, |_, window, cx| window.click(id, cx))
            .expect("window");
        self.pump(cx);
    }

    fn input(&self, cx: &mut TestAppContext, text: &str) {
        let text = text.to_owned();
        cx.update_window(self.rig.window, |_, window, cx| window.input(&text, cx))
            .expect("window");
        self.pump(cx);
    }

    fn invites_of(&self, cx: &mut TestAppContext, community: &str) {
        let shell = self.rig.root.read_with(cx, |root, _| root.shell.clone());
        let route = Route::CommunitySettings {
            community_id: community.to_owned(),
            tab: CommunityTab::Invites,
        };
        shell
            .expect("the shell")
            .update(cx, |shell, cx| shell.navigate(route, cx));
        self.pump(cx);
    }

    fn link_name(&self, community: &str) -> Option<String> {
        self.core
            .community_invites(community.to_owned())
            .custom
            .name
    }
}

#[gpui_kit::test]
fn a_link_is_set_in_lower_case_refused_when_taken_and_turned_off(cx: &mut TestAppContext) {
    let app = app(cx);
    let (couch, lumen) = (entity_uuid("c-couch"), entity_uuid("c-lumen"));
    app.net
        .block_on(app.core.set_custom_link(lumen.clone(), "taken-name".into()))
        .expect("set");
    app.invites_of(cx, &couch);

    app.click(cx, "custom-link-set");
    app.click(cx, "custom-link-name");
    app.input(cx, "Taken-Name");
    app.click(cx, "custom-link-save");
    app.until(cx, "the refusal", |app, cx| {
        let view = app.core.community_invites(entity_uuid("c-couch"));
        !view.op.busy && view.op.error.is_some() && app.has(cx, "custom-link-save")
    });
    assert_eq!(app.link_name(&couch), None);

    app.click(cx, "custom-link-name");
    app.input(cx, "2");
    app.click(cx, "custom-link-save");
    app.until(cx, "the link", |app, cx| app.has(cx, "custom-link-url"));
    assert!(!app.has(cx, "custom-link-save"));
    assert_eq!(app.link_name(&couch).as_deref(), Some("taken-name2"));
    app.until(cx, "the other community's link stays", |app, _| {
        app.link_name(&entity_uuid("c-lumen")).as_deref() == Some("taken-name")
    });

    app.click(cx, "custom-link-off");
    app.click(cx, "custom-link-off-confirm");
    app.until(cx, "off", |app, cx| app.has(cx, "custom-link-set"));
    assert_eq!(app.link_name(&couch), None);
}

#[gpui_kit::test]
fn signing_in_from_a_custom_links_page_comes_back_to_it(cx: &mut TestAppContext) {
    let app = app(cx);
    app.net
        .block_on(
            app.core
                .set_custom_link(entity_uuid("c-couch"), "our-name".into()),
        )
        .expect("set");
    app.net.block_on(app.core.sign_out()).expect("signed out");
    app.until(cx, "signed out", |app, cx| {
        app.rig
            .root
            .read_with(cx, |root, _| root.shell.is_none() && root.auth.is_some())
    });

    cx.update_window(app.rig.window, |_, _, cx| {
        app.rig.root.update(cx, |root, cx| {
            root.route_link(
                DeepLink::Invite {
                    invite_code: "our-name".into(),
                },
                cx,
            )
        })
    })
    .expect("window");
    app.until(cx, "the invite's page", |app, cx| {
        app.has(cx, "invite-sign-in")
    });
    assert!(!app.has(cx, "invite-accept"), "no account to make");
    app.click(cx, "invite-sign-in");

    app.net
        .block_on(
            app.core
                .sign_in(app.server.base_url(), "alexk".into(), "hunter2".into()),
        )
        .expect("signed in");
    app.until(cx, "the invite again", |app, cx| app.has(cx, "invite-join"));
}

const SET: &str = "InviteController_setCustomLink";

/// Presses Save on a new link whose answer the server keeps back for `held`.
fn save_held(app: &App, cx: &mut TestAppContext, community: &str, name: &str, held: Duration) {
    app.server.hold_responses(SET, Some(held));
    app.invites_of(cx, community);
    app.click(cx, "custom-link-set");
    app.click(cx, "custom-link-name");
    app.input(cx, name);
    app.click(cx, "custom-link-save");
    app.until(cx, "the save waiting", |app, _| {
        app.server.held_responses() == 1
    });
}

#[gpui_kit::test]
fn a_save_answered_after_moving_to_another_community_stays_with_its_own(cx: &mut TestAppContext) {
    let app = app(cx);
    let (couch, lumen) = (entity_uuid("c-couch"), entity_uuid("c-lumen"));
    save_held(&app, cx, &couch, "our-name", Duration::from_secs(2));

    app.invites_of(cx, &lumen);
    app.until(cx, "the other community's card", |app, cx| {
        app.has(cx, "custom-link-set")
    });
    assert!(!app.has(cx, "custom-link-save"), "its dialog is gone");
    app.until(cx, "the late answer", |app, _| {
        app.server.held_responses() == 0
            && app.link_name(&entity_uuid("c-couch")).as_deref() == Some("our-name")
    });
    assert!(app.has(cx, "custom-link-set"));
    assert!(!app.has(cx, "custom-link-url"));
    assert_eq!(app.link_name(&lumen), None);
}

#[gpui_kit::test]
fn closing_the_settings_mid_save_keeps_the_link_and_drops_the_dialog(cx: &mut TestAppContext) {
    let app = app(cx);
    let couch = entity_uuid("c-couch");
    save_held(&app, cx, &couch, "our-name", Duration::from_secs(2));

    let shell = app.rig.root.read_with(cx, |root, _| root.shell.clone());
    shell
        .expect("the shell")
        .update(cx, |shell, cx| shell.navigate(Route::Home, cx));
    app.pump(cx);
    assert!(!app.has(cx, "custom-link-save"));
    app.until(cx, "the late answer", |app, _| {
        app.server.held_responses() == 0
            && app.link_name(&entity_uuid("c-couch")).as_deref() == Some("our-name")
    });

    app.invites_of(cx, &couch);
    app.until(cx, "the link", |app, cx| app.has(cx, "custom-link-url"));
    assert!(!app.has(cx, "custom-link-save"));
}

#[gpui_kit::test]
fn signing_out_mid_save_leaves_nothing_behind(cx: &mut TestAppContext) {
    let app = app(cx);
    let couch = entity_uuid("c-couch");
    save_held(&app, cx, &couch, "our-name", Duration::from_secs(2));

    app.net.block_on(app.core.sign_out()).expect("signed out");
    app.until(cx, "signed out", |app, cx| {
        app.server.held_responses() == 0
            && app
                .rig
                .root
                .read_with(cx, |root, _| root.shell.is_none() && root.auth.is_some())
    });
    assert!(!app.has(cx, "custom-link-save"));
    assert_eq!(app.link_name(&couch), None, "nothing kept for nobody");
}

#[gpui_kit::test]
fn focus_goes_into_a_link_dialog_and_back_to_its_button(cx: &mut TestAppContext) {
    use gpui_kit::test::TestEventExt as _;
    let app = app(cx);
    let couch = entity_uuid("c-couch");
    app.net
        .block_on(app.core.set_custom_link(couch.clone(), "our-name".into()))
        .expect("set");
    app.invites_of(cx, &couch);
    app.until(cx, "the link", |app, cx| app.has(cx, "custom-link-change"));

    let focused = |cx: &mut TestAppContext, id: &str| {
        let id = id.to_owned();
        cx.update_window(app.rig.window, |_, window, _| window.find(id).focused())
            .expect("window")
    };
    let press = |cx: &mut TestAppContext, key: &str| {
        cx.update_window(app.rig.window, |_, window, cx| {
            window.key_down(key, false, cx);
            window.key_up(key, cx);
        })
        .expect("window");
        app.pump(cx);
    };
    for (button, inside) in [
        ("custom-link-change", "custom-link-name"),
        ("custom-link-off", "custom-link-off-confirm"),
    ] {
        // By keyboard: tab to the button, then press it.
        let mut tabs = 0;
        while focused(cx, button) != Some(true) {
            tabs += 1;
            assert!(tabs < 200, "{button} is never tabbed to");
            cx.update_window(app.rig.window, |_, window, cx| window.focus_next(cx))
                .expect("window");
            app.pump(cx);
        }
        press(cx, "enter");
        app.until(cx, inside, |app, cx| app.has(cx, inside));
        assert_ne!(focused(cx, button), Some(true), "focus left the card");
        if inside == "custom-link-name" {
            assert_eq!(focused(cx, inside), Some(true), "in the name");
        }
        press(cx, "escape");
        assert!(!app.has(cx, inside), "closed");
        assert_eq!(focused(cx, button), Some(true), "back on {button}");
    }
}
