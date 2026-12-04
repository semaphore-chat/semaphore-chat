//! The dashboard's stories: loading, ready, each attention severity and target, all good, the
//! storage read still loading or failed, the page's read failed, fewer permissions, no access, long
//! numbers and names, and a server without a disk figure, plus the dashboard in the admin frame.
//! `rigs/shot/scripts/ua2-admin-dashboard.steps` renders them all on a desktop (dark) and a phone
//! (light).

use super::DashboardPage;
use super::fixtures::*;
use crate::stories::{Story, StoryEnv};
use crate::theme::SemTheme;
use gpui_kit::*;
use semaphore_core::model::{AdminDashboardView, AttentionSeverity, InstanceAdminCaps};

fn page_view(
    caps: InstanceAdminCaps,
    view: AdminDashboardView,
    window: &mut Window,
    cx: &mut App,
) -> AnyView {
    cx.new(|cx| {
        let mut page = DashboardPage::new(window, cx);
        page.set_caps(caps, cx);
        page.set_view(view, cx);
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
            .bg(cx.sem().background_default)
            .child(self.0.clone())
    }
}

fn page(
    caps: InstanceAdminCaps,
    view: AdminDashboardView,
    window: &mut Window,
    cx: &mut App,
) -> AnyView {
    let page = page_view(caps, view, window, cx);
    cx.new(|_| Ground(page)).into()
}

fn in_shell(
    env: &StoryEnv,
    view: AdminDashboardView,
    window: &mut Window,
    cx: &mut App,
) -> AnyView {
    let page = page_view(owner(), view, window, cx);
    super::super::layout::shell_frame(
        env,
        owner(),
        Some(semaphore_core::model::AdminPage::Dashboard),
        Some(page),
        window,
        cx,
    )
}

type Build = fn(&StoryEnv, &mut Window, &mut App) -> AnyView;

pub(super) fn stories() -> Vec<Story> {
    let all: Vec<(&'static str, Build)> = vec![
        ("admin-dashboard-loading", |_, w, cx| {
            page(owner(), AdminDashboardView::default(), w, cx)
        }),
        ("admin-dashboard-ready", |_, w, cx| {
            page(
                owner(),
                ready(Some(storage(42., 3)), vec![over_quota_item("3", false)]),
                w,
                cx,
            )
        }),
        ("admin-dashboard-attention", |_, w, cx| {
            page(owner(), attention_view(), w, cx)
        }),
        ("admin-dashboard-disk-warning", |_, w, cx| {
            page(
                owner(),
                ready(
                    Some(storage(85., 0)),
                    vec![disk_item(AttentionSeverity::Warning, 85)],
                ),
                w,
                cx,
            )
        }),
        ("admin-dashboard-healthy", |_, w, cx| {
            page(owner(), ready(Some(storage(42., 0)), Vec::new()), w, cx)
        }),
        ("admin-dashboard-storage-loading", |_, w, cx| {
            page(owner(), ready(None, Vec::new()), w, cx)
        }),
        ("admin-dashboard-storage-failed", |_, w, cx| {
            page(
                owner(),
                ready(None, vec![storage_unavailable_item()]),
                w,
                cx,
            )
        }),
        ("admin-dashboard-failed", |_, w, cx| {
            page(owner(), failed_view(), w, cx)
        }),
        ("admin-dashboard-limited", |_, w, cx| {
            page(dashboard_only(), attention_view(), w, cx)
        }),
        ("admin-dashboard-denied", |_, w, cx| {
            page(
                InstanceAdminCaps::default(),
                AdminDashboardView::default(),
                w,
                cx,
            )
        }),
        ("admin-dashboard-long", |_, w, cx| {
            page(owner(), long_view(), w, cx)
        }),
        ("admin-dashboard-in-shell", |env, w, cx| {
            in_shell(
                env,
                ready(Some(storage(42., 3)), vec![over_quota_item("3", false)]),
                w,
                cx,
            )
        }),
        ("admin-dashboard-in-shell-long", |env, w, cx| {
            in_shell(env, long_view(), w, cx)
        }),
        ("admin-dashboard-no-disk", |_, w, cx| {
            page(owner(), no_disk_view(), w, cx)
        }),
    ];
    all.into_iter()
        .map(|(name, build)| Story::new(name, build))
        .collect()
}
