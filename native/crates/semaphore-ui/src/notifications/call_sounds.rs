//! The call sounds under Settings › Notifications › Sounds: one volume for every app sound
//! (notifications, call cues, the ring; not soundboard previews), then a row per cue with a play
//! button and a switch. They're this device's (the app's local settings, not the server's), so
//! they save as they change, apart from the form's Save bar above them.

use super::{NotificationSettingsSection, SettingsEvent};
use crate::kit::{ControlSize, IconButton, Slider, Switch, Variant, spacing, text};
use crate::theme::SemTheme;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::slider::{SliderEvent, SliderState, SliderValue};
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::model::SoundCue;
use semaphore_design::LoungeIcon;
use std::collections::BTreeSet;

/// One row of the list: a cue, or a pair the web always plays together.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum CueRow {
    JoinLeave,
    Connection,
    Calls,
    MicMuted,
    MicUnmuted,
    ShareStarted,
    ShareStopped,
    ShareFailed,
    Undeafened,
    Camera,
    Errors,
}

impl CueRow {
    pub const ALL: [CueRow; 11] = [
        CueRow::JoinLeave,
        CueRow::Connection,
        CueRow::Calls,
        CueRow::MicMuted,
        CueRow::MicUnmuted,
        CueRow::ShareStarted,
        CueRow::ShareStopped,
        CueRow::ShareFailed,
        CueRow::Undeafened,
        CueRow::Camera,
        CueRow::Errors,
    ];

    pub fn label(self) -> &'static str {
        match self {
            CueRow::JoinLeave => "Someone joins or leaves",
            CueRow::Connection => "Connected and disconnected",
            CueRow::Calls => "Incoming call and call ended",
            CueRow::MicMuted => "Mic muted",
            CueRow::MicUnmuted => "Mic unmuted",
            CueRow::ShareStarted => "Screen share started",
            CueRow::ShareStopped => "Screen share stopped",
            CueRow::ShareFailed => "Screen share failed",
            CueRow::Undeafened => "Undeafened",
            CueRow::Camera => "Camera on and off",
            CueRow::Errors => "Join failed or muted by a moderator",
        }
    }

    /// The settings file's name for it, and the row's element ids.
    pub fn key(self) -> &'static str {
        match self {
            CueRow::JoinLeave => "join-leave",
            CueRow::Connection => "connection",
            CueRow::Calls => "calls",
            CueRow::MicMuted => "mic-muted",
            CueRow::MicUnmuted => "mic-unmuted",
            CueRow::ShareStarted => "share-started",
            CueRow::ShareStopped => "share-stopped",
            CueRow::ShareFailed => "share-failed",
            CueRow::Undeafened => "undeafened",
            CueRow::Camera => "camera",
            CueRow::Errors => "errors",
        }
    }

    pub fn from_key(key: &str) -> Option<CueRow> {
        CueRow::ALL.into_iter().find(|row| row.key() == key)
    }

    /// The row a cue of core's belongs to. Stopping the ring has one too, but the owner always
    /// lets a stop through.
    pub fn of(cue: SoundCue) -> CueRow {
        match cue {
            SoundCue::UserJoined | SoundCue::UserLeft => CueRow::JoinLeave,
            SoundCue::Connected | SoundCue::Disconnected => CueRow::Connection,
            SoundCue::IncomingRingStart | SoundCue::IncomingRingStop | SoundCue::CallEnded => {
                CueRow::Calls
            }
            SoundCue::MicMuted => CueRow::MicMuted,
            SoundCue::MicUnmuted => CueRow::MicUnmuted,
            SoundCue::ScreenShareStarted => CueRow::ShareStarted,
            SoundCue::ScreenShareStopped => CueRow::ShareStopped,
            SoundCue::ScreenShareFailed => CueRow::ShareFailed,
            SoundCue::Undeafened => CueRow::Undeafened,
            SoundCue::CameraOn | SoundCue::CameraOff => CueRow::Camera,
            SoundCue::Error => CueRow::Errors,
        }
    }

    /// What its play button plays, once: the first of a pair (the ring plays once, not looped).
    pub fn preview(self) -> SoundCue {
        match self {
            CueRow::JoinLeave => SoundCue::UserJoined,
            CueRow::Connection => SoundCue::Connected,
            CueRow::Calls => SoundCue::IncomingRingStart,
            CueRow::MicMuted => SoundCue::MicMuted,
            CueRow::MicUnmuted => SoundCue::MicUnmuted,
            CueRow::ShareStarted => SoundCue::ScreenShareStarted,
            CueRow::ShareStopped => SoundCue::ScreenShareStopped,
            CueRow::ShareFailed => SoundCue::ScreenShareFailed,
            CueRow::Undeafened => SoundCue::Undeafened,
            CueRow::Camera => SoundCue::CameraOn,
            CueRow::Errors => SoundCue::Error,
        }
    }
}

/// The volume (0 to 100) and the rows switched off.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallSoundsModel {
    pub volume: u8,
    pub off: BTreeSet<CueRow>,
}

impl Default for CallSoundsModel {
    fn default() -> Self {
        Self {
            volume: 100,
            off: BTreeSet::new(),
        }
    }
}

impl CallSoundsModel {
    pub fn is_on(&self, row: CueRow) -> bool {
        !self.off.contains(&row)
    }

    /// Whether core's `cue` plays: its row is on. Stopping the ring always gets through, so a
    /// ring started before its row went off never loops on.
    pub fn plays(&self, cue: SoundCue) -> bool {
        cue == SoundCue::IncomingRingStop || self.is_on(CueRow::of(cue))
    }
}

pub(super) struct CallSounds {
    pub(super) model: CallSoundsModel,
    slider: Entity<SliderState>,
    _events: Subscription,
}

impl NotificationSettingsSection {
    /// The app's local call sounds: shows the block. Without it (a host with no sounds of its
    /// own), the block isn't drawn.
    pub fn set_call_sounds(&mut self, model: CallSoundsModel, cx: &mut Context<Self>) {
        let slider_moved = self
            .call_sounds
            .as_ref()
            .is_none_or(|sounds| sounds.model.volume != model.volume);
        if slider_moved {
            let slider = cx.new(|_| {
                SliderState::new()
                    .min(0.)
                    .max(100.)
                    .step(1.)
                    .default_value(f32::from(model.volume.min(100)))
            });
            let events = cx.subscribe(&slider, |section: &mut Self, _, event, cx| {
                // Heard at once while dragging; written to the settings file once, on release.
                let (value, save) = match *event {
                    SliderEvent::Change(SliderValue::Single(value)) => (value, false),
                    SliderEvent::Release(SliderValue::Single(value)) => (value, true),
                    _ => return,
                };
                let volume = value.round().clamp(0., 100.) as u8;
                let Some(sounds) = &mut section.call_sounds else {
                    return;
                };
                if save || sounds.model.volume != volume {
                    sounds.model.volume = volume;
                    cx.emit(SettingsEvent::SetSoundVolume { volume, save });
                    cx.notify();
                }
            });
            self.call_sounds = Some(CallSounds {
                model,
                slider,
                _events: events,
            });
        } else if let Some(sounds) = &mut self.call_sounds {
            sounds.model = model;
        }
        cx.notify();
    }

    pub fn call_sounds(&self) -> Option<&CallSoundsModel> {
        self.call_sounds.as_ref().map(|sounds| &sounds.model)
    }

    /// The block under the notification sound: a note, the volume, a row per cue.
    pub(super) fn call_sounds_block(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let sounds = self.call_sounds.as_ref()?;
        let sem = cx.sem().clone();
        let model = &sounds.model;
        let volume = div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(
                div()
                    .flex()
                    .justify_between()
                    .child(text(Variant::Body2, "Volume").text_color(sem.role.text))
                    .child(
                        text(Variant::Caption, format!("{}%", model.volume))
                            .text_color(sem.role.text_secondary),
                    ),
            )
            .child(Slider::new(&sounds.slider, "Sound volume").label_hidden());
        let rows = CueRow::ALL.into_iter().map(|row| {
            let on = model.is_on(row);
            let key = row.key();
            div()
                .id(SharedString::from(format!("call-sound-{key}")))
                .test_support()
                .min_h(px(40.))
                .flex()
                .items_center()
                .gap(spacing(1.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(text(Variant::Body1, row.label()).text_color(sem.role.text)),
                )
                .child(
                    IconButton::new(
                        SharedString::from(format!("call-sound-{key}-play")),
                        LoungeIcon::Play,
                        format!("Play {}", row.label()),
                    )
                    .size(ControlSize::Sm)
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(SettingsEvent::PreviewCue(row));
                    })),
                )
                .child(
                    Switch::new(
                        SharedString::from(format!("call-sound-{key}-on")),
                        row.label(),
                        on,
                    )
                    .label_hidden()
                    .on_change({
                        let view = cx.weak_entity();
                        move |on, _, cx| {
                            view.update(cx, |section, cx| section.toggle_cue(row, on, cx))
                                .ok();
                        }
                    }),
                )
        });
        Some(
            div()
                .id("call-sounds")
                .test_support()
                .role(Role::Group)
                .aria_label("Call sounds on this device")
                .mt(spacing(1.))
                .pt(spacing(2.))
                .border_t_1()
                .border_color(sem.role.hairline)
                .flex()
                .flex_col()
                .gap(spacing(1.5))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .child(text(Variant::Body1, "Call sounds").text_color(sem.role.text))
                        .child(
                            text(
                                Variant::Caption,
                                "These apply to this device and save immediately.",
                            )
                            .text_color(sem.role.text_secondary),
                        ),
                )
                .child(volume)
                .child(div().flex().flex_col().children(rows))
                .into_any_element(),
        )
    }

    fn toggle_cue(&mut self, row: CueRow, on: bool, cx: &mut Context<Self>) {
        let Some(sounds) = &mut self.call_sounds else {
            return;
        };
        let changed = if on {
            sounds.model.off.remove(&row)
        } else {
            sounds.model.off.insert(row)
        };
        if changed {
            cx.emit(SettingsEvent::SetCueSound { row, on });
            cx.notify();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::rust_2024::test;

    #[test]
    fn every_cue_has_a_row_and_keys_round_trip() {
        for row in CueRow::ALL {
            assert_eq!(CueRow::from_key(row.key()), Some(row));
            assert_eq!(CueRow::of(row.preview()), row);
        }
        assert_eq!(CueRow::from_key("nope"), None);
    }

    #[test]
    fn undeafen_camera_and_errors_have_their_own_rows() {
        assert_eq!(CueRow::of(SoundCue::Undeafened), CueRow::Undeafened);
        assert_eq!(CueRow::of(SoundCue::CameraOn), CueRow::Camera);
        assert_eq!(CueRow::of(SoundCue::CameraOff), CueRow::Camera);
        assert_eq!(CueRow::of(SoundCue::Error), CueRow::Errors);
    }

    #[test]
    fn a_row_off_silences_its_cues_but_never_stopping_the_ring() {
        let mut model = CallSoundsModel::default();
        assert!(model.plays(SoundCue::MicMuted));
        model.off.insert(CueRow::MicMuted);
        assert!(!model.plays(SoundCue::MicMuted));
        assert!(model.plays(SoundCue::MicUnmuted));
        model.off.insert(CueRow::Calls);
        assert!(!model.plays(SoundCue::IncomingRingStart));
        assert!(!model.plays(SoundCue::CallEnded));
        assert!(model.plays(SoundCue::IncomingRingStop));
    }
}
