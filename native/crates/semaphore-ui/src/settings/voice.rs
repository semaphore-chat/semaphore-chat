//! The voice and video tab, after `Settings/AudioVideoSettingsPanel.tsx`: input mode and the
//! push-to-talk key, processing, mic quality, devices, the mic test, the camera test with its
//! preview, and camera and screen share. No "Voice isolation". Each change goes out at once as the
//! whole new state.

use super::camera_test::{self, CameraTestEvent, CameraTestState};
use super::key_capture::{Capture, ptt_key_from, ptt_key_label};
use super::shell::{caption, section, segmented, switch_row, tab_page};
use super::{
    DeviceLists, DeviceOption, EncoderOption, InputMode, MicQuality, Openh264Status, ShareQuality,
    VoiceLimits, VoiceSettingsEvent, VoiceVideoSettings, VoiceVideoState,
};
use crate::kit::{
    Button, ButtonSize, Radio, SelectField, Skeleton, Slider, Spinner, Switch, Variant,
};
use crate::kit::{select_state, spacing, text};
use crate::panel::common::{design_icon, error_block, icon_button};
use crate::theme::SemTheme;
use crate::voice::{Fit, VideoFrames};
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::IndexPath;
use gpui_kit::component::select::SelectEvent;
use gpui_kit::component::slider::{SliderEvent, SliderState, SliderValue};
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::entrance;
use semaphore_core::model::{
    CAMERA_TEST_TRACK_SID, LOCAL_REPLAY_LENGTHS, LoadState, ShareResolution,
    local_replay_disk_line, local_replay_limit_line,
};
use semaphore_core::wording::{RECORD_VOICES, RECORD_VOICES_NOTE};
use semaphore_design::LoungeIcon;
use semaphore_design::lounge::{RADIUS_FULL, RADIUS_MD, RADIUS_SM};
use std::sync::Arc;

/// What a share at a quality records, in bits a second; `None` when its size isn't known.
pub type ReplayRate = fn(&ShareQuality) -> Option<u64>;

/// The OpenH264 switch's label.
const OPENH264_LABEL: &str = "Use Cisco's H.264 encoder (OpenH264)";

/// The Video encoder setting's automatic row, and the line under the field.
const ENCODER_AUTOMATIC_LABEL: &str = "Automatic (recommended)";
const ENCODER_HELPER: &str =
    "Which part of your computer encodes your screen share. Automatic picks the best one.";

/// A device select's row: what it says, and the device it picks (`None` = the system default).
pub(crate) type DeviceRow = (SharedString, Option<String>);

/// `MIC_QUALITY_OPTIONS[q].label`.
pub fn mic_quality_label(quality: MicQuality) -> &'static str {
    match quality {
        MicQuality::Standard => "Standard (48 kbps)",
        MicQuality::High => "High (96 kbps)",
        MicQuality::Music => "Music (128 kbps)",
    }
}

fn mic_quality_description(quality: MicQuality) -> &'static str {
    match quality {
        MicQuality::Standard => "Clear speech with the least bandwidth.",
        MicQuality::High => "Transparent voice. Recommended.",
        MicQuality::Music => "For instruments and music: highest bitrate, never gates silence.",
    }
}

/// The screen share sizes offered, largest first.
pub const SHARE_SIZES: [ShareResolution; 6] = [
    ShareResolution::Native,
    ShareResolution::P2160,
    ShareResolution::P1440,
    ShareResolution::P1080,
    ShareResolution::P720,
    ShareResolution::P480,
];

/// The frame rates offered.
pub const SHARE_FPS: [u32; 3] = [15, 30, 60];

/// The same words as the app's `ShareSize::label`.
pub fn share_size_label(size: ShareResolution) -> &'static str {
    match size {
        ShareResolution::Native => "Native",
        ShareResolution::P2160 => "4K",
        ShareResolution::P1440 => "1440p",
        ShareResolution::P1080 => "1080p",
        ShareResolution::P720 => "720p",
        ShareResolution::P480 => "480p",
    }
}

fn share_size_key(size: ShareResolution) -> &'static str {
    match size {
        ShareResolution::Native => "native",
        ShareResolution::P2160 => "2160",
        ShareResolution::P1440 => "1440",
        ShareResolution::P1080 => "1080",
        ShareResolution::P720 => "720",
        ShareResolution::P480 => "480",
    }
}

/// A device select's rows: the system default, a selected device that's gone (as the web's
/// "Previously selected device (disconnected)"), then each device, with a repeated name told
/// apart. With no devices at all there is one row, `empty`.
pub(crate) fn device_rows(
    devices: &[DeviceOption],
    selected: Option<&str>,
    empty: &'static str,
) -> Vec<DeviceRow> {
    if devices.is_empty() {
        return vec![(empty.into(), None)];
    }
    let mut rows: Vec<DeviceRow> = vec![("System default".into(), None)];
    if let Some(id) = selected
        && !devices.iter().any(|device| device.id == id)
    {
        rows.push((
            "Previously selected device (disconnected)".into(),
            Some(id.to_owned()),
        ));
    }
    for device in devices {
        let base = if device.is_default {
            format!("{} (default)", device.name)
        } else {
            device.name.clone()
        };
        let mut label = base.clone();
        let mut n = 2;
        while rows.iter().any(|(existing, _)| existing.as_ref() == label) {
            label = format!("{base} ({n})");
            n += 1;
        }
        rows.push((label.into(), Some(device.id.clone())));
    }
    rows
}

/// The web's gate: the level is above the threshold.
pub(crate) fn transmitting(level: f32, threshold: u8) -> bool {
    // Rounded as the web's 0..100 level is, so 0.3 at a threshold of 30 stays gated.
    (level * 100.).round() > f32::from(threshold)
}

/// The push-to-talk key a fresh push-to-talk mode gets: the web's default (`Backquote`), by GPUI's
/// name for that key.
pub const DEFAULT_PTT_KEY: &str = "`";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ModeKind {
    VoiceActivity,
    PushToTalk,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DeviceKind {
    Input,
    Output,
    Camera,
}

impl VoiceVideoSettings {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let state = VoiceVideoState::default();
        let quality = select_state(
            MicQuality::ALL
                .iter()
                .map(|quality| SharedString::from(mic_quality_label(*quality)))
                .collect(),
            MicQuality::ALL.iter().position(|q| *q == state.mic_quality),
            window,
            cx,
        );
        let input = select_state(vec!["System default".into()], Some(0), window, cx);
        let output = select_state(vec!["System default".into()], Some(0), window, cx);
        let camera = select_state(vec!["System default".into()], Some(0), window, cx);
        let encoder = select_state(vec![ENCODER_AUTOMATIC_LABEL.into()], Some(0), window, cx);
        let threshold = cx.new(|_| {
            SliderState::new()
                .min(0.)
                .max(100.)
                .step(1.)
                .default_value(0.)
        });
        let soundboard = cx.new(|_| {
            SliderState::new()
                .min(0.)
                .max(100.)
                .step(1.)
                .default_value(100.)
        });
        let capture_focus = cx.focus_handle();
        let subscriptions = vec![
            cx.subscribe_in(&quality, window, |this, _, event, _, cx| {
                let SelectEvent::Confirm(Some(label)) = event else {
                    return;
                };
                if let Some(quality) = MicQuality::ALL
                    .into_iter()
                    .find(|quality| mic_quality_label(*quality) == label.as_ref())
                {
                    this.change(cx, |state| state.mic_quality = quality);
                }
            }),
            cx.subscribe_in(&input, window, |this, _, event, _, cx| {
                this.on_device(DeviceKind::Input, event, cx)
            }),
            cx.subscribe_in(&output, window, |this, _, event, _, cx| {
                this.on_device(DeviceKind::Output, event, cx)
            }),
            cx.subscribe_in(&camera, window, |this, _, event, _, cx| {
                this.on_device(DeviceKind::Camera, event, cx)
            }),
            cx.subscribe_in(&encoder, window, |this, _, event, _, cx| {
                this.on_encoder(event, cx)
            }),
            cx.subscribe_in(&threshold, window, |this, _, event, _, cx| {
                let (SliderEvent::Change(value) | SliderEvent::Release(value)) = event;
                let SliderValue::Single(value) = value else {
                    return;
                };
                let value = value.round().clamp(0., 100.) as u8;
                if let InputMode::VoiceActivity { threshold } = this.state.input_mode
                    && threshold != value
                {
                    this.last_threshold = value;
                    this.change(cx, |state| {
                        state.input_mode = InputMode::VoiceActivity { threshold: value }
                    });
                }
            }),
            cx.subscribe_in(&soundboard, window, |this, _, event, _, cx| {
                let (SliderEvent::Change(value) | SliderEvent::Release(value)) = event;
                let SliderValue::Single(value) = value else {
                    return;
                };
                let value = value.round().clamp(0., 100.) as u8;
                if this.state.soundboard_volume != value {
                    this.change(cx, |state| state.soundboard_volume = value);
                }
            }),
            cx.on_blur(&capture_focus, window, |this, _, cx| {
                if this.capturing {
                    this.capturing = false;
                    cx.notify();
                }
            }),
        ];
        let mut this = Self {
            state,
            openh264: Openh264Status::default(),
            limits: VoiceLimits::default(),
            devices: DeviceLists::default(),
            mic_level: None,
            camera_test: CameraTestState::default(),
            camera_published: false,
            frames: None,
            last_threshold: 0,
            capturing: false,
            capture_focus,
            quality,
            input,
            output,
            camera,
            encoder,
            encoder_options: Vec::new(),
            input_rows: Vec::new(),
            output_rows: Vec::new(),
            camera_rows: Vec::new(),
            threshold,
            soundboard,
            replay_rate: None,
            replay_limit: None,
            _subscriptions: subscriptions,
        };
        this.sync(window, cx);
        this
    }

    /// The app's local settings for voice.
    pub fn set_state(
        &mut self,
        state: VoiceVideoState,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let InputMode::VoiceActivity { threshold } = state.input_mode {
            self.last_threshold = threshold;
        }
        self.state = state;
        self.sync(window, cx);
        self.sync_encoder(window, cx);
        cx.notify();
    }

    /// The media engine's devices; `state: Loading` while they're listed.
    pub fn set_devices(
        &mut self,
        devices: DeviceLists,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.devices = devices;
        self.sync(window, cx);
        cx.notify();
    }

    /// Replays are recorded on this computer: their length is offered, with its cost by `rate`.
    /// `None`: nothing is said of them.
    pub fn set_local_replay(&mut self, rate: Option<ReplayRate>, cx: &mut Context<Self>) {
        self.replay_rate = rate;
        cx.notify();
    }

    /// The largest file this server takes, for the Replay length lines; `None` while not known.
    pub fn set_replay_limit(&mut self, bytes: Option<u64>, cx: &mut Context<Self>) {
        if self.replay_limit != bytes {
            self.replay_limit = bytes;
            cx.notify();
        }
    }

    /// Where Cisco's OpenH264 stands: the line under its switch.
    pub fn set_openh264_status(&mut self, status: Openh264Status, cx: &mut Context<Self>) {
        if self.openh264 != status {
            self.openh264 = status;
            cx.notify();
        }
    }

    /// The encoders this machine has, for the Video encoder field. Listed when the settings page
    /// opens, off the UI thread; nothing is activated.
    pub fn set_encoder_options(
        &mut self,
        options: Vec<EncoderOption>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.encoder_options = options;
        self.sync_encoder(window, cx);
        cx.notify();
    }

    /// What this build can't do: said in place of it.
    pub fn set_limits(&mut self, limits: VoiceLimits, cx: &mut Context<Self>) {
        self.limits = limits;
        cx.notify();
    }

    /// The mic's level, 0..1, while a test runs; `None` when no test runs.
    pub fn set_mic_level(&mut self, level: Option<f32>, cx: &mut Context<Self>) {
        self.mic_level = level.map(|level| level.clamp(0., 1.));
        cx.notify();
    }

    /// The window's frames, so the camera test's preview draws on the same surfaces a call's own
    /// camera tile does.
    pub fn set_frames(&mut self, frames: Arc<VideoFrames>, cx: &mut Context<Self>) {
        self.frames = Some(frames);
        cx.notify();
    }

    /// Whether the call is sending the camera. It can't be tested then: the test says so and its
    /// button is off.
    pub fn set_camera_published(&mut self, published: bool, cx: &mut Context<Self>) {
        if self.camera_published != published {
            self.camera_published = published;
            cx.notify();
        }
    }

    /// What the camera test did: it started, a frame reached the preview, it failed, or it stopped.
    pub fn camera_test_event(&mut self, event: CameraTestEvent, cx: &mut Context<Self>) {
        let next = camera_test::next(&self.camera_test, &event);
        if next != self.camera_test {
            self.camera_test = next;
            cx.notify();
        } else if matches!(event, CameraTestEvent::Frame) {
            // A new picture in the same state: draw it again.
            cx.notify();
        }
    }

    /// What the camera test is doing now, for the owner and the rigs.
    pub fn camera_test_state(&self) -> &CameraTestState {
        &self.camera_test
    }

    pub fn state(&self) -> &VoiceVideoState {
        &self.state
    }

    /// "Press a key…" is showing.
    pub fn is_capturing(&self) -> bool {
        self.capturing
    }

    /// Puts the selects and the slider where the state says.
    fn sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let quality = MicQuality::ALL
            .iter()
            .position(|quality| *quality == self.state.mic_quality);
        self.quality.update(cx, |select, cx| {
            select.set_selected_index(quality.map(|row| IndexPath::default().row(row)), window, cx)
        });
        self.input_rows = device_rows(
            &self.devices.inputs,
            self.state.input_device.as_deref(),
            "No devices found",
        );
        self.output_rows = device_rows(
            &self.devices.outputs,
            self.state.output_device.as_deref(),
            "No devices found",
        );
        self.camera_rows = device_rows(
            &self.devices.cameras,
            self.state.camera.as_deref(),
            "No cameras found",
        );
        for (select, rows, chosen) in [
            (&self.input, &self.input_rows, &self.state.input_device),
            (&self.output, &self.output_rows, &self.state.output_device),
            (&self.camera, &self.camera_rows, &self.state.camera),
        ] {
            let labels: Vec<SharedString> = rows.iter().map(|(label, _)| label.clone()).collect();
            let index = rows.iter().position(|(_, id)| id == chosen).unwrap_or(0);
            select.update(cx, |select, cx| {
                select.set_items(labels, window, cx);
                select.set_selected_index(Some(IndexPath::default().row(index)), window, cx);
            });
        }
        let soundboard = f32::from(self.state.soundboard_volume);
        self.soundboard.update(cx, |slider, cx| {
            if slider.value() != SliderValue::Single(soundboard) {
                slider.set_value(soundboard, window, cx);
            }
        });
        let threshold = f32::from(self.last_threshold);
        self.threshold.update(cx, |slider, cx| {
            if slider.value() != SliderValue::Single(threshold) {
                slider.set_value(threshold, window, cx);
            }
        });
    }

    fn change(&mut self, cx: &mut Context<Self>, edit: impl FnOnce(&mut VoiceVideoState)) {
        let mut next = self.state.clone();
        edit(&mut next);
        if next != self.state {
            self.state = next.clone();
            cx.emit(VoiceSettingsEvent::Changed(next));
        }
        cx.notify();
    }

    fn on_device(
        &mut self,
        kind: DeviceKind,
        event: &SelectEvent<Vec<SharedString>>,
        cx: &mut Context<Self>,
    ) {
        let SelectEvent::Confirm(Some(label)) = event else {
            return;
        };
        let rows = match kind {
            DeviceKind::Input => &self.input_rows,
            DeviceKind::Output => &self.output_rows,
            DeviceKind::Camera => &self.camera_rows,
        };
        let Some((_, id)) = rows.iter().find(|(row, _)| row == label).cloned() else {
            return;
        };
        self.change(cx, |state| match kind {
            DeviceKind::Input => state.input_device = id,
            DeviceKind::Output => state.output_device = id,
            DeviceKind::Camera => state.camera = id,
        });
    }

    fn set_mode(&mut self, mode: ModeKind, cx: &mut Context<Self>) {
        let threshold = self.last_threshold;
        if mode == ModeKind::VoiceActivity {
            self.capturing = false;
        }
        self.change(cx, |state| {
            state.input_mode = match mode {
                ModeKind::VoiceActivity => InputMode::VoiceActivity { threshold },
                ModeKind::PushToTalk => InputMode::PushToTalk,
            };
            // As the web: push to talk starts out on the key left of 1 (its `Backquote`), so the
            // mode works before a key is chosen.
            if mode == ModeKind::PushToTalk && state.ptt_key.is_none() {
                state.ptt_key = Some(DEFAULT_PTT_KEY.into());
            }
        });
    }

    fn start_capture(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.capturing = true;
        window.focus(&self.capture_focus, cx);
        cx.notify();
    }

    fn cancel_capture(&mut self, cx: &mut Context<Self>) {
        self.capturing = false;
        cx.notify();
    }

    /// While capturing, every key stops here, so the app's own key handlers don't see it.
    fn on_capture_key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        if !self.capturing {
            return;
        }
        cx.stop_propagation();
        match ptt_key_from(&event.keystroke) {
            Capture::Key(key) => {
                self.capturing = false;
                self.change(cx, |state| state.ptt_key = Some(key));
            }
            Capture::Cancel => self.cancel_capture(cx),
            Capture::Ignore => {}
        }
    }

    fn testing(&self) -> bool {
        self.mic_level.is_some()
    }

    /// Rebuilds the Video encoder field: Automatic first, then each encoder, with the saved choice
    /// selected when it is still there (a stored id for a GPU that is gone reads as Automatic).
    fn sync_encoder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut labels = vec![SharedString::from(ENCODER_AUTOMATIC_LABEL)];
        labels.extend(
            self.encoder_options
                .iter()
                .map(|option| SharedString::from(option.label.clone())),
        );
        let selected = self
            .state
            .video_encoder
            .as_deref()
            .and_then(|id| {
                self.encoder_options
                    .iter()
                    .position(|option| option.id == id)
            })
            .map_or(0, |index| index + 1);
        self.encoder = select_state(labels, Some(selected), window, cx);
        self._subscriptions.push(cx.subscribe_in(
            &self.encoder,
            window,
            |this, _, event, _, cx| this.on_encoder(event, cx),
        ));
    }

    fn on_encoder(&mut self, event: &SelectEvent<Vec<SharedString>>, cx: &mut Context<Self>) {
        let SelectEvent::Confirm(Some(label)) = event else {
            return;
        };
        let chosen = if label.as_ref() == ENCODER_AUTOMATIC_LABEL {
            Some(None)
        } else {
            self.encoder_options
                .iter()
                .find(|option| option.label == label.as_ref())
                .map(|option| Some(option.id.clone()))
        };
        if let Some(choice) = chosen {
            self.change(cx, |state| state.video_encoder = choice);
        }
    }
}

impl Render for VoiceVideoSettings {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let sem = cx.sem().clone();
        let refresh = icon_button(
            "voice-refresh-devices",
            LoungeIcon::RefreshCw,
            "Refresh devices",
            false,
            sem.role.text_secondary,
            cx,
        )
        .on_click(cx.listener(|_, _, _, cx| cx.emit(VoiceSettingsEvent::RefreshDevices)))
        .into_any_element();
        let body = div()
            .flex()
            .flex_col()
            .gap(spacing(3.))
            .child(self.input_mode(cx))
            .children(
                matches!(self.state.input_mode, InputMode::PushToTalk).then(|| self.ptt_key(cx)),
            )
            // The mic test sits under the input mode, beside the threshold it sets.
            .child(self.mic_test(cx))
            .child(self.processing(cx))
            .child(self.quality_section(cx))
            .child(self.devices_section(cx))
            .child(self.soundboard_section(cx))
            .child(self.share(cx))
            .children(self.replay_rate.map(|rate| self.replay_length(rate, cx)));
        tab_page(
            "voice-settings",
            "Voice & video",
            Some(
                "Choose your devices, check your microphone and camera, and set how your voice is sent."
                    .into(),
            ),
            vec![refresh],
            body,
            cx,
        )
    }
}

impl VoiceVideoSettings {
    fn input_mode(&self, cx: &mut Context<Self>) -> Div {
        let view = cx.weak_entity();
        let (kind, hint) = match self.state.input_mode {
            InputMode::VoiceActivity { .. } => (
                ModeKind::VoiceActivity,
                "Your microphone is always active when unmuted",
            ),
            InputMode::PushToTalk => (ModeKind::PushToTalk, "Hold a key to transmit audio"),
        };
        section("Input Mode", cx)
            .child(segmented(
                "voice-mode",
                &[
                    (ModeKind::VoiceActivity, "Voice Activity"),
                    (ModeKind::PushToTalk, "Push to Talk"),
                ],
                kind,
                move |mode, _, cx| {
                    view.update(cx, |this, cx| this.set_mode(mode, cx)).ok();
                },
            ))
            .child(caption(hint, cx))
    }

    fn ptt_key(&self, cx: &mut Context<Self>) -> Div {
        let sem = cx.sem().clone();
        let capturing = self.capturing;
        let shown: SharedString = if capturing {
            "Press a key…".into()
        } else {
            match &self.state.ptt_key {
                Some(key) => ptt_key_label(key).into(),
                None => "Not set".into(),
            }
        };
        let (ground, ink) = if capturing {
            (sem.role.accent, sem.role.on_accent)
        } else {
            (sem.role.ground, sem.role.text)
        };
        let key_box = div()
            .id("voice-ptt-key")
            .test_support()
            .track_focus(&self.capture_focus)
            .on_key_down(cx.listener(Self::on_capture_key))
            .role(Role::Status)
            .aria_label(SharedString::from(format!("Push to talk key: {shown}")))
            .min_w(px(140.))
            .h(px(36.))
            .px(spacing(2.))
            .flex()
            .items_center()
            .justify_center()
            .gap(spacing(1.))
            .rounded(px(RADIUS_SM))
            .border_1()
            .border_color(sem.role.hairline)
            .bg(ground)
            .text_color(ink)
            .child(design_icon(LoungeIcon::Keyboard, 20., ink))
            .child(text(Variant::Body2, shown).font_weight(FontWeight(500.)));
        let change = Button::new(
            "voice-ptt-change",
            if capturing { "Cancel" } else { "Change Key" },
        )
        .soft()
        .size(ButtonSize::Sm)
        .on_click(cx.listener(move |this, _, window, cx| {
            if capturing {
                this.cancel_capture(cx);
            } else {
                this.start_capture(window, cx);
            }
        }));
        section("Push to Talk Key", cx)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(spacing(2.))
                    .child(key_box)
                    .child(change),
            )
            .child(caption(
                if capturing {
                    "Press the key to use. Escape keeps the current one."
                } else {
                    "This key will activate your microphone while held"
                },
                cx,
            ))
    }

    fn processing(&self, cx: &mut Context<Self>) -> Div {
        let view = cx.weak_entity();
        let processing = self.state.processing;
        let toggle = |id: &'static str,
                      label: &'static str,
                      hint: &'static str,
                      checked: bool,
                      set: fn(&mut VoiceVideoState, bool),
                      cx: &App| {
            let view = view.clone();
            switch_row(
                Switch::new(id, label, checked)
                    .label_hidden()
                    .on_change(move |on, _, cx| {
                        view.update(cx, |this, cx| this.change(cx, |state| set(state, on)))
                            .ok();
                    }),
                label,
                Some(hint.into()),
                cx,
            )
        };
        section("Audio Processing", cx)
            .child(toggle(
                "voice-echo-cancellation",
                "Echo Cancellation",
                "Reduces echo from your speakers",
                processing.echo_cancellation,
                |state, on| state.processing.echo_cancellation = on,
                cx,
            ))
            .child(toggle(
                "voice-noise-suppression",
                "Noise Suppression",
                "Filters out steady background noise",
                processing.noise_suppression,
                |state, on| state.processing.noise_suppression = on,
                cx,
            ))
            .child(toggle(
                "voice-auto-gain",
                "Auto Gain Control",
                "Automatically adjusts microphone volume",
                processing.auto_gain,
                |state, on| state.processing.auto_gain = on,
                cx,
            ))
    }

    fn quality_section(&self, cx: &mut Context<Self>) -> Div {
        section("Microphone Quality", cx)
            .child(SelectField::new(
                "voice-mic-quality",
                &self.quality,
                "Microphone quality",
            ))
            .child(caption(
                format!(
                    "{} Applies the next time you join voice.",
                    mic_quality_description(self.state.mic_quality)
                ),
                cx,
            ))
    }

    fn device_select(
        &self,
        id: &'static str,
        select: &Entity<gpui_kit::component::select::SelectState<Vec<SharedString>>>,
        label: &'static str,
        empty: bool,
    ) -> AnyElement {
        match &self.devices.state {
            LoadState::Loading => div()
                .id(SharedString::from(format!("{id}-loading")))
                .test_support()
                .role(Role::ProgressIndicator)
                .aria_label(SharedString::from(format!("Loading {label}")))
                .child(Skeleton::block(
                    SharedString::from(format!("{id}-skeleton")),
                    relative(1.),
                    56.,
                ))
                .into_any_element(),
            _ => SelectField::new(id, select, label)
                .disabled(empty)
                .into_any_element(),
        }
    }

    fn soundboard_section(&self, cx: &mut Context<Self>) -> Div {
        let view = cx.weak_entity();
        let entrance = switch_row(
            Switch::new(
                "voice-entrance-sounds",
                entrance::SWITCH,
                self.state.entrance_sounds,
            )
            .label_hidden()
            .on_change(move |on, _, cx| {
                view.update(cx, |this, cx| {
                    this.change(cx, |state| state.entrance_sounds = on)
                })
                .ok();
            }),
            entrance::SWITCH,
            Some(entrance::SWITCH_HELP.into()),
            cx,
        );
        section("Soundboard", cx)
            .child(
                Slider::new(&self.soundboard, "Soundboard volume").format_value(|value| {
                    if value <= 0. {
                        "Off".into()
                    } else {
                        format!("{}%", value.round()).into()
                    }
                }),
            )
            .child(entrance)
    }

    fn devices_section(&self, cx: &mut Context<Self>) -> Div {
        let view_failed = matches!(self.devices.state, LoadState::Failed { .. });
        if view_failed {
            return div().child(error_block(
                "voice-devices-retry",
                "Couldn't list your devices",
                "Check that your microphone and speakers are connected, then try again.",
                cx.listener(|_, _, _, cx| cx.emit(VoiceSettingsEvent::RefreshDevices)),
                cx,
            ));
        }
        let ready = matches!(self.devices.state, LoadState::Ready);
        let test_sound = Button::new("voice-test-sound", "Play test sound")
            .soft()
            .size(ButtonSize::Sm)
            .start_icon(LoungeIcon::Play)
            .disabled(ready && self.devices.outputs.is_empty())
            .on_click(cx.listener(|_, _, _, cx| cx.emit(VoiceSettingsEvent::PlayTestSound)));
        div()
            .flex()
            .flex_col()
            .gap(spacing(3.))
            .child(section("Microphone", cx).child(self.device_select(
                "voice-input-device",
                &self.input,
                "Microphone",
                self.devices.inputs.is_empty(),
            )))
            .child(
                section("Speakers", cx)
                    .child(self.device_select(
                        "voice-output-device",
                        &self.output,
                        "Speakers",
                        self.devices.outputs.is_empty(),
                    ))
                    .child(div().flex().child(test_sound)),
            )
            .child(
                section("Camera", cx)
                    .child(self.device_select(
                        "voice-camera-device",
                        &self.camera,
                        "Camera",
                        self.devices.cameras.is_empty(),
                    ))
                    .child(self.camera_test_section(cx)),
            )
    }

    /// The web's "Test Camera" paper: the button, then the preview surface under it, drawn from
    /// the same frames a call's own camera tile takes. Nothing is published; the owner opens the
    /// selected camera and feeds `camera_test_event`.
    fn camera_test_section(&self, cx: &mut Context<Self>) -> Div {
        let sem = cx.sem().clone();
        let loading = matches!(self.devices.state, LoadState::Loading);
        let no_camera =
            matches!(self.devices.state, LoadState::Ready) && self.devices.cameras.is_empty();
        let active = self.camera_test.is_active();
        let blocked = self.camera_published;
        let button = Button::new(
            "voice-camera-test",
            if active { "Stop" } else { "Test camera" },
        )
        .soft()
        .size(ButtonSize::Sm)
        .start_icon(if active {
            LoungeIcon::VideoOff
        } else {
            LoungeIcon::Video
        })
        .disabled(!active && (loading || no_camera || blocked))
        .on_click(cx.listener(move |_, _, _, cx| {
            cx.emit(if active {
                VoiceSettingsEvent::StopCameraTest
            } else {
                VoiceSettingsEvent::StartCameraTest
            })
        }));
        let surface = if blocked {
            self.camera_test_note(
                "voice-camera-test-blocked",
                LoungeIcon::VideoOff,
                "The call is using your camera.",
                Some("Turn your camera off in the call to test it here."),
                cx,
            )
        } else if loading {
            div()
                .id("voice-camera-test-loading")
                .test_support()
                .role(Role::ProgressIndicator)
                .aria_label("Loading cameras")
                .absolute()
                .inset_0()
                .child(Skeleton::block(
                    "voice-camera-test-skeleton",
                    relative(1.),
                    200.,
                ))
                .into_any_element()
        } else if no_camera {
            self.camera_test_note(
                "voice-camera-test-no-camera",
                LoungeIcon::VideoOff,
                "No camera found.",
                Some("Connect a camera, then refresh the list."),
                cx,
            )
        } else {
            match &self.camera_test {
                CameraTestState::Idle => self.camera_test_note(
                    "voice-camera-test-idle",
                    LoungeIcon::Video,
                    "Click \"Test camera\" to preview your camera",
                    None,
                    cx,
                ),
                CameraTestState::Starting => div()
                    .id("voice-camera-test-starting")
                    .test_support()
                    .role(Role::ProgressIndicator)
                    .aria_label("Opening the camera")
                    .absolute()
                    .inset_0()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(spacing(1.))
                    .child(Spinner::new("voice-camera-test-spinner").size(crate::kit::IconSize::Xl))
                    .child(caption("Opening the camera…", cx))
                    .into_any_element(),
                CameraTestState::Running => self.camera_preview(cx),
                CameraTestState::Failed { reason } => error_block(
                    "voice-camera-test-failed",
                    "Couldn't start the camera",
                    reason.clone(),
                    cx.listener(|_, _, _, cx| cx.emit(VoiceSettingsEvent::StartCameraTest)),
                    cx,
                ),
            }
        };
        section("Test Camera", cx)
            .child(div().flex().child(button))
            .child(
                div()
                    .id("voice-camera-test-surface")
                    .test_support()
                    .relative()
                    .h(px(200.))
                    .w_full()
                    .overflow_hidden()
                    .rounded(px(RADIUS_MD))
                    .bg(sem
                        .role
                        .text
                        .opacity(semaphore_design::lounge::STATE_PRESSED))
                    .child(surface),
            )
    }

    /// A note in place of the picture: what to do, or why there can't be one.
    fn camera_test_note(
        &self,
        id: &'static str,
        icon: LoungeIcon,
        title: impl Into<SharedString>,
        hint: Option<&'static str>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let sem = cx.sem().clone();
        let title = title.into();
        div()
            .id(id)
            .test_support()
            .role(Role::Note)
            .aria_label(title.clone())
            .absolute()
            .inset_0()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(spacing(1.))
            .px(spacing(2.))
            .child(design_icon(icon, 40., sem.role.text_secondary))
            .child(
                text(Variant::Body2, title)
                    .text_color(sem.role.text_secondary)
                    .text_center(),
            )
            .children(hint.map(|hint| caption(hint, cx)))
            .into_any_element()
    }

    /// The camera's picture, through the window's `VideoFrames` and under the test's track id, as
    /// a call's own camera tile draws under its publication's sid.
    fn camera_preview(&self, cx: &mut Context<Self>) -> AnyElement {
        let background = cx
            .sem()
            .role
            .text
            .opacity(semaphore_design::lounge::STATE_PRESSED);
        let Some(frames) = self.frames.clone() else {
            return self.camera_test_note(
                "voice-camera-test-no-surface",
                LoungeIcon::VideoOff,
                "This window can't show the camera preview.",
                None,
                cx,
            );
        };
        div()
            .id("voice-camera-preview")
            .test_support()
            .absolute()
            .size_full()
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, cx| {
                        frames.paint(
                            CAMERA_TEST_TRACK_SID,
                            bounds,
                            px(0.),
                            Fit::Cover {
                                corners: background,
                            },
                            window,
                            cx,
                        );
                    },
                )
                .absolute()
                .size_full(),
            )
            .into_any_element()
    }

    fn mic_test(&self, cx: &mut Context<Self>) -> Div {
        let sem = cx.sem().clone();
        let testing = self.testing();
        let no_mic =
            matches!(self.devices.state, LoadState::Ready) && self.devices.inputs.is_empty();
        let button = Button::new("voice-mic-test", if testing { "Stop" } else { "Test" })
            .soft()
            .size(ButtonSize::Sm)
            .start_icon(if testing {
                LoungeIcon::MicOff
            } else {
                LoungeIcon::Mic
            })
            .disabled(no_mic && !testing)
            .on_click(cx.listener(move |_, _, _, cx| {
                cx.emit(if testing {
                    VoiceSettingsEvent::StopMicTest
                } else {
                    VoiceSettingsEvent::StartMicTest
                })
            }));
        let threshold = match self.state.input_mode {
            InputMode::VoiceActivity { threshold } => Some(threshold),
            InputMode::PushToTalk => None,
        };
        let sensitivity = threshold.map(|_| {
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(caption("Input Sensitivity", cx))
                .child(Slider::new(&self.threshold, "Input sensitivity").label_hidden())
                .child(
                    div()
                        .flex()
                        .justify_between()
                        .child(caption("High", cx))
                        .child(caption("Medium", cx))
                        .child(caption("Low", cx)),
                )
                .child(caption(
                    "Drag the slider to set the threshold: audio above it is transmitted.",
                    cx,
                ))
        });
        let meter = self.mic_level.map(|level| {
            let (status, status_color, fill) = match threshold {
                Some(threshold) if transmitting(level, threshold) => (
                    "Transmitting".to_owned(),
                    sem.role.positive,
                    sem.role.positive,
                ),
                Some(_) => (
                    "Gated".to_owned(),
                    sem.role.text_secondary,
                    sem.role.text_dim,
                ),
                None => {
                    let percent = (level * 100.).round();
                    let fill = if percent > 80. {
                        sem.role.danger
                    } else if percent > 50. {
                        sem.role.warning
                    } else {
                        sem.role.positive
                    };
                    (format!("{percent}%"), sem.role.text_secondary, fill)
                }
            };
            div()
                .id("voice-mic-meter")
                .test_support()
                .role(Role::ProgressIndicator)
                .aria_label(SharedString::from(format!("Microphone level: {status}")))
                .flex()
                .flex_col()
                .gap(spacing(1.))
                .child(
                    div()
                        .flex()
                        .justify_between()
                        .child(caption("Microphone Level", cx))
                        .child(
                            text(Variant::Caption, status)
                                .font_weight(FontWeight(500.))
                                .text_color(status_color),
                        ),
                )
                .child(
                    div()
                        .relative()
                        .h(px(8.))
                        .w_full()
                        .rounded(px(RADIUS_FULL))
                        .bg(sem
                            .role
                            .text
                            .opacity(semaphore_design::lounge::STATE_PRESSED))
                        .child(
                            div()
                                .absolute()
                                .left_0()
                                .top_0()
                                .h_full()
                                .w(relative(level))
                                .rounded(px(RADIUS_FULL))
                                .bg(fill),
                        )
                        .children(threshold.map(|threshold| {
                            div()
                                .absolute()
                                .top(px(-4.))
                                .left(relative(f32::from(threshold) / 100.))
                                .w(px(2.))
                                .h(px(16.))
                                .bg(sem.role.accent)
                        })),
                )
        });
        if let Some(note) = self.limits.mic_test.clone() {
            return section("Test Microphone", cx)
                .child(
                    div()
                        .id("voice-mic-test-limit")
                        .test_support()
                        .role(Role::Note)
                        .aria_label(note.clone())
                        .child(caption(note, cx)),
                )
                .children(sensitivity);
        }
        section("Test Microphone", cx)
            .child(div().flex().child(button))
            .children(sensitivity)
            .children(meter)
    }

    fn replay_length(&self, rate: ReplayRate, cx: &mut Context<Self>) -> Div {
        let sem = cx.sem().clone();
        let minutes = self.state.replay_minutes;
        let share = self.state.share;
        let view = cx.weak_entity();
        let lengths = LOCAL_REPLAY_LENGTHS.iter().map(|&length| {
            let view = view.clone();
            Radio::new(
                SharedString::from(format!("replay-length-{length}")),
                format!("{length} min"),
                minutes == length,
            )
            .on_select(move |_, cx| {
                view.update(cx, |this, cx| {
                    this.change(cx, |state| state.replay_minutes = length)
                })
                .ok();
            })
        });
        let quality = format!("{}{}", share_size_label(share.resolution), share.fps);
        let bits = rate(&share);
        let cost = bits.map(|bits| (bits, quality.as_str()));
        let disk = local_replay_disk_line(minutes, cost);
        let limit = local_replay_limit_line(minutes, bits, self.replay_limit);
        let line = |id: &'static str, line: String| {
            text(Variant::Caption, line.clone())
                .id(id)
                .test_support()
                .aria_label(line)
                .text_color(sem.role.text_secondary)
        };
        section("Replay length", cx)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_x(spacing(1.))
                    .children(lengths),
            )
            .child(line("replay-length-cost", disk))
            .children(limit.map(|limit| line("replay-length-limit", limit)))
            .child(self.record_voices(cx))
    }

    fn record_voices(&self, cx: &mut Context<Self>) -> Div {
        let view = cx.weak_entity();
        switch_row(
            Switch::new("replay-voices", RECORD_VOICES, self.state.record_voices)
                .label_hidden()
                .on_change(move |on, _, cx| {
                    view.update(cx, |this, cx| {
                        this.change(cx, |state| state.record_voices = on)
                    })
                    .ok();
                }),
            RECORD_VOICES,
            Some(RECORD_VOICES_NOTE.into()),
            cx,
        )
    }

    fn share(&self, cx: &mut Context<Self>) -> Div {
        let sem = cx.sem().clone();
        let share = self.state.share;
        let view = cx.weak_entity();
        let sizes = SHARE_SIZES.iter().map(|&size| {
            let view = view.clone();
            Radio::new(
                SharedString::from(format!("share-size-{}", share_size_key(size))),
                share_size_label(size),
                share.resolution == size,
            )
            .on_select(move |_, cx| {
                view.update(cx, |this, cx| {
                    this.change(cx, |state| state.share.resolution = size)
                })
                .ok();
            })
        });
        let rates = SHARE_FPS.iter().map(|&fps| {
            let view = view.clone();
            Radio::new(
                SharedString::from(format!("share-fps-{fps}")),
                format!("{fps} fps"),
                share.fps == fps,
            )
            .on_select(move |_, cx| {
                view.update(cx, |this, cx| {
                    this.change(cx, |state| state.share.fps = fps)
                })
                .ok();
            })
        });
        let audio_view = view.clone();
        let openh264_view = view.clone();
        let share_section = section("Screen Share", cx);
        // The encoder is a desktop choice: macOS has VideoToolbox only, so there is nothing to
        // pick.
        #[cfg(not(target_os = "macos"))]
        let share_section = share_section.child(
            SelectField::new("voice-video-encoder", &self.encoder, "Video encoder")
                .helper(ENCODER_HELPER),
        );
        #[cfg(target_os = "macos")]
        let share_section = share_section;
        share_section
            .child(text(Variant::Body2, "Resolution").text_color(sem.role.text_secondary))
            .child(div().flex().flex_wrap().gap_x(spacing(1.)).children(sizes))
            .child(text(Variant::Body2, "Frame rate").text_color(sem.role.text_secondary))
            .child(div().flex().flex_wrap().gap_x(spacing(1.)).children(rates))
            .child(switch_row(
                Switch::new("share-audio", "Share system audio", share.audio)
                    .label_hidden()
                    .on_change(move |on, _, cx| {
                        audio_view
                            .update(cx, |this, cx| {
                                this.change(cx, |state| state.share.audio = on)
                            })
                            .ok();
                    }),
                "Share system audio",
                Some("Everything you hear, except this call".into()),
                cx,
            ))
            .child(switch_row(
                Switch::new("share-openh264", OPENH264_LABEL, self.state.openh264)
                    .label_hidden()
                    .on_change(move |on, _, cx| {
                        openh264_view
                            .update(cx, |this, cx| this.change(cx, |state| state.openh264 = on))
                            .ok();
                    }),
                OPENH264_LABEL,
                Some(
                    "Downloaded once, only on computers with no H.264 encoder of their own, so \
                     replays of your screen shares can be saved without re-encoding"
                        .into(),
                ),
                cx,
            ))
            .child({
                let line = self.openh264.line();
                text(Variant::Caption, line.clone())
                    .id("share-openh264-status")
                    .test_support()
                    .aria_label(line)
                    .text_color(sem.role.text_secondary)
            })
            // Cisco's binary licence (condition 3): this text where the user controls the
            // library, whatever the switch says. About shows it too.
            .child(
                text(Variant::Caption, crate::about::OPENH264_CREDIT)
                    .id("share-openh264-credit")
                    .test_support()
                    .aria_label(crate::about::OPENH264_CREDIT)
                    .text_color(sem.role.text_secondary),
            )
    }
}
