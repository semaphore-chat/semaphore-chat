//! A community's custom link through the app, over the fake server: set, taken and turned off in
//! its settings, and a signed-out reader who signs in from its page and comes back to it.

use super::community::LINK_TOAST;
use super::inbox::tests::{AppRig, app_rig_sized};
use super::server::tests::{TestClock, TestSecrets};
use core::prelude::v1::test;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, TestAppContext, px, size};
use semaphore_core::{Core, CoreEvent};
use semaphore_fake_server::{FakeServer, ScenarioSource, entity_uuid};
use semaphore_net::{ClientInfo, HttpBackend};
use semaphore_ui::auth::AuthEvent;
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

    fn run_for(&self, cx: &mut TestAppContext, time: Duration) {
        let end = Instant::now() + time;
        while Instant::now() < end {
            self.pump(cx);
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn sign_out(&self, cx: &mut TestAppContext) {
        self.net.block_on(self.core.sign_out()).expect("signed out");
        self.until(cx, "signed out", |app, cx| {
            app.rig
                .root
                .read_with(cx, |root, _| root.shell.is_none() && root.auth.is_some())
        });
    }

    fn sign_in(&self, cx: &mut TestAppContext) {
        self.net
            .block_on(
                self.core
                    .sign_in(self.server.base_url(), "alexk".into(), "hunter2".into()),
            )
            .expect("signed in");
        self.until(cx, "the shell", |app, cx| {
            app.rig.root.read_with(cx, |root, _| root.shell.is_some())
        });
    }

    fn route_invite(&self, cx: &mut TestAppContext, code: &str) {
        let invite_code = code.to_owned();
        cx.update_window(self.rig.window, |_, _, cx| {
            self.rig.root.update(cx, |root, cx| {
                root.route_link(DeepLink::Invite { invite_code }, cx)
            })
        })
        .expect("window");
        self.pump(cx);
    }

    /// Signed out: the link's page, once it shows the invite.
    fn open_invite(&self, cx: &mut TestAppContext, code: &str) {
        self.route_invite(cx, code);
        self.until(cx, "the invite's page", |app, cx| {
            app.has(cx, "invite-sign-in")
        });
    }

    fn register(&self, cx: &mut TestAppContext, code: Option<&str>) {
        let code = code.map(str::to_owned);
        cx.update_window(self.rig.window, |_, window, cx| {
            self.rig
                .root
                .update(cx, |root, cx| root.open_register(code, window, cx))
        })
        .expect("window");
        self.pump(cx);
    }

    /// The invite the shell is on, if it is on one.
    fn invite_shown(&self, cx: &mut TestAppContext) -> Option<String> {
        self.pump(cx);
        let shell = self.rig.root.read_with(cx, |root, _| root.shell.clone());
        shell
            .expect("the shell")
            .read_with(cx, |shell, _| match shell.nav().current() {
                Route::Invite { invite_code } => Some(invite_code.clone()),
                _ => None,
            })
    }

    fn toast(&self, cx: &mut TestAppContext) -> Option<String> {
        cx.update_window(self.rig.window, |_, _, cx| {
            self.rig
                .root
                .update(cx, |root, cx| root.toasts().message_of(LINK_TOAST, cx))
        })
        .expect("window")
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

/// The app signed out, the server's two communities having the links "our-name" and "other-name".
fn signed_out_with_links(cx: &mut TestAppContext) -> App {
    let app = app(cx);
    for (community, name) in [("c-couch", "our-name"), ("c-lumen", "other-name")] {
        app.net
            .block_on(
                app.core
                    .set_custom_link(entity_uuid(community), name.into()),
            )
            .expect("set");
    }
    app.sign_out(cx);
    app
}

const SET: &str = "InviteController_setCustomLink";

/// Presses Save on a new link whose answer the server keeps back until `release_responses`.
fn save_held(app: &App, cx: &mut TestAppContext, community: &str, name: &str) {
    app.server
        .hold_responses(SET, Some(Duration::from_secs(300)));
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
    save_held(&app, cx, &couch, "our-name");

    app.invites_of(cx, &lumen);
    app.until(cx, "the other community's card", |app, cx| {
        app.has(cx, "custom-link-set")
    });
    assert!(!app.has(cx, "custom-link-save"), "its dialog is gone");
    app.server.release_responses();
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
    save_held(&app, cx, &couch, "our-name");

    let shell = app.rig.root.read_with(cx, |root, _| root.shell.clone());
    shell
        .expect("the shell")
        .update(cx, |shell, cx| shell.navigate(Route::Home, cx));
    app.pump(cx);
    assert!(!app.has(cx, "custom-link-save"));
    app.server.release_responses();
    app.until(cx, "the late answer", |app, _| {
        app.server.held_responses() == 0
            && app.link_name(&entity_uuid("c-couch")).as_deref() == Some("our-name")
    });

    app.invites_of(cx, &couch);
    app.until(cx, "the link", |app, cx| app.has(cx, "custom-link-url"));
    assert!(!app.has(cx, "custom-link-save"));
}

#[gpui_kit::test]
fn a_save_answered_after_signing_in_again_changes_nothing(cx: &mut TestAppContext) {
    let app = app(cx);
    let couch = entity_uuid("c-couch");
    save_held(&app, cx, &couch, "our-name");

    app.sign_out(cx);
    app.sign_in(cx);
    app.server.hold_responses(SET, None);
    app.net
        .block_on(app.core.set_custom_link(couch.clone(), "newer-name".into()))
        .expect("set");
    app.invites_of(cx, &couch);
    app.until(cx, "the link", |app, cx| app.has(cx, "custom-link-url"));
    assert_eq!(app.server.held_responses(), 1, "the old save still waits");
    app.server.release_responses();
    app.until(cx, "the old answer", |app, _| {
        app.server.held_responses() == 0
    });
    app.run_for(cx, Duration::from_millis(300));
    assert_eq!(app.link_name(&couch).as_deref(), Some("newer-name"));
    assert!(!app.has(cx, "custom-link-save"));
    assert_eq!(app.toast(cx), None);
}

#[gpui_kit::test]
fn signing_out_takes_the_links_notice_with_it(cx: &mut TestAppContext) {
    let app = app(cx);
    let couch = entity_uuid("c-couch");
    app.invites_of(cx, &couch);
    app.click(cx, "custom-link-set");
    app.click(cx, "custom-link-name");
    app.input(cx, "our-name");
    app.click(cx, "custom-link-save");
    app.until(cx, "the notice", |app, cx| app.toast(cx).is_some());
    app.sign_out(cx);
    assert_eq!(app.toast(cx), None);
}

#[gpui_kit::test]
fn the_newest_invite_is_the_one_come_back_to(cx: &mut TestAppContext) {
    let app = signed_out_with_links(cx);
    app.open_invite(cx, "our-name");
    app.click(cx, "invite-sign-in");
    // A second one, left without pressing anything, as while A's browser sign-in runs.
    app.open_invite(cx, "other-name");
    app.sign_in(cx);
    assert_eq!(app.invite_shown(cx).as_deref(), Some("other-name"));

    // Once only.
    app.sign_out(cx);
    app.sign_in(cx);
    assert_eq!(app.invite_shown(cx), None);
}

#[gpui_kit::test]
fn an_unusable_invite_doesnt_bring_the_one_before_back(cx: &mut TestAppContext) {
    let app = signed_out_with_links(cx);
    app.open_invite(cx, "our-name");
    app.click(cx, "invite-sign-in");
    app.route_invite(cx, "no-such-name");
    app.until(cx, "the refusal", |app, cx| app.has(cx, "invite-invalid"));
    // "Back to sign in".
    app.click(cx, "invite-sign-in");
    app.sign_in(cx);
    assert_eq!(app.invite_shown(cx), None);
}

#[gpui_kit::test]
fn registering_drops_the_kept_invite(cx: &mut TestAppContext) {
    let app = signed_out_with_links(cx);
    app.open_invite(cx, "our-name");
    app.click(cx, "invite-sign-in");
    app.register(cx, None);
    app.sign_in(cx);
    assert_eq!(app.invite_shown(cx), None);
}

#[gpui_kit::test]
fn sign_in_from_an_invites_form_keeps_it(cx: &mut TestAppContext) {
    let app = signed_out_with_links(cx);
    app.register(cx, Some("our-name"));
    app.click(cx, "register-sign-in");
    app.sign_in(cx);
    assert_eq!(app.invite_shown(cx).as_deref(), Some("our-name"));
}

#[gpui_kit::test]
fn another_server_drops_the_kept_invite(cx: &mut TestAppContext) {
    let app = signed_out_with_links(cx);
    let other = app
        .net
        .block_on(FakeServer::start(ScenarioSource::Named("showcase")))
        .expect("the scenario loads");
    app.open_invite(cx, "our-name");
    app.click(cx, "invite-sign-in");
    let url = other.base_url();
    for event in [
        AuthEvent::ChangeServer,
        AuthEvent::ConnectServer {
            url: url.clone(),
            name: None,
        },
    ] {
        cx.update_window(app.rig.window, |_, window, cx| {
            app.rig.root.update(cx, |root, cx| {
                let auth = root.auth.clone().expect("the sign-in screen");
                root.on_auth_event(&auth, &event, window, cx)
            })
        })
        .expect("window");
        app.pump(cx);
    }
    app.until(cx, "the other server", |app, cx| {
        app.rig.root.read_with(cx, |root, _| {
            root.server.as_ref().is_some_and(|(now, _)| *now == url)
        })
    });
    app.net
        .block_on(app.core.sign_in(url, "alexk".into(), "hunter2".into()))
        .expect("signed in");
    app.until(cx, "the shell", |app, cx| {
        app.rig.root.read_with(cx, |root, _| root.shell.is_some())
    });
    assert_eq!(app.invite_shown(cx), None);
}

#[gpui_kit::test]
fn an_invite_page_hears_what_the_server_offers(cx: &mut TestAppContext) {
    let app = signed_out_with_links(cx);
    let asked = |app: &App, cx: &mut TestAppContext| {
        app.rig
            .root
            .read_with(cx, |root, _| root.server_info.is_some())
    };
    app.until(cx, "the first answer", asked);
    app.rig.root.update(cx, |root, _| root.server_info = None);
    app.open_invite(cx, "our-name");
    assert!(!app.has(cx, "invite-no-account"), "not yet known");
    cx.update_window(app.rig.window, |_, window, cx| {
        app.rig
            .root
            .update(cx, |root, cx| root.probe_for_sign_in(window, cx))
    })
    .expect("window");
    app.until(cx, "what it offers", |app, cx| {
        app.has(cx, "invite-no-account")
    });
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
