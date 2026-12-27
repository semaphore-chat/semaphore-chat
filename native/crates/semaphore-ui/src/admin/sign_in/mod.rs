//! The owner's "Sign-in" page: how people sign in to this instance, read only. It is changed on
//! the web page, which "Change in browser" opens. After the web's `SignInSection.tsx`.

use crate::community_settings::common::{loading_rows, settings_page};
use crate::kit::{Button, Switch, Variant, spacing, text};
use crate::panel::common::error_block;
use crate::theme::SemTheme;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::model::{InstanceAdminCaps, LoadState, SignInSettingsView};
use semaphore_core::wording::{
    CHANGE_IN_BROWSER, CODE_SWITCH, CODE_SWITCH_HINT, SIGN_IN_SETTINGS_CAPTION,
    SIGN_IN_SETTINGS_FAILED,
};
use semaphore_design::LoungeIcon;

#[cfg(feature = "stories")]
mod stories;
#[cfg(test)]
mod tests;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SignInEvent {
    /// "Change in browser": the owner opens the web page.
    Open { url: String },
    /// The read failed and the user asked again: `Core::retry_failed`.
    Retry,
    /// The "Sign in with a code" switch: `Core::update_instance_settings`.
    SetCodeSignIn(bool),
}

pub struct SignInPage {
    caps: InstanceAdminCaps,
    view: SignInSettingsView,
}

impl EventEmitter<SignInEvent> for SignInPage {}

impl SignInPage {
    pub fn new(_: &mut Window, _: &mut Context<Self>) -> Self {
        Self {
            caps: InstanceAdminCaps::default(),
            view: SignInSettingsView::default(),
        }
    }

    pub fn set_caps(&mut self, caps: InstanceAdminCaps, cx: &mut Context<Self>) {
        self.caps = caps;
        cx.notify();
    }

    /// `Core::sign_in_settings`, read again on `ViewChanged { InstanceSettings }`.
    pub fn set_view(&mut self, view: SignInSettingsView, cx: &mut Context<Self>) {
        self.view = view;
        cx.notify();
    }

    /// Its own setting, saved at once. Not there on a server without the feature.
    fn code_switch(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.view.code_sign_in.map(|on| {
            Switch::new("sign-in-with-code", CODE_SWITCH, on)
                .description(CODE_SWITCH_HINT)
                .disabled(self.view.op.busy)
                .on_change({
                    let page = cx.weak_entity();
                    move |on, _, cx| {
                        page.update(cx, |_, cx| cx.emit(SignInEvent::SetCodeSignIn(on)))
                            .ok();
                    }
                })
                .into_any_element()
        })
    }

    fn rows(&self, cx: &App) -> AnyElement {
        let sem = cx.sem();
        div()
            .id("sign-in-settings")
            .test_support()
            .role(Role::List)
            .aria_label("Sign-in settings")
            .flex()
            .flex_col()
            .gap(spacing(2.))
            .children(self.view.rows.iter().enumerate().map(|(index, row)| {
                // The label over its value: an address is long, and has no spaces to wrap at.
                div()
                    .id(("sign-in-setting", index))
                    .test_support()
                    .role(Role::ListItem)
                    .aria_label(SharedString::from(format!("{}: {}", row.label, row.value)))
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        text(Variant::Caption, row.label.clone())
                            .text_color(sem.role.text_secondary),
                    )
                    .child(
                        text(Variant::Body2, row.value.clone())
                            .w_full()
                            .text_color(sem.role.text),
                    )
            }))
            .into_any_element()
    }
}

impl Render for SignInPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = if !self.caps.sign_in {
            // Only reached by a route kept from before the role changed.
            text(
                Variant::Body2,
                "Only an instance owner can see how people sign in.",
            )
            .text_color(cx.sem().role.text_secondary)
            .into_any_element()
        } else {
            match &self.view.state {
                LoadState::Loading => {
                    loading_rows("sign-in-loading", "Loading sign-in settings", 5)
                }
                LoadState::Failed { .. } => error_block(
                    "sign-in-retry",
                    SIGN_IN_SETTINGS_FAILED,
                    "Check your connection and try again.",
                    cx.listener(|_, _, _, cx| cx.emit(SignInEvent::Retry)),
                    cx,
                ),
                LoadState::Ready => {
                    let url = self.view.change_url.clone();
                    div()
                        .flex()
                        .flex_col()
                        .gap(spacing(3.))
                        .child(
                            div().flex().child(
                                Button::new("sign-in-change", CHANGE_IN_BROWSER)
                                    .primary()
                                    .start_icon(LoungeIcon::ExternalLink)
                                    .on_click(cx.listener(move |_, _, _, cx| {
                                        cx.emit(SignInEvent::Open { url: url.clone() })
                                    })),
                            ),
                        )
                        .child(self.rows(cx))
                        .children(self.code_switch(cx))
                        .into_any_element()
                }
            }
        };
        settings_page(
            "admin-sign-in",
            "Sign-in",
            Some(SIGN_IN_SETTINGS_CAPTION.into()),
            Vec::new(),
            body,
            window,
            cx,
        )
    }
}

#[cfg(feature = "stories")]
pub fn stories() -> Vec<crate::stories::Story> {
    stories::stories()
}
