//! The instance invites page in a window: the create form's two rules, the draft it sends, the
//! link a copy asks for, the delete confirm, and what the caps turn off.

use super::InstanceInvitesPage;
use super::fixtures::*;
use crate::dms::rig::{Rig, rig};
use crate::panel::PanelClock;
use core::prelude::v1::test;
use gpui_kit::TestAppContext;
use semaphore_core::model::{
    AdminActionKind as K, AdminInvitesView, AdminOp, InstanceAdminCaps, InstanceInviteDraft,
    LoadState,
};

fn invites_rig(
    cx: &mut TestAppContext,
    caps: InstanceAdminCaps,
    view: AdminInvitesView,
) -> Rig<InstanceInvitesPage, super::InstanceInvitesEvent> {
    rig(cx, 1200., move |window, cx| {
        let mut page = InstanceInvitesPage::new(window, cx);
        page.set_caps(caps, cx);
        page.set_clock(PanelClock::fixed(1_000), cx);
        page.set_link_base("https://chat.example.com/".into(), cx);
        page.set_communities(communities(), LoadState::Ready, cx);
        page.set_view(view, cx);
        page
    })
}

#[gpui_kit::test]
fn create_may_pick_no_community(cx: &mut TestAppContext) {
    let rig = invites_rig(cx, owner(), ready());
    rig.click(cx, "admin-invites-create");
    rig.with(cx, |view, _, cx| {
        view.update(cx, |page, cx| page.pick_communities(&[], cx))
    });
    assert!(
        rig.has(cx, "admin-invites-no-community"),
        "the form says what happens"
    );
    rig.click(cx, "admin-invites-create-submit");
    assert_eq!(
        rig.events(),
        [super::InstanceInvitesEvent::Create(InstanceInviteDraft {
            community_ids: Vec::new(),
            max_uses: None,
            valid_until_ms: None,
        })]
    );
}

#[gpui_kit::test]
fn create_with_a_community_picked_has_no_note(cx: &mut TestAppContext) {
    let rig = invites_rig(cx, owner(), ready());
    rig.click(cx, "admin-invites-create");
    rig.with(cx, |view, _, cx| {
        view.update(cx, |page, cx| page.pick_communities(&["c-nightowl"], cx))
    });
    assert!(!rig.has(cx, "admin-invites-no-community"));
    rig.click(cx, "admin-invites-create-submit");
    assert_eq!(
        rig.events(),
        [super::InstanceInvitesEvent::Create(InstanceInviteDraft {
            community_ids: vec!["c-nightowl".into()],
            max_uses: None,
            valid_until_ms: None,
        })]
    );
}

#[gpui_kit::test]
fn create_with_no_communities_at_all_sends_none(cx: &mut TestAppContext) {
    let rig = rig(cx, 1200., move |window, cx| {
        let mut page = InstanceInvitesPage::new(window, cx);
        page.set_caps(owner(), cx);
        page.set_clock(PanelClock::fixed(1_000), cx);
        page.set_communities(Vec::new(), LoadState::Ready, cx);
        page.set_view(ready(), cx);
        page
    });
    rig.click(cx, "admin-invites-create");
    assert!(
        !rig.has(cx, "admin-invites-no-community"),
        "the none-exist line stands in for it"
    );
    rig.click(cx, "admin-invites-create-submit");
    assert_eq!(
        rig.events(),
        [super::InstanceInvitesEvent::Create(InstanceInviteDraft {
            community_ids: Vec::new(),
            max_uses: None,
            valid_until_ms: None,
        })]
    );
}

#[gpui_kit::test]
fn mark_copied_marks_that_invite_as_copied(cx: &mut TestAppContext) {
    let rig = invites_rig(cx, owner(), ready());
    let copied = |rig: &Rig<InstanceInvitesPage, super::InstanceInvitesEvent>,
                  cx: &mut TestAppContext| {
        rig.with(cx, |view, _, cx| view.read(cx).copied.clone())
    };
    assert_eq!(copied(&rig, cx), None);
    rig.with(cx, |view, _, cx| {
        view.update(cx, |page, cx| page.mark_copied("aB3x9Q", cx))
    });
    assert_eq!(copied(&rig, cx).as_deref(), Some("aB3x9Q"));
    assert!(rig.events().is_empty(), "marking sends nothing");
}

#[gpui_kit::test]
fn create_sends_the_draft(cx: &mut TestAppContext) {
    let rig = invites_rig(cx, owner(), ready());
    rig.with(cx, |view, window, cx| {
        view.update(cx, |page, cx| {
            page.open_create(
                " 5 ",
                crate::community_settings::rules::ExpiryPreset::Week,
                false,
                window,
                cx,
            );
            page.pick_communities(&["c-northwind", "c-riverside"], cx);
        })
    });
    rig.click(cx, "admin-invites-create-submit");
    assert_eq!(
        rig.events(),
        [super::InstanceInvitesEvent::Create(InstanceInviteDraft {
            community_ids: vec!["c-northwind".into(), "c-riverside".into()],
            max_uses: Some(5),
            valid_until_ms: Some(1_000 + 7 * 24 * 60 * 60 * 1000),
        })]
    );
}

#[gpui_kit::test]
fn copy_link_uses_the_base(cx: &mut TestAppContext) {
    let rig = invites_rig(cx, owner(), ready());
    rig.click(cx, "admin-invites-copy-aB3x9Q");
    assert_eq!(
        rig.events(),
        [super::InstanceInvitesEvent::CopyLink {
            url: "https://chat.example.com/#/join/aB3x9Q".into()
        }]
    );
}

#[gpui_kit::test]
fn delete_confirm_sends_delete(cx: &mut TestAppContext) {
    let rig = invites_rig(cx, owner(), ready());
    rig.click(cx, "admin-invites-delete-fr33Pass");
    assert!(rig.events().is_empty(), "asks first");
    assert!(rig.has(cx, "admin-invites-delete-confirm"));
    rig.click(cx, "admin-invites-delete-cancel");
    assert!(rig.events().is_empty());
    rig.click(cx, "admin-invites-delete-fr33Pass");
    rig.click(cx, "admin-invites-delete-confirm");
    assert_eq!(
        rig.events(),
        [super::InstanceInvitesEvent::Delete {
            code: "fr33Pass".into()
        }]
    );
}

#[gpui_kit::test]
fn controls_follow_the_caps(cx: &mut TestAppContext) {
    let rig = invites_rig(cx, reader(), ready());
    assert!(rig.has(cx, "admin-invites-create-locked"));
    rig.click(cx, "admin-invites-create");
    assert!(rig.events().is_empty());
    assert!(!rig.has(cx, "admin-invites-create-submit"));

    rig.click(cx, "admin-invites-delete-aB3x9Q");
    assert!(rig.events().is_empty());
    assert!(!rig.has(cx, "admin-invites-delete-confirm"));

    let rig = invites_rig(cx, InstanceAdminCaps::default(), ready());
    assert!(rig.has(cx, "admin-invites-denied"));
    assert!(!rig.has(cx, "admin-invites-list"));
}

#[gpui_kit::test]
fn a_failed_read_asks_again(cx: &mut TestAppContext) {
    let rig = invites_rig(cx, owner(), view(failed(), Vec::new(), AdminOp::default()));
    rig.click(cx, "admin-invites-retry");
    assert_eq!(rig.events(), [super::InstanceInvitesEvent::Retry]);
}

/// A create that fails stays in the form, beside the button that sent it.
#[gpui_kit::test]
fn a_refused_create_keeps_the_form(cx: &mut TestAppContext) {
    let rig = invites_rig(
        cx,
        owner(),
        view(
            LoadState::Ready,
            rows(),
            erred(K::CreateInstanceInvite, None, "Not your community."),
        ),
    );
    rig.with(cx, |view, window, cx| {
        view.update(cx, |page, cx| {
            page.open_create(
                "",
                crate::community_settings::rules::ExpiryPreset::Never,
                true,
                window,
                cx,
            )
        })
    });
    assert!(rig.has(cx, "admin-invites-create-submit"));
}

fn lone_rig(
    cx: &mut TestAppContext,
    state: LoadState,
) -> Rig<InstanceInvitesPage, super::InstanceInvitesEvent> {
    rig(cx, 1200., move |window, cx| {
        let mut page = InstanceInvitesPage::new(window, cx);
        page.set_caps(owner(), cx);
        page.set_clock(PanelClock::fixed(1_000), cx);
        page.set_communities(Vec::new(), state, cx);
        page.set_view(ready(), cx);
        page
    })
}

fn arrives(rig: &Rig<InstanceInvitesPage, super::InstanceInvitesEvent>, cx: &mut TestAppContext) {
    rig.with(cx, |view, _, cx| {
        view.update(cx, |page, cx| {
            page.set_communities(communities(), LoadState::Ready, cx)
        })
    });
}

#[gpui_kit::test]
fn while_the_communities_load_the_dialog_shows_the_loading_state_and_waits(
    cx: &mut TestAppContext,
) {
    let rig = lone_rig(cx, LoadState::Loading);
    rig.click(cx, "admin-invites-create");
    assert!(rig.has(cx, "admin-invites-communities-loading"));
    assert!(!rig.has(cx, "admin-invites-communities-empty"));
    rig.click(cx, "admin-invites-create-submit");
    assert!(rig.events().is_empty(), "Create is off until they are read");
}

#[gpui_kit::test]
fn communities_that_failed_to_load_say_so_and_create_still_works(cx: &mut TestAppContext) {
    let rig = lone_rig(cx, failed());
    rig.click(cx, "admin-invites-create");
    assert!(rig.has(cx, "admin-invites-communities-empty"));
    assert!(!rig.has(cx, "admin-invites-communities-loading"));
    rig.click(cx, "admin-invites-create-submit");
    assert_eq!(
        rig.events(),
        [super::InstanceInvitesEvent::Create(InstanceInviteDraft {
            community_ids: Vec::new(),
            max_uses: None,
            valid_until_ms: None,
        })]
    );
}

#[gpui_kit::test]
fn communities_that_arrive_while_the_dialog_is_open_get_the_default_picks(cx: &mut TestAppContext) {
    let rig = lone_rig(cx, LoadState::Loading);
    rig.click(cx, "admin-invites-create");
    arrives(&rig, cx);
    assert!(!rig.has(cx, "admin-invites-communities-loading"));
    rig.click(cx, "admin-invites-create-submit");
    assert_eq!(
        rig.events(),
        [super::InstanceInvitesEvent::Create(InstanceInviteDraft {
            community_ids: vec![
                "c-northwind".into(),
                "c-nightowl".into(),
                "c-riverside".into(),
                "c-archived".into()
            ],
            max_uses: None,
            valid_until_ms: None,
        })]
    );
}

#[gpui_kit::test]
fn communities_that_arrive_late_keep_what_the_person_picked(cx: &mut TestAppContext) {
    let rig = lone_rig(cx, failed());
    rig.click(cx, "admin-invites-create");
    rig.with(cx, |view, _, cx| {
        view.update(cx, |page, cx| page.pick_communities(&["c-nightowl"], cx))
    });
    arrives(&rig, cx);
    rig.click(cx, "admin-invites-create-submit");
    assert_eq!(
        rig.events(),
        [super::InstanceInvitesEvent::Create(InstanceInviteDraft {
            community_ids: vec!["c-nightowl".into()],
            max_uses: None,
            valid_until_ms: None,
        })]
    );
}

use super::InstanceInvitesEvent as E;
use crate::community_settings::rules::parse_expiry;
use crate::messages::TimeFormat;
use gpui_kit::Window;
use gpui_kit::component::select::SelectEvent;
use gpui_kit::test::TestWindowExt as _;
use jiff::tz::Offset;

fn press(rig: &Rig<InstanceInvitesPage, E>, cx: &mut TestAppContext, key: &str) {
    let key = key.to_owned();
    rig.with(cx, move |_, window: &mut Window, cx| window.press(&key, cx));
}

fn type_expiry(rig: &Rig<InstanceInvitesPage, E>, cx: &mut TestAppContext, typed: &str) {
    let typed = typed.to_owned();
    rig.with(cx, move |view, window, cx| {
        view.update(cx, |page, cx| {
            page.set_time(TimeFormat::fixed(1_000), cx);
            page.pick_communities(&[], cx);
            page.type_expiry(&typed, window, cx);
        })
    });
}

/// 2026-12-31 23:59 UTC.
const YEAR_END: i64 = 1_798_761_540_000;

#[test]
fn a_date_alone_lasts_to_the_end_of_that_day_in_the_users_zone() {
    let utc = TimeFormat::fixed(0);
    assert_eq!(parse_expiry("2026-12-31", &utc, 0), Ok(YEAR_END));
    assert_eq!(parse_expiry("  2026-12-31 23:59 ", &utc, 0), Ok(YEAR_END));
    assert_eq!(parse_expiry("2026-12-31T23:59", &utc, 0), Ok(YEAR_END));
    let mut east = TimeFormat::fixed(0);
    east.zone = Offset::from_hours(2).ok();
    assert_eq!(
        parse_expiry("2026-12-31", &east, 0),
        Ok(YEAR_END - 2 * 60 * 60 * 1000)
    );
    let mut west = TimeFormat::fixed(0);
    west.zone = Offset::from_hours(-5).ok();
    assert_eq!(
        parse_expiry("2026-12-31", &west, 0),
        Ok(YEAR_END + 5 * 60 * 60 * 1000)
    );
}

#[test]
fn an_expiry_must_be_a_real_date_in_the_future() {
    let utc = TimeFormat::fixed(0);
    for typed in [
        "",
        "tomorrow",
        "31/12/2026",
        "2026-12",
        "26-12-31",
        "2026-12-31 7",
        "2026-12-31 18:3",
        "2026-12-31-01",
        "+2026-12-31",
        "2026-02-29",
        "2026-13-01",
        "2026-12-31 24:00",
        "2026-12-31 12:60",
    ] {
        assert!(parse_expiry(typed, &utc, 0).is_err(), "{typed:?}");
    }
    assert!(parse_expiry("2028-02-29", &utc, 0).is_ok(), "a leap day");
    // The limit is strictly after now, to the minute.
    let now = YEAR_END;
    assert_eq!(
        parse_expiry("2026-12-31 23:59", &utc, now),
        Err("Choose a time in the future".into())
    );
    assert_eq!(parse_expiry("2026-12-31 23:59", &utc, now - 1), Ok(now));
    assert!(parse_expiry("2026-12-30", &utc, now).is_err());
}

#[gpui_kit::test]
fn an_exact_date_is_what_create_sends(cx: &mut TestAppContext) {
    // Tall enough for the dialog with its date field: a shorter window scrolls the dialog.
    let rig = tall_rig(cx);
    rig.click(cx, "admin-invites-create");
    rig.click(cx, "admin-invites-expiry-exact");
    // Nothing typed: nothing sent.
    rig.click(cx, "admin-invites-create-submit");
    assert!(rig.events().is_empty());
    type_expiry(&rig, cx, "2026-12-31");
    rig.click(cx, "admin-invites-create-submit");
    assert_eq!(
        rig.events(),
        [E::Create(InstanceInviteDraft {
            community_ids: Vec::new(),
            max_uses: None,
            valid_until_ms: Some(YEAR_END),
        })]
    );
}

#[gpui_kit::test]
fn a_past_date_sends_nothing_and_a_preset_takes_over(cx: &mut TestAppContext) {
    let rig = invites_rig(cx, owner(), ready());
    rig.click(cx, "admin-invites-create");
    type_expiry(&rig, cx, "1960-01-01");
    rig.click(cx, "admin-invites-create-submit");
    assert!(rig.events().is_empty());
    rig.click(cx, "admin-invites-expiry-never");
    assert!(!rig.has(cx, "admin-invites-expires-on"));
    rig.click(cx, "admin-invites-create-submit");
    assert_eq!(rig.events().len(), 1);
}

#[gpui_kit::test]
fn exact_date_is_chosen_from_the_keyboard_and_takes_typing(cx: &mut TestAppContext) {
    let rig = invites_rig(cx, owner(), ready());
    rig.click(cx, "admin-invites-create");
    rig.click(cx, "admin-invites-expiry-month");
    press(&rig, cx, "tab");
    press(&rig, cx, "enter");
    assert!(rig.has(cx, "admin-invites-expires-on"));
    // The field has the focus.
    for key in ["2", "0", "2", "6", "-", "1", "2", "-", "3", "1"] {
        press(&rig, cx, key);
    }
    let typed = rig.with(cx, |view, _, cx| {
        view.read(cx).expires_on.read(cx).value().to_string()
    });
    assert_eq!(typed, "2026-12-31");
}

#[gpui_kit::test]
fn communities_the_user_cant_invite_to_cant_be_ticked(cx: &mut TestAppContext) {
    let rig = invites_rig(cx, owner(), ready());
    rig.with(cx, |view, _, cx| {
        view.update(cx, |page, cx| {
            page.set_refused(vec!["c-nightowl".into()], cx)
        })
    });
    rig.click(cx, "admin-invites-create");
    rig.click(cx, "admin-invites-community-c-nightowl");
    rig.click(cx, "admin-invites-create-submit");
    assert_eq!(
        rig.events(),
        [E::Create(InstanceInviteDraft {
            community_ids: vec![
                "c-northwind".into(),
                "c-riverside".into(),
                "c-archived".into()
            ],
            max_uses: None,
            valid_until_ms: None,
        })]
    );
}

fn shown(rig: &Rig<InstanceInvitesPage, E>, cx: &mut TestAppContext) -> Vec<&'static str> {
    ["aB3x9Q", "fr33Pass", "oldLink", "fullUp", "paused"]
        .into_iter()
        .filter(|code| rig.has(cx, &format!("admin-invites-copy-{code}")))
        .collect()
}

fn pick(rig: &Rig<InstanceInvitesPage, E>, cx: &mut TestAppContext, usage: bool, label: &str) {
    let label = gpui_kit::SharedString::from(label.to_owned());
    rig.with(cx, move |view, _, cx| {
        let select = if usage {
            view.read(cx).usage_select.clone()
        } else {
            view.read(cx).status_select.clone()
        };
        select.update(cx, |_, cx| cx.emit(SelectEvent::Confirm(Some(label))));
    });
}

#[gpui_kit::test]
fn the_filters_narrow_the_list(cx: &mut TestAppContext) {
    let rig = lone_filter_rig(cx);
    assert_eq!(
        shown(&rig, cx),
        ["aB3x9Q", "fr33Pass", "oldLink", "fullUp", "paused"]
    );
    assert!(rig.has(cx, "admin-invites-totals"));
    for (status, want) in [
        ("Active", vec!["aB3x9Q", "fr33Pass"]),
        ("Expired", vec!["oldLink"]),
        ("Disabled", vec!["paused"]),
    ] {
        pick(&rig, cx, false, status);
        assert_eq!(shown(&rig, cx), want, "{status}");
    }
    pick(&rig, cx, false, "All");
    for (usage, want) in [
        ("Unused", vec!["paused"]),
        ("Partial", vec!["aB3x9Q", "fr33Pass", "oldLink"]),
        ("Exhausted", vec!["fullUp"]),
    ] {
        pick(&rig, cx, true, usage);
        assert_eq!(shown(&rig, cx), want, "{usage}");
    }
    pick(&rig, cx, false, "Disabled");
    assert_eq!(shown(&rig, cx), Vec::<&str>::new(), "no matches");
}

#[gpui_kit::test]
fn a_filter_is_picked_from_the_keyboard(cx: &mut TestAppContext) {
    let rig = lone_filter_rig(cx);
    rig.with(cx, |view, window, cx| {
        let focus = view.read(cx).status_select.clone();
        gpui_kit::Focusable::focus_handle(focus.read(cx), cx).focus(window, cx);
    });
    for key in ["enter", "down", "down", "enter"] {
        press(&rig, cx, key);
    }
    assert_eq!(shown(&rig, cx), ["oldLink"]);
}

/// The fixtures' five invites at the stories' clock, wide enough for every row.
fn lone_filter_rig(cx: &mut TestAppContext) -> Rig<InstanceInvitesPage, E> {
    let rig = invites_rig(cx, owner(), ready());
    rig.with(cx, |view, _, cx| {
        view.update(cx, |page, cx| page.set_clock(PanelClock::fixed(now()), cx))
    });
    rig
}

fn tall_rig(cx: &mut TestAppContext) -> Rig<InstanceInvitesPage, E> {
    crate::dms::rig::rig_sized(cx, 1200., 1200., |window, cx| {
        let mut page = InstanceInvitesPage::new(window, cx);
        page.set_caps(owner(), cx);
        page.set_clock(PanelClock::fixed(1_000), cx);
        page.set_communities(communities(), LoadState::Ready, cx);
        page.set_view(ready(), cx);
        page
    })
}
