//! The voice notice (design F2, §3.5), the native side of `VoiceNoticeBar.tsx`: in the call slot
//! when there is no call, a join that failed or why the last call ended (core's words), with Retry
//! when trying again can help, and Dismiss.

use super::super::Act;
use crate::kit::{Alert, Severity};
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::model::{CallNotice, CallNoticeSeverity};

#[derive(IntoElement)]
pub struct VoiceNoticeBar {
    model: CallNotice,
    on_retry: Option<Act>,
    on_dismiss: Act,
}

impl VoiceNoticeBar {
    /// `on_retry` is used only when the model offers Retry.
    pub fn new(model: CallNotice, on_retry: Option<Act>, on_dismiss: Act) -> Self {
        Self {
            model,
            on_retry,
            on_dismiss,
        }
    }
}

impl RenderOnce for VoiceNoticeBar {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let severity = match self.model.severity {
            CallNoticeSeverity::Error => Severity::Danger,
            CallNoticeSeverity::Warning => Severity::Warning,
            CallNoticeSeverity::Info => Severity::Info,
        };
        let dismiss = self.on_dismiss.clone();
        let mut alert = Alert::new("voice-notice", severity, self.model.message.clone())
            .title(self.model.title.clone())
            .on_close(move |window, cx| dismiss(window, cx));
        if let Some(retry) = self.on_retry.filter(|_| self.model.retry) {
            alert = alert.action("Retry", move |window, cx| retry(window, cx));
        }
        div().w_full().child(alert)
    }
}
