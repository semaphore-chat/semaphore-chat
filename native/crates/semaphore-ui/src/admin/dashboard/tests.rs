//! The formatting the web does (counts, uptime; sizes are `crate::format::file_size`), then the
//! page in a window: what each tile and attention action sends, what a missing permission turns
//! off, and which sections show.

use super::fixtures::*;
use super::*;
use crate::dms::rig::{Rig, rig};
use core::prelude::v1::test;
use gpui_kit::TestAppContext;

fn page_rig(
    cx: &mut TestAppContext,
    width: f32,
    caps: InstanceAdminCaps,
    view: AdminDashboardView,
) -> Rig<DashboardPage, DashboardEvent> {
    rig(cx, width, move |window, cx| {
        let mut page = DashboardPage::new(window, cx);
        page.set_caps(caps, cx);
        page.set_view(view, cx);
        page
    })
}

fn open(page: AdminPage, storage_min_percent: Option<u32>) -> DashboardEvent {
    DashboardEvent::Open {
        page,
        storage_min_percent,
        users_banned: None,
    }
}

#[test]
fn tiles_per_row_follows_the_width_the_totals_get() {
    // Six need 6 tiles of TILE_MIN and 5 gaps; three need 3 and 2; below that, two.
    let six = TILE_MIN * 6. + TILE_GAP * 5.;
    let three = TILE_MIN * 3. + TILE_GAP * 2.;
    assert_eq!(tiles_per_row(six), 6);
    assert_eq!(tiles_per_row(six - 0.5), 3);
    assert_eq!(tiles_per_row(three), 3);
    assert_eq!(tiles_per_row(three - 0.5), 2);
    assert_eq!(tiles_per_row(0.), 2);
    assert_eq!(tiles_per_row(5000.), 6);
    // The shell's widest content column (1100 px) never gets six; a window over about 1650 px
    // wide, with the page list beside it, still doesn't, because the column stops at 1100.
    assert_eq!(tiles_per_row(estimated_width(1280.)), 3);
    assert_eq!(tiles_per_row(estimated_width(2000.)), 3);
    assert_eq!(tiles_per_row(estimated_width(700.)), 2);
}

#[test]
fn counts_and_uptime_format_like_the_web() {
    assert_eq!(count_label(0), "0");
    assert_eq!(count_label(999), "999");
    assert_eq!(count_label(1_000), "1,000");
    assert_eq!(count_label(999_999), "999,999");
    assert_eq!(count_label(1_000_000), "1M");
    assert_eq!(count_label(1_234_567), "1.2M");
    assert_eq!(count_label(12_345_678), "12.3M");
    assert_eq!(count_label(999_950_000), "1B");
    assert_eq!(count_label(1_234_567_890), "1.2B");
    assert_eq!(count_label(98_765_432_109), "98.8B");
    assert_eq!(count_label(2_500_000_000_000), "2.5T");
    assert_eq!(count_label(u64::MAX), "18446744.1T");

    assert_eq!(uptime_label(0), "0m");
    assert_eq!(uptime_label(59), "0m");
    assert_eq!(uptime_label(7 * 60), "7m");
    assert_eq!(uptime_label(4 * 3_600 + 5 * 60), "4h 5m");
    assert_eq!(uptime_label(2 * 86_400 + 3 * 3_600 + 59), "2d 3h");

    assert_eq!(grouped(1_234_567), "1,234,567");
    assert_eq!(grouped(100), "100");
}

#[gpui_kit::test]
fn tile_opens_its_page(cx: &mut TestAppContext) {
    let rig = page_rig(cx, 1200., owner(), healthy());
    rig.click(cx, "admin-tile-users");
    rig.click(cx, "admin-tile-communities");
    rig.click(cx, "admin-tile-channels");
    rig.click(cx, "admin-tile-invites");
    rig.click(cx, "admin-tile-banned");
    rig.click(cx, "admin-tile-messages");
    assert_eq!(
        rig.events(),
        [
            open(AdminPage::Users, None),
            open(AdminPage::Communities, None),
            open(AdminPage::Communities, None),
            open(AdminPage::Invites, None),
            DashboardEvent::Open {
                page: AdminPage::Users,
                storage_min_percent: None,
                users_banned: Some(true),
            },
        ]
    );
    // The same on a phone.
    let rig = page_rig(cx, 390., owner(), healthy());
    rig.click(cx, "admin-tile-users");
    assert_eq!(rig.events(), [open(AdminPage::Users, None)]);
}

#[gpui_kit::test]
fn tile_without_access_emits_nothing(cx: &mut TestAppContext) {
    let rig = page_rig(cx, 1200., dashboard_only(), healthy());
    for tile in [
        "admin-tile-users",
        "admin-tile-communities",
        "admin-tile-channels",
        "admin-tile-invites",
        "admin-tile-banned",
    ] {
        rig.click(cx, tile);
    }
    assert!(rig.events().is_empty());
}

#[gpui_kit::test]
fn the_banned_tile_opens_users_filtered_to_banned_and_no_other_tile_filters(
    cx: &mut TestAppContext,
) {
    let rig = page_rig(cx, 1200., owner(), healthy());
    rig.click(cx, "admin-tile-banned");
    rig.click(cx, "admin-tile-users");
    rig.click(cx, "admin-tile-invites");
    assert_eq!(
        rig.events(),
        [
            DashboardEvent::Open {
                page: AdminPage::Users,
                storage_min_percent: None,
                users_banned: Some(true),
            },
            open(AdminPage::Users, None),
            open(AdminPage::Invites, None),
        ]
    );
}

#[gpui_kit::test]
fn attention_storage_action_carries_the_filter(cx: &mut TestAppContext) {
    let rig = page_rig(cx, 1200., owner(), attention_view());
    rig.click(cx, "admin-attention-over-quota-action");
    rig.click(cx, "admin-attention-disk-action");
    assert_eq!(
        rig.events(),
        [
            open(AdminPage::Storage, Some(90)),
            open(AdminPage::Storage, None)
        ]
    );
}

#[gpui_kit::test]
fn attention_url_action_emits_open_url(cx: &mut TestAppContext) {
    let rig = page_rig(cx, 390., owner(), attention_view());
    rig.click(cx, "admin-attention-livekit-action");
    assert_eq!(
        rig.events(),
        [DashboardEvent::OpenUrl(
            "https://docs.semaphorechat.app/installation/docker-compose/#connecting-your-livekit-server"
                .into()
        )]
    );
}

#[gpui_kit::test]
fn attention_retry_action_emits_retry(cx: &mut TestAppContext) {
    let rig = page_rig(
        cx,
        1200.,
        owner(),
        ready(None, vec![storage_unavailable_item()]),
    );
    rig.click(cx, "admin-attention-storage-unavailable-action");
    assert_eq!(rig.events(), [DashboardEvent::Retry]);
    // A failed storage read hides its section rather than showing a skeleton forever.
    assert!(!rig.has(cx, "admin-storage-card"));
    assert!(!rig.has(cx, "admin-storage-loading"));
    assert!(!rig.has(cx, "admin-attention-loading"));
}

#[gpui_kit::test]
fn failed_try_again_emits_retry(cx: &mut TestAppContext) {
    let rig = page_rig(cx, 1200., owner(), failed_view());
    assert!(!rig.has(cx, "admin-tile-users"));
    rig.click(cx, "admin-dashboard-retry");
    assert_eq!(rig.events(), [DashboardEvent::Retry]);
}

#[gpui_kit::test]
fn storage_action_without_cap_is_disabled(cx: &mut TestAppContext) {
    let rig = page_rig(cx, 1200., dashboard_only(), attention_view());
    assert!(rig.has(cx, "admin-attention-disk-locked"));
    assert!(rig.has(cx, "admin-attention-over-quota-locked"));
    rig.click(cx, "admin-attention-disk-action");
    rig.click(cx, "admin-attention-over-quota-action");
    assert!(rig.events().is_empty());
    // A web page needs no permission.
    assert!(!rig.has(cx, "admin-attention-livekit-locked"));
    rig.click(cx, "admin-attention-livekit-action");
    assert_eq!(rig.events().len(), 1);
}

#[gpui_kit::test]
fn view_storage_opens_storage(cx: &mut TestAppContext) {
    let rig = page_rig(cx, 1200., owner(), healthy());
    rig.click(cx, "admin-view-storage");
    assert_eq!(rig.events(), [open(AdminPage::Storage, None)]);
    let rig = page_rig(cx, 1200., dashboard_only(), healthy());
    assert!(!rig.has(cx, "admin-view-storage"));
    assert!(rig.has(cx, "admin-view-storage-locked"));
}

#[gpui_kit::test]
fn denied_shows_only_the_reason(cx: &mut TestAppContext) {
    let rig = page_rig(cx, 1200., InstanceAdminCaps::default(), healthy());
    assert!(rig.has(cx, "admin-dashboard-denied"));
    assert!(!rig.has(cx, "admin-tile-users"));
    assert!(!rig.has(cx, "admin-storage-card"));
}

#[gpui_kit::test]
fn sections_follow_what_has_loaded(cx: &mut TestAppContext) {
    // Nothing yet: skeletons, no tiles.
    let rig = page_rig(cx, 1200., owner(), AdminDashboardView::default());
    assert!(rig.has(cx, "admin-attention-loading"));
    assert!(rig.has(cx, "admin-storage-loading"));
    assert!(!rig.has(cx, "admin-tile-users"));
    // Stats in, storage still out.
    let rig = page_rig(cx, 1200., owner(), ready(None, Vec::new()));
    assert!(rig.has(cx, "admin-tile-users"));
    assert!(rig.has(cx, "admin-attention-loading"));
    assert!(!rig.has(cx, "admin-attention-all-good"));
    // Everything in and healthy.
    let rig = page_rig(cx, 1200., owner(), healthy());
    assert!(rig.has(cx, "admin-attention-all-good"));
    assert!(!rig.has(cx, "admin-attention"));
    assert!(rig.has(cx, "admin-storage-card"));
    assert!(rig.has(cx, "admin-disk-bar"));
    // A server without a disk figure has no disk bar.
    let rig = page_rig(cx, 1200., owner(), no_disk_view());
    assert!(!rig.has(cx, "admin-disk-bar"));
    assert!(rig.has(cx, "admin-memory-bar"));
    // Long numbers and names on a phone still draw every section.
    let rig = page_rig(cx, 390., owner(), long_view());
    assert!(rig.has(cx, "admin-tile-messages"));
    assert!(rig.has(cx, "admin-attention-over-quota"));
    assert!(rig.has(cx, "admin-storage-card"));
}

fn healthy() -> AdminDashboardView {
    ready(Some(storage(42., 0)), Vec::new())
}

#[test]
fn storage_resource_types_read_as_words() {
    assert_eq!(
        storage_kind_label("MESSAGE_ATTACHMENT"),
        "Message attachments"
    );
    assert_eq!(storage_kind_label("USER_AVATAR"), "Profile pictures");
    assert_eq!(storage_kind_label("SOUNDBOARD_SOUND"), "Soundboard sounds");
    // A kind this build doesn't know still reads as words, not as its wire name.
    assert_eq!(storage_kind_label("SOME_NEW_KIND"), "Some new kind");
}
