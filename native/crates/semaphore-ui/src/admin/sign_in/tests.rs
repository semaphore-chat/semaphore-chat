use super::{SignInEvent, SignInPage};
use crate::dms::rig::{Rig, rig};
use gpui_kit::TestAppContext;
use gpui_kit::test::TestQueryExt as _;
use semaphore_core::model::{InstanceAdminCaps, LoadState, SignInSettingsRow, SignInSettingsView};

const URL: &str = "https://chat.example.com/#/admin/sign-in";

fn view(state: LoadState) -> SignInSettingsView {
    SignInSettingsView {
        code_sign_in: None,
        op: Default::default(),
        state,
        rows: vec![SignInSettingsRow {
            label: "Issuer URL".into(),
            value: "https://auth.example.com".into(),
        }],
        change_url: URL.into(),
    }
}

fn page_rig(cx: &mut TestAppContext, owner: bool) -> Rig<SignInPage, SignInEvent> {
    rig(cx, 1000., move |window, cx| {
        let mut page = SignInPage::new(window, cx);
        page.set_caps(
            InstanceAdminCaps {
                sign_in: owner,
                ..InstanceAdminCaps::default()
            },
            cx,
        );
        page.set_view(view(LoadState::Ready), cx);
        page
    })
}

#[gpui_kit::test]
fn the_owner_reads_the_settings_and_opens_the_web_page(cx: &mut TestAppContext) {
    let rig = page_rig(cx, true);
    assert!(rig.with(cx, |_, window, _| {
        window
            .try_find_by_label("Issuer URL: https://auth.example.com")
            .is_some()
    }));
    rig.click(cx, "sign-in-change");
    assert_eq!(rig.events(), [SignInEvent::Open { url: URL.into() }]);
}

#[gpui_kit::test]
fn anyone_else_sees_no_settings(cx: &mut TestAppContext) {
    let rig = page_rig(cx, false);
    assert!(!rig.has(cx, "sign-in-settings"));
    assert!(!rig.has(cx, "sign-in-change"));
}

#[gpui_kit::test]
fn the_switch_is_there_when_the_server_has_the_setting_and_waits_while_saving(
    cx: &mut TestAppContext,
) {
    let rig = page_rig(cx, true);
    assert!(!rig.has(cx, "sign-in-with-code"), "an older server");
    let show = |cx: &mut TestAppContext, on: bool, busy: bool| {
        rig.with(cx, |page, _, cx| {
            let mut view = view(LoadState::Ready);
            view.code_sign_in = Some(on);
            view.op.busy = busy;
            page.update(cx, |page, cx| page.set_view(view, cx));
        });
    };
    show(cx, true, false);
    rig.click(cx, "sign-in-with-code");
    assert_eq!(rig.events(), [SignInEvent::SetCodeSignIn(false)]);
    rig.clear();
    show(cx, false, true);
    rig.click(cx, "sign-in-with-code");
    assert!(rig.events().is_empty());
}
