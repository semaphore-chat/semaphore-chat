//! "Sound in the clip": what of the recorded sound goes into it. Shown only when the capture
//! dialog is given the choices ([`SoundChoices`]).

use crate::kit::{Switch, Variant, text};
use crate::theme::SemTheme as _;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_design::LoungeIcon;
use std::rc::Rc;

pub const SOUND_HEADING: &str = "Sound in the clip";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SoundChoices {
    pub system: bool,
    pub microphone: bool,
    pub voices: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SoundSource {
    System,
    Microphone,
    Voices,
}

type Change = Rc<dyn Fn(SoundSource, bool, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub(crate) struct SoundRows {
    choices: SoundChoices,
    disabled: bool,
    on_change: Change,
}

impl SoundRows {
    pub(crate) fn new(
        choices: SoundChoices,
        disabled: bool,
        on_change: impl Fn(SoundSource, bool, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            choices,
            disabled,
            on_change: Rc::new(on_change),
        }
    }
}

impl RenderOnce for SoundRows {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let sem = cx.sem().clone();
        let row = |source, id: &'static str, icon: LoungeIcon, label: &'static str, on| {
            let change = self.on_change.clone();
            div()
                .flex()
                .items_center()
                .gap(px(12.))
                .min_h(px(44.))
                .child(
                    svg()
                        .path(crate::kit::icon_path(icon))
                        .size(px(20.))
                        .flex_none()
                        .text_color(sem.role.text_secondary),
                )
                .child(
                    div().flex_1().min_w_0().child(
                        Switch::new(id, label, on)
                            .disabled(self.disabled)
                            .on_change(move |on, window, cx| change(source, on, window, cx)),
                    ),
                )
        };
        div()
            .id("capture-sound")
            .test_support()
            .flex()
            .flex_col()
            .child(text(Variant::Subtitle2, SOUND_HEADING).text_color(sem.role.text))
            .child(row(
                SoundSource::System,
                "capture-sound-system",
                LoungeIcon::Volume2,
                "System audio",
                self.choices.system,
            ))
            .child(row(
                SoundSource::Microphone,
                "capture-sound-microphone",
                LoungeIcon::Mic,
                "My microphone",
                self.choices.microphone,
            ))
            .child(row(
                SoundSource::Voices,
                "capture-sound-voices",
                LoungeIcon::Users,
                "Other people’s voices",
                self.choices.voices,
            ))
    }
}
