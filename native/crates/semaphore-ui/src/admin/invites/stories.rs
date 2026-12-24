//! The instance invites stories: loading, empty, failed, ready with each status, forty long rows,
//! the create dialog filled in, invalid, with no community picked, with none to pick, loading them,
//! failing to load them, busy and
//! refused, an invite just copied, a delete refused, a reader who may only list them, and the phone
//! layout.
//! `rigs/shot/scripts/ua4-admin-communities-invites.steps` renders them on a desktop (dark) and a
//! phone (light).

use super::InstanceInvitesPage;
use super::fixtures::*;
use crate::community_settings::rules::ExpiryPreset;
use crate::messages::TimeFormat;
use crate::panel::PanelClock;
use crate::stories::{Story, StoryEnv};
use crate::theme::SemTheme;
use gpui_kit::*;
use semaphore_core::invites::{InviteStatus, InviteUsage};
use semaphore_core::model::{
    AdminActionKind as K, AdminInvitesView, AdminOp, AdminPage, InstanceAdminCaps, LoadState,
};

fn build_raw(
    caps: InstanceAdminCaps,
    view: AdminInvitesView,
    window: &mut Window,
    cx: &mut App,
    tweak: impl FnOnce(&mut InstanceInvitesPage, &mut Window, &mut Context<InstanceInvitesPage>),
) -> AnyView {
    cx.new(|cx| {
        let mut page = InstanceInvitesPage::new(window, cx);
        page.set_caps(caps, cx);
        page.set_clock(PanelClock::fixed(now()), cx);
        page.set_time(TimeFormat::fixed(now()), cx);
        page.set_link_base("https://chat.example.com".into(), cx);
        page.set_communities(communities(), LoadState::Ready, cx);
        page.set_view(view, cx);
        tweak(&mut page, window, cx);
        page
    })
    .into()
}

/// The page on the app's ground, as a story without the shell draws it.
struct Ground(AnyView);

impl Render for Ground {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .bg(cx.sem().role.ground)
            .child(self.0.clone())
    }
}

fn build(
    caps: InstanceAdminCaps,
    view: AdminInvitesView,
    window: &mut Window,
    cx: &mut App,
    tweak: impl FnOnce(&mut InstanceInvitesPage, &mut Window, &mut Context<InstanceInvitesPage>),
) -> AnyView {
    let page = build_raw(caps, view, window, cx, tweak);
    cx.new(|_| Ground(page)).into()
}

fn plain(
    caps: InstanceAdminCaps,
    view: AdminInvitesView,
    window: &mut Window,
    cx: &mut App,
) -> AnyView {
    build(caps, view, window, cx, |_, _, _| {})
}

type Build = fn(&StoryEnv, &mut Window, &mut App) -> AnyView;

pub(super) fn stories() -> Vec<Story> {
    let all: Vec<(&'static str, Build)> = vec![
        ("admin-invites-loading", |_, w, cx| {
            plain(
                owner(),
                view(LoadState::Loading, Vec::new(), AdminOp::default()),
                w,
                cx,
            )
        }),
        ("admin-invites-empty", |_, w, cx| {
            plain(
                owner(),
                view(LoadState::Ready, Vec::new(), AdminOp::default()),
                w,
                cx,
            )
        }),
        ("admin-invites-failed", |_, w, cx| {
            plain(
                owner(),
                view(failed(), Vec::new(), AdminOp::default()),
                w,
                cx,
            )
        }),
        ("admin-invites-ready", |_, w, cx| {
            plain(owner(), ready(), w, cx)
        }),
        ("admin-invites-in-shell", |env, w, cx| {
            let page = build_raw(owner(), ready(), w, cx, |_, _, _| {});
            super::super::layout::shell_frame(
                env,
                owner(),
                Some(AdminPage::Invites),
                Some(page),
                w,
                cx,
            )
        }),
        ("admin-invites-long", |_, w, cx| {
            plain(
                owner(),
                view(LoadState::Ready, long_rows(), AdminOp::default()),
                w,
                cx,
            )
        }),
        ("admin-invites-create", |_, w, cx| {
            build(owner(), ready(), w, cx, |page, window, cx| {
                page.open_create("25", ExpiryPreset::Week, false, window, cx);
            })
        }),
        ("admin-invites-create-invalid", |_, w, cx| {
            build(owner(), ready(), w, cx, |page, window, cx| {
                page.open_create("0", ExpiryPreset::Never, true, window, cx);
            })
        }),
        ("admin-invites-create-no-community", |_, w, cx| {
            build(owner(), ready(), w, cx, |page, window, cx| {
                page.open_create("", ExpiryPreset::Never, false, window, cx);
                page.pick_communities(&[], cx);
            })
        }),
        ("admin-invites-create-none-exist", |_, w, cx| {
            build(owner(), ready(), w, cx, |page, window, cx| {
                page.set_communities(Vec::new(), LoadState::Ready, cx);
                page.open_create("", ExpiryPreset::Never, false, window, cx);
            })
        }),
        ("admin-invites-create-loading", |_, w, cx| {
            build(owner(), ready(), w, cx, |page, window, cx| {
                page.set_communities(Vec::new(), LoadState::Loading, cx);
                page.open_create("", ExpiryPreset::Never, false, window, cx);
            })
        }),
        ("admin-invites-create-failed", |_, w, cx| {
            build(owner(), ready(), w, cx, |page, window, cx| {
                page.set_communities(Vec::new(), failed(), cx);
                page.open_create("", ExpiryPreset::Never, false, window, cx);
            })
        }),
        ("admin-invites-create-busy", |_, w, cx| {
            build(
                owner(),
                view(
                    LoadState::Ready,
                    rows(),
                    busy(K::CreateInstanceInvite, None),
                ),
                w,
                cx,
                |page, window, cx| {
                    page.open_create("5", ExpiryPreset::Day, true, window, cx);
                },
            )
        }),
        ("admin-invites-create-refused", |_, w, cx| {
            build(
                owner(),
                view(
                    LoadState::Ready,
                    rows(),
                    erred(
                        K::CreateInstanceInvite,
                        None,
                        "You need the \u{201c}Create invites\u{201d} permission on every community you pick.",
                    ),
                ),
                w,
                cx,
                |page, window, cx| {
                    page.open_create("5", ExpiryPreset::Day, true, window, cx);
                },
            )
        }),
        ("admin-invites-copied", |_, w, cx| {
            build(owner(), ready(), w, cx, |page, _, cx| {
                page.mark_copied("fr33Pass", cx);
            })
        }),
        ("admin-invites-delete-refused", |_, w, cx| {
            plain(
                owner(),
                view(
                    LoadState::Ready,
                    rows(),
                    erred(
                        K::DeleteInstanceInvite,
                        Some("aB3x9Q"),
                        "Only the invite's creator can delete it.",
                    ),
                ),
                w,
                cx,
            )
        }),
        ("admin-invites-ready-light", |_, w, cx| {
            crate::stories::light_theme(cx);
            plain(owner(), ready(), w, cx)
        }),
        ("admin-invites-filtered", |_, w, cx| {
            build(owner(), ready(), w, cx, |page, window, cx| {
                page.filter(Some(InviteStatus::Expired), None, window, cx);
            })
        }),
        ("admin-invites-filtered-none", |_, w, cx| {
            build(owner(), ready(), w, cx, |page, window, cx| {
                page.filter(
                    Some(InviteStatus::Disabled),
                    Some(InviteUsage::Exhausted),
                    window,
                    cx,
                );
            })
        }),
        ("admin-invites-filtered-used-up", |_, w, cx| {
            build(owner(), ready(), w, cx, |page, window, cx| {
                page.filter(Some(InviteStatus::MaxedOut), None, window, cx);
            })
        }),
        ("admin-invites-create-exact-empty-tried", |_, w, cx| {
            build(owner(), ready(), w, cx, |page, window, cx| {
                page.open_create("", ExpiryPreset::Never, true, window, cx);
                page.type_expiry("", window, cx);
            })
        }),
        ("admin-invites-create-exact", |_, w, cx| {
            build(owner(), ready(), w, cx, |page, window, cx| {
                page.open_create("5", ExpiryPreset::Never, false, window, cx);
                page.type_expiry("2027-03-01 18:30", window, cx);
            })
        }),
        ("admin-invites-create-exact-empty", |_, w, cx| {
            build(owner(), ready(), w, cx, |page, window, cx| {
                page.open_create("", ExpiryPreset::Never, false, window, cx);
                page.type_expiry("", window, cx);
            })
        }),
        ("admin-invites-create-exact-past-light", |_, w, cx| {
            crate::stories::light_theme(cx);
            build(owner(), ready(), w, cx, |page, window, cx| {
                page.open_create("", ExpiryPreset::Never, false, window, cx);
                page.type_expiry("2001-01-01", window, cx);
            })
        }),
        ("admin-invites-create-not-allowed", |_, w, cx| {
            build(owner(), ready(), w, cx, |page, window, cx| {
                page.set_refused(vec!["c-nightowl".into(), "c-archived".into()], cx);
                page.open_create("", ExpiryPreset::Never, false, window, cx);
            })
        }),
        ("admin-invites-create-not-allowed-long-light", |_, w, cx| {
            crate::stories::light_theme(cx);
            build(owner(), ready(), w, cx, |page, window, cx| {
                let long =
                    "A community name that keeps going and going well past one line of the dialog";
                page.set_communities(
                    vec![community("c-long", long), community("c-other", long)],
                    LoadState::Ready,
                    cx,
                );
                page.set_refused(vec!["c-long".into()], cx);
                page.open_create("", ExpiryPreset::Never, false, window, cx);
            })
        }),
        ("admin-invites-limited", |_, w, cx| {
            plain(reader(), ready(), w, cx)
        }),
        ("admin-invites-phone", |_, w, cx| {
            build(owner(), ready(), w, cx, |page, _, _| {
                page.open_delete("fr33Pass");
            })
        }),
    ];
    all.into_iter()
        .map(|(name, build)| Story::new(name, build))
        .collect()
}
