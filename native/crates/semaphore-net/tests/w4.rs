//! W4 over the real transports: DM calls and the incoming call, server mute, kick, the
//! soundboard, the replay buffer, captures and clips, by `Core` on `HttpBackend` and
//! `SocketRealtime` against `semaphore-fake-server`'s showcase. The media engine is a stand-in that
//! connects at once; what it would report is handed to `Core::ingest_media` by the test.

mod common;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use common::until;
use semaphore_core::lifecycle::ConnectionState;
use semaphore_core::model::{
    CaptureRequest, ClipDestination, ClipUpload, ClipUploadEnd, LoadState, LocalMediaView,
    LocalShare, MediaDiagnostics, ReplayClipResult, ReplayMinutes, ReplayState, ScreenShareRequest,
    SessionState, ShareTracks, SoundCue, VideoDemand, VoiceRoom, VoiceStatus, VoiceView,
    WatchedStream,
};
use semaphore_core::platform::{
    Clock, CoreError, CoreEvent, EventSink, MediaEngine, MicStart, ScreenShareStarted, SecretStore,
};
use semaphore_core::{Core, Services};
use semaphore_fake_server::{FakeServer, Record, ScenarioSource, entity_uuid};
use semaphore_net::Timeouts;
use semaphore_net::socket::SocketConfig;
use semaphore_net::{ClientInfo, HttpBackend, SocketRealtime};

fn id(readable: &str) -> String {
    entity_uuid(readable)
}

#[derive(Default)]
struct MemSecrets(Mutex<HashMap<String, String>>);

impl SecretStore for MemSecrets {
    fn load(&self, key: String) -> Result<Option<String>, CoreError> {
        Ok(self.0.lock().unwrap().get(&key).cloned())
    }
    fn save(&self, key: String, value: String) -> Result<(), CoreError> {
        self.0.lock().unwrap().insert(key, value);
        Ok(())
    }
    fn delete(&self, key: String) -> Result<(), CoreError> {
        self.0.lock().unwrap().remove(&key);
        Ok(())
    }
}

struct WallClock;
impl Clock for WallClock {
    fn now_ms(&self) -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_millis() as u64)
    }
}

#[derive(Default)]
struct Recorder(Mutex<Vec<CoreEvent>>);
impl EventSink for Recorder {
    fn on_event(&self, event: CoreEvent) {
        self.0.lock().unwrap().push(event);
    }
}

impl Recorder {
    fn cues(&self) -> Vec<SoundCue> {
        self.0
            .lock()
            .unwrap()
            .iter()
            .filter_map(|event| match event {
                CoreEvent::Sound { cue } => Some(*cue),
                _ => None,
            })
            .collect()
    }
}

/// Connects at once and remembers what it was asked; a share starts without audio.
#[derive(Default)]
struct StandInMedia {
    calls: Mutex<Vec<String>>,
    last_call: Mutex<u64>,
    sounds: Mutex<Vec<(String, Vec<u8>)>>,
}

#[async_trait]
impl MediaEngine for StandInMedia {
    async fn connect(&self, url: String, _token: String, call: u64) -> Result<(), CoreError> {
        self.calls.lock().unwrap().push(format!("connect {url}"));
        *self.last_call.lock().unwrap() = call;
        Ok(())
    }
    async fn disconnect(&self) {
        self.calls.lock().unwrap().push("disconnect".into());
    }
    fn set_muted(&self, _muted: bool) {}
    fn set_deafened(&self, _deafened: bool) {}
    fn set_channel_bitrate(&self, _kbps: Option<u32>) {}
    fn set_video_demands(&self, _demands: Vec<VideoDemand>) {}
    async fn start_screen_share(
        &self,
        _request: ScreenShareRequest,
    ) -> Result<ScreenShareStarted, CoreError> {
        Ok(ScreenShareStarted {
            audio: None,
            codec: semaphore_core::model::ShareVideoCodec::H264,
            vp8_reason: None,
        })
    }
    async fn play_soundboard(&self, sound_id: String, bytes: Vec<u8>) -> Result<(), CoreError> {
        self.sounds.lock().unwrap().push((sound_id, bytes));
        Ok(())
    }
    fn set_room_muted(&self) {}
    fn start_with(&self, _call: u64, _start: MicStart) {}
    fn set_watched_streams(&self, _watched: Vec<WatchedStream>) {}
    fn connectivity_changed(&self, _available: bool) {}
    async fn set_camera(&self, _on: bool) -> Result<(), CoreError> {
        Ok(())
    }
    async fn stop_screen_share(&self) {}
    fn stop_soundboard(&self) {}
    fn plays_sound_events(&self) -> bool {
        false
    }
    async fn play_sound_event(
        &self,
        _play_id: String,
        _identity: String,
        _file_id: String,
        _bytes: Vec<u8>,
        _start_within_ms: u64,
    ) -> Result<Option<u32>, CoreError> {
        Ok(None)
    }
    fn stop_sound_event(&self, _play_id: String) {}
    fn set_soundboard_volume(&self, _percent: u32) {}
    fn set_soundboard_muted(&self, _identity: String, _muted: bool) {}
    fn can_send_soundboard_track(&self) -> bool {
        false
    }
    fn set_participant_volume(&self, _identity: String, _percent: u32) {}
    fn set_screen_share_volume(&self, _identity: String, _percent: u32) {}
    async fn diagnostics(&self) -> Option<MediaDiagnostics> {
        None
    }
}

struct Client {
    backend: HttpBackend,
    core: Core,
    events: Arc<Recorder>,
    media: Arc<StandInMedia>,
}

impl Client {
    /// What the engine would report while our share is published, with its video track's sid.
    fn report_share(&self, video_sid: &str) {
        let call = *self.media.last_call.lock().unwrap();
        self.core.ingest_media(
            call,
            VoiceView {
                status: VoiceStatus::Connected,
                local: LocalMediaView {
                    screen: LocalShare::On,
                    may_share: true,
                    may_speak: true,
                    screen_tracks: Some(ShareTracks {
                        video_sid: video_sid.into(),
                        audio_sid: None,
                    }),
                    ..LocalMediaView::default()
                },
                ..VoiceView::default()
            },
        );
    }
}

async fn signed_in(server: &FakeServer) -> Client {
    signed_in_as(server, "me").await
}

/// Signed in as `username`, which `FakeServer::sign_in_as` maps to a scenario user.
async fn signed_in_as(server: &FakeServer, username: &str) -> Client {
    let backend = HttpBackend::new(Arc::new(MemSecrets::default()), ClientInfo::desktop());
    client_over(server, username, backend).await
}

/// Signed in over a backend with its own `timeouts`.
async fn signed_in_with(server: &FakeServer, timeouts: Timeouts) -> Client {
    let secrets = Arc::new(MemSecrets::default());
    let backend = HttpBackend::with_timeouts(secrets, timeouts, ClientInfo::desktop());
    client_over(server, "me", backend).await
}

async fn client_over(server: &FakeServer, username: &str, backend: HttpBackend) -> Client {
    let mut config = SocketConfig::new("unused");
    config.reconnect_delay = Duration::from_millis(50);
    let realtime = SocketRealtime::new(config, backend.clone());
    let events = Arc::new(Recorder::default());
    let media = Arc::new(StandInMedia::default());
    let core = Core::with_services(
        Arc::new(WallClock),
        events.clone(),
        Services {
            backend: Arc::new(backend.clone()),
            realtime: realtime.clone(),
            media: Some(media.clone()),
        },
    );
    realtime.attach(core.clone());
    let driver = core.clone();
    tokio::spawn(async move { driver.drive().await });
    core.sign_in(server.base_url(), username.into(), "pw".into())
        .await
        .unwrap();
    until("sign-in", || {
        matches!(core.session(), SessionState::SignedIn { .. })
    })
    .await;
    until("the socket", || {
        core.connection() == ConnectionState::Connected
    })
    .await;
    Client {
        backend,
        core,
        events,
        media,
    }
}

async fn server() -> FakeServer {
    FakeServer::start(ScenarioSource::Named("showcase"))
        .await
        .expect("the scenario loads")
}

fn count(server: &FakeServer, operation: &str) -> usize {
    server
        .requests()
        .into_iter()
        .filter(
            |record| matches!(record, Record::Http { operation: Some(op), .. } if *op == operation),
        )
        .count()
}

/// The statuses the fake answered `operation` with, in order.
fn statuses(server: &FakeServer, operation: &str) -> Vec<u16> {
    server
        .requests()
        .into_iter()
        .filter_map(|record| match record {
            Record::Http {
                operation: Some(op),
                status,
                ..
            } if op == operation => Some(status),
            _ => None,
        })
        .collect()
}

fn participants(core: &Core) -> Vec<String> {
    let mut ids: Vec<String> = core
        .voice()
        .participants
        .iter()
        .map(|participant| participant.identity.clone())
        .collect();
    ids.sort();
    ids
}

// --- DM calls and the incoming call ---

#[tokio::test]
async fn a_dm_call_rings_is_answered_and_ends_when_the_caller_leaves() {
    let server = server().await;
    let client = signed_in(&server).await;
    let core = &client.core;
    let dm = id("dm-priya");
    assert!(server.dm_call_join(&dm, &id("u-priya")));
    until("the ring", || core.incoming_call().is_some()).await;
    let call = core.incoming_call().unwrap();
    assert_eq!(call.dm_group_id, dm);
    assert_eq!(call.caller.id, id("u-priya"));
    assert_eq!(call.group_name, "pri");

    core.accept_incoming_call().await.unwrap();
    assert_eq!(core.incoming_call(), None);
    let voice = core.voice();
    assert_eq!(voice.status, VoiceStatus::Connected);
    assert_eq!(
        voice.room,
        Some(VoiceRoom::Dm {
            dm_group_id: dm.clone()
        })
    );
    assert_eq!(
        statuses(&server, "LivekitController_generateDmToken"),
        [201]
    );
    assert_eq!(
        statuses(&server, "DmVoicePresenceController_refreshDmPresence"),
        [201]
    );
    assert_eq!(count(&server, "VoicePresenceController_joinPresence"), 0);
    // The refresh listed me; the call's presence names us both.
    until("both in the call", || {
        participants(core) == vec![id("me"), id("u-priya")]
    })
    .await;
    core.refresh_voice_presence().await;
    assert_eq!(
        count(&server, "DmVoicePresenceController_refreshDmPresence"),
        2
    );

    assert!(server.dm_call_leave(&dm, &id("u-priya")));
    until("the call ending", || {
        client.events.cues().contains(&SoundCue::CallEnded)
    })
    .await;
    assert_eq!(participants(core), vec![id("me")]);
    let cues = client.events.cues();
    assert_eq!(
        cues,
        [
            SoundCue::IncomingRingStart,
            SoundCue::IncomingRingStop,
            SoundCue::Connected,
            SoundCue::CallEnded
        ]
    );
    core.leave_voice().await.unwrap();
    assert_eq!(count(&server, "VoicePresenceController_leavePresence"), 0);
}

#[tokio::test]
async fn deafening_in_a_dm_call_goes_to_the_dm_presence_route() {
    let server = server().await;
    let client = signed_in(&server).await;
    let dm = id("dm-priya");
    client.core.join_dm_call(dm.clone()).await.unwrap();

    client.core.set_deafened(true).await.unwrap();
    assert!(client.core.voice().deafened);
    // The server hears from the background.
    until("the deafen request", || {
        !statuses(&server, "DmVoicePresenceController_updateDmDeafenState").is_empty()
    })
    .await;
    assert_eq!(
        statuses(&server, "DmVoicePresenceController_updateDmDeafenState"),
        [201]
    );
    assert_eq!(
        count(&server, "VoicePresenceController_updateDeafenState"),
        0,
        "the channel's route is not the DM call's"
    );
}

#[tokio::test]
async fn the_ring_stops_when_the_caller_gives_up() {
    let server = server().await;
    let client = signed_in(&server).await;
    let dm = id("dm-marcus");
    server.dm_call_join(&dm, &id("u-marcus"));
    until("the ring", || client.core.incoming_call().is_some()).await;
    until("the call's presence read", || {
        count(&server, "DmVoicePresenceController_getDmPresence") == 1
    })
    .await;
    server.dm_call_leave(&dm, &id("u-marcus"));
    until("the ring to stop", || client.core.incoming_call().is_none()).await;
}

#[tokio::test]
async fn every_ringing_callee_stops_when_the_caller_hangs_up_before_anyone_answers() {
    let server = server().await;
    server.sign_in_as("aiko", &id("u-aiko"));
    let me = signed_in(&server).await;
    let aiko = signed_in_as(&server, "aiko").await;
    let dm = id("dm-launch");
    assert!(server.dm_call_join(&dm, &id("u-samira")));
    until("both rings", || {
        me.core.incoming_call().is_some() && aiko.core.incoming_call().is_some()
    })
    .await;
    assert_eq!(me.core.incoming_call().unwrap().caller.id, id("u-samira"));

    // Nobody answers: the caller hangs up, and the call's presence empties.
    assert!(server.dm_call_leave(&dm, &id("u-samira")));
    until("both rings to stop", || {
        me.core.incoming_call().is_none() && aiko.core.incoming_call().is_none()
    })
    .await;
    for client in [&me, &aiko] {
        let cues = client.events.cues();
        assert!(
            cues.contains(&SoundCue::IncomingRingStart),
            "it rang: {cues:?}"
        );
        assert!(
            cues.contains(&SoundCue::IncomingRingStop),
            "the ring stopped: {cues:?}"
        );
        assert_eq!(client.core.voice().room, None, "nobody answered");
    }
}

#[tokio::test]
async fn the_ring_stops_when_another_of_my_devices_answers() {
    let server = server().await;
    let client = signed_in(&server).await;
    let dm = id("dm-launch");
    server.dm_call_join(&dm, &id("u-samira"));
    // Not listed yet: named after the caller, then by the group's own name once the list is in.
    until("the ring", || client.core.incoming_call().is_some()).await;
    until("the group's name", || {
        client.core.incoming_call().unwrap().group_name == "Launch crew 🚀"
    })
    .await;
    // My other device joins: presence names me.
    server.dm_call_join(&dm, &id("me"));
    until("the ring to stop", || client.core.incoming_call().is_none()).await;
    assert!(client.core.voice().room.is_none(), "this device stays out");
}

#[tokio::test]
async fn a_call_i_start_does_not_ring_me() {
    let server = server().await;
    let client = signed_in(&server).await;
    let dm = id("dm-grace");
    client.core.join_dm_call(dm.clone()).await.unwrap();
    // The real backend sends dmVoiceCallStarted to the whole group, the caller included. The
    // socket keeps order, so once grace's join is in, so is that start.
    server.dm_call_join(&dm, &id("u-grace"));
    until("grace in the call", || {
        participants(&client.core).contains(&id("u-grace"))
    })
    .await;
    assert_eq!(client.core.incoming_call(), None);
    assert!(!client.events.cues().contains(&SoundCue::IncomingRingStart));
    assert!(client.events.cues().contains(&SoundCue::UserJoined));
}

#[tokio::test]
async fn a_decline_over_the_real_transports_ends_the_callers_one_to_one_call() {
    let server = server().await;
    server.sign_in_as("pri", &id("u-priya"));
    let caller = signed_in(&server).await;
    let callee = signed_in_as(&server, "pri").await;
    let dm = id("dm-priya");
    caller.core.join_dm_call(dm.clone()).await.unwrap();
    until("the ring", || callee.core.incoming_call().is_some()).await;
    assert_eq!(caller.core.voice().status, VoiceStatus::Connected);

    callee.core.decline_incoming_call();
    assert_eq!(
        callee.core.incoming_call(),
        None,
        "the ring stops here at once"
    );
    until("the caller's call to end", || {
        caller.core.voice().status == VoiceStatus::Disconnected
    })
    .await;
    assert_eq!(caller.core.voice().room, None);
    assert!(
        caller
            .media
            .calls
            .lock()
            .unwrap()
            .iter()
            .any(|call| call == "disconnect"),
        "{:?}",
        caller.media.calls.lock().unwrap()
    );
    assert_eq!(
        statuses(&server, "DmVoicePresenceController_declineDmVoiceCall"),
        [201]
    );
    // The callee's device heard its own decline on the socket too: still nothing ringing.
    until("the callee's ring to stay down", || {
        callee.core.incoming_call().is_none()
    })
    .await;
}

// --- Server mute and kick ---

#[tokio::test]
async fn a_moderator_mutes_someone_and_a_mute_on_me_holds_my_mic() {
    let server = server().await;
    let client = signed_in(&server).await;
    let core = &client.core;
    let squad = id("vc-squad");
    core.join_voice(squad.clone()).await.unwrap();
    until("the squad listed", || participants(core).len() == 3).await;

    core.server_mute(id("u-marcus"), true).await.unwrap();
    assert_eq!(
        statuses(&server, "LivekitController_muteParticipant"),
        [201]
    );
    until("marcus muted", || {
        core.voice()
            .participants
            .iter()
            .any(|p| p.identity == id("u-marcus") && p.server_muted && p.muted)
    })
    .await;
    // Myself: refused by rank, with the server's message.
    let error = core.server_mute(id("me"), true).await.unwrap_err();
    assert!(error.to_string().contains("outrank"), "{error}");

    server.server_mute(&squad, &id("me"), true);
    until("my server mute", || core.voice().server_muted).await;
    assert!(core.set_muted(false).await.is_err());
    server.server_mute(&squad, &id("me"), false);
    until("lifted", || !core.voice().server_muted).await;
    core.set_muted(false).await.unwrap();
}

#[tokio::test]
async fn kicking_a_member_sends_the_reason() {
    let server = server().await;
    // W5: kicking needs a role that outranks theirs; `me` is only a Member there.
    server.act_as(&id("c-couch"), None, &["role-community-admin-c-couch"]);
    let client = signed_in(&server).await;
    client
        .core
        .kick_member(id("c-couch"), id("u-kwame"), Some("spam".into()))
        .await
        .unwrap();
    assert_eq!(statuses(&server, "ModerationController_kickUser"), [200]);
}

// --- Soundboard ---

#[tokio::test]
async fn the_soundboard_lists_the_calls_community_and_reads_each_file_once() {
    let server = server().await;
    let client = signed_in(&server).await;
    let core = &client.core;
    let couch = id("c-couch");
    until("couch's channels", || {
        !core.channels(couch.clone()).is_empty()
    })
    .await;
    core.join_voice(id("vc-squad")).await.unwrap();
    until("the soundboard", || {
        core.soundboard(couch.clone()).state == LoadState::Ready
    })
    .await;
    let board = core.soundboard(couch.clone());
    let names: Vec<&str> = board
        .sounds
        .iter()
        .map(|sound| sound.name.as_str())
        .collect();
    assert_eq!(names, ["Airhorn", "Rimshot", "Silence"]);
    let (airhorn, _) = FakeServer::sound_ids(&couch, "Airhorn");
    core.play_sound(airhorn.clone()).await.unwrap();
    core.play_sound(airhorn.clone()).await.unwrap();
    assert_eq!(count(&server, "FileController_getFile"), 1);
    let sounds = client.media.sounds.lock().unwrap().clone();
    assert_eq!(sounds.len(), 2);
    assert_eq!(sounds[0].0, airhorn);
    assert!(sounds[0].1.starts_with(b"ID3"));
}

// --- Replay and clips ---

/// Me in vc-squad's call, sharing, with the buffer running.
async fn recording(server: &FakeServer) -> Client {
    let client = signed_in(server).await;
    let core = &client.core;
    core.join_voice(id("vc-squad")).await.unwrap();
    core.start_screen_share(ScreenShareRequest {
        audio: false,
        ..ScreenShareRequest::default()
    })
    .await
    .unwrap();
    client.report_share("TR_v");
    until("the buffer", || {
        matches!(core.voice().replay, ReplayState::Recording { .. })
    })
    .await;
    assert_eq!(
        statuses(server, "LivekitController_startReplayBuffer"),
        [201]
    );
    client
}

#[tokio::test]
async fn the_buffer_records_previews_captures_everywhere_and_stops_with_the_share() {
    let server = server().await;
    let client = recording(&server).await;
    let core = &client.core;

    assert_eq!(core.replay_session().state, LoadState::Loading);
    until("the session", || {
        core.replay_session().state == LoadState::Ready
    })
    .await;
    assert!(server.emit_segments_ready(3));
    until("three segments", || {
        core.replay_session().total_segments == 3
    })
    .await;
    assert_eq!(core.replay_session().total_seconds, 30);

    let library = core
        .capture_replay(CaptureRequest {
            minutes: ReplayMinutes::One,
            trim: None,
            destination: ClipDestination::Library,
            snapshot_id: None,
            name: None,
        })
        .await
        .unwrap();
    assert_eq!(library.message_id, None);
    let posted = core
        .capture_replay(CaptureRequest {
            minutes: ReplayMinutes::One,
            trim: Some(semaphore_core::model::ReplayTrim {
                start_seconds: 5,
                end_seconds: 25,
            }),
            destination: ClipDestination::Channel {
                channel_id: id("cc-clips"),
            },
            snapshot_id: None,
            name: None,
        })
        .await
        .unwrap();
    assert!(posted.message_id.is_some());
    core.capture_replay(CaptureRequest {
        minutes: ReplayMinutes::Two,
        trim: None,
        destination: ClipDestination::Dm {
            dm_group_id: id("dm-priya"),
        },
        snapshot_id: None,
        name: None,
    })
    .await
    .unwrap();
    assert_eq!(
        statuses(&server, "LivekitController_captureReplay"),
        [201, 201, 201]
    );
    until("the new clips", || core.clips().clips.len() >= 3).await;

    core.stop_screen_share().await.unwrap();
    until("the stop", || {
        count(&server, "LivekitController_stopReplayBuffer") == 1
    })
    .await;
    assert_eq!(core.voice().replay, ReplayState::Off);
}

#[tokio::test]
async fn a_failed_egress_shows_why_and_is_not_restarted() {
    let server = server().await;
    let client = recording(&server).await;
    assert!(server.emit_replay_failed("egress died"));
    until("the failure", || {
        client.core.voice().replay
            == ReplayState::Failed {
                message: "egress died".into(),
            }
    })
    .await;
    client.report_share("TR_v");
    assert_eq!(count(&server, "LivekitController_startReplayBuffer"), 1);
}

#[tokio::test]
async fn the_clip_library_lists_toggles_deletes_and_shares() {
    let server = server().await;
    let (kept, _) = server.seed_clip(&id("me"), false, 30);
    let (gone, _) = server.seed_clip(&id("me"), false, 45);
    let client = signed_in(&server).await;
    let core = &client.core;
    until("the library", || core.clips().clips.len() == 2).await;
    core.set_clip_public(kept.clone(), true).await.unwrap();
    core.rename_clip(kept.clone(), " Last corner ".into())
        .await
        .unwrap();
    until("the new name", || {
        core.clips().clips.iter().any(|clip| {
            clip.id == kept
                && clip.name.as_deref() == Some("Last corner")
                && clip.filename == "Last corner.mp4"
        })
    })
    .await;
    assert!(core.rename_clip(kept.clone(), "  ".into()).await.is_err());
    assert!(
        core.clips()
            .clips
            .iter()
            .any(|clip| clip.id == kept && clip.is_public)
    );
    core.delete_clip(gone.clone()).await.unwrap();
    assert_eq!(core.clips().clips.len(), 1);
    core.share_clip(
        kept.clone(),
        ClipDestination::Channel {
            channel_id: id("cc-clips"),
        },
    )
    .await
    .unwrap();
    core.share_clip(
        kept.clone(),
        ClipDestination::Dm {
            dm_group_id: id("dm-priya"),
        },
    )
    .await
    .unwrap();
    assert_eq!(statuses(&server, "LivekitController_shareClip"), [201, 201]);
    assert!(core.clips().error.is_none());
    // Mine, public, as others see them.
    until("my public clips", || {
        core.user_clips(id("me")).clips.len() == 1
    })
    .await;
}

#[tokio::test]
async fn a_trim_counts_from_the_buffers_start_and_download_only_keeps_nothing() {
    let server = server().await;
    let client = recording(&server).await;
    let core = &client.core;
    // A buffer of 13:20 (80 segments of 10 s).
    assert!(server.emit_segments_ready(80));
    until("the buffer's length", || {
        core.replay_session().total_seconds == 800
    })
    .await;
    let trimmed = |start_seconds, end_seconds| CaptureRequest {
        minutes: ReplayMinutes::One,
        trim: Some(semaphore_core::model::ReplayTrim {
            start_seconds,
            end_seconds,
        }),
        destination: ClipDestination::Library,
        snapshot_id: None,
        name: None,
    };
    // 11:40 to 13:10, with the one-minute preset showing: the range is what's taken.
    let late = core.capture_replay(trimmed(700, 790)).await.unwrap();
    assert_eq!(late.duration_seconds, 90);
    // From the very start: a start of 0 is still a range.
    let early = core.capture_replay(trimmed(0, 20)).await.unwrap();
    assert_eq!(early.duration_seconds, 20);
    // Past the buffer: refused before asking.
    assert!(core.capture_replay(trimmed(790, 810)).await.is_err());
    assert_eq!(
        statuses(&server, "LivekitController_captureReplay"),
        [201, 201]
    );

    let download = core
        .download_replay(ReplayMinutes::Two, None)
        .await
        .unwrap();
    assert_eq!(&download.bytes[4..8], b"ftyp");
    assert_eq!(statuses(&server, "LivekitController_streamReplay"), [200]);
    // The two captures only: the download is kept nowhere.
    until("the library", || core.clips().clips.len() == 2).await;
    let clip = core.clips().clips.remove(0);
    assert_eq!(clip.mime_type, "video/mp4");
    assert!(!clip.has_thumbnail);
}

// --- Join-failure reports ---

/// The web's upload, over the real client: a failed join reaches the server once, with the
/// contract's fields and `platform: native`, and the server's own answer is all it takes.
#[tokio::test]
async fn a_failed_join_reaches_the_server_as_a_native_join_failure_report() {
    let server = server().await;
    let client = signed_in(&server).await;
    let core = &client.core;
    core.set_app_version("0.9.0".into());
    server.fail_route("LivekitController_generateToken", 403, "FORBIDDEN");
    let channel = id("vc-squad");
    assert!(core.join_voice(channel.clone()).await.is_err());
    until("the report", || !server.join_failures().is_empty()).await;
    let reports = server.join_failures();
    assert_eq!(reports.len(), 1);
    let report = &reports[0];
    assert_eq!(report["platform"], "native");
    assert_eq!(report["errorClass"], "permission");
    assert_eq!(report["channelId"], channel);
    assert_eq!(report["isDm"], false);
    assert_eq!(report["appVersion"], "0.9.0");
    assert!(report["os"].is_string(), "{report}");
    assert!(report["message"].is_string(), "{report}");
    assert_eq!(
        statuses(&server, "VoiceDiagnosticsController_reportJoinFailure"),
        [204]
    );
}

/// The buffer previews as a snapshot whose MP4 comes in ranges with the session's token, and a
/// clip is queued and heard of on the socket.
#[tokio::test]
async fn a_buffer_previews_a_snapshot_and_queues_its_clips() {
    let server = server().await;
    let client = recording(&server).await;
    let core = &client.core;
    assert!(server.emit_segments_ready(6));
    until("six chunks", || core.replay_session().total_seconds == 60).await;

    let semaphore_core::model::ReplaySnapshotResult::Ready { snapshot } =
        core.replay_snapshot().await.unwrap()
    else {
        panic!("no snapshot");
    };
    assert_eq!(snapshot.duration_seconds, 60);
    let backend = HttpBackend::new(Arc::new(MemSecrets::default()), ClientInfo::desktop());
    // A backend with no session reads nothing.
    assert!(
        backend
            .snapshot_range(&snapshot.snapshot_id, 0, 9)
            .await
            .is_err()
    );
    let mp4: &[u8] = include_bytes!("../../semaphore-fake-server/fixtures/replay/snapshot.mp4");
    let range = client
        .backend
        .snapshot_range(&snapshot.snapshot_id, 100, 199)
        .await
        .unwrap();
    assert_eq!(range.bytes, &mp4[100..200]);
    assert_eq!(range.size, Some(mp4.len() as u64));

    client.events.0.lock().unwrap().clear();
    let job = core
        .queue_replay_capture(CaptureRequest {
            minutes: ReplayMinutes::One,
            trim: Some(semaphore_core::model::ReplayTrim {
                start_seconds: 10,
                end_seconds: 40,
            }),
            destination: ClipDestination::Library,
            snapshot_id: Some(snapshot.snapshot_id.clone()),
            name: None,
        })
        .await
        .unwrap();
    let semaphore_core::model::QueuedCapture::Queued { job_id: job } = job else {
        panic!("{job:?}");
    };
    assert_eq!(
        statuses(&server, "LivekitController_captureReplayAsync"),
        [202]
    );
    let finished = || {
        client
            .events
            .0
            .lock()
            .unwrap()
            .iter()
            .filter_map(|event| match event {
                CoreEvent::ReplayClipFinished { job_id, result } => {
                    Some((job_id.clone(), result.clone()))
                }
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    until("the clip", || !finished().is_empty()).await;
    let ended = finished();
    assert_eq!(ended.len(), 1);
    assert_eq!(ended[0].0, job);
    let ReplayClipResult::Saved { clip } = &ended[0].1 else {
        panic!("{ended:?}");
    };
    assert_eq!(clip.duration_seconds, 30);
    until("the clip in the library", || {
        core.clips().clips.iter().any(|c| c.id == clip.clip_id)
    })
    .await;

    // Held, then failed: the failure, once.
    server.hold_clip_jobs(true);
    client.events.0.lock().unwrap().clear();
    let job = core
        .queue_replay_capture(CaptureRequest {
            minutes: ReplayMinutes::One,
            trim: None,
            destination: ClipDestination::Library,
            snapshot_id: None,
            name: None,
        })
        .await
        .unwrap();
    let semaphore_core::model::QueuedCapture::Queued { job_id: job } = job else {
        panic!("{job:?}");
    };
    assert_eq!(server.finish_clip_jobs(Some("Encoding failed")), 1);
    until("the failure", || !finished().is_empty()).await;
    assert_eq!(
        finished(),
        [(
            job,
            ReplayClipResult::Failed {
                message: "Encoding failed".into()
            }
        )]
    );
}

// --- Clips the app made itself ---

/// A finished clip on disk, standing in for what the writer makes.
fn clip_file(label: &str) -> std::path::PathBuf {
    use std::sync::atomic::{AtomicU32, Ordering};
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let path = std::env::temp_dir().join(format!(
        "w4-clip-{}-{}-{label}.mp4",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::write(&path, b"not really an mp4").unwrap();
    path
}

fn clip(path: &std::path::Path, destination: ClipDestination) -> ClipUpload {
    ClipUpload {
        path: path.to_owned(),
        size_bytes: std::fs::metadata(path).unwrap().len(),
        title: "Ace round".into(),
        name: Some("Ace round".into()),
        channel_id: Some(id("vc-squad")),
        has_voices: false,
        destination,
    }
}

fn to_channel() -> ClipDestination {
    ClipDestination::Channel {
        channel_id: id("cc-clips"),
    }
}

/// Adds the clip and runs it on its own task.
fn send(core: &Core, upload: ClipUpload) -> (u64, tokio::task::JoinHandle<ClipUploadEnd>) {
    let session = core.clip_session();
    let id = core.add_clip_upload(upload, session).unwrap();
    let core = core.clone();
    (
        id,
        tokio::spawn(async move { core.run_clip_upload(id).await }),
    )
}

async fn ended(task: tokio::task::JoinHandle<ClipUploadEnd>) -> ClipUploadEnd {
    tokio::time::timeout(Duration::from_secs(20), task)
        .await
        .expect("the upload never ended")
        .unwrap()
}

const UPLOAD: &str = "FileUploadController_uploadFile";
const REGISTER: &str = "LivekitController_registerClip";

fn stopped(core: &Core) -> Option<String> {
    core.clip_uploads()
        .first()
        .and_then(|upload| upload.failed.as_ref())
        .map(|error| error.line().to_owned())
}

#[tokio::test]
async fn a_clip_made_here_is_uploaded_registered_and_posted_to_a_channel_and_a_dm() {
    let server = server().await;
    let client = signed_in(&server).await;
    let core = &client.core;
    for (destination, chosen) in [
        (to_channel(), id("cc-clips")),
        (
            ClipDestination::Dm {
                dm_group_id: id("dm-priya"),
            },
            id("dm-priya"),
        ),
    ] {
        let before = server.messages_in(&chosen).len();
        // The call it was recorded in is another room than the one chosen.
        let recorded_in = server.messages_in(&id("vc-squad")).len();
        let path = clip_file("posted");
        let (_, task) = send(core, clip(&path, destination));
        let ClipUploadEnd::Saved {
            message_id: Some(message),
            not_posted: None,
            ..
        } = ended(task).await
        else {
            panic!("not posted");
        };
        let posted = server.messages_in(&chosen);
        assert_eq!(posted.len(), before + 1, "one message, where it was sent");
        assert_eq!(server.messages_in(&id("vc-squad")).len(), recorded_in);
        let message = posted.iter().find(|m| m.id == message).expect("there");
        assert_eq!(message.attachments.len(), 1);
        assert_eq!(message.attachments[0].filename, "Ace round.mp4");
        assert!(!path.exists(), "the clip file goes");
        assert!(core.clip_uploads().is_empty());
    }
    assert_eq!(statuses(&server, UPLOAD), [201, 201]);
    assert_eq!(statuses(&server, REGISTER), [201, 201]);
}

#[tokio::test]
async fn a_lost_answer_registers_the_same_file_again_for_one_clip_and_one_message() {
    let server = server().await;
    let client = signed_in(&server).await;
    let core = &client.core;
    server.lose_clip_answers(1);
    let before = server.messages_in(&id("cc-clips")).len();
    let path = clip_file("lost");
    let (upload, task) = send(core, clip(&path, to_channel()));
    until("the failure", || stopped(core).is_some()).await;
    assert!(path.exists(), "kept for the retry");
    core.retry_clip_upload(upload);
    let ClipUploadEnd::Saved { message_id, .. } = ended(task).await else {
        panic!("not saved");
    };
    assert_eq!(statuses(&server, UPLOAD), [201], "not sent again");
    assert_eq!(statuses(&server, REGISTER), [502, 201]);
    core.clips();
    until("one clip", || core.clips().clips.len() == 1).await;
    let message = server.message(&message_id.expect("posted")).unwrap();
    assert_eq!(message.attachments.len(), 1);
    assert_eq!(server.messages_in(&id("cc-clips")).len(), before + 1);
    assert!(!path.exists());
}

#[tokio::test]
async fn a_busy_server_is_waited_out() {
    let server = server().await;
    let client = signed_in(&server).await;
    server.fail_route_with_retry_after(REGISTER, 503, "INTERNAL", 1000);
    let path = clip_file("busy");
    let (_, task) = send(&client.core, clip(&path, ClipDestination::Library));
    assert!(matches!(ended(task).await, ClipUploadEnd::Saved { .. }));
    assert_eq!(statuses(&server, REGISTER), [503, 201]);
    assert_eq!(statuses(&server, UPLOAD), [201]);
}

#[tokio::test]
async fn a_message_that_does_not_go_leaves_the_clip_saved_with_the_reason() {
    let server = server().await;
    let client = signed_in(&server).await;
    server.clip_not_posted(Some("Slow mode is on."));
    let path = clip_file("slow");
    let (_, task) = send(&client.core, clip(&path, to_channel()));
    let ClipUploadEnd::Saved {
        message_id,
        not_posted,
        ..
    } = ended(task).await
    else {
        panic!("not saved");
    };
    assert_eq!(message_id, None);
    assert_eq!(not_posted.as_deref(), Some("Slow mode is on."));
}

/// The clip's one row, once it has stopped.
async fn stopped_view(core: &Core) -> semaphore_core::model::ClipUploadView {
    until("the failure", || stopped(core).is_some()).await;
    core.clip_uploads().remove(0)
}

#[tokio::test]
async fn a_refused_register_keeps_the_clip_and_says_why() {
    let server = server().await;
    let client = signed_in(&server).await;
    let core = &client.core;
    server.fail_route(REGISTER, 403, "FORBIDDEN");
    let path = clip_file("refused");
    let (upload, _task) = send(core, clip(&path, to_channel()));
    let view = stopped_view(core).await;
    assert!(!view.destination_refused, "not the place");
    assert!(!view.maybe_saved);
    assert!(path.exists(), "kept to download");
    let (file, _held) = core.stopped_clip_file(upload).expect("the file");
    assert_eq!(file, path);
    assert!(core.cancel_clip_upload(upload));
}

#[tokio::test]
async fn a_refused_destination_can_still_go_to_the_library_without_a_second_upload() {
    let server = server().await;
    let client = signed_in(&server).await;
    let core = &client.core;
    let gone = ClipDestination::Channel {
        channel_id: uuid::Uuid::from_u128(99).to_string(),
    };
    let path = clip_file("no-channel");
    let (upload, task) = send(core, clip(&path, gone));
    assert!(stopped_view(core).await.destination_refused);
    core.retry_clip_upload(upload);
    until("the second refusal", || count(&server, REGISTER) == 2).await;
    stopped_view(core).await;
    core.save_clip_to_library(upload);
    let ClipUploadEnd::Saved {
        message_id: None, ..
    } = ended(task).await
    else {
        panic!("not saved to the library");
    };
    assert_eq!(statuses(&server, UPLOAD), [201], "sent once");
    assert_eq!(statuses(&server, REGISTER), [404, 404, 201]);
}

#[tokio::test]
async fn an_upload_the_server_lost_is_sent_again() {
    let server = server().await;
    let client = signed_in(&server).await;
    let core = &client.core;
    server.fail_route(REGISTER, 404, "CLIP_UPLOAD_NOT_FOUND");
    let path = clip_file("gone");
    let (upload, task) = send(core, clip(&path, ClipDestination::Library));
    assert!(!stopped_view(core).await.maybe_saved);
    core.retry_clip_upload(upload);
    assert!(matches!(ended(task).await, ClipUploadEnd::Saved { .. }));
    assert_eq!(statuses(&server, UPLOAD), [201, 201]);
}

#[tokio::test]
async fn after_a_lost_answer_the_file_is_never_sent_again() {
    let server = server().await;
    let client = signed_in(&server).await;
    let core = &client.core;
    let before = server.messages_in(&id("cc-clips")).len();
    server.lose_clip_answers(1);
    let path = clip_file("lost-then-gone");
    let (upload, _task) = send(core, clip(&path, to_channel()));
    assert!(stopped_view(core).await.maybe_saved);
    server.fail_route(REGISTER, 404, "CLIP_UPLOAD_NOT_FOUND");
    core.retry_clip_upload(upload);
    until("the second answer", || count(&server, REGISTER) == 2).await;
    let view = stopped_view(core).await;
    let error = view.failed.expect("stopped");
    assert_eq!(error.line(), "The server no longer has this upload.");
    assert!(!error.retryable);
    assert!(view.maybe_saved);
    core.retry_clip_upload(upload);
    until("the third", || count(&server, REGISTER) == 3).await;
    assert_eq!(count(&server, UPLOAD), 1);
    assert_eq!(server.messages_in(&id("cc-clips")).len(), before + 1);
}

#[tokio::test]
async fn an_upload_over_the_quota_keeps_the_clip() {
    let server = server().await;
    let client = signed_in(&server).await;
    let core = &client.core;
    server.fail_route(UPLOAD, 403, "STORAGE_QUOTA_EXCEEDED");
    let path = clip_file("quota");
    let (_, _task) = send(core, clip(&path, ClipDestination::Library));
    stopped_view(core).await;
    assert!(path.exists());
}

#[tokio::test]
async fn a_limit_lowered_since_sign_in_is_said_as_too_large() {
    let server = server().await;
    let client = signed_in(&server).await;
    let core = &client.core;
    core.probe_server(server.base_url()).await.unwrap();
    server.set_public_setting("maxFileSizeBytes", serde_json::json!(5));
    server.fail_route(UPLOAD, 413, "PAYLOAD_TOO_LARGE");
    let path = clip_file("lowered");
    let (upload, _task) = send(core, clip(&path, ClipDestination::Library));
    stopped_view(core).await;
    assert!(
        stopped(core)
            .unwrap()
            .contains("this server takes files up to"),
        "{:?}",
        stopped(core)
    );
    assert!(path.exists());
    // The next try knows before it sends.
    core.retry_clip_upload(upload);
    stopped_view(core).await;
    assert_eq!(count(&server, UPLOAD), 1);
}

#[tokio::test]
async fn a_clip_being_saved_cannot_be_cancelled() {
    let server = server().await;
    let client = signed_in(&server).await;
    let core = &client.core;
    server.hold_responses(REGISTER, Some(Duration::from_secs(2)));
    let before = server.messages_in(&id("cc-clips")).len();
    let path = clip_file("saving");
    let (upload, task) = send(core, clip(&path, to_channel()));
    until("the register", || server.held_responses() == 1).await;
    assert!(core.clip_uploads()[0].saving);
    assert!(!core.cancel_clip_upload(upload));
    assert_eq!(core.clip_uploads().len(), 1);
    assert!(matches!(ended(task).await, ClipUploadEnd::Saved { .. }));
    assert_eq!(server.messages_in(&id("cc-clips")).len(), before + 1);
}

#[tokio::test]
async fn saving_may_take_longer_than_an_ordinary_answer() {
    let server = server().await;
    let timeouts = Timeouts {
        read: Duration::from_millis(1500),
        ..Timeouts::default()
    };
    let client = signed_in_with(&server, timeouts).await;
    server.hold_responses(REGISTER, Some(Duration::from_secs(4)));
    let path = clip_file("slow-save");
    let (_, task) = send(&client.core, clip(&path, ClipDestination::Library));
    let done = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            if task.is_finished() || stopped(&client.core).is_some() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    });
    done.await.expect("neither saved nor failed");
    assert_eq!(stopped(&client.core), None);
    assert!(matches!(ended(task).await, ClipUploadEnd::Saved { .. }));
}

#[tokio::test]
async fn a_clips_number_is_not_used_again_by_the_next_session() {
    let server = server().await;
    server.sign_in_as("aiko", &id("u-aiko"));
    let client = signed_in(&server).await;
    let core = &client.core;
    let first = core
        .add_clip_upload(clip(&clip_file("one"), to_channel()), core.clip_session())
        .unwrap();
    core.sign_out().await.unwrap();
    core.sign_in(server.base_url(), "aiko".into(), "pw".into())
        .await
        .unwrap();
    let second = core
        .add_clip_upload(clip(&clip_file("two"), to_channel()), core.clip_session())
        .unwrap();
    assert!(second > first, "{first} then {second}");
}

#[tokio::test]
async fn cancelling_stops_the_upload_and_deletes_the_file() {
    let server = server().await;
    let client = signed_in(&server).await;
    let core = &client.core;
    server.hold_responses(UPLOAD, Some(Duration::from_secs(20)));
    let path = clip_file("cancelled");
    let (upload, task) = send(core, clip(&path, to_channel()));
    until("the upload", || server.held_responses() == 1).await;
    core.cancel_clip_upload(upload);
    assert_eq!(ended(task).await, ClipUploadEnd::Cancelled);
    assert!(!path.exists());
    assert!(core.clip_uploads().is_empty());
    assert_eq!(count(&server, REGISTER), 0);
}

#[tokio::test]
async fn signing_out_calls_the_clip_off_and_nothing_goes_as_the_next_account() {
    let server = server().await;
    server.sign_in_as("aiko", &id("u-aiko"));
    let client = signed_in(&server).await;
    let core = &client.core;
    let made_in = core.clip_session();
    server.hold_responses(UPLOAD, Some(Duration::from_secs(20)));
    let path = clip_file("signed-out");
    let (_, task) = send(core, clip(&path, to_channel()));
    until("the upload", || server.held_responses() == 1).await;
    core.sign_out().await.unwrap();
    assert_eq!(ended(task).await, ClipUploadEnd::Cancelled);
    assert!(!path.exists());

    server.hold_responses(UPLOAD, None);
    core.sign_in(server.base_url(), "aiko".into(), "pw".into())
        .await
        .unwrap();
    // A clip made before, handed over now.
    let late = clip_file("late");
    assert!(
        core.add_clip_upload(clip(&late, to_channel()), made_in)
            .is_err()
    );
    assert!(!late.exists());
    assert!(core.clip_uploads().is_empty());
    assert_eq!(count(&server, REGISTER), 0);
}

#[tokio::test]
async fn a_server_without_the_route_is_said_so_and_takes_no_more() {
    let server = server().await;
    let client = signed_in(&server).await;
    let core = &client.core;
    assert!(core.takes_clip_uploads());
    server.set_old_server(true);
    let path = clip_file("old-pod");
    let (upload, _task) = send(core, clip(&path, ClipDestination::Library));
    until("the failure", || stopped(core).is_some()).await;
    assert_eq!(
        stopped(core).as_deref(),
        Some("Update the server to save clips there.")
    );
    assert!(!core.takes_clip_uploads());
    // Updated since: asking again finds the route.
    server.set_old_server(false);
    core.refresh_clip_server().await;
    assert!(core.takes_clip_uploads());
    core.cancel_clip_upload(upload);
}

#[tokio::test]
async fn an_older_server_and_a_small_size_limit_are_known_before_anything_is_sent() {
    let server = server().await;
    server.set_public_setting("apiLevel", serde_json::json!(1));
    server.set_public_setting("maxFileSizeBytes", serde_json::json!(1024 * 1024));
    let client = signed_in(&server).await;
    let core = &client.core;
    core.probe_server(server.base_url()).await.unwrap();
    assert!(!core.takes_clip_uploads());
    assert_eq!(core.clip_too_large(1024 * 1024), None);
    assert_eq!(
        core.clip_too_large(1024 * 1024 + 1).as_deref(),
        Some("This clip is 2 MB, and this server takes files up to 1 MB. Download it, or trim it.")
    );
}
