//! The settings stories: the shell on each tab and the phone list, then each tab on its own in the
//! states it can be in. `rigs/shot/scripts/w3-settings.steps` renders them all.

use super::{
    AppearanceSettings, CameraTestEvent, CameraTestState, ChangeServerDialog, ChangeServerPhase,
    DesktopAppSettings, DesktopAppState, DeviceLists, DeviceOption, EncoderOption, InputMode,
    LanguageSettings, LanguageState, LinkHandler, Openh264Status, PrivacySettings,
    SessionsSettings, SettingsNotice, SettingsScreen, SettingsTab, VoiceLimits, VoiceVideoSettings,
    VoiceVideoState, settings_notice,
};
use crate::dms::stories::failed;
use crate::kit::{AppFrame, Island, Severity, Variant, text};
use crate::messages::fixture::NOW_MS;
use crate::panel::PanelClock;
use crate::settings::{SettingsServer, SettingsServers};
use crate::stories::Story;
use crate::stories::story_servers;
use crate::theme::{self, DEFAULT_BASE, ThemeInput};
use crate::voice::{VideoFrames, test_card};
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::model::ShareResolution;
use semaphore_core::model::{
    AccentColor, Appearance, AppearanceView, CAMERA_TEST_TRACK_SID, CustomLook, LoadState,
    NotificationSettings, NotificationSettingsView, PrivacyView, ReplayVoiceSetting, Rgb,
    SessionRow, SessionsView, SignInMethodsView, ThemeIntensity, ThemeMode, ThemeSettings,
};
use semaphore_core::servers::merge::{ServerState, appearance_source};
use semaphore_design::{Intensity, Mode};

/// A story at a phone-narrow width.
struct Narrow(AnyView);

impl Render for Narrow {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().w(px(360.)).h_full().child(self.0.clone())
    }
}

const MIN: i64 = 60 * 1000;
const DAY: i64 = 24 * 60 * MIN;

fn device(id: &str, name: &str, is_default: bool) -> DeviceOption {
    DeviceOption {
        id: id.into(),
        name: name.into(),
        is_default,
    }
}

pub(crate) fn sample_devices() -> DeviceLists {
    DeviceLists {
        state: LoadState::Ready,
        inputs: vec![
            device("mic-builtin", "Built-in Microphone", true),
            device("mic-yeti", "Blue Yeti USB Microphone", false),
        ],
        outputs: vec![
            device("out-builtin", "Built-in Speakers", true),
            device("out-xm5", "WH-1000XM5", false),
        ],
        cameras: vec![device("cam-integrated", "Integrated Camera", true)],
    }
}

fn long_devices() -> DeviceLists {
    let long = |id: &str, prefix: &str| {
        device(
            id,
            &format!(
                "{prefix} Family 17h/19h HD Audio Controller Analog Stereo Duplex (USB Composite Device, Rear Panel)"
            ),
            false,
        )
    };
    DeviceLists {
        state: LoadState::Ready,
        inputs: vec![long("mic-long", "Advanced Micro Devices, Inc. [AMD]")],
        outputs: vec![long("out-long", "Advanced Micro Devices, Inc. [AMD]")],
        cameras: vec![long("cam-long", "Logitech BRIO Ultra HD Pro Webcam")],
    }
}

/// The encoders a Windows desktop with an NVIDIA card and an Intel iGPU offers, as the Video
/// encoder field lists them.
fn sample_encoders() -> Vec<EncoderOption> {
    [
        (
            "mf:{a1b2c3d4-0001-4000-8000-000000000001}:4318:GPU 0",
            "NVIDIA GeForce RTX 4090 (NVENC)",
        ),
        (
            "mf:{a1b2c3d4-0002-4000-8000-000000000002}:32902:GPU 1",
            "Intel UHD Graphics 770 (Quick Sync)",
        ),
        (
            "mf:{a1b2c3d4-0003-4000-8000-000000000003}:0:",
            "Software H.264 (Windows)",
        ),
    ]
    .into_iter()
    .map(|(id, label)| EncoderOption {
        id: id.into(),
        label: label.into(),
    })
    .collect()
}

pub(crate) fn sample_voice() -> VoiceVideoState {
    VoiceVideoState {
        input_device: Some("mic-yeti".into()),
        input_mode: InputMode::VoiceActivity { threshold: 30 },
        openh264: true,
        ..VoiceVideoState::default()
    }
}

fn voice_story(
    state: VoiceVideoState,
    devices: DeviceLists,
    level: Option<f32>,
    window: &mut Window,
    cx: &mut App,
) -> AnyView {
    cx.new(|cx| {
        let mut voice = VoiceVideoSettings::new(window, cx);
        voice.set_devices(devices, window, cx);
        voice.set_state(state, window, cx);
        voice.set_mic_level(level, cx);
        voice
    })
    .into()
}

/// A page drawn `up` px higher than the window, to show what is below the fold.
struct ScrolledTo {
    tab: AnyView,
    up: f32,
}

impl Render for ScrolledTo {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let height = window.viewport_size().height + px(self.up);
        div().size_full().overflow_hidden().child(
            div()
                .w_full()
                .h(height)
                .mt(px(-self.up))
                .child(self.tab.clone()),
        )
    }
}

const GIB: u64 = 1024 * 1024 * 1024;

/// The voice tab of a computer that records replays, moved down to their length.
fn replay_length_story(
    resolution: ShareResolution,
    fps: u32,
    minutes: u32,
    limit: Option<u64>,
    voices: bool,
    window: &mut Window,
    cx: &mut App,
) -> AnyView {
    let mut state = sample_voice();
    state.record_voices = voices;
    state.replay_minutes = minutes;
    state.share.resolution = resolution;
    state.share.fps = fps;
    let tab = voice_story(state, sample_devices(), None, window, cx);
    if let Ok(voice) = tab.clone().downcast::<VoiceVideoSettings>() {
        voice.update(cx, |voice, cx| {
            // A 1080p60 share with its sound; nothing for the source's own size.
            voice.set_local_replay(
                Some(|share| (share.resolution != ShareResolution::Native).then_some(9_128_000)),
                cx,
            );
            voice.set_replay_limit(limit, cx);
        });
    }
    // The section is the last one: a taller page, moved up to it.
    let up = if crate::panel::common::is_phone(window) {
        1700.
    } else {
        1600.
    };
    cx.new(|_| ScrolledTo { tab, up }).into()
}

/// The voice tab with Cisco's OpenH264 in `status`.
fn openh264_story(status: Openh264Status, window: &mut Window, cx: &mut App) -> AnyView {
    let view = voice_story(sample_voice(), sample_devices(), None, window, cx);
    if let Ok(voice) = view.clone().downcast::<VoiceVideoSettings>() {
        voice.update(cx, |voice, cx| voice.set_openh264_status(status, cx));
    }
    view
}

/// The voice tab with the camera test in `state`; a running one paints the same test card a call's
/// own camera tile shows, since nothing opens a real camera here.
fn camera_story(
    state: CameraTestState,
    published: bool,
    devices: DeviceLists,
    window: &mut Window,
    cx: &mut App,
) -> AnyView {
    cx.new(|cx| {
        let mut voice = VoiceVideoSettings::new(window, cx);
        voice.set_devices(devices, window, cx);
        voice.set_state(sample_voice(), window, cx);
        let frames = VideoFrames::for_window(window);
        voice.set_frames(frames.clone(), cx);
        voice.set_camera_published(published, cx);
        match &state {
            CameraTestState::Idle => {}
            CameraTestState::Starting => voice.camera_test_event(CameraTestEvent::Start, cx),
            CameraTestState::Running => {
                test_card(&frames, CAMERA_TEST_TRACK_SID, 4, 640, 360);
                voice.camera_test_event(CameraTestEvent::Start, cx);
                voice.camera_test_event(CameraTestEvent::Frame, cx);
            }
            CameraTestState::Failed { reason } => {
                voice.camera_test_event(CameraTestEvent::Start, cx);
                voice.camera_test_event(
                    CameraTestEvent::Failed {
                        reason: reason.clone(),
                    },
                    cx,
                );
            }
        }
        voice
    })
    .into()
}

fn appearance_view(
    mode: ThemeMode,
    accent: AccentColor,
    intensity: ThemeIntensity,
) -> AppearanceView {
    AppearanceView {
        state: LoadState::Ready,
        save_failed: false,
        saving: false,
        appearance: Appearance {
            mode,
            accent,
            intensity,
            base: accent.primary(),
            match_system: false,
            load_remote_content: true,
            themes: None,
        },
    }
}

fn sample_privacy(load_remote_content: bool) -> PrivacyView {
    PrivacyView {
        state: LoadState::Ready,
        load_remote_content,
        saving: false,
        save_failed: false,
        held_off: false,
    }
}

fn privacy_story(view: PrivacyView, mode: Mode, cx: &mut App) -> AnyView {
    theme::apply(ThemeInput::new(DEFAULT_BASE, mode, Intensity::Minimal), cx);
    cx.new(|cx| {
        let mut settings = PrivacySettings::new(cx);
        settings.set_view(view, cx);
        settings
    })
    .into()
}

/// Privacy with "Keep my voice out of replays" under the pictures switch.
fn replay_voice_story(
    on: bool,
    available: bool,
    problem: Option<&str>,
    mode: Mode,
    zoom: f32,
    window: &mut Window,
    cx: &mut App,
) -> AnyView {
    theme::apply(ThemeInput::new(DEFAULT_BASE, mode, Intensity::Minimal), cx);
    window.set_ui_zoom(zoom, cx);
    let setting = ReplayVoiceSetting {
        state: LoadState::Ready,
        available,
        on,
        saving: false,
        label: semaphore_core::wording::KEEP_VOICE_OUT.into(),
        note: semaphore_core::wording::KEEP_VOICE_OUT_NOTE.into(),
        problem: problem.map(str::to_owned),
    };
    cx.new(|cx| {
        let mut settings = PrivacySettings::new(cx);
        settings.set_view(sample_privacy(true), cx);
        settings.set_replay_voice(setting, cx);
        settings
    })
    .into()
}

fn sample_dictionary(words: &[&str]) -> semaphore_core::model::DictionaryView {
    semaphore_core::model::DictionaryView {
        state: LoadState::Ready,
        words: words.iter().map(|w| (*w).to_owned()).collect(),
        limit: 5000,
        saving: false,
        save_failed: false,
        device_words_left: false,
    }
}

const DICTIONARY: [&str; 5] = ["aiko", "dropbear", "gracie", "pri", "tomatillo"];

/// Settings > Language: `state` of the device, `words` in the dictionary, `open` its dialog.
fn language_story(
    state: LanguageState,
    words: &[&str],
    open: bool,
    window: &mut Window,
    cx: &mut App,
) -> AnyView {
    cx.new(|cx| {
        let mut settings = LanguageSettings::new(window, cx);
        settings.set_state(state, cx);
        settings.set_dictionary(sample_dictionary(words), cx);
        if open {
            settings.open_dictionary(cx);
        }
        settings
    })
    .into()
}

fn appearance_story(view: AppearanceView, window: &mut Window, cx: &mut App) -> AnyView {
    zoomed_appearance_story(view, crate::zoom::DEFAULT_ZOOM, window, cx)
}

/// A server with themes: the picks of each mode.
fn themed_view(mode: ThemeMode, dark: Option<&str>, light: Option<&str>) -> AppearanceView {
    let mut view = appearance_view(mode, AccentColor::Purple, ThemeIntensity::Minimal);
    view.appearance.themes = Some(ThemeSettings {
        dark: dark.map(str::to_owned),
        light: light.map(str::to_owned),
        custom_base: AccentColor::Purple.primary(),
        custom_intensity: ThemeIntensity::Minimal,
        custom_dark: None,
        custom_light: None,
        served_mode: None,
    });
    view
}

fn custom_look(base: &str, accent: &str, tint_hundredths: u16, shade: &str) -> CustomLook {
    CustomLook {
        base: Rgb::parse(base).expect("a color"),
        accent: Rgb::parse(accent).expect("a color"),
        tint_hundredths,
        shade: shade.into(),
    }
}

/// The dark custom look, with an accent too close to its background, so the line shows.
fn custom_view() -> AppearanceView {
    let mut view = themed_view(ThemeMode::Dark, None, Some("fresh-paint"));
    if let Some(own) = &mut view.appearance.themes {
        own.custom_dark = Some(custom_look("#101418", "#151a22", 260, "rich"));
    }
    view
}

/// The appearance tab drawn in the theme its view stands for.
fn themed_story(view: AppearanceView, window: &mut Window, cx: &mut App) -> AnyView {
    theme::apply(super::theme_input(&view.appearance, Mode::Dark), cx);
    appearance_story(view, window, cx)
}

fn zoomed_appearance_story(
    view: AppearanceView,
    zoom_percent: u16,
    window: &mut Window,
    cx: &mut App,
) -> AnyView {
    cx.new(|cx| {
        let mut settings = AppearanceSettings::new(window, cx);
        settings.set_view(view, cx);
        settings.set_zoom(zoom_percent, window, cx);
        settings
    })
    .into()
}

fn session(id: &str, name: Option<&str>, ip: Option<&str>, used_ago: i64) -> SessionRow {
    SessionRow {
        id: id.into(),
        device_name: name.map(str::to_owned),
        ip_address: ip.map(str::to_owned),
        created_at_ms: NOW_MS - 20 * DAY,
        last_used_at_ms: NOW_MS - used_ago,
        expires_at_ms: NOW_MS + 10 * DAY,
        is_current: false,
        busy: false,
    }
}

fn current() -> SessionRow {
    SessionRow {
        is_current: true,
        ..session(
            "s-here",
            Some("Semaphore Desktop on Linux"),
            Some("192.168.1.20"),
            10_000,
        )
    }
}

pub(crate) fn sample_sessions() -> SessionsView {
    SessionsView {
        state: LoadState::Ready,
        sessions: vec![
            current(),
            session(
                "s-phone",
                Some("Chrome on Android"),
                Some("10.0.0.7"),
                5 * MIN,
            ),
            session(
                "s-laptop",
                Some("Firefox on macOS"),
                Some("203.0.113.9"),
                3 * DAY,
            ),
            session("s-unknown", None, None, 40 * DAY),
        ],
        revoking_others: false,
    }
}

fn many_sessions() -> SessionsView {
    let mut view = sample_sessions();
    for index in 0..10 {
        view.sessions.push(session(
            &format!("s-long-{index}"),
            Some(&format!(
                "Mozilla/5.0 (X11; Linux x86_64; rv:132.0) Gecko/20100101 Firefox/132.0 Developer Edition Nightly Build {index}"
            )),
            Some("2001:0db8:85a3:0000:0000:8a2e:0370:7334"),
            (index + 1) * 7 * DAY,
        ));
    }
    view
}

pub(super) fn sessions_story(
    view: SessionsView,
    notice: Option<(Severity, String)>,
    cx: &mut App,
) -> AnyView {
    cx.new(|cx| {
        let mut settings = SessionsSettings::new(cx);
        settings.set_clock(PanelClock::fixed(NOW_MS), cx);
        settings.set_time(crate::messages::TimeFormat::fixed(NOW_MS), cx);
        settings.set_view(view, cx);
        settings.set_notice(notice, cx);
        settings
    })
    .into()
}

/// "Sign-in methods" above the device list.
fn sign_in_methods_story(methods: SignInMethodsView, cx: &mut App) -> AnyView {
    let view = sessions_story(sample_sessions(), None, cx);
    let settings = view
        .clone()
        .downcast::<SessionsSettings>()
        .expect("sessions");
    settings.update(cx, |settings, cx| settings.set_sign_in_methods(methods, cx));
    view
}

fn sign_in_methods(connected: bool, has_password: bool, passwords: bool) -> SignInMethodsView {
    use semaphore_core::wording;
    SignInMethodsView {
        shown: true,
        state: LoadState::Ready,
        password_line: wording::password_line(has_password, passwords).into(),
        provider_line: if connected {
            wording::connected_line(Some("ada.lovelace@auth.northwind.example"))
        } else {
            wording::NOT_CONNECTED.into()
        },
        connected,
        note: wording::sign_in_methods_note(connected, has_password, passwords).map(str::to_owned),
        change_url: (has_password && (!connected || passwords))
            .then(|| "https://chat.example.com/#/settings/sessions".into()),
    }
}

pub(crate) fn sample_desktop(links: LinkHandler) -> DesktopAppState {
    DesktopAppState {
        close_to_tray: true,
        open_links: true,
        links,
        server_url: "https://chat.example.org".into(),
        server_name: Some("Example Community".into()),
        app_version: "0.9.0".into(),
        server_version: Some("0.8.2".into()),
        links_note: None,
        links_blocked: None,
        update: crate::update::UpdateStatus::UpToDate,
        update_enabled: true,
        auto_update: true,
        update_note: None,
        log_folder: true,
        debug_logging: false,
        logs_note: None,
    }
}

/// The Change server dialog over the page it opens from, in the phase it has got to.
fn change_server_story(
    phase: ChangeServerPhase,
    error: Option<&str>,
    window: &mut Window,
    cx: &mut App,
) -> AnyView {
    let dialog = cx.new(|cx| {
        let mut dialog = ChangeServerDialog::new(
            "Example Community".into(),
            "https://chat.example-community.org",
            Some("Example Community"),
            window,
            cx,
        );
        match error {
            Some(error) => dialog.show_error(error.to_owned(), cx),
            None => dialog.set_phase(phase, cx),
        }
        dialog
    });
    crate::dms::stories::dialog_framed(dialog.into(), cx)
}

fn desktop_story(state: DesktopAppState, cx: &mut App) -> AnyView {
    cx.new(|cx| {
        let mut settings = DesktopAppSettings::new(cx);
        settings.set_state(state, cx);
        settings
    })
    .into()
}

/// The shell with every tab fed; `tab: None` leaves it as it opens (on a phone, the list).
fn shell_story(tab: Option<SettingsTab>, window: &mut Window, cx: &mut App) -> AnyView {
    cx.new(|cx| {
        let mut screen = SettingsScreen::new(window, cx);
        screen.notifications().update(cx, |section, cx| {
            section.set_view(
                NotificationSettingsView {
                    state: LoadState::Ready,
                    settings: NotificationSettings::default(),
                },
                window,
                cx,
            )
        });
        screen.voice().update(cx, |voice, cx| {
            voice.set_devices(sample_devices(), window, cx);
            voice.set_state(sample_voice(), window, cx);
        });
        screen.appearance().update(cx, |settings, cx| {
            settings.set_view(
                appearance_view(ThemeMode::Dark, AccentColor::Blue, ThemeIntensity::Balanced),
                cx,
            )
        });
        screen.sessions().update(cx, |settings, cx| {
            settings.set_clock(PanelClock::fixed(NOW_MS), cx);
            settings.set_time(crate::messages::TimeFormat::fixed(NOW_MS), cx);
            settings.set_view(sample_sessions(), cx);
        });
        screen.privacy().update(cx, |settings, cx| {
            settings.set_view(sample_privacy(true), cx)
        });
        screen.desktop().update(cx, |settings, cx| {
            settings.set_state(sample_desktop(LinkHandler::NotRegistered), cx)
        });
        screen.language().update(cx, |settings, cx| {
            settings.set_dictionary(sample_dictionary(&DICTIONARY), cx)
        });
        if let Some(tab) = tab {
            screen.set_tab(tab, cx);
        }
        screen
    })
    .into()
}

/// The settings notice as the app shows it: in the frame's banner row, over the screen.
struct NoticeStory(SettingsNotice);

impl Render for NoticeStory {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        AppFrame::new(
            Island::new("settings-notice-island")
                .child(text(Variant::Body1, "The app, under the notice.")),
        )
        .banner(settings_notice(self.0, |_, _| {}))
    }
}

fn notice_story(notice: SettingsNotice, cx: &mut App) -> AnyView {
    cx.new(|_| NoticeStory(notice)).into()
}

/// The settings list grouped by server, on `tab`; `None` is a phone's list.
fn servers_story(
    states: &[ServerState],
    long: bool,
    tab: Option<SettingsTab>,
    window: &mut Window,
    cx: &mut App,
) -> AnyView {
    let known = story_servers(states, long);
    let current = known[0].0.id.clone();
    let servers = SettingsServers {
        current,
        servers: known
            .into_iter()
            .map(|(status, mark)| {
                let signed_in =
                    !matches!(status.state, ServerState::SignedOut | ServerState::TooOld);
                SettingsServer {
                    id: status.id,
                    mark,
                    username: signed_in.then(|| "alexk".to_owned()),
                    state: status.state.label().map(str::to_owned),
                    signed_in,
                }
            })
            .collect(),
    };
    let note = appearance_source(&servers.servers[0].mark.name);
    let view = shell_story(tab, window, cx);
    let screen = view
        .clone()
        .downcast::<SettingsScreen>()
        .expect("the settings screen");
    screen.update(cx, |screen, cx| {
        screen
            .appearance()
            .update(cx, |page, cx| page.set_note(Some(note.into()), cx));
        screen.set_servers(Some(servers), cx);
    });
    view
}

pub fn stories() -> Vec<Story> {
    const ON: ServerState = ServerState::Online;
    vec![
        Story::new("settings-servers-two", |_, window, cx| {
            servers_story(
                &[ON, ON],
                false,
                Some(SettingsTab::Notifications),
                window,
                cx,
            )
        }),
        Story::new("settings-servers-five", |_, window, cx| {
            servers_story(&[ON; 5], false, Some(SettingsTab::Privacy), window, cx)
        }),
        Story::new("settings-servers-states-long", |_, window, cx| {
            servers_story(
                &[ON, ServerState::Offline, ServerState::SignedOut],
                true,
                Some(SettingsTab::Sessions),
                window,
                cx,
            )
        }),
        Story::new("settings-servers-appearance", |_, window, cx| {
            servers_story(&[ON, ON], false, Some(SettingsTab::Appearance), window, cx)
        }),
        Story::new("settings-servers-too-old", |_, window, cx| {
            servers_story(
                &[ON, ServerState::TooOld],
                false,
                Some(SettingsTab::Notifications),
                window,
                cx,
            )
        }),
        Story::new("settings-servers-phone-list", |_, window, cx| {
            servers_story(&[ON, ServerState::SignedOut], false, None, window, cx)
        }),
        Story::new("settings-notice-newer-version", |_, _, cx| {
            notice_story(SettingsNotice::NewerVersion, cx)
        }),
        Story::new("settings-notice-unreadable", |_, _, cx| {
            notice_story(SettingsNotice::Unreadable, cx)
        }),
        Story::new("settings-notice-save-failed", |_, _, cx| {
            notice_story(SettingsNotice::SaveFailed, cx)
        }),
        // The shell.
        Story::new("settings-shell-notifications", |_, window, cx| {
            shell_story(Some(SettingsTab::Notifications), window, cx)
        }),
        Story::new("settings-shell-voice", |_, window, cx| {
            shell_story(Some(SettingsTab::VoiceVideo), window, cx)
        }),
        Story::new("settings-shell-appearance", |_, window, cx| {
            shell_story(Some(SettingsTab::Appearance), window, cx)
        }),
        Story::new("settings-shell-privacy", |_, window, cx| {
            shell_story(Some(SettingsTab::Privacy), window, cx)
        }),
        Story::new("settings-shell-language", |_, window, cx| {
            shell_story(Some(SettingsTab::Language), window, cx)
        }),
        Story::new("settings-language-both", |_, window, cx| {
            let state = LanguageState {
                check_spelling: true,
                languages: vec![
                    crate::spell::SpellLanguage::EnUs,
                    crate::spell::SpellLanguage::EnGb,
                ],
            };
            language_story(state, &DICTIONARY, false, window, cx)
        }),
        Story::new("settings-language-off", |_, window, cx| {
            let state = LanguageState {
                check_spelling: false,
                ..LanguageState::default()
            };
            language_story(state, &["dropbear"], false, window, cx)
        }),
        Story::new("settings-language-dictionary", |_, window, cx| {
            language_story(LanguageState::default(), &DICTIONARY, true, window, cx)
        }),
        Story::new("settings-language-dictionary-empty", |_, window, cx| {
            language_story(LanguageState::default(), &[], true, window, cx)
        }),
        Story::new("settings-shell-sessions", |_, window, cx| {
            shell_story(Some(SettingsTab::Sessions), window, cx)
        }),
        Story::new("settings-shell-desktop", |_, window, cx| {
            shell_story(Some(SettingsTab::DesktopApp), window, cx)
        }),
        Story::new("settings-shell-phone-list", |_, window, cx| {
            shell_story(None, window, cx)
        }),
        // Voice and video.
        Story::new("settings-voice-transmitting", |_, window, cx| {
            voice_story(sample_voice(), sample_devices(), Some(0.62), window, cx)
        }),
        Story::new("settings-voice-gated", |_, window, cx| {
            voice_story(sample_voice(), sample_devices(), Some(0.12), window, cx)
        }),
        Story::new("settings-voice-ptt", |_, window, cx| {
            let state = VoiceVideoState {
                input_mode: InputMode::PushToTalk,
                ptt_key: None,
                ..sample_voice()
            };
            voice_story(state, sample_devices(), None, window, cx)
        }),
        Story::new("settings-voice-ptt-key", |_, window, cx| {
            let state = VoiceVideoState {
                input_mode: InputMode::PushToTalk,
                ptt_key: Some("F13".into()),
                ..sample_voice()
            };
            voice_story(state, sample_devices(), Some(0.9), window, cx)
        }),
        // A build without the microphone test: the tab says so where its button would be.
        Story::new("settings-voice-video-encoder", |_, window, cx| {
            let view = voice_story(sample_voice(), sample_devices(), None, window, cx);
            if let Ok(voice) = view.clone().downcast::<VoiceVideoSettings>() {
                voice.update(cx, |voice, cx| {
                    voice.set_encoder_options(sample_encoders(), window, cx)
                });
            }
            view
        }),
        Story::new("settings-voice-video-encoder-chosen", |_, window, cx| {
            let state = VoiceVideoState {
                video_encoder: Some("mf:{a1b2c3d4-0001-4000-8000-000000000001}:4318:GPU 0".into()),
                ..sample_voice()
            };
            let view = voice_story(state, sample_devices(), None, window, cx);
            if let Ok(voice) = view.clone().downcast::<VoiceVideoSettings>() {
                voice.update(cx, |voice, cx| {
                    voice.set_encoder_options(sample_encoders(), window, cx)
                });
            }
            view
        }),
        Story::new("settings-voice-limited", |_, window, cx| {
            let state = VoiceVideoState {
                input_mode: InputMode::PushToTalk,
                ptt_key: Some("f13".into()),
                ..sample_voice()
            };
            let view = voice_story(state, sample_devices(), None, window, cx);
            if let Ok(voice) = view.clone().downcast::<VoiceVideoSettings>() {
                voice.update(cx, |voice, cx| {
                    voice.set_limits(
                        VoiceLimits {
                            mic_test: Some(
                                "Testing the microphone isn't available in this version yet."
                                    .into(),
                            ),
                        },
                        cx,
                    )
                });
            }
            view
        }),
        // The OpenH264 line while it downloads, and after a download failed.
        Story::new("settings-voice-openh264-downloading", |_, window, cx| {
            openh264_story(Openh264Status::Downloading { percent: 42 }, window, cx)
        }),
        Story::new("settings-voice-openh264-failed", |_, window, cx| {
            openh264_story(
                Openh264Status::Failed {
                    reason: "the download failed: connection reset".into(),
                },
                window,
                cx,
            )
        }),
        Story::new("settings-voice-devices-loading", |_, window, cx| {
            voice_story(sample_voice(), DeviceLists::default(), None, window, cx)
        }),
        Story::new("settings-voice-devices-failed", |_, window, cx| {
            let devices = DeviceLists {
                state: failed(),
                ..DeviceLists::default()
            };
            voice_story(sample_voice(), devices, None, window, cx)
        }),
        Story::new("settings-voice-no-devices", |_, window, cx| {
            let devices = DeviceLists {
                state: LoadState::Ready,
                ..DeviceLists::default()
            };
            voice_story(VoiceVideoState::default(), devices, None, window, cx)
        }),
        // Shown only while replays are recorded on this computer: the length, its cost and how
        // much of it fits the server.
        Story::new("settings-voice-replay-length", |_, window, cx| {
            replay_length_story(ShareResolution::P1080, 60, 20, Some(GIB), true, window, cx)
        }),
        Story::new("settings-voice-replay-length-fits", |_, window, cx| {
            replay_length_story(ShareResolution::P1080, 60, 10, Some(GIB), true, window, cx)
        }),
        Story::new("settings-voice-replay-length-no-limit", |_, window, cx| {
            replay_length_story(ShareResolution::P1080, 60, 20, None, true, window, cx)
        }),
        Story::new("settings-voice-replay-length-light", |_, window, cx| {
            theme::apply(
                ThemeInput::new(DEFAULT_BASE, Mode::Light, Intensity::Minimal),
                cx,
            );
            replay_length_story(ShareResolution::P1080, 60, 20, Some(GIB), true, window, cx)
        }),
        // The source's own size: there is no figure to give.
        Story::new("settings-voice-replay-length-native", |_, window, cx| {
            replay_length_story(ShareResolution::Native, 30, 20, Some(GIB), true, window, cx)
        }),
        Story::new("settings-voice-replay-voices-off", |_, window, cx| {
            replay_length_story(ShareResolution::P1080, 60, 10, Some(GIB), false, window, cx)
        }),
        // "Play entrance sounds" off.
        Story::new("settings-voice-entrance-off", |_, window, cx| {
            let state = VoiceVideoState {
                entrance_sounds: false,
                ..sample_voice()
            };
            let tab = voice_story(state, sample_devices(), None, window, cx);
            let up = if crate::panel::common::is_phone(window) {
                900.
            } else {
                980.
            };
            cx.new(|_| ScrolledTo { tab, up }).into()
        }),
        Story::new("settings-voice-soundboard-off", |_, window, cx| {
            let state = VoiceVideoState {
                soundboard_volume: 0,
                ..sample_voice()
            };
            let tab = voice_story(state, sample_devices(), None, window, cx);
            // The soundboard is below the fold: a taller page, moved up to it.
            let up = if crate::panel::common::is_phone(window) {
                900.
            } else {
                980.
            };
            cx.new(|_| ScrolledTo { tab, up }).into()
        }),
        Story::new("settings-voice-long-devices", |_, window, cx| {
            let state = VoiceVideoState {
                input_device: Some("mic-long".into()),
                output_device: Some("out-gone".into()),
                camera: Some("cam-long".into()),
                ..sample_voice()
            };
            voice_story(state, long_devices(), None, window, cx)
        }),
        // The camera test's states; a running one draws a test card.
        Story::new("settings-voice-camera-idle", |_, window, cx| {
            camera_story(CameraTestState::Idle, false, sample_devices(), window, cx)
        }),
        Story::new("settings-voice-camera-starting", |_, window, cx| {
            camera_story(
                CameraTestState::Starting,
                false,
                sample_devices(),
                window,
                cx,
            )
        }),
        Story::new("settings-voice-camera-running", |_, window, cx| {
            camera_story(
                CameraTestState::Running,
                false,
                sample_devices(),
                window,
                cx,
            )
        }),
        Story::new("settings-voice-camera-failed", |_, window, cx| {
            camera_story(
                CameraTestState::Failed {
                    reason: "the camera is in use by another application".into(),
                },
                false,
                sample_devices(),
                window,
                cx,
            )
        }),
        Story::new("settings-voice-camera-no-camera", |_, window, cx| {
            let devices = DeviceLists {
                state: LoadState::Ready,
                inputs: sample_devices().inputs,
                outputs: sample_devices().outputs,
                cameras: Vec::new(),
            };
            camera_story(CameraTestState::Idle, false, devices, window, cx)
        }),
        // In a call that is sending the camera: the test can't hold it, and says why.
        Story::new("settings-voice-camera-in-use", |_, window, cx| {
            camera_story(CameraTestState::Idle, true, sample_devices(), window, cx)
        }),
        // Appearance.
        Story::new("settings-appearance-dark", |_, window, cx| {
            appearance_story(
                appearance_view(ThemeMode::Dark, AccentColor::Teal, ThemeIntensity::Minimal),
                window,
                cx,
            )
        }),
        Story::new("settings-appearance-light", |_, window, cx| {
            appearance_story(
                appearance_view(ThemeMode::Light, AccentColor::Rose, ThemeIntensity::Minimal),
                window,
                cx,
            )
        }),
        Story::new("settings-appearance-balanced", |_, window, cx| {
            appearance_story(
                appearance_view(
                    ThemeMode::Dark,
                    AccentColor::Indigo,
                    ThemeIntensity::Balanced,
                ),
                window,
                cx,
            )
        }),
        Story::new("settings-appearance-vibrant", |_, window, cx| {
            appearance_story(
                appearance_view(
                    ThemeMode::Light,
                    AccentColor::Amber,
                    ThemeIntensity::Vibrant,
                ),
                window,
                cx,
            )
        }),
        // A new account: the design default, #8e75ff.
        Story::new("settings-appearance-default", |_, window, cx| {
            appearance_story(
                AppearanceView {
                    state: LoadState::Ready,
                    save_failed: false,
                    saving: false,
                    appearance: Appearance::default(),
                },
                window,
                cx,
            )
        }),
        // Following the system's mode: the third mode button is picked.
        Story::new("settings-appearance-match-system", |_, window, cx| {
            let mut view =
                appearance_view(ThemeMode::Dark, AccentColor::Cyan, ThemeIntensity::Balanced);
            view.appearance.match_system = true;
            appearance_story(view, window, cx)
        }),
        // A base no preset has (set on another client): no swatch is picked, the caption has the hex.
        Story::new("settings-appearance-custom-base", |_, window, cx| {
            let mut view =
                appearance_view(ThemeMode::Dark, AccentColor::Rose, ThemeIntensity::Vibrant);
            view.appearance.base = semaphore_core::model::Rgb::parse("#e0457b").expect("a colour");
            appearance_story(view, window, cx)
        }),
        Story::new("settings-appearance-themes", |_, window, cx| {
            themed_story(
                themed_view(ThemeMode::Dark, Some("blue-hour"), Some("fresh-paint")),
                window,
                cx,
            )
        }),
        Story::new("settings-appearance-themes-light", |_, window, cx| {
            themed_story(
                themed_view(ThemeMode::Light, Some("blue-hour"), Some("fire-truck")),
                window,
                cx,
            )
        }),
        Story::new(
            "settings-appearance-themes-match-system",
            |_, window, cx| {
                let mut view =
                    themed_view(ThemeMode::Dark, Some("ember"), Some("permanent-marker"));
                view.appearance.match_system = true;
                themed_story(view, window, cx)
            },
        ),
        Story::new("settings-appearance-themes-custom", |_, window, cx| {
            themed_story(custom_view(), window, cx)
        }),
        Story::new(
            "settings-appearance-themes-custom-untouched",
            |_, window, cx| themed_story(themed_view(ThemeMode::Light, None, None), window, cx),
        ),
        Story::new("settings-appearance-themes-save-failed", |_, window, cx| {
            let mut view = themed_view(ThemeMode::Dark, Some("midnight"), None);
            view.save_failed = true;
            themed_story(view, window, cx)
        }),
        Story::new("settings-appearance-themes-unknown", |_, window, cx| {
            themed_story(
                themed_view(ThemeMode::Dark, Some("from-the-future"), None),
                window,
                cx,
            )
        }),
        Story::new("settings-appearance-themes-narrow", |_, window, cx| {
            let view = custom_view();
            theme::apply(super::theme_input(&view.appearance, Mode::Dark), cx);
            let tab = appearance_story(view, window, cx);
            cx.new(|_| Narrow(tab)).into()
        }),
        Story::new("settings-appearance-loading", |_, window, cx| {
            appearance_story(AppearanceView::default(), window, cx)
        }),
        Story::new("settings-appearance-failed", |_, window, cx| {
            appearance_story(
                AppearanceView {
                    state: failed(),
                    ..AppearanceView::default()
                },
                window,
                cx,
            )
        }),
        // Zoomed in: the select shows the step (the story itself draws at 100%). Over the failed
        // load, the tab's short form, so the select is above the fold.
        Story::new("settings-appearance-zoom-150", |_, window, cx| {
            zoomed_appearance_story(
                AppearanceView {
                    state: failed(),
                    ..AppearanceView::default()
                },
                150,
                window,
                cx,
            )
        }),
        // Privacy.
        Story::new("settings-privacy-voice-recorded", |_, window, cx| {
            replay_voice_story(false, true, None, Mode::Dark, 1., window, cx)
        }),
        Story::new("settings-privacy-voice-kept-out-light", |_, window, cx| {
            replay_voice_story(true, true, None, Mode::Light, 1., window, cx)
        }),
        Story::new("settings-privacy-voice-old-server", |_, window, cx| {
            let why = semaphore_core::wording::KEEP_VOICE_OUT_UNAVAILABLE;
            replay_voice_story(false, false, Some(why), Mode::Dark, 1., window, cx)
        }),
        Story::new("settings-privacy-voice-not-saved", |_, window, cx| {
            let why = semaphore_core::wording::KEEP_VOICE_OUT_NOT_SAVED;
            replay_voice_story(false, true, Some(why), Mode::Dark, 1., window, cx)
        }),
        Story::new("settings-privacy-voice-largest-text", |_, window, cx| {
            replay_voice_story(true, true, None, Mode::Dark, 2., window, cx)
        }),
        Story::new("settings-privacy-on", |_, _, cx| {
            privacy_story(sample_privacy(true), Mode::Dark, cx)
        }),
        Story::new("settings-privacy-on-light", |_, _, cx| {
            privacy_story(sample_privacy(true), Mode::Light, cx)
        }),
        Story::new("settings-privacy-off", |_, _, cx| {
            privacy_story(sample_privacy(false), Mode::Dark, cx)
        }),
        Story::new("settings-privacy-off-light", |_, _, cx| {
            privacy_story(sample_privacy(false), Mode::Light, cx)
        }),
        Story::new("settings-privacy-loading", |_, _, cx| {
            privacy_story(PrivacyView::default(), Mode::Dark, cx)
        }),
        Story::new("settings-privacy-loading-light", |_, _, cx| {
            privacy_story(PrivacyView::default(), Mode::Light, cx)
        }),
        Story::new("settings-privacy-failed", |_, _, cx| {
            privacy_story(
                PrivacyView {
                    state: failed(),
                    ..PrivacyView::default()
                },
                Mode::Dark,
                cx,
            )
        }),
        Story::new("settings-privacy-failed-light", |_, _, cx| {
            privacy_story(
                PrivacyView {
                    state: failed(),
                    ..PrivacyView::default()
                },
                Mode::Light,
                cx,
            )
        }),
        Story::new("settings-privacy-saving", |_, _, cx| {
            privacy_story(
                PrivacyView {
                    saving: true,
                    ..sample_privacy(false)
                },
                Mode::Dark,
                cx,
            )
        }),
        // A refused "on": back to off, with the notice.
        Story::new("settings-privacy-save-failed", |_, _, cx| {
            privacy_story(
                PrivacyView {
                    save_failed: true,
                    ..sample_privacy(false)
                },
                Mode::Dark,
                cx,
            )
        }),
        // A refused "off": held off on this device, with a retry.
        Story::new("settings-privacy-off-save-failed", |_, _, cx| {
            privacy_story(
                PrivacyView {
                    save_failed: true,
                    held_off: true,
                    ..sample_privacy(false)
                },
                Mode::Dark,
                cx,
            )
        }),
        Story::new("settings-privacy-off-save-failed-light", |_, _, cx| {
            privacy_story(
                PrivacyView {
                    save_failed: true,
                    held_off: true,
                    ..sample_privacy(false)
                },
                Mode::Light,
                cx,
            )
        }),
        // Sessions.
        Story::new("settings-sessions-sign-in-connected", |_, _, cx| {
            sign_in_methods_story(sign_in_methods(true, true, true), cx)
        }),
        Story::new("settings-sessions-sign-in-not-connected", |_, _, cx| {
            sign_in_methods_story(sign_in_methods(false, true, true), cx)
        }),
        Story::new("settings-sessions-sign-in-provider-only", |_, _, cx| {
            sign_in_methods_story(sign_in_methods(true, false, false), cx)
        }),
        Story::new("settings-sessions-sign-in-light", |_, _, cx| {
            crate::stories::light_theme(cx);
            sign_in_methods_story(sign_in_methods(true, true, true), cx)
        }),
        Story::new("settings-sessions-sign-in-loading", |_, _, cx| {
            sign_in_methods_story(
                SignInMethodsView {
                    shown: true,
                    ..Default::default()
                },
                cx,
            )
        }),
        Story::new("settings-sessions-sign-in-failed", |_, _, cx| {
            sign_in_methods_story(
                SignInMethodsView {
                    shown: true,
                    state: LoadState::Failed {
                        error: semaphore_core::model::ErrorView {
                            code: "INTERNAL".into(),
                            message: "boom".into(),
                            retryable: true,
                            retry_after_ms: None,
                        },
                    },
                    ..Default::default()
                },
                cx,
            )
        }),
        Story::new("settings-sessions-loading", |_, _, cx| {
            sessions_story(SessionsView::default(), None, cx)
        }),
        Story::new("settings-sessions-failed", |_, _, cx| {
            let view = SessionsView {
                state: failed(),
                ..SessionsView::default()
            };
            sessions_story(view, None, cx)
        }),
        Story::new("settings-sessions-empty", |_, _, cx| {
            let view = SessionsView {
                state: LoadState::Ready,
                ..SessionsView::default()
            };
            sessions_story(view, None, cx)
        }),
        Story::new("settings-sessions-only-current", |_, _, cx| {
            let view = SessionsView {
                state: LoadState::Ready,
                sessions: vec![current()],
                revoking_others: false,
            };
            sessions_story(view, None, cx)
        }),
        Story::new("settings-sessions-list", |_, _, cx| {
            sessions_story(sample_sessions(), None, cx)
        }),
        Story::new("settings-sessions-many", |_, _, cx| {
            sessions_story(many_sessions(), None, cx)
        }),
        Story::new("settings-sessions-busy", |_, _, cx| {
            let mut view = sample_sessions();
            view.sessions[1].busy = true;
            sessions_story(view, None, cx)
        }),
        Story::new("settings-sessions-revoking", |_, _, cx| {
            let view = SessionsView {
                revoking_others: true,
                ..sample_sessions()
            };
            sessions_story(view, None, cx)
        }),
        Story::new("settings-sessions-notice", |_, _, cx| {
            let view = SessionsView {
                state: LoadState::Ready,
                sessions: vec![current()],
                revoking_others: false,
            };
            sessions_story(
                view,
                Some((Severity::Success, "Signed out 3 other devices".into())),
                cx,
            )
        }),
        Story::new("settings-sessions-notice-failed", |_, _, cx| {
            sessions_story(
                sample_sessions(),
                Some((
                    Severity::Danger,
                    "Couldn't sign out the other devices".into(),
                )),
                cx,
            )
        }),
        // Desktop app.
        Story::new("settings-change-server", |_, window, cx| {
            change_server_story(ChangeServerPhase::Idle, None, window, cx)
        }),
        Story::new("settings-change-server-testing", |_, window, cx| {
            change_server_story(ChangeServerPhase::Testing, None, window, cx)
        }),
        Story::new("settings-change-server-failed", |_, window, cx| {
            change_server_story(
                ChangeServerPhase::Idle,
                Some(
                    "Can't reach that server. Check the address and your connection, then try again.",
                ),
                window,
                cx,
            )
        }),
        Story::new("settings-desktop-registered", |_, _, cx| {
            desktop_story(sample_desktop(LinkHandler::Registered), cx)
        }),
        Story::new("settings-desktop-not-registered", |_, _, cx| {
            desktop_story(sample_desktop(LinkHandler::NotRegistered), cx)
        }),
        Story::new("settings-desktop-links-another-app", |_, _, cx| {
            desktop_story(sample_desktop(LinkHandler::AnotherApp), cx)
        }),
        Story::new("settings-desktop-links-off", |_, _, cx| {
            desktop_story(
                DesktopAppState {
                    open_links: false,
                    ..sample_desktop(LinkHandler::NotRegistered)
                },
                cx,
            )
        }),
        Story::new("settings-desktop-package-owned", |_, _, cx| {
            desktop_story(sample_desktop(LinkHandler::PackageOwned), cx)
        }),
        Story::new("settings-desktop-dev-build", |_, _, cx| {
            desktop_story(
                DesktopAppState {
                    links_note: Some("This is a development build: registering takes semaphore:// links away from an installed Semaphore app.".into()),
                    ..sample_desktop(LinkHandler::NotRegistered)
                },
                cx,
            )
        }),
        Story::new("settings-desktop-links-blocked", |_, _, cx| {
            desktop_story(
                DesktopAppState {
                    links_blocked: Some(
                        "Turned off for this computer (SEMAPHORE_REGISTER_SCHEME=0).".into(),
                    ),
                    ..sample_desktop(LinkHandler::NotRegistered)
                },
                cx,
            )
        }),
        Story::new("settings-desktop-update-auto-on", |_, _, cx| {
            desktop_story(sample_desktop(LinkHandler::PackageOwned), cx)
        }),
        Story::new("settings-desktop-update-auto-off", |_, _, cx| {
            desktop_story(
                DesktopAppState {
                    auto_update: false,
                    update: crate::update::UpdateStatus::Unknown,
                    ..sample_desktop(LinkHandler::PackageOwned)
                },
                cx,
            )
        }),
        Story::new("settings-desktop-update-available", |_, _, cx| {
            desktop_story(
                DesktopAppState {
                    update: crate::update::UpdateStatus::Available {
                        version: "1.4.0".into(),
                        notes_url: Some(
                            "https://github.com/semaphore-chat/semaphore-chat/releases/tag/v1.4.0"
                                .into(),
                        ),
                    },
                    ..sample_desktop(LinkHandler::PackageOwned)
                },
                cx,
            )
        }),
        Story::new("settings-desktop-update-downloading", |_, _, cx| {
            desktop_story(
                DesktopAppState {
                    update: crate::update::UpdateStatus::Downloading {
                        received: 12_138_288,
                        total: 30_345_720,
                    },
                    ..sample_desktop(LinkHandler::PackageOwned)
                },
                cx,
            )
        }),
        Story::new("settings-desktop-update-checking", |_, _, cx| {
            desktop_story(
                DesktopAppState {
                    update: crate::update::UpdateStatus::Checking,
                    ..sample_desktop(LinkHandler::PackageOwned)
                },
                cx,
            )
        }),
        Story::new("settings-desktop-update-ready", |_, _, cx| {
            desktop_story(
                DesktopAppState {
                    update: crate::update::UpdateStatus::Ready {
                        version: "1.4.0".into(),
                        how: crate::update::ReadyHow::Package {
                            command: Some("sudo apt install '/home/mike/.cache/semaphore/updates/semaphore-chat-native_1.4.0_amd64.deb'".into()),
                        },
                    },
                    ..sample_desktop(LinkHandler::PackageOwned)
                },
                cx,
            )
        }),
        Story::new(
            "settings-desktop-update-ready-no-command-light",
            |_, _, cx| {
                crate::stories::light_theme(cx);
                desktop_story(
                    DesktopAppState {
                        update: crate::update::UpdateStatus::Ready {
                            version: "1.4.0".into(),
                            how: crate::update::ReadyHow::Package { command: None },
                        },
                        ..sample_desktop(LinkHandler::PackageOwned)
                    },
                    cx,
                )
            },
        ),
        Story::new("settings-desktop-update-failed", |_, _, cx| {
            desktop_story(
                DesktopAppState {
                    update: crate::update::UpdateStatus::Failed {
                        message:
                            "The download didn't match the release's SHA-256, so it was discarded."
                                .into(),
                        retryable: true,
                        release_url: None,
                    },
                    ..sample_desktop(LinkHandler::PackageOwned)
                },
                cx,
            )
        }),
        Story::new("settings-desktop-update-off", |_, _, cx| {
            desktop_story(
                DesktopAppState {
                    update: crate::update::UpdateStatus::Unknown,
                    update_enabled: false,
                    update_note: Some("This build has no update feed.".into()),
                    ..sample_desktop(LinkHandler::PackageOwned)
                },
                cx,
            )
        }),
        Story::new("settings-desktop-update-dev-build", |_, _, cx| {
            desktop_story(
                DesktopAppState {
                    update: crate::update::UpdateStatus::Unknown,
                    update_enabled: false,
                    update_note: Some(
                        "Updates aren't available for the way this copy was installed.".into(),
                    ),
                    ..sample_desktop(LinkHandler::NotRegistered)
                },
                cx,
            )
        }),
        Story::new("settings-desktop-log-folder", |_, _, cx| {
            desktop_story(sample_desktop(LinkHandler::Registered), cx)
        }),
        Story::new("settings-desktop-debug-off", |_, _, cx| {
            desktop_story(
                DesktopAppState {
                    debug_logging: false,
                    ..sample_desktop(LinkHandler::Registered)
                },
                cx,
            )
        }),
        Story::new("settings-desktop-debug-on", |_, _, cx| {
            desktop_story(
                DesktopAppState {
                    debug_logging: true,
                    ..sample_desktop(LinkHandler::Registered)
                },
                cx,
            )
        }),
        Story::new("settings-desktop-logs-exported", |_, _, cx| {
            desktop_story(
                DesktopAppState {
                    debug_logging: true,
                    logs_note: Some((
                        Severity::Success,
                        "Exported logs to /home/sam/Downloads/semaphore-logs-20261216-153000.zip"
                            .into(),
                    )),
                    ..sample_desktop(LinkHandler::Registered)
                },
                cx,
            )
        }),
        Story::new("settings-desktop-logs-export-failed", |_, _, cx| {
            desktop_story(
                DesktopAppState {
                    logs_note: Some((
                        Severity::Danger,
                        "Couldn't export the logs: Permission denied (os error 13)".into(),
                    )),
                    ..sample_desktop(LinkHandler::Registered)
                },
                cx,
            )
        }),
        Story::new("settings-desktop-long-server", |_, _, cx| {
            let state = DesktopAppState {
                server_name: Some(
                    "The Very Long-Winded Neighbourhood Board Game and Voice Chat Society".into(),
                ),
                server_url: "https://a-very-long-self-hosted-server-name.chat.example-community.org:8443/semaphore".into(),
                ..sample_desktop(LinkHandler::Registered)
            };
            desktop_story(state, cx)
        }),
        Story::new("settings-desktop-unknown", |_, _, cx| {
            let state = DesktopAppState {
                server_name: None,
                server_version: None,
                close_to_tray: false,
                server_url: "https://a-very-long-self-hosted-server-name.chat.example-community.org:8443/semaphore".into(),
                ..sample_desktop(LinkHandler::Unknown)
            };
            desktop_story(state, cx)
        }),
    ]
    .into_iter()
    .chain(super::show_code::stories::stories())
    .collect()
}
