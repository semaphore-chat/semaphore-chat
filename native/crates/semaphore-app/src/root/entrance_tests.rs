//! The entrance sound dialog through the app: opening it, a pick, the preview and each way it
//! stops, and the listener's switch. Over core's fake server, as `reopen_tests`.

use super::reopen_tests::{App, app_over};
use crate::conversation::reopen_tests::common::{self, CHANNEL, Rig};
use crate::conversation::reopen_tests::fake_server_on;
use crate::sounds::Sounds;
use crate::voice::VoiceRequest;
use core::prelude::v1::test;
use gpui_kit::*;
use semaphore_core::model::{EntranceState, VoiceStatus, VoiceView};
use semaphore_core::{CoreEvent, model::RemovalCause};
use semaphore_media_livekit::audio::{
    AudioDevices, AudioIo, AudioStream, ErrorCallback, InputCallback, OutputCallback,
};
use semaphore_ui::nav::Route;
use semaphore_ui::settings::{SettingsTab, VoiceSettingsEvent};
use semaphore_ui::shell::ShellEvent;
use semaphore_ui::shell::lounge::EntranceDialogEvent;
use serde_json::{Value, json};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

const S1: &str = "00000000-0000-4000-8000-0000000000a1";

fn choice(sound: Option<&str>) -> Value {
    json!({ "communityId": "comm", "soundId": sound, "soundDeleted": false })
}

/// `millis` of one level (1000, so that what was heard can be counted) as a WAV file.
fn wav(millis: u32) -> Vec<u8> {
    let (rate, data) = (8_000u32, 1_000i16.to_le_bytes().repeat(8 * millis as usize));
    let mut out = b"RIFF".to_vec();
    out.extend((36 + data.len() as u32).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend(rate.to_le_bytes());
    out.extend((rate * 2).to_le_bytes());
    out.extend(2u16.to_le_bytes());
    out.extend(16u16.to_le_bytes());
    out.extend(b"data");
    out.extend((data.len() as u32).to_le_bytes());
    out.extend(data);
    out
}

/// 48 kHz samples in a millisecond.
const MS: usize = 48;

/// Whether every sample is `level`, give or take what resampling the file rounds off.
fn all_at(samples: &[i16], level: i16) -> bool {
    samples
        .iter()
        .all(|sample| (level - 1..=level).contains(sample))
}

/// An output the test is the clock of: it opens when the test lets it, and takes samples only
/// when the test pulls them. One stream at a time, which is all a preview needs.
#[derive(Default)]
pub(super) struct Speaker {
    feed: Arc<Mutex<Option<OutputCallback>>>,
    died: Mutex<Option<ErrorCallback>>,
    opened: Mutex<Vec<Option<String>>>,
    /// While held, the next open waits, as a slow device does.
    slow: Mutex<Option<mpsc::Receiver<()>>>,
    broken: AtomicBool,
}

struct Unplug(Arc<Mutex<Option<OutputCallback>>>);

impl Drop for Unplug {
    fn drop(&mut self) {
        *self.0.lock().unwrap() = None;
    }
}

impl Speaker {
    /// The next open waits until the sender is used or dropped.
    fn open_slowly(&self) -> mpsc::Sender<()> {
        let (release, held) = mpsc::channel();
        *self.slow.lock().unwrap() = Some(held);
        release
    }

    fn wait_open(&self) {
        let deadline = Instant::now() + Duration::from_secs(20);
        while self.feed.lock().unwrap().is_none() {
            assert!(Instant::now() < deadline, "the output didn't open");
            std::thread::yield_now();
        }
    }

    /// The next `samples`, given `ahead_ms` before the device plays them.
    fn pull(&self, samples: usize, ahead_ms: u32) -> Vec<i16> {
        let mut out = vec![0; samples];
        (self.feed.lock().unwrap().as_mut().expect("an open output"))(&mut out, ahead_ms);
        out
    }
}

impl AudioIo for Speaker {
    fn devices(&self) -> Result<AudioDevices, String> {
        Ok(AudioDevices::default())
    }

    fn open_input(
        &self,
        _: Option<&str>,
        _: InputCallback,
        _: ErrorCallback,
    ) -> Result<AudioStream, String> {
        Err("no mic here".into())
    }

    fn open_output(
        &self,
        device: Option<&str>,
        on_audio: OutputCallback,
        on_error: ErrorCallback,
    ) -> Result<AudioStream, String> {
        self.opened.lock().unwrap().push(device.map(str::to_owned));
        let held = self.slow.lock().unwrap().take();
        if let Some(held) = held {
            held.recv_timeout(Duration::from_secs(30)).ok();
        }
        if self.broken.load(Ordering::Relaxed) {
            return Err("busy".into());
        }
        *self.died.lock().unwrap() = Some(on_error);
        *self.feed.lock().unwrap() = Some(on_audio);
        Ok(AudioStream::new(Unplug(self.feed.clone())))
    }
}

fn entrance_app(
    cx: &mut TestAppContext,
    saved: impl FnOnce(&mut crate::settings::Settings),
) -> (App, Arc<Speaker>) {
    use common::w4::sound_json;
    use common::w5b::{role_json, user_roles_json};
    let rig = fake_server_on(Rig::with_media(), 10, 9, 0);
    rig.backend.w4.answer("entrance", choice(Some(S1)));
    rig.backend
        .w4
        .answer("sounds", json!([sound_json(S1, "f1")]));
    rig.backend.w5b.answer(
        "my_roles comm",
        user_roles_json(
            common::ME,
            "comm",
            &[role_json("member", 1, &["READ_SOUNDBOARD_SOUND", "SPEAK"])],
        ),
    );
    rig.backend
        .files
        .lock()
        .unwrap()
        .insert("f1".into(), wav(8_000));
    let app = app_over(cx, 900., rig, Some("https://a.example"), saved, |_| {});
    // A preview's end is told from the sounds' own thread.
    cx.executor().allow_parking();
    let speaker = Arc::new(Speaker::default());
    app.app.root.update(cx, |root, _| {
        root.inbox.sounds = Some(Sounds::start(speaker.clone()))
    });
    (app, speaker)
}

/// Pumps until `done`; the preview decodes on a thread of its own.
fn until(
    app: &mut App,
    cx: &mut TestAppContext,
    what: &str,
    done: impl Fn(&App, &mut TestAppContext) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !done(app, cx) {
        assert!(Instant::now() < deadline, "no {what}");
        app.pump(cx);
    }
}

/// What the dialog shows: the state and the pick. `None` while it's closed.
fn dialog(app: &App, cx: &mut TestAppContext) -> Option<(EntranceState, Option<String>, bool)> {
    app.app.root.read_with(cx, |root, cx| {
        let view = root.server_root.read(cx).entrance_dialog()?.read(cx);
        Some((
            view.view().state,
            view.view().selected.clone(),
            view.playing(),
        ))
    })
}

fn press(app: &mut App, cx: &mut TestAppContext, event: EntranceDialogEvent) {
    let view = app.app.root.read_with(cx, |root, cx| {
        root.server_root
            .read(cx)
            .entrance_dialog()
            .expect("the dialog")
            .clone()
    });
    view.update(cx, |_, cx| cx.emit(event));
    app.pump(cx);
}

fn shell_event(app: &mut App, cx: &mut TestAppContext, event: ShellEvent) {
    let shell = app
        .app
        .root
        .read_with(cx, |root, _| root.shell.clone())
        .expect("the shell");
    shell.update(cx, |_, cx| cx.emit(event));
    app.pump(cx);
}

fn open(app: &mut App, cx: &mut TestAppContext) {
    let community_id = "comm".into();
    shell_event(app, cx, ShellEvent::OpenEntranceSound { community_id });
    until(app, cx, "the dialog's sounds", |app, cx| {
        dialog(app, cx).is_some_and(|(state, ..)| state == EntranceState::Ready)
    });
}

fn previewing(app: &App, cx: &mut TestAppContext) -> bool {
    app.app.root.read_with(cx, |root, _| root.sound_preview().0)
}

/// Presses Play and waits for the sound to start.
fn play(app: &mut App, cx: &mut TestAppContext) {
    let before = app.app.root.read_with(cx, |root, _| root.sound_preview().1);
    press(app, cx, EntranceDialogEvent::Play("f1".into()));
    until(app, cx, "a preview", |app, cx| {
        app.app.root.read_with(cx, |root, _| root.sound_preview().1) > before
    });
    assert!(previewing(app, cx));
}

fn stopped(app: &App, cx: &mut TestAppContext) {
    assert!(!previewing(app, cx), "the preview still plays");
    assert!(dialog(app, cx).is_none_or(|(.., playing)| !playing));
}

#[gpui_kit::test]
fn a_pick_is_saved_and_a_refused_one_goes_back(cx: &mut TestAppContext) {
    let (mut app, _) = entrance_app(cx, |_| {});
    open(&mut app, cx);
    assert_eq!(dialog(&app, cx).unwrap().1.as_deref(), Some(S1));
    app.core.backend.w4.answer("set_entrance", choice(None));
    // What the server answers from now on.
    app.core.backend.w4.answer("entrance", choice(None));
    press(&mut app, cx, EntranceDialogEvent::Pick(None));
    until(&mut app, cx, "the save", |app, _| {
        app.core.backend.w4.count("set_entrance") == 1
    });
    assert_eq!(dialog(&app, cx).unwrap().1, None);

    app.core.backend.w4.script_error(
        "set_entrance",
        common::api_error(
            403,
            semaphore_wire::enums::ErrorCode::Unknown("FORBIDDEN".into()),
            "no",
        ),
    );
    press(&mut app, cx, EntranceDialogEvent::Pick(Some(S1.into())));
    until(&mut app, cx, "the refusal", |app, cx| {
        app.app.root.read_with(cx, |root, cx| {
            let view = root.server_root.read(cx).entrance_dialog().unwrap();
            view.read(cx).view().error.is_some()
        })
    });
    assert_eq!(dialog(&app, cx).unwrap().1, None, "back to the old value");
}

/// Pumps until the button reads Play again with nothing playing.
fn ends(app: &mut App, cx: &mut TestAppContext) {
    until(app, cx, "the preview's end", |app, cx| {
        !previewing(app, cx) && dialog(app, cx).is_some_and(|(.., playing)| !playing)
    });
}

fn playing(app: &mut App, cx: &mut TestAppContext) -> bool {
    app.pump(cx);
    previewing(app, cx) && dialog(app, cx).is_some_and(|(.., playing)| playing)
}

#[gpui_kit::test]
fn a_short_sound_is_heard_whole_however_slowly_the_output_opens(cx: &mut TestAppContext) {
    let (mut app, speaker) = entrance_app(cx, |_| {});
    app.core
        .backend
        .files
        .lock()
        .unwrap()
        .insert("f1".into(), wav(500));
    open(&mut app, cx);
    let release = speaker.open_slowly();
    play(&mut app, cx);
    cx.executor().advance_clock(Duration::from_secs(10));
    assert!(playing(&mut app, cx), "a clock ended it before it began");
    release.send(()).expect("the output waits");
    speaker.wait_open();
    let heard = speaker.pull(500 * MS, 100);
    assert!(all_at(&heard, 1_000), "all of it");
    // The device is 100 ms behind what it was given: that much is still to be heard.
    speaker.pull(100 * MS, 100);
    assert!(playing(&mut app, cx), "the tail is cut");
    speaker.pull(10 * MS, 100);
    ends(&mut app, cx);
}

#[gpui_kit::test]
fn a_preview_lasts_six_seconds_at_most(cx: &mut TestAppContext) {
    let (mut app, speaker) = entrance_app(cx, |_| {});
    open(&mut app, cx);
    play(&mut app, cx);
    speaker.wait_open();
    let heard = speaker.pull(6_000 * MS, 0);
    assert!(all_at(&heard, 1_000));
    assert!(playing(&mut app, cx), "not cut before six seconds");
    let after = speaker.pull(10 * MS, 0);
    assert!(after.iter().all(|sample| *sample == 0), "cut at six");
    ends(&mut app, cx);
}

#[gpui_kit::test]
fn the_preview_stops_on_stop_on_a_pick_and_on_close(cx: &mut TestAppContext) {
    let (mut app, _) = entrance_app(cx, |_| {});
    open(&mut app, cx);

    play(&mut app, cx);
    press(&mut app, cx, EntranceDialogEvent::Stop);
    stopped(&app, cx);

    play(&mut app, cx);
    app.core.backend.w4.answer("set_entrance", choice(None));
    press(&mut app, cx, EntranceDialogEvent::Pick(None));
    stopped(&app, cx);

    play(&mut app, cx);
    press(&mut app, cx, EntranceDialogEvent::Close);
    assert!(dialog(&app, cx).is_none());
    stopped(&app, cx);
}

#[gpui_kit::test]
fn the_preview_plays_on_the_chosen_speaker_at_the_soundboard_volume(cx: &mut TestAppContext) {
    let (mut app, speaker) = entrance_app(cx, |settings| {
        settings.voice.soundboard_volume = 50;
        settings.voice.output_device = Some("spk-1".into());
    });
    open(&mut app, cx);
    play(&mut app, cx);
    speaker.wait_open();
    assert_eq!(*speaker.opened.lock().unwrap(), [Some("spk-1".to_owned())]);
    let heard = speaker.pull(10 * MS, 0);
    assert!(all_at(&heard, 500), "{:?}", &heard[..4]);
}

#[gpui_kit::test]
fn a_stopped_preview_stays_stopped_when_its_download_lands(cx: &mut TestAppContext) {
    let (mut app, _) = entrance_app(cx, |_| {});
    open(&mut app, cx);
    let (release, held) = tokio::sync::oneshot::channel();
    app.core
        .backend
        .w4
        .gates
        .lock()
        .unwrap()
        .insert("file", held);
    press(&mut app, cx, EntranceDialogEvent::Play("f1".into()));
    assert!(dialog(&app, cx).unwrap().2);
    press(&mut app, cx, EntranceDialogEvent::Stop);
    release.send(()).expect("the download waits");
    // Nothing is to happen, so there is nothing to wait for: decoding gets two seconds.
    let end = Instant::now() + Duration::from_secs(2);
    while Instant::now() < end {
        app.pump(cx);
    }
    assert_eq!(
        app.app.root.read_with(cx, |root, _| root.sound_preview().1),
        0
    );
    stopped(&app, cx);
}

#[gpui_kit::test]
fn the_preview_stops_when_what_the_dialog_offers_changes_by_itself(cx: &mut TestAppContext) {
    // Another device picks None.
    let (mut app, _) = entrance_app(cx, |_| {});
    open(&mut app, cx);
    play(&mut app, cx);
    app.core.backend.w4.answer("set_entrance", choice(None));
    app.core.backend.w4.answer("entrance", choice(None));
    app.runtime
        .block_on(app.core.core.set_entrance_sound("comm".into(), None))
        .expect("saved");
    app.pump(cx);
    assert_eq!(dialog(&app, cx).unwrap().1, None);
    stopped(&app, cx);
}

#[gpui_kit::test]
fn the_preview_stops_when_the_right_is_lost(cx: &mut TestAppContext) {
    use common::w5b::{role_json, user_roles_json};
    let (mut app, _) = entrance_app(cx, |_| {});
    open(&mut app, cx);
    play(&mut app, cx);
    app.core.backend.w5b.answer(
        "my_roles comm",
        user_roles_json(common::ME, "comm", &[role_json("member", 1, &["SPEAK"])]),
    );
    app.core.core.ingest(common::event(
        "roleUpdated",
        json!({ "communityId": "comm", "roleId": "member", "roleName": "member" }),
    ));
    until(&mut app, cx, "the lost right", |app, cx| {
        dialog(app, cx).is_some_and(|(state, ..)| state == EntranceState::NoRight)
    });
    stopped(&app, cx);
}

#[gpui_kit::test]
fn stop_goes_when_leaving_the_communitys_settings_drops_the_download(cx: &mut TestAppContext) {
    let (mut app, _) = entrance_app(cx, |_| {});
    app.go(cx, "/community/comm/edit");
    assert!(
        app.app
            .root
            .read_with(cx, |root, cx| root.community_settings_open(cx).is_some()),
        "in the settings"
    );
    open(&mut app, cx);
    let (_release, held) = tokio::sync::oneshot::channel();
    app.core
        .backend
        .w4
        .gates
        .lock()
        .unwrap()
        .insert("file", held);
    press(&mut app, cx, EntranceDialogEvent::Play("f1".into()));
    assert!(dialog(&app, cx).unwrap().2);
    app.go(cx, &format!("/community/comm/channel/{CHANNEL}"));
    assert!(dialog(&app, cx).is_some(), "the same community");
    stopped(&app, cx);
}

#[gpui_kit::test]
fn stop_goes_when_the_output_fails_to_open_or_dies(cx: &mut TestAppContext) {
    let (mut app, speaker) = entrance_app(cx, |_| {});
    open(&mut app, cx);
    speaker.broken.store(true, Ordering::Relaxed);
    press(&mut app, cx, EntranceDialogEvent::Play("f1".into()));
    until(&mut app, cx, "an open", |_, _| {
        !speaker.opened.lock().unwrap().is_empty()
    });
    ends(&mut app, cx);

    speaker.broken.store(false, Ordering::Relaxed);
    play(&mut app, cx);
    speaker.wait_open();
    let died = speaker.died.lock().unwrap().clone().expect("a stream");
    died("unplugged".into());
    ends(&mut app, cx);
}

#[gpui_kit::test]
fn opening_the_dialog_again_forgets_the_last_save_error(cx: &mut TestAppContext) {
    let (mut app, _) = entrance_app(cx, |_| {});
    open(&mut app, cx);
    app.core.backend.w4.script_error(
        "set_entrance",
        common::api_error(
            403,
            semaphore_wire::enums::ErrorCode::Unknown("FORBIDDEN".into()),
            "no",
        ),
    );
    let failed = |app: &App, cx: &mut TestAppContext| {
        app.app.root.read_with(cx, |root, cx| {
            let view = root.server_root.read(cx).entrance_dialog().unwrap();
            view.read(cx).view().error.is_some()
        })
    };
    press(&mut app, cx, EntranceDialogEvent::Pick(None));
    until(&mut app, cx, "the refusal", |app, cx| failed(app, cx));
    press(&mut app, cx, EntranceDialogEvent::Close);
    open(&mut app, cx);
    assert!(!failed(&app, cx));
}

#[gpui_kit::test]
fn another_community_and_a_lost_one_close_the_dialog_and_its_preview(cx: &mut TestAppContext) {
    let (mut app, _) = entrance_app(cx, |_| {});
    open(&mut app, cx);
    play(&mut app, cx);
    shell_event(&mut app, cx, ShellEvent::Navigated(Route::Friends));
    assert!(dialog(&app, cx).is_none());
    stopped(&app, cx);

    open(&mut app, cx);
    play(&mut app, cx);
    let server = app
        .app
        .root
        .read_with(cx, |root, _| root.server_root.clone());
    server.update(cx, |server, cx| {
        server.entrance_on_core(
            &CoreEvent::CommunityRemoved {
                community_id: "comm".into(),
                name: "Comm".into(),
                cause: RemovalCause::Left,
            },
            cx,
        )
    });
    app.pump(cx);
    assert!(dialog(&app, cx).is_none());
    stopped(&app, cx);
}

#[gpui_kit::test]
fn the_soundboards_button_opens_it_for_the_calls_community(cx: &mut TestAppContext) {
    let (mut app, _) = entrance_app(cx, |_| {});
    app.core.core.channels("comm".into());
    app.pump(cx);
    app.runtime
        .block_on(app.core.core.join_voice(CHANNEL.into()))
        .expect("joined");
    let call = *app.core.media.last_call.lock().unwrap();
    app.core.core.ingest_media(
        call,
        VoiceView {
            status: VoiceStatus::Connected,
            ..Default::default()
        },
    );
    app.pump(cx);
    cx.update_window(app.app.window, |_, window, cx| {
        app.app.root.update(cx, |root, cx| {
            root.toggle_soundboard(true, cx);
            assert!(root.soundboard_bar(cx).entrance);
            // What the soundboard's button asks for.
            root.voice_request(VoiceRequest::OpenEntranceSound, window, cx);
            assert!(!root.soundboard_bar(cx).open, "the board closes");
        })
    })
    .expect("window");
    app.pump(cx);
    assert!(dialog(&app, cx).is_some());
    assert_eq!(app.core.core.voice().status, VoiceStatus::Connected);
}

#[gpui_kit::test]
fn the_listeners_switch_is_saved_and_reaches_core(cx: &mut TestAppContext) {
    let (mut app, _) = entrance_app(cx, |settings| settings.voice.entrance_sounds = false);
    assert!(!app.core.core.entrance_sounds_on(), "handed over at start");
    app.app.root.update(cx, |root, cx| {
        root.open_settings(SettingsTab::VoiceVideo, cx)
    });
    app.pump(cx);
    let voice = app.app.root.read_with(cx, |root, cx| {
        let screen = root.account.settings.as_ref().expect("settings");
        screen.read(cx).voice()
    });
    let mut state = voice.read_with(cx, |voice, _| voice.state().clone());
    assert!(!state.entrance_sounds);
    state.entrance_sounds = true;
    voice.update(cx, |_, cx| cx.emit(VoiceSettingsEvent::Changed(state)));
    app.pump(cx);
    let saved = app
        .app
        .root
        .read_with(cx, |root, _| root.settings.get().voice.entrance_sounds);
    assert!(saved);
    assert!(app.core.core.entrance_sounds_on());
}
