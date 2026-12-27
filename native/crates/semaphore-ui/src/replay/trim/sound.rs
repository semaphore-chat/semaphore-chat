//! "Sound in the clip": what of the recorded sound goes into it. Shown only when the capture
//! dialog is given the choices ([`SoundChoices`]).

use crate::kit::{Alert, Severity, Switch, Variant, beside_label, text};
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

/// What is said under the switches. A row with a reason is disabled and keeps its choice.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SoundNotes {
    /// Why each can't go in.
    pub system_off: Option<&'static str>,
    pub microphone_off: Option<&'static str>,
    pub voices_off: Option<&'static str>,
    /// Whose voices the clip would hold, and who is left out; said while they can go in.
    pub voices: Option<String>,
}

type Change = Rc<dyn Fn(SoundSource, bool, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub(crate) struct SoundRows {
    choices: SoundChoices,
    disabled: bool,
    notes: SoundNotes,
    /// Voices that went while the dialog was open, said.
    removed: Option<String>,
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
            notes: SoundNotes::default(),
            removed: None,
            on_change: Rc::new(on_change),
        }
    }

    pub(crate) fn notes(mut self, notes: SoundNotes) -> Self {
        self.notes = notes;
        self
    }

    pub(crate) fn removed(mut self, line: Option<String>) -> Self {
        self.removed = line;
        self
    }
}

impl RenderOnce for SoundRows {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let sem = cx.sem().clone();
        let row = |source,
                   id: &'static str,
                   icon: LoungeIcon,
                   label: &'static str,
                   on,
                   off: Option<&'static str>,
                   said: Option<String>| {
            let change = self.on_change.clone();
            // With nothing of its kind to put in, it is drawn off; the choice stays.
            let mut switch = Switch::new(id, label, on && off.is_none())
                .disabled(self.disabled || off.is_some())
                .on_change(move |on, window, cx| change(source, on, window, cx));
            if let Some(line) = off.map(str::to_owned).or(said) {
                switch = switch.description(line);
            }
            div().flex().items_center().min_h(px(44.)).child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(12.))
                    .w_full()
                    .child(
                        svg()
                            .path(crate::kit::icon_path(icon))
                            .size(px(20.))
                            .mt(px(beside_label(20.)))
                            .flex_none()
                            .text_color(sem.role.text_secondary),
                    )
                    .child(div().flex_1().min_w_0().child(switch)),
            )
        };
        div()
            .id("capture-sound")
            .test_support()
            .flex()
            .flex_col()
            .child(text(Variant::Subtitle2, SOUND_HEADING).text_color(sem.role.text))
            .children(self.removed.clone().map(|message| {
                div()
                    .id("capture-voices-removed")
                    .test_support()
                    .child(Alert::new(
                        "replay-capture-voices-removed",
                        Severity::Info,
                        message,
                    ))
            }))
            .child(row(
                SoundSource::System,
                "capture-sound-system",
                LoungeIcon::Volume2,
                "System audio",
                self.choices.system,
                self.notes.system_off,
                None,
            ))
            .child(row(
                SoundSource::Microphone,
                "capture-sound-microphone",
                LoungeIcon::Mic,
                "My microphone",
                self.choices.microphone,
                self.notes.microphone_off,
                None,
            ))
            .child(row(
                SoundSource::Voices,
                "capture-sound-voices",
                LoungeIcon::Users,
                "Other people’s voices",
                self.choices.voices,
                self.notes.voices_off,
                self.notes.voices.clone(),
            ))
    }
}
