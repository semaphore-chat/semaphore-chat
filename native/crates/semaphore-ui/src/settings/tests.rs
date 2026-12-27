//! The pure parts first (key capture, the theme mapping, device rows, session lines, the link
//! status), then every tab and the shell in a window: the event each control sends.

use super::desktop::link_note;
use super::voice::{device_rows, transmitting};
use super::{appearance, picked_themes};
use super::{camera_test, *};
use crate::dms::rig::{Rig, rig, rig_sized};
use crate::theme::ThemeInput;
use core::prelude::v1::test;
use gpui_kit::component::select::SelectEvent;
use gpui_kit::component::slider::{SliderEvent, SliderValue};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    AppContext as _, Bounds, Context, EventEmitter, Point, Render, Window, WindowBounds,
    WindowOptions, px, size,
};
use gpui_kit::{ElementId, Focusable as _, TestAppContext};
use semaphore_core::model::{
    AccentColor, Appearance, AppearancePatch, AppearanceView, ErrorView, PrivacyView, SessionRow,
    ThemeIntensity, ThemeMode,
};
use semaphore_core::model::{CustomLook, CustomPick, Rgb, ThemePick, ThemeSettings};
use semaphore_design::{Intensity, Mode, Rgba};
use std::cell::RefCell;
use std::rc::Rc;

const MIN: i64 = 60 * 1000;
const DAY: i64 = 24 * 60 * MIN;
/// 2026-11-01T00:00:00Z.
const NOW: i64 = 1_793_491_200_000;

fn failed() -> LoadState {
    LoadState::Failed {
        error: ErrorView {
            code: "NETWORK".into(),
            message: "network unreachable".into(),
            retryable: true,
            retry_after_ms: None,
        },
    }
}

// ---- Key capture. ----

fn key(source: &'static str) -> Capture {
    ptt_key_from(&Keystroke::parse(source).expect("keystroke"))
}

#[test]
fn a_keystroke_records_its_key_without_modifiers() {
    assert_eq!(key("f13"), Capture::Key("f13".into()));
    assert_eq!(key("shift-a"), Capture::Key("a".into()));
    assert_eq!(key("ctrl-alt-f5"), Capture::Key("f5".into()));
    assert_eq!(key("space"), Capture::Key("space".into()));
    assert_eq!(key("`"), Capture::Key("`".into()));
    assert_eq!(
        key("tab"),
        Capture::Key("tab".into()),
        "Tab is a key like any other"
    );
    assert_eq!(key("escape"), Capture::Cancel);
    assert_eq!(key("shift"), Capture::Ignore, "a modifier alone waits");
    assert_eq!(key("control"), Capture::Ignore);
}

#[test]
fn stored_keys_read_as_names() {
    assert_eq!(ptt_key_label("space"), "Space");
    assert_eq!(ptt_key_label("f13"), "F13");
    assert_eq!(
        ptt_key_label("F13"),
        "F13",
        "today's stored F13 still reads"
    );
    assert_eq!(ptt_key_label("`"), "`");
    assert_eq!(ptt_key_label("a"), "A");
    assert_eq!(ptt_key_label("tab"), "Tab");
    assert_eq!(ptt_key_label("pageup"), "Page Up");
}

// ---- Appearance. ----

#[test]
fn every_appearance_maps_to_its_theme() {
    let modes = [
        (ThemeMode::Dark, Mode::Dark),
        (ThemeMode::Light, Mode::Light),
    ];
    let intensities = [
        (ThemeIntensity::Minimal, Intensity::Minimal),
        (ThemeIntensity::Balanced, Intensity::Balanced),
        (ThemeIntensity::Vibrant, Intensity::Vibrant),
    ];
    for (base, _) in base_presets() {
        for (mode, expected_mode) in modes {
            for (intensity, expected_intensity) in intensities {
                let appearance = Appearance {
                    mode,
                    intensity,
                    base,
                    ..Appearance::default()
                };
                let packed = Rgba(
                    u32::from(base.r) << 24
                        | u32::from(base.g) << 16
                        | u32::from(base.b) << 8
                        | 0xff,
                );
                let expected = ThemeInput::new(packed, expected_mode, expected_intensity);
                // The system's mode is ignored unless the appearance follows it.
                assert_eq!(theme_input(&appearance, Mode::Light), expected);
                assert_eq!(theme_input(&appearance, Mode::Dark), expected);
                let following = Appearance {
                    match_system: true,
                    ..appearance
                };
                for system in Mode::ALL {
                    assert_eq!(
                        theme_input(&following, system),
                        ThemeInput {
                            mode: system,
                            ..expected
                        }
                    );
                }
            }
        }
    }
    // The server's defaults are the design default.
    assert_eq!(
        theme_input(&Appearance::default(), Mode::Light),
        ThemeInput::default()
    );
    assert_eq!(accent_name(AccentColor::Slate), "Slate Gray");
}

#[test]
fn the_presets_start_with_the_default_and_hold_every_old_accent() {
    let presets = base_presets();
    assert_eq!(presets.len(), 13);
    assert_eq!(presets[0].0.to_hex(), "#8e75ff");
    for accent in AccentColor::ALL {
        assert!(
            presets.iter().any(|(base, _)| *base == accent.primary()),
            "{accent:?}"
        );
    }
}

// ---- Voice and video, the pure parts. ----

fn device(id: &str, name: &str, is_default: bool) -> DeviceOption {
    DeviceOption {
        id: id.into(),
        name: name.into(),
        is_default,
    }
}

#[test]
fn device_rows_lead_with_the_default_and_keep_a_lost_device() {
    let devices = [
        device("a", "USB Audio", true),
        device("b", "USB Audio", false),
        device("c", "Headset", false),
    ];
    let rows = device_rows(&devices, None, "No devices found");
    let labels: Vec<&str> = rows.iter().map(|(label, _)| label.as_ref()).collect();
    assert_eq!(
        labels,
        [
            "System default",
            "USB Audio (default)",
            "USB Audio",
            "Headset"
        ]
    );
    assert_eq!(rows[0].1, None);
    assert_eq!(rows[2].1.as_deref(), Some("b"));

    let twins = [device("a", "Mic", false), device("b", "Mic", false)];
    let rows = device_rows(&twins, Some("gone"), "No devices found");
    let labels: Vec<&str> = rows.iter().map(|(label, _)| label.as_ref()).collect();
    assert_eq!(
        labels,
        [
            "System default",
            "Previously selected device (disconnected)",
            "Mic",
            "Mic (2)"
        ]
    );
    assert_eq!(rows[1].1.as_deref(), Some("gone"));

    assert_eq!(
        device_rows(&[], Some("gone"), "No devices found"),
        [("No devices found".into(), None)]
    );
}

#[test]
fn the_gate_opens_above_the_threshold() {
    assert!(transmitting(0.5, 30));
    assert!(!transmitting(0.3, 30));
    assert!(transmitting(0.01, 0));
    assert!(!transmitting(1.0, 100));
}

// ---- The camera test's states, the pure part. ----

fn camera_state(name: &str) -> CameraTestState {
    match name {
        "idle" => CameraTestState::Idle,
        "starting" => CameraTestState::Starting,
        "running" => CameraTestState::Running,
        "failed" => CameraTestState::Failed {
            reason: "the camera is in use by another application".into(),
        },
        other => panic!("no state {other}"),
    }
}

fn camera_event(name: &str) -> CameraTestEvent {
    match name {
        "start" => CameraTestEvent::Start,
        "frame" => CameraTestEvent::Frame,
        "stop" => CameraTestEvent::Stop,
        "failed" => CameraTestEvent::Failed {
            reason: "the camera is in use by another application".into(),
        },
        other => panic!("no event {other}"),
    }
}

/// Every state against every event: Test starts, a frame only turns the spinner into a picture,
/// Stop always empties it, and a refusal is shown only for a test that was started.
#[test]
fn the_camera_test_transitions_by_table() {
    let table = [
        ("idle", "start", "starting", "Test camera"),
        ("idle", "frame", "idle", "a stray frame draws nothing"),
        ("idle", "stop", "idle", "Stop with nothing running"),
        (
            "idle",
            "failed",
            "idle",
            "a refusal after a stop isn't shown",
        ),
        (
            "starting",
            "start",
            "starting",
            "pressed again before a frame",
        ),
        ("starting", "frame", "running", "the first frame"),
        ("starting", "stop", "idle", "cancelled while opening"),
        ("starting", "failed", "failed", "the camera wouldn't open"),
        (
            "running",
            "start",
            "starting",
            "a changed camera restarts it",
        ),
        ("running", "frame", "running", "every frame after the first"),
        ("running", "stop", "idle", "Stopped"),
        ("running", "failed", "failed", "the camera was unplugged"),
        ("failed", "start", "starting", "Try again"),
        (
            "failed",
            "frame",
            "failed",
            "a late frame doesn't revive it",
        ),
        ("failed", "stop", "idle", "dismissed"),
        ("failed", "failed", "failed", "a second reason replaces it"),
    ];
    for (from, on, to, why) in table {
        assert_eq!(
            camera_test::next(&camera_state(from), &camera_event(on)),
            camera_state(to),
            "{from} + {on}: {why}"
        );
    }
}

#[test]
fn the_camera_button_says_stop_only_while_a_test_is_in_flight() {
    assert!(!CameraTestState::Idle.is_active());
    assert!(CameraTestState::Starting.is_active());
    assert!(CameraTestState::Running.is_active());
    assert!(
        !CameraTestState::Failed {
            reason: "no camera".into()
        }
        .is_active(),
        "a failed test can be retried"
    );
}

// ---- Sessions, the pure parts. ----

fn row(id: &str) -> SessionRow {
    SessionRow {
        id: id.into(),
        device_name: Some("Firefox on Linux".into()),
        ip_address: Some("203.0.113.9".into()),
        created_at_ms: NOW - 10 * DAY,
        last_used_at_ms: NOW - 5 * MIN,
        expires_at_ms: NOW + 20 * DAY,
        is_current: false,
        busy: false,
    }
}

#[test]
fn session_lines_read_against_the_clock() {
    let utc = crate::messages::TimeFormat::fixed(NOW);
    assert_eq!(
        session_details(&row("a"), &utc, NOW),
        [
            "Last active: 5 minutes ago",
            "IP: 203.0.113.9",
            "Signed in Oct 22, 2026 · Expires Nov 21, 2026"
        ]
    );
    let bare = SessionRow {
        device_name: Some("  ".into()),
        ip_address: None,
        last_used_at_ms: NOW - 3 * DAY,
        ..row("b")
    };
    assert_eq!(session_device_name(&bare), "Unknown device");
    assert_eq!(
        session_details(&bare, &utc, NOW),
        [
            "Last active: 3 days ago",
            "Signed in Oct 22, 2026 · Expires Nov 21, 2026"
        ]
    );
    assert_eq!(session_device_name(&row("c")), "Firefox on Linux");
}

#[test]
fn session_dates_are_written_in_the_users_zone() {
    use crate::messages::TimeFormat;

    // Zone minutes east of UTC, the instant, the local date, and the UTC date.
    let cases = [
        (9 * 60, 1_793_804_340_000, "Nov 4, 2026", "Nov 4, 2026"),
        (9 * 60, 1_793_804_460_000, "Nov 5, 2026", "Nov 4, 2026"),
        (-8 * 60, 1_793_865_540_000, "Nov 4, 2026", "Nov 5, 2026"),
        (-8 * 60, 1_793_865_660_000, "Nov 5, 2026", "Nov 5, 2026"),
        // 2026-12-31 15:30 UTC: New Year's Day in +09:00.
        (9 * 60, 1_798_731_000_000, "Jan 1, 2027", "Dec 31, 2026"),
        // 2026-11-05 18:31 UTC: 00:01 the 6th in +05:30.
        (5 * 60 + 30, 1_793_903_460_000, "Nov 6, 2026", "Nov 5, 2026"),
        // 2026-11-05 18:16 UTC: 00:01 the 6th in +05:45.
        (5 * 60 + 45, 1_793_902_560_000, "Nov 6, 2026", "Nov 5, 2026"),
    ];
    for (minutes, ms, local, utc_date) in cases {
        let zone = jiff::tz::Offset::from_seconds(minutes * 60).expect("a zone");
        let zone_time = TimeFormat {
            zone: Some(zone),
            now: PanelClock::fixed(NOW),
        };
        let signed_in = SessionRow {
            created_at_ms: ms,
            expires_at_ms: ms,
            last_used_at_ms: NOW,
            ip_address: None,
            ..row("zone")
        };
        assert_eq!(
            session_details(&signed_in, &zone_time, NOW).last(),
            Some(&format!("Signed in {local} · Expires {local}")),
            "{minutes} minutes east"
        );
        assert_eq!(
            TimeFormat::fixed(NOW).format_at(ms, "%b %-d, %Y"),
            utc_date,
            "{minutes} minutes east: the UTC date"
        );
    }
}

#[test]
fn each_link_owner_reads_as_the_settings_row_says_it() {
    assert_eq!(LinkHandler::Registered.owner(), "This app");
    assert_eq!(LinkHandler::PackageOwned.owner(), "This app");
    assert_eq!(LinkHandler::AnotherApp.owner(), "Another app");
    assert_eq!(LinkHandler::NotRegistered.owner(), "Not registered");
    assert_eq!(LinkHandler::Unknown.owner(), "Couldn't tell");
    assert_eq!(
        LinkHandler::ManagedElsewhere.owner(),
        "Managed outside the app"
    );
    assert!(
        link_note(LinkHandler::ManagedElsewhere, true)
            .unwrap()
            .contains("can't change")
    );
    // The line under the switch says something only when there is more to say than the owner.
    assert_eq!(link_note(LinkHandler::Registered, true), None);
    assert!(link_note(LinkHandler::PackageOwned, true).is_some());
    assert!(
        link_note(LinkHandler::AnotherApp, true)
            .unwrap()
            .contains("takes them back")
    );
    assert!(link_note(LinkHandler::AnotherApp, false).is_some());
    assert!(link_note(LinkHandler::NotRegistered, true).is_some());
    assert!(link_note(LinkHandler::Unknown, false).is_some());
}

// ---- Voice and video in a window. ----

/// `dms::rig::rig`, but tall enough that the whole voice tab is on screen: a click needs its
/// target visible.
fn tall_rig<V, E>(
    cx: &mut TestAppContext,
    build: impl FnOnce(&mut Window, &mut Context<V>) -> V,
) -> Rig<V, E>
where
    V: Render + EventEmitter<E> + 'static,
    E: Clone + 'static,
{
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::theme::init(cx);
        crate::kit::set_reduced_motion(true, cx);
    });
    let events = Rc::new(RefCell::new(Vec::new()));
    let log = events.clone();
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds {
            origin: Point::default(),
            size: size(px(900.), px(3000.)),
        })),
        ..Default::default()
    };
    let (window, view) = cx.update(|cx| {
        let mut made = None;
        let handle = gpui_kit::open_window(options, cx, |window, cx| {
            let view = cx.new(|cx| build(window, cx));
            cx.subscribe(&view, move |_, event: &E, _| {
                log.borrow_mut().push(event.clone());
            })
            .detach();
            made = Some(view.clone());
            view
        })
        .expect("window");
        (handle.0, made.expect("built"))
    });
    Rig {
        window,
        view,
        events,
    }
}

fn devices() -> DeviceLists {
    DeviceLists {
        state: LoadState::Ready,
        inputs: vec![
            device("mic-a", "Mic A", true),
            device("mic-b", "Mic B", false),
        ],
        outputs: vec![device("out-a", "Speakers", true)],
        cameras: vec![device("cam-a", "Webcam", true)],
    }
}

fn voice(
    cx: &mut TestAppContext,
    state: VoiceVideoState,
) -> Rig<VoiceVideoSettings, VoiceSettingsEvent> {
    tall_rig(cx, move |window, cx| {
        let mut voice = VoiceVideoSettings::new(window, cx);
        voice.set_devices(devices(), window, cx);
        voice.set_state(state, window, cx);
        voice
    })
}

fn last_state(rig: &Rig<VoiceVideoSettings, VoiceSettingsEvent>) -> VoiceVideoState {
    match rig.events().last() {
        Some(VoiceSettingsEvent::Changed(state)) => state.clone(),
        other => panic!("expected Changed, got {other:?}"),
    }
}

#[gpui_kit::test]
fn each_voice_control_sends_the_new_state(cx: &mut TestAppContext) {
    let rig = voice(cx, VoiceVideoState::default());
    rig.click(cx, "voice-echo-cancellation");
    assert!(!last_state(&rig).processing.echo_cancellation);
    rig.click(cx, "voice-noise-suppression");
    assert!(!last_state(&rig).processing.noise_suppression);
    rig.click(cx, "voice-auto-gain");
    let state = last_state(&rig);
    assert!(!state.processing.auto_gain);
    assert!(
        !state.processing.echo_cancellation,
        "earlier changes carry on"
    );

    rig.click(cx, "voice-mode-push-to-talk");
    assert_eq!(last_state(&rig).input_mode, InputMode::PushToTalk);
    assert_eq!(
        last_state(&rig).ptt_key.as_deref(),
        Some("`"),
        "no key yet: the web's default, Backquote"
    );
    rig.click(cx, "voice-mode-voice-activity");
    assert_eq!(
        last_state(&rig).input_mode,
        InputMode::VoiceActivity { threshold: 0 }
    );

    rig.click(cx, "share-size-720");
    assert_eq!(last_state(&rig).share.resolution, ShareResolution::P720);
    rig.click(cx, "share-fps-60");
    assert_eq!(last_state(&rig).share.fps, 60);
    rig.click(cx, "share-audio");
    assert!(!last_state(&rig).share.audio);
    assert_eq!(rig.events().len(), 8, "one event a change");

    rig.clear();
    rig.click(cx, "share-fps-60");
    assert_eq!(
        rig.events(),
        [],
        "picking what's already chosen sends nothing"
    );
}

#[gpui_kit::test]
fn the_openh264_switch_sends_the_new_state_and_its_line_follows_the_status(
    cx: &mut TestAppContext,
) {
    use gpui_kit::test::TestQueryExt as _;
    let rig = voice(
        cx,
        VoiceVideoState {
            openh264: true,
            ..VoiceVideoState::default()
        },
    );
    let shown = |rig: &Rig<VoiceVideoSettings, VoiceSettingsEvent>,
                 cx: &mut TestAppContext,
                 line: String| {
        rig.with(cx, move |_, window, _| {
            assert!(
                window.try_find_by_label(&line).is_some(),
                "{line:?} is shown"
            )
        })
    };
    shown(&rig, cx, Openh264Status::Off.line());
    // Cisco's condition 3: the credit where the user controls the library, on or off.
    assert!(rig.has(cx, "share-openh264-credit"));
    shown(&rig, cx, crate::about::OPENH264_CREDIT.to_owned());
    for status in [
        Openh264Status::Downloading { percent: 42 },
        Openh264Status::Ready {
            version: "2.7.0".into(),
        },
        Openh264Status::Failed {
            reason: "the download failed: connection reset".into(),
        },
    ] {
        let line = status.line();
        rig.with(cx, move |view, _, cx| {
            view.update(cx, |view, cx| view.set_openh264_status(status, cx))
        });
        shown(&rig, cx, line);
    }
    rig.click(cx, "share-openh264");
    assert!(!last_state(&rig).openh264);
    assert!(
        rig.has(cx, "share-openh264-credit"),
        "still credited when off"
    );
    rig.click(cx, "share-openh264");
    assert!(last_state(&rig).openh264);
}

#[test]
fn the_openh264_lines_say_what_happens() {
    assert_eq!(
        Openh264Status::Ready {
            version: "2.7.0".into()
        }
        .line(),
        "OpenH264 2.7.0 is ready."
    );
    assert_eq!(
        Openh264Status::NotNeeded("VideoToolbox".into()).line(),
        "Not needed: VideoToolbox encodes H.264 on this computer."
    );
    assert_eq!(
        Openh264Status::Downloading { percent: 7 }.line(),
        "Downloading from Cisco… 7%"
    );
    assert!(
        Openh264Status::Failed {
            reason: "Cisco's server answered 503".into()
        }
        .line()
        .starts_with("Not ready: Cisco's server answered 503. ")
    );
}

#[gpui_kit::test]
fn the_video_encoder_field_lists_automatic_first_and_sends_the_new_state(cx: &mut TestAppContext) {
    let rig = tall_rig(cx, |window, cx| {
        let mut voice = VoiceVideoSettings::new(window, cx);
        voice.set_devices(devices(), window, cx);
        voice.set_state(VoiceVideoState::default(), window, cx);
        voice.set_encoder_options(
            vec![
                EncoderOption {
                    id: "nvenc".into(),
                    label: "NVIDIA GeForce RTX 4090 (NVENC)".into(),
                },
                EncoderOption {
                    id: "software".into(),
                    label: "Software H.264 (Windows)".into(),
                },
            ],
            window,
            cx,
        );
        voice
    });
    assert_eq!(
        VoiceVideoState::default().video_encoder,
        None,
        "Automatic is the default"
    );
    rig.with(cx, |view, _, cx| {
        let encoder = view.read(cx).encoder.clone();
        encoder.update(cx, |_, cx| {
            cx.emit(SelectEvent::Confirm(Some(
                "NVIDIA GeForce RTX 4090 (NVENC)".into(),
            )))
        });
    });
    assert_eq!(last_state(&rig).video_encoder.as_deref(), Some("nvenc"));
    rig.with(cx, |view, _, cx| {
        let encoder = view.read(cx).encoder.clone();
        encoder.update(cx, |_, cx| {
            cx.emit(SelectEvent::Confirm(Some("Automatic (recommended)".into())))
        });
    });
    assert_eq!(
        last_state(&rig).video_encoder,
        None,
        "Automatic clears the stored id"
    );
}

#[gpui_kit::test]
fn push_to_talk_keeps_a_key_already_chosen(cx: &mut TestAppContext) {
    let rig = voice(
        cx,
        VoiceVideoState {
            ptt_key: Some("f13".into()),
            ..VoiceVideoState::default()
        },
    );
    rig.click(cx, "voice-mode-push-to-talk");
    assert_eq!(last_state(&rig).ptt_key.as_deref(), Some("f13"));
}

#[gpui_kit::test]
fn the_selects_and_the_slider_send_the_new_state(cx: &mut TestAppContext) {
    let rig = voice(cx, VoiceVideoState::default());
    rig.with(cx, |view, _, cx| {
        let quality = view.read(cx).quality.clone();
        quality.update(cx, |_, cx| {
            cx.emit(SelectEvent::Confirm(Some("Music (128 kbps)".into())))
        });
    });
    assert_eq!(last_state(&rig).mic_quality, MicQuality::Music);
    rig.with(cx, |view, _, cx| {
        let input = view.read(cx).input.clone();
        input.update(cx, |_, cx| {
            cx.emit(SelectEvent::Confirm(Some("Mic B".into())))
        });
    });
    assert_eq!(last_state(&rig).input_device.as_deref(), Some("mic-b"));
    rig.with(cx, |view, _, cx| {
        let input = view.read(cx).input.clone();
        input.update(cx, |_, cx| {
            cx.emit(SelectEvent::Confirm(Some("System default".into())))
        });
    });
    assert_eq!(last_state(&rig).input_device, None);
    rig.with(cx, |view, _, cx| {
        let output = view.read(cx).output.clone();
        output.update(cx, |_, cx| {
            cx.emit(SelectEvent::Confirm(Some("Speakers (default)".into())))
        });
    });
    assert_eq!(last_state(&rig).output_device.as_deref(), Some("out-a"));
    rig.with(cx, |view, _, cx| {
        let camera = view.read(cx).camera.clone();
        camera.update(cx, |_, cx| {
            cx.emit(SelectEvent::Confirm(Some("Webcam (default)".into())))
        });
    });
    assert_eq!(last_state(&rig).camera.as_deref(), Some("cam-a"));
    rig.with(cx, |view, _, cx| {
        let slider = view.read(cx).threshold.clone();
        slider.update(cx, |_, cx| {
            cx.emit(SliderEvent::Change(SliderValue::Single(42.4)))
        });
    });
    assert_eq!(
        last_state(&rig).input_mode,
        InputMode::VoiceActivity { threshold: 42 }
    );
    // Push to talk keeps the threshold to go back to.
    rig.click(cx, "voice-mode-push-to-talk");
    rig.click(cx, "voice-mode-voice-activity");
    assert_eq!(
        last_state(&rig).input_mode,
        InputMode::VoiceActivity { threshold: 42 }
    );
}

#[gpui_kit::test]
fn the_buttons_ask_the_owner(cx: &mut TestAppContext) {
    let rig = voice(cx, VoiceVideoState::default());
    rig.click(cx, "voice-mic-test");
    rig.click(cx, "voice-test-sound");
    rig.click(cx, "voice-refresh-devices");
    assert!(
        !rig.has(cx, "voice-mic-meter"),
        "no meter until a level comes"
    );
    rig.with(cx, |view, _, cx| {
        view.update(cx, |voice, cx| voice.set_mic_level(Some(0.5), cx))
    });
    assert!(rig.has(cx, "voice-mic-meter"));
    rig.click(cx, "voice-mic-test");
    assert_eq!(
        rig.events(),
        [
            VoiceSettingsEvent::StartMicTest,
            VoiceSettingsEvent::PlayTestSound,
            VoiceSettingsEvent::RefreshDevices,
            VoiceSettingsEvent::StopMicTest,
        ]
    );
}

/// The voice tab with a window's frames and the given devices, for the camera test's states.
fn camera_voice(
    cx: &mut TestAppContext,
    devices: DeviceLists,
) -> Rig<VoiceVideoSettings, VoiceSettingsEvent> {
    tall_rig(cx, move |window, cx| {
        let mut voice = VoiceVideoSettings::new(window, cx);
        voice.set_devices(devices, window, cx);
        voice.set_state(VoiceVideoState::default(), window, cx);
        voice.set_frames(crate::voice::VideoFrames::for_window(window), cx);
        voice
    })
}

fn camera_test_state(
    rig: &Rig<VoiceVideoSettings, VoiceSettingsEvent>,
    cx: &mut TestAppContext,
) -> CameraTestState {
    rig.with(cx, |view, _, cx| view.read(cx).camera_test_state().clone())
}

#[gpui_kit::test]
fn the_camera_test_shows_each_state(cx: &mut TestAppContext) {
    let rig = camera_voice(cx, devices());
    assert!(rig.has(cx, "voice-camera-test-idle"));
    assert!(!rig.has(cx, "voice-camera-preview"));

    rig.click(cx, "voice-camera-test");
    assert_eq!(
        rig.events(),
        [VoiceSettingsEvent::StartCameraTest],
        "Test camera"
    );
    rig.with(cx, |view, _, cx| {
        view.update(cx, |voice, cx| {
            voice.camera_test_event(CameraTestEvent::Start, cx)
        })
    });
    assert!(rig.has(cx, "voice-camera-test-starting"), "opening");
    assert!(!rig.has(cx, "voice-camera-test-idle"));

    rig.with(cx, |view, _, cx| {
        view.update(cx, |voice, cx| {
            voice.camera_test_event(CameraTestEvent::Frame, cx)
        })
    });
    assert!(rig.has(cx, "voice-camera-preview"), "the picture");
    assert!(!rig.has(cx, "voice-camera-test-starting"));
    assert_eq!(camera_test_state(&rig, cx), CameraTestState::Running);

    rig.click(cx, "voice-camera-test");
    assert_eq!(
        rig.events().last(),
        Some(&VoiceSettingsEvent::StopCameraTest),
        "the button says Stop"
    );
    rig.with(cx, |view, _, cx| {
        view.update(cx, |voice, cx| {
            voice.camera_test_event(CameraTestEvent::Stop, cx)
        })
    });
    assert!(rig.has(cx, "voice-camera-test-idle"));
    assert!(!rig.has(cx, "voice-camera-preview"), "the picture empties");
}

#[gpui_kit::test]
fn a_camera_that_wont_open_shows_why_and_offers_a_retry(cx: &mut TestAppContext) {
    let rig = camera_voice(cx, devices());
    let reason = "the camera is in use by another application";
    rig.with(cx, |view, _, cx| {
        view.update(cx, |voice, cx| {
            voice.camera_test_event(CameraTestEvent::Start, cx);
            voice.camera_test_event(
                CameraTestEvent::Failed {
                    reason: reason.into(),
                },
                cx,
            );
        })
    });
    assert!(rig.has(cx, "voice-camera-test-failed-block"), "the reason");
    assert_eq!(
        camera_test_state(&rig, cx),
        CameraTestState::Failed {
            reason: reason.into()
        }
    );
    rig.click(cx, "voice-camera-test-failed");
    assert_eq!(
        rig.events(),
        [VoiceSettingsEvent::StartCameraTest],
        "Try again"
    );
}

#[gpui_kit::test]
fn no_camera_disables_the_test_and_says_so(cx: &mut TestAppContext) {
    let rig = camera_voice(
        cx,
        DeviceLists {
            state: LoadState::Ready,
            inputs: vec![device("mic-a", "Mic A", true)],
            outputs: vec![device("out-a", "Speakers", true)],
            cameras: Vec::new(),
        },
    );
    assert!(rig.has(cx, "voice-camera-test-no-camera"));
    rig.click(cx, "voice-camera-test");
    assert_eq!(rig.events(), [], "a disabled button sends nothing");
}

#[gpui_kit::test]
fn a_published_camera_blocks_the_test(cx: &mut TestAppContext) {
    let rig = camera_voice(cx, devices());
    rig.with(cx, |view, _, cx| {
        view.update(cx, |voice, cx| voice.set_camera_published(true, cx))
    });
    assert!(rig.has(cx, "voice-camera-test-blocked"), "why it can't");
    rig.click(cx, "voice-camera-test");
    assert_eq!(rig.events(), [], "a disabled button sends nothing");
    rig.with(cx, |view, _, cx| {
        view.update(cx, |voice, cx| voice.set_camera_published(false, cx))
    });
    assert!(rig.has(cx, "voice-camera-test-idle"));
}

#[gpui_kit::test]
fn failed_devices_offer_a_retry(cx: &mut TestAppContext) {
    let rig = tall_rig(cx, |window, cx| {
        let mut voice = VoiceVideoSettings::new(window, cx);
        voice.set_devices(
            DeviceLists {
                state: failed(),
                ..DeviceLists::default()
            },
            window,
            cx,
        );
        voice
    });
    rig.click(cx, "voice-devices-retry");
    assert_eq!(rig.events(), [VoiceSettingsEvent::RefreshDevices]);
}

// ---- Push-to-talk key capture in a window. ----

fn ptt(cx: &mut TestAppContext) -> Rig<VoiceVideoSettings, VoiceSettingsEvent> {
    voice(
        cx,
        VoiceVideoState {
            input_mode: InputMode::PushToTalk,
            ptt_key: Some("F13".into()),
            ..VoiceVideoState::default()
        },
    )
}

fn capturing(rig: &Rig<VoiceVideoSettings, VoiceSettingsEvent>, cx: &mut TestAppContext) -> bool {
    rig.with(cx, |view, _, cx| view.read(cx).is_capturing())
}

#[gpui_kit::test]
fn a_pressed_key_becomes_the_push_to_talk_key(cx: &mut TestAppContext) {
    let rig = ptt(cx);
    rig.click(cx, "voice-ptt-change");
    assert!(capturing(&rig, cx));
    // A modifier alone keeps waiting.
    cx.simulate_keystrokes(rig.window, "shift");
    assert!(capturing(&rig, cx));
    assert_eq!(rig.events(), []);
    cx.simulate_keystrokes(rig.window, "f14");
    assert!(!capturing(&rig, cx), "back to idle");
    let state = last_state(&rig);
    assert_eq!(state.ptt_key.as_deref(), Some("f14"));
    assert_eq!(state.input_mode, InputMode::PushToTalk);
    assert_eq!(rig.events().len(), 1);
}

#[gpui_kit::test]
fn escape_and_blur_cancel_the_capture(cx: &mut TestAppContext) {
    let rig = ptt(cx);
    // Focus events only reach a window the platform says is active.
    rig.with(cx, |_, window, _| window.activate_window());
    rig.click(cx, "voice-ptt-change");
    cx.simulate_keystrokes(rig.window, "escape");
    assert!(!capturing(&rig, cx));
    rig.click(cx, "voice-ptt-change");
    assert!(capturing(&rig, cx));
    rig.with(cx, |_, window, cx| window.blur(cx));
    assert!(!capturing(&rig, cx), "losing focus cancels");
    rig.click(cx, "voice-ptt-change");
    rig.click(cx, "voice-ptt-change");
    assert!(!capturing(&rig, cx), "Cancel cancels");
    assert_eq!(rig.events(), [], "nothing changed");
    assert_eq!(
        rig.with(cx, |view, _, cx| view.read(cx).state().ptt_key.clone()),
        Some("F13".into())
    );
}

// ---- Appearance in a window. ----

fn appearance(
    cx: &mut TestAppContext,
    state: LoadState,
) -> Rig<AppearanceSettings, AppearanceEvent> {
    rig(cx, 900., move |window, cx| {
        let mut settings = AppearanceSettings::new(window, cx);
        settings.set_view(
            AppearanceView {
                save_failed: false,
                saving: false,
                state,
                appearance: Appearance::default(),
            },
            cx,
        );
        settings
    })
}

#[gpui_kit::test]
fn each_appearance_pick_goes_out_at_once(cx: &mut TestAppContext) {
    let rig = appearance(cx, LoadState::Ready);
    rig.click(cx, "appearance-mode-light");
    rig.click(cx, "appearance-mode-match-system");
    rig.click(cx, "appearance-base-f59e0b");
    rig.click(cx, "appearance-intensity-vibrant");
    assert_eq!(
        rig.events(),
        [
            AppearanceEvent::Update(AppearancePatch {
                mode: Some(ThemeMode::Light),
                match_system: Some(false),
                ..AppearancePatch::default()
            }),
            AppearanceEvent::Update(AppearancePatch {
                match_system: Some(true),
                ..AppearancePatch::default()
            }),
            // A base colour, never an accent: the server derives the accent from it.
            AppearanceEvent::Update(AppearancePatch {
                base: Some(AccentColor::Amber.primary()),
                ..AppearancePatch::default()
            }),
            AppearanceEvent::Update(AppearancePatch {
                intensity: Some(ThemeIntensity::Vibrant),
                ..AppearancePatch::default()
            }),
        ]
    );
    assert!(rig.has(cx, "appearance-preview"));
}

#[gpui_kit::test]
fn failed_appearance_offers_a_retry(cx: &mut TestAppContext) {
    let rig = appearance(cx, failed());
    assert!(!rig.has(cx, "appearance-mode-dark"));
    rig.click(cx, "appearance-retry");
    assert_eq!(rig.events(), [AppearanceEvent::Retry]);
}

/// The label of the row the zoom select has picked.
fn zoom_shown(
    rig: &Rig<AppearanceSettings, AppearanceEvent>,
    cx: &mut TestAppContext,
) -> Option<String> {
    rig.with(cx, |view, _, cx| {
        let zoom = view.read(cx).zoom.clone();
        zoom.read(cx)
            .selected_value()
            .map(|value| value.to_string())
    })
}

#[gpui_kit::test]
fn the_zoom_shows_the_step_and_sends_a_pick(cx: &mut TestAppContext) {
    let rig = appearance(cx, LoadState::Ready);
    assert!(rig.has(cx, "appearance-zoom"));
    assert_eq!(zoom_shown(&rig, cx).as_deref(), Some("100%"));
    rig.with(cx, |view, window, cx| {
        view.update(cx, |view, cx| view.set_zoom(150, window, cx));
    });
    assert_eq!(zoom_shown(&rig, cx).as_deref(), Some("150%"));
    rig.with(cx, |view, _, cx| {
        let zoom = view.read(cx).zoom.clone();
        zoom.update(cx, |_, cx| {
            cx.emit(SelectEvent::Confirm(Some("67%".into())))
        });
    });
    assert_eq!(rig.events(), [AppearanceEvent::SetZoom(67)]);
}

#[gpui_kit::test]
fn the_zoom_is_there_without_the_accounts_settings(cx: &mut TestAppContext) {
    for state in [LoadState::Loading, failed()] {
        let rig = appearance(cx, state);
        assert!(rig.has(cx, "appearance-zoom"));
    }
}

// ---- Privacy in a window. ----

fn privacy(cx: &mut TestAppContext, view: PrivacyView) -> Rig<PrivacySettings, PrivacyEvent> {
    rig(cx, 900., move |_, cx| {
        let mut settings = PrivacySettings::new(cx);
        settings.set_view(view, cx);
        settings
    })
}

fn ready_privacy(load_remote_content: bool) -> PrivacyView {
    PrivacyView {
        state: LoadState::Ready,
        load_remote_content,
        saving: false,
        save_failed: false,
        held_off: false,
    }
}

#[gpui_kit::test]
fn the_privacy_switch_shows_the_setting_and_saves_the_new_value(cx: &mut TestAppContext) {
    let rig = privacy(cx, ready_privacy(true));
    assert!(rig.has(cx, "privacy-remote-content"));
    rig.click(cx, "privacy-remote-content");
    assert_eq!(rig.events(), [PrivacyEvent::SetLoadRemoteContent(false)]);
}

#[gpui_kit::test]
fn a_privacy_save_in_flight_is_disabled_and_a_failure_is_shown(cx: &mut TestAppContext) {
    let saving = PrivacyView {
        saving: true,
        ..ready_privacy(false)
    };
    let rig = privacy(cx, saving);
    rig.click(cx, "privacy-remote-content");
    assert_eq!(rig.events(), [], "the switch waits for the save");

    let failed_save = PrivacyView {
        save_failed: true,
        ..ready_privacy(false)
    };
    let rig = privacy(cx, failed_save);
    assert!(rig.has(cx, "privacy-save-failed"));
    assert!(
        !rig.has(cx, "privacy-save-failed-action"),
        "a refused on: flip it again"
    );
}

#[gpui_kit::test]
fn a_refused_off_stays_off_and_offers_to_save_it_again(cx: &mut TestAppContext) {
    let held = PrivacyView {
        save_failed: true,
        held_off: true,
        ..ready_privacy(false)
    };
    let rig = privacy(cx, held);
    assert!(rig.has(cx, "privacy-save-failed"));
    rig.with(cx, |_, window, _| {
        assert_eq!(
            window.find("privacy-remote-content").checked(),
            Some(false),
            "the switch shows off"
        );
    });
    rig.click(cx, "privacy-save-failed-action");
    assert_eq!(rig.events(), [PrivacyEvent::RetrySave]);
}

#[gpui_kit::test]
fn loading_privacy_draws_a_skeleton_and_a_failed_load_offers_a_retry(cx: &mut TestAppContext) {
    let rig = privacy(cx, PrivacyView::default());
    assert!(rig.has(cx, "privacy-loading"));
    assert!(!rig.has(cx, "privacy-remote-content"));

    let rig = privacy(
        cx,
        PrivacyView {
            state: failed(),
            ..PrivacyView::default()
        },
    );
    rig.click(cx, "privacy-retry");
    assert_eq!(rig.events(), [PrivacyEvent::Retry]);
}

// ---- Sessions in a window. ----

fn sessions(cx: &mut TestAppContext, view: SessionsView) -> Rig<SessionsSettings, SessionsEvent> {
    rig(cx, 900., move |_, cx| {
        let mut settings = SessionsSettings::new(cx);
        settings.set_clock(PanelClock::fixed(NOW), cx);
        settings.set_view(view, cx);
        settings
    })
}

fn session_view() -> SessionsView {
    SessionsView {
        state: LoadState::Ready,
        sessions: vec![
            SessionRow {
                is_current: true,
                ..row("here")
            },
            row("phone"),
            SessionRow {
                busy: true,
                ..row("laptop")
            },
        ],
        revoking_others: false,
    }
}

#[gpui_kit::test]
fn only_other_sessions_can_be_revoked(cx: &mut TestAppContext) {
    let rig = sessions(cx, session_view());
    assert!(rig.has(cx, "session-here"));
    assert!(
        !rig.has(cx, "session-revoke-here"),
        "the current one has no revoke"
    );
    assert!(
        !rig.has(cx, "session-revoke-laptop"),
        "a busy one shows a spinner"
    );
    assert!(rig.has(cx, "session-busy-laptop"));
    rig.click(cx, "session-revoke-phone");
    assert_eq!(
        rig.events(),
        [SessionsEvent::Revoke {
            session_id: "phone".into()
        }]
    );
}

#[gpui_kit::test]
fn signing_out_the_others_asks_first(cx: &mut TestAppContext) {
    let rig = sessions(cx, session_view());
    rig.click(cx, "sessions-revoke-others");
    assert!(rig.has(cx, "sessions-confirm-revoke"), "a confirm opens");
    assert_eq!(rig.events(), [], "nothing until it's confirmed");
    rig.click(cx, "sessions-confirm-cancel");
    assert!(!rig.has(cx, "sessions-confirm-revoke"));
    assert_eq!(rig.events(), []);
    rig.click(cx, "sessions-revoke-others");
    rig.click(cx, "sessions-confirm-revoke");
    assert!(
        !rig.has(cx, "sessions-confirm-revoke"),
        "the confirm closes"
    );
    assert_eq!(rig.events(), [SessionsEvent::RevokeOthers]);
}

#[gpui_kit::test]
fn sign_out_all_is_hidden_with_only_this_session(cx: &mut TestAppContext) {
    let view = SessionsView {
        sessions: vec![SessionRow {
            is_current: true,
            ..row("here")
        }],
        ..session_view()
    };
    let rig = sessions(cx, view);
    assert!(rig.has(cx, "session-here"));
    assert!(!rig.has(cx, "sessions-revoke-others"));
}

#[gpui_kit::test]
fn failed_sessions_offer_a_retry(cx: &mut TestAppContext) {
    let rig = sessions(
        cx,
        SessionsView {
            state: failed(),
            ..SessionsView::default()
        },
    );
    rig.click(cx, "sessions-retry");
    assert_eq!(rig.events(), [SessionsEvent::Retry]);
}

// ---- Desktop app in a window. ----

fn desktop_state(links: LinkHandler, open_links: bool) -> DesktopAppState {
    DesktopAppState {
        close_to_tray: true,
        open_links,
        links,
        server_url: "https://chat.example.org".into(),
        server_name: None,
        app_version: "0.9.0".into(),
        server_version: None,
        links_note: None,
        links_blocked: None,
        update_enabled: true,
        auto_update: true,
        log_folder: true,
        debug_logging: false,
        logs_note: None,
        ..DesktopAppState::default()
    }
}

fn desktop(
    cx: &mut TestAppContext,
    links: LinkHandler,
) -> Rig<DesktopAppSettings, DesktopAppEvent> {
    desktop_with(cx, desktop_state(links, true))
}

fn desktop_with(
    cx: &mut TestAppContext,
    state: DesktopAppState,
) -> Rig<DesktopAppSettings, DesktopAppEvent> {
    // The controls' design-system sizes make the page taller than the default 800.
    crate::dms::rig::rig_sized(cx, 900., 1100., move |_, cx| {
        let mut settings = DesktopAppSettings::new(cx);
        settings.set_state(state, cx);
        settings
    })
}

#[gpui_kit::test]
fn each_desktop_control_sends_its_event(cx: &mut TestAppContext) {
    let rig = desktop(cx, LinkHandler::NotRegistered);
    rig.click(cx, "desktop-close-to-tray");
    rig.click(cx, "desktop-open-links");
    rig.click(cx, "desktop-change-server");
    rig.click(cx, "desktop-auto-update");
    rig.click(cx, "desktop-check-updates");
    rig.click(cx, "desktop-open-logs");
    rig.click(cx, "desktop-debug-logging");
    rig.click(cx, "desktop-export-logs");
    assert_eq!(
        rig.events(),
        [
            DesktopAppEvent::SetCloseToTray(false),
            DesktopAppEvent::SetOpenLinks(false),
            DesktopAppEvent::ChangeServer,
            DesktopAppEvent::SetAutoUpdate(false),
            DesktopAppEvent::CheckForUpdates,
            DesktopAppEvent::OpenLogFolder,
            DesktopAppEvent::SetDebugLogging(true),
            DesktopAppEvent::ExportLogs,
        ]
    );
}

#[gpui_kit::test]
fn the_debug_switch_reflects_the_state_and_toggles_off(cx: &mut TestAppContext) {
    let state = DesktopAppState {
        debug_logging: true,
        ..desktop_state(LinkHandler::NotRegistered, false)
    };
    let rig = desktop_with(cx, state);
    rig.click(cx, "desktop-debug-logging");
    assert_eq!(rig.events(), [DesktopAppEvent::SetDebugLogging(false)]);
}

#[gpui_kit::test]
fn the_update_switch_is_there_only_where_updates_apply(cx: &mut TestAppContext) {
    let off = DesktopAppState {
        auto_update: false,
        ..desktop_state(LinkHandler::NotRegistered, false)
    };
    let rig = desktop_with(cx, off);
    rig.click(cx, "desktop-auto-update");
    assert_eq!(rig.events(), [DesktopAppEvent::SetAutoUpdate(true)]);
    let development = DesktopAppState {
        update_enabled: false,
        ..desktop_state(LinkHandler::NotRegistered, false)
    };
    let rig = desktop_with(cx, development);
    assert!(rig.has(cx, "desktop-check-updates"));
    assert!(!rig.has(cx, "desktop-auto-update"));
}

#[gpui_kit::test]
fn a_build_that_checks_says_when_it_has_not_checked_yet(cx: &mut TestAppContext) {
    use gpui_kit::test::TestQueryExt as _;
    for (update_enabled, line) in [
        (true, "Not checked yet."),
        (false, "Updates aren't checked in this build."),
    ] {
        let state = DesktopAppState {
            update_enabled,
            ..desktop_state(LinkHandler::NotRegistered, false)
        };
        let rig = desktop_with(cx, state);
        let found = rig.with(cx, |_, window, _| {
            !window.find_all_by_label(line).is_empty()
        });
        assert!(found, "{line}");
    }
}

#[gpui_kit::test]
fn the_links_switch_shows_the_owner_for_each_state(cx: &mut TestAppContext) {
    for (links, open_links, owner) in [
        (LinkHandler::Registered, true, "This app"),
        (LinkHandler::PackageOwned, true, "This app"),
        (LinkHandler::AnotherApp, true, "Another app"),
        (LinkHandler::NotRegistered, false, "Not registered"),
        (LinkHandler::Unknown, false, "Couldn't tell"),
    ] {
        use gpui_kit::test::TestQueryExt as _;
        let rig = desktop_with(cx, desktop_state(links, open_links));
        assert!(rig.has(cx, "desktop-open-links"), "{links:?}");
        assert!(rig.has(cx, "desktop-link-owner"), "{links:?}");
        let label = format!("Opens semaphore:// links: {owner}");
        let found = rig.with(cx, |_, window, _| {
            !window.find_all_by_label(&label).is_empty()
        });
        assert!(found, "{links:?}: {label}");
    }
}

#[gpui_kit::test]
fn a_blocked_machine_has_the_switch_off_and_clicking_it_does_nothing(cx: &mut TestAppContext) {
    let mut state = desktop_state(LinkHandler::NotRegistered, false);
    state.links_blocked = Some("Turned off on this computer".into());
    let rig = desktop_with(cx, state);
    rig.click(cx, "desktop-open-links");
    assert!(rig.events().is_empty(), "{:?}", rig.events());
}

// ---- The shell. ----

fn shell(cx: &mut TestAppContext, width: f32) -> Rig<SettingsScreen, SettingsShellEvent> {
    rig(cx, width, SettingsScreen::new)
}

#[gpui_kit::test]
fn the_nav_switches_tabs(cx: &mut TestAppContext) {
    let rig = shell(cx, 1280.);
    assert!(
        rig.has(cx, "notification-settings"),
        "opens on Notifications"
    );
    rig.click(cx, "settings-tab-voice");
    assert!(rig.has(cx, "voice-settings"));
    assert!(!rig.has(cx, "notification-settings"));
    rig.click(cx, "settings-tab-appearance");
    assert!(rig.has(cx, "appearance-settings"));
    rig.click(cx, "settings-tab-privacy");
    assert!(rig.has(cx, "privacy-settings"));
    rig.click(cx, "settings-tab-sessions");
    assert!(rig.has(cx, "sessions-settings"));
    rig.click(cx, "settings-tab-desktop");
    assert!(rig.has(cx, "desktop-settings"));
    rig.click(cx, "settings-close");
    assert_eq!(
        rig.events(),
        [
            SettingsShellEvent::TabChanged(SettingsTab::VoiceVideo),
            SettingsShellEvent::TabChanged(SettingsTab::Appearance),
            SettingsShellEvent::TabChanged(SettingsTab::Privacy),
            SettingsShellEvent::TabChanged(SettingsTab::Sessions),
            SettingsShellEvent::TabChanged(SettingsTab::DesktopApp),
            SettingsShellEvent::Close,
        ]
    );
    // The route's own tab changes what shows, without an event.
    rig.clear();
    rig.with(cx, |view, _, cx| {
        view.update(cx, |screen, cx| {
            screen.set_tab(SettingsTab::Notifications, cx)
        })
    });
    assert!(rig.has(cx, "notification-settings"));
    assert_eq!(rig.events(), []);
}

#[gpui_kit::test]
fn a_phone_taps_into_a_tab_and_back(cx: &mut TestAppContext) {
    let rig = shell(cx, 390.);
    assert!(rig.has(cx, "settings-tab-sessions"), "the list first");
    assert!(!rig.has(cx, "notification-settings"));
    rig.click(cx, "settings-tab-sessions");
    assert!(rig.has(cx, "sessions-settings"));
    assert!(!rig.has(cx, "settings-tab-voice"), "the list gives way");
    rig.click(cx, "settings-back");
    assert!(rig.has(cx, "settings-tab-voice"), "back to the list");
    assert!(!rig.has(cx, "sessions-settings"));
    assert_eq!(
        rig.events(),
        [SettingsShellEvent::TabChanged(SettingsTab::Sessions)]
    );
    // A route straight to a tab opens it.
    rig.with(cx, |view, _, cx| {
        view.update(cx, |screen, cx| screen.set_tab(SettingsTab::VoiceVideo, cx))
    });
    assert!(rig.has(cx, "voice-settings"));
    assert!(rig.has(cx, "settings-back"));
}

/// The Server section says the app is on one server at a time and what Change server does, and
/// names the address.
#[gpui_kit::test]
fn the_server_section_says_what_change_server_does(cx: &mut TestAppContext) {
    use gpui_kit::test::TestQueryExt as _;
    let rig = desktop(cx, LinkHandler::Registered);
    rig.with(cx, |_, window, _| {
        window.find_by_label(super::desktop::SERVER_ABOUT);
        window.find_by_label("Address: https://chat.example.org");
    });
}

#[gpui_kit::test]
fn the_sign_in_methods_open_the_web_page_and_hide_without_a_provider(cx: &mut TestAppContext) {
    let rig = sessions(cx, session_view());
    assert!(!rig.has(cx, "sign-in-methods"), "no provider, nothing");
    let url = "https://chat.example.com/#/settings/sessions".to_owned();
    rig.with(cx, |settings, _, cx| {
        settings.update(cx, |settings, cx| {
            settings.set_sign_in_methods(
                semaphore_core::model::SignInMethodsView {
                    shown: true,
                    state: LoadState::Ready,
                    password_line: "Set".into(),
                    provider_line: "Not connected".into(),
                    change_url: Some(url.clone()),
                    ..Default::default()
                },
                cx,
            )
        })
    });
    assert!(rig.has(cx, "sign-in-methods"));
    rig.click(cx, "sign-in-methods-change");
    assert_eq!(rig.events(), [SessionsEvent::ChangeSignIn { url }]);
}

/// A server with themes: the picks of each mode, and the custom looks.
fn themed(dark: Option<&str>, light: Option<&str>) -> Appearance {
    Appearance {
        themes: Some(ThemeSettings {
            dark: dark.map(str::to_owned),
            light: light.map(str::to_owned),
            custom_base: Rgb::parse("#112233").expect("a color"),
            custom_intensity: ThemeIntensity::Balanced,
            custom_dark: None,
            custom_light: None,
            served_mode: None,
        }),
        ..Appearance::default()
    }
}

#[test]
fn a_named_theme_is_drawn_by_its_id_and_custom_by_the_persons_color() {
    let appearance = themed(Some("midnight"), None);
    let dark = theme_input(&appearance, Mode::Light);
    assert_eq!(dark.name(), "theme:midnight");
    let picked = picked_themes(&appearance);
    assert_eq!(picked.dark, dark);
    assert_eq!(picked.light.name(), "light-balanced-112233");
    // Following the system, its mode picks the column.
    let following = Appearance {
        match_system: true,
        ..appearance
    };
    assert_eq!(theme_input(&following, Mode::Light), picked.light);
}

#[test]
fn the_grid_has_custom_first_and_marks_the_pick() {
    let mut appearance = themed(Some("midnight"), Some("from-the-future"));
    appearance.match_system = true;
    let (tiles, selected) = appearance::tiles(&appearance, ThemeMode::Dark);
    assert_eq!(tiles.len(), 19);
    assert_eq!(tiles[0].key, "custom");
    assert_eq!(
        selected.map(|i| tiles[i].key.to_string()),
        Some("midnight".into())
    );
    let (light, selected) = appearance::tiles(&appearance, ThemeMode::Light);
    assert_eq!(light.len(), 16);
    // A theme this app doesn't have marks nothing.
    assert_eq!(selected, None);
    assert_eq!(
        appearance::tiles(&themed(None, None), ThemeMode::Dark).1,
        Some(0)
    );
}

fn themed_tab(
    cx: &mut TestAppContext,
    appearance: Appearance,
) -> Rig<AppearanceSettings, AppearanceEvent> {
    rig_sized(cx, 900., 6000., move |window, cx| {
        let mut settings = AppearanceSettings::new(window, cx);
        settings.set_view(
            AppearanceView {
                save_failed: false,
                saving: false,
                state: LoadState::Ready,
                appearance,
            },
            cx,
        );
        settings
    })
}

/// With the system's mode not followed, a tile also switches to its mode.
#[gpui_kit::test]
fn a_tile_picks_its_theme_and_its_mode(cx: &mut TestAppContext) {
    let rig = themed_tab(cx, themed(Some("midnight"), None));
    rig.click(cx, "appearance-light-themes-taxi");
    rig.click(cx, "appearance-dark-themes-custom");
    // The chosen tile again sends nothing.
    rig.click(cx, "appearance-dark-themes-midnight");
    assert_eq!(
        rig.events(),
        [
            AppearanceEvent::Update(AppearancePatch {
                mode: Some(ThemeMode::Light),
                light_theme: Some(ThemePick::Named { id: "taxi".into() }),
                ..AppearancePatch::default()
            }),
            AppearanceEvent::Update(AppearancePatch {
                mode: Some(ThemeMode::Dark),
                dark_theme: Some(ThemePick::Custom),
                ..AppearancePatch::default()
            }),
        ]
    );
    assert!(!rig.has(cx, "appearance-base-f59e0b"));
}

#[gpui_kit::test]
fn following_the_system_a_tile_picks_only_its_column(cx: &mut TestAppContext) {
    let appearance = Appearance {
        match_system: true,
        ..themed(None, None)
    };
    let rig = themed_tab(cx, appearance);
    rig.click(cx, "appearance-light-themes-taxi");
    assert_eq!(
        rig.events(),
        [AppearanceEvent::Update(AppearancePatch {
            light_theme: Some(ThemePick::Named { id: "taxi".into() }),
            ..AppearancePatch::default()
        })]
    );
}

#[gpui_kit::test]
fn start_from_this_theme_copies_it_into_custom(cx: &mut TestAppContext) {
    let rig = themed_tab(cx, themed(Some("ember"), Some("taxi")));
    rig.click(cx, "appearance-dark-themes-start");
    assert!(!rig.has(cx, "appearance-light-themes-start"));
    let ember = semaphore_core::model::themes::named_theme("ember", ThemeMode::Dark)
        .expect("a named theme");
    assert_eq!(
        rig.events(),
        [AppearanceEvent::Update(AppearancePatch {
            custom_dark: Some(CustomPick::Look {
                look: CustomLook::from_theme(ember),
            }),
            ..AppearancePatch::default()
        })]
    );
}

#[gpui_kit::test]
fn the_custom_controls_change_one_thing_of_the_look(cx: &mut TestAppContext) {
    let mut appearance = themed(None, Some("taxi"));
    let own = appearance.themes.as_mut().expect("themes");
    own.custom_dark = Some(CustomLook {
        base: Rgb::parse("#101418").expect("a color"),
        accent: Rgb::parse("#ff0000").expect("a color"),
        tint_hundredths: 260,
        shade: "rich".into(),
    });
    let stored = own.custom_dark.clone().expect("just set");
    let rig = themed_tab(cx, appearance);
    // Strength is radio 2 of 3 ("Strong"); the shade is picked from its list.
    let id = ElementId::named_usize("appearance-dark-strength-radio", 2);
    rig.with(cx, move |_, window, cx| window.click(id, cx));
    rig.with(cx, |view, _, cx| {
        let shade = view.read(cx).custom[0].shade.clone();
        shade.update(cx, |_, cx| {
            cx.emit(SelectEvent::Confirm(Some("Normal".into())))
        });
    });
    rig.click(cx, "appearance-dark-reset");
    let look = |change: CustomLook| {
        AppearanceEvent::Update(AppearancePatch {
            custom_dark: Some(CustomPick::Look { look: change }),
            ..AppearancePatch::default()
        })
    };
    assert_eq!(
        rig.events(),
        [
            look(CustomLook {
                tint_hundredths: 500,
                ..stored.clone()
            }),
            look(CustomLook {
                shade: "normal".into(),
                ..stored.clone()
            }),
            AppearanceEvent::Update(AppearancePatch {
                custom_dark: Some(CustomPick::Reset),
                ..AppearancePatch::default()
            }),
        ]
    );
    // Only the mode on Custom has controls.
    assert!(!rig.has(cx, "appearance-light-reset"));
    assert!(!rig.has(cx, "appearance-light-background"));
}

/// Light or Dark puts that grid on top; a tile that switches the mode moves nothing until the
/// page is opened again.
#[gpui_kit::test]
fn the_top_grid_stays_put_until_the_mode_buttons_or_a_reopen(cx: &mut TestAppContext) {
    let rig = themed_tab(cx, themed(None, None));
    let top = |cx: &mut TestAppContext| rig.with(cx, |view, _, cx| view.read(cx).grid_top);
    assert!(rig.has(cx, "appearance-dark-themes"));
    assert_eq!(top(cx), Some(ThemeMode::Dark));
    rig.with(cx, |view, _, cx| {
        view.update(cx, |page, cx| {
            let appearance = Appearance {
                mode: ThemeMode::Light,
                ..themed(None, None)
            };
            let view = AppearanceView {
                state: LoadState::Ready,
                appearance,
                save_failed: false,
                saving: false,
            };
            page.set_view(view, cx);
        })
    });
    assert_eq!(top(cx), Some(ThemeMode::Dark));
    rig.with(cx, |view, _, cx| {
        view.update(cx, |page, cx| page.reopened(cx))
    });
    assert_eq!(top(cx), Some(ThemeMode::Light));
    rig.click(cx, "appearance-mode-dark");
    assert_eq!(top(cx), Some(ThemeMode::Dark));
}

#[gpui_kit::test]
fn a_refused_change_says_so_and_tries_again(cx: &mut TestAppContext) {
    let rig = themed_tab(cx, themed(None, None));
    rig.with(cx, |view, _, cx| {
        view.update(cx, |page, cx| {
            let view = AppearanceView {
                state: LoadState::Ready,
                appearance: themed(None, None),
                save_failed: true,
                saving: false,
            };
            page.set_view(view, cx);
        })
    });
    assert!(rig.has(cx, "appearance-save-failed"));
    rig.click(cx, "appearance-save-failed-action");
    assert_eq!(rig.events(), [AppearanceEvent::RetrySave]);
}

/// The open list's cursor is the keyboard's: a redraw must not put it back on the stored shade.
#[gpui_kit::test]
fn the_shade_list_is_picked_from_with_the_arrow_keys(cx: &mut TestAppContext) {
    let rig = themed_tab(cx, themed(None, None));
    rig.with(cx, |view, window, cx| {
        let shade = view.read(cx).custom[0].shade.clone();
        shade.focus_handle(cx).focus(window, cx);
    });
    for key in ["enter", "down", "down", "enter"] {
        cx.simulate_keystrokes(rig.window, key);
        rig.with(cx, |view, _, cx| view.update(cx, |_, cx| cx.notify()));
    }
    let shade = semaphore_core::model::themes::shades(ThemeMode::Dark)[2].to_owned();
    let look = themed(None, None)
        .editable_look(ThemeMode::Dark)
        .expect("themes");
    assert_eq!(
        rig.events(),
        [AppearanceEvent::Update(AppearancePatch {
            custom_dark: Some(CustomPick::Look {
                look: CustomLook { shade, ..look }
            }),
            ..AppearancePatch::default()
        })]
    );
}

#[gpui_kit::test]
fn the_replay_length_is_offered_only_where_replays_are_recorded(cx: &mut TestAppContext) {
    let rig = voice(cx, VoiceVideoState::default());
    assert!(!rig.has(cx, "replay-length-20"));
    rig.with(cx, |voice, _, cx| {
        voice.update(cx, |voice, cx| {
            voice.set_local_replay(Some(|_| Some(9_128_000)), cx)
        })
    });
    assert!(rig.has(cx, "replay-length-cost"));
    assert!(!rig.has(cx, "replay-length-limit"), "no limit known yet");
    rig.with(cx, |voice, _, cx| {
        voice.update(cx, |voice, cx| {
            voice.set_replay_limit(Some(1024 * 1024 * 1024), cx)
        })
    });
    assert!(rig.has(cx, "replay-length-limit"));
    for minutes in [20, 5, 15, 10] {
        rig.click(
            cx,
            match minutes {
                5 => "replay-length-5",
                10 => "replay-length-10",
                15 => "replay-length-15",
                _ => "replay-length-20",
            },
        );
        assert_eq!(last_state(&rig).replay_minutes, minutes);
    }
}

#[gpui_kit::test]
fn the_replay_lines_follow_the_length_the_quality_and_the_limit(cx: &mut TestAppContext) {
    let rig = voice(cx, VoiceVideoState::default());
    rig.with(cx, |voice, _, cx| {
        voice.update(cx, |voice, cx| {
            voice.set_local_replay(Some(|share| Some(u64::from(share.fps) * 152_000)), cx)
        })
    });
    let change = |cx: &mut TestAppContext, minutes: u32, fps: u32, limit: u64| {
        rig.with(cx, move |voice, window, cx| {
            voice.update(cx, |voice, cx| {
                let mut state = VoiceVideoState {
                    replay_minutes: minutes,
                    ..VoiceVideoState::default()
                };
                state.share.fps = fps;
                voice.set_state(state, window, cx);
                voice.set_replay_limit(Some(limit), cx);
            })
        });
        let label = |cx: &mut TestAppContext, id: &'static str| {
            rig.with(cx, move |_, window, _| {
                window
                    .try_find(id)
                    .and_then(|found| found.label().map(str::to_owned))
                    .unwrap_or_default()
            })
        };
        (
            label(cx, "replay-length-cost"),
            label(cx, "replay-length-limit"),
        )
    };
    let gib = 1024 * 1024 * 1024;
    let (disk, limit) = change(cx, 20, 60, gib);
    assert!(disk.contains("1.4 GB"), "{disk}");
    assert!(limit.contains("about 15 minutes"), "{limit}");
    let (disk, limit) = change(cx, 10, 60, gib);
    assert!(disk.contains("684 MB"), "{disk}");
    assert!(limit.contains("A full 10-minute clip"), "{limit}");
    let (disk, limit) = change(cx, 10, 30, gib);
    assert!(disk.contains("342 MB"), "{disk}");
    assert!(limit.contains("A full 10-minute clip"), "{limit}");
    let (_, limit) = change(cx, 10, 30, 100_000_000);
    assert!(limit.contains("about 2 minutes"), "{limit}");
}

#[gpui_kit::test]
fn the_entrance_sounds_switch_sends_the_new_state(cx: &mut TestAppContext) {
    let rig = voice(cx, VoiceVideoState::default());
    assert!(VoiceVideoState::default().entrance_sounds);
    rig.click(cx, "voice-entrance-sounds");
    assert!(!last_state(&rig).entrance_sounds);
}
