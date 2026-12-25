//! A share started while the previous negotiation is ending still reaches the others (#1601,
//! livekit/rust-sdks#1748), through a real SFU.
//!
//!   native/crates/semaphore-media-livekit/proof/test-voice.sh
//!
//! The moment is a few microseconds wide, so the vendored `livekit`'s test hook holds the finished
//! negotiation task back (`third_party/PATCHES.md`). It is process-wide, which is why this test has
//! its own file. Skips, loudly, without `LK_URL`.

#[path = "../examples/common/token.rs"]
mod token;

use livekit::rtc_engine::negotiation_gap;
use semaphore_core::model::{ScreenShareRequest, ShareResolution};
use semaphore_core::platform::MediaEngine;
use semaphore_media_livekit::audio::apm::AudioProcessing;
use semaphore_media_livekit::audio::virtual_io::VirtualIo;
use semaphore_media_livekit::testing::{FakeSystemAudio, FakeVideoSources};
use semaphore_media_livekit::{EngineOptions, LiveKitEngine};
use std::sync::Arc;
use std::time::Duration;

/// Longer than it takes to join and start sharing, so the share's negotiation request lands while
/// the microphone's negotiation task is still there.
const GAP: Duration = Duration::from_secs(2);
const SEEN_WITHIN: Duration = Duration::from_secs(8);

async fn join(url: &str, room: &str, identity: &str) -> LiveKitEngine {
    let engine = LiveKitEngine::new(EngineOptions {
        audio_io: Arc::new(VirtualIo::new()),
        processing: AudioProcessing::OFF,
        video_sources: Arc::new(FakeVideoSources::default()),
        system_audio: Some(Arc::new(FakeSystemAudio::default())),
        ..EngineOptions::default()
    });
    engine.set_openh264(false);
    engine
        .connect(
            url.to_owned(),
            token::dev_token(room, identity, identity),
            1,
        )
        .await
        .expect("joins");
    engine
}

#[tokio::test(flavor = "multi_thread")]
async fn a_share_started_as_a_negotiation_ends_is_seen() {
    let Ok(url) = std::env::var("LK_URL") else {
        eprintln!("SKIPPED: no LK_URL");
        return;
    };
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .subsec_nanos();
    let room = format!("negotiation-{nanos}");
    tokio::time::timeout(Duration::from_secs(30), async {
        let me = join(&url, &room, "me").await;
        negotiation_gap::set(GAP);
        let friend = join(&url, &room, "friend").await;
        friend
            .start_screen_share(ScreenShareRequest {
                source_id: Some("screen:1".into()),
                resolution: ShareResolution::Native,
                fps: 30,
                audio: true,
            })
            .await
            .expect("the share starts");
        let friends_share = || {
            me.snapshot()
                .voice
                .participants
                .iter()
                .any(|p| p.identity == "friend" && p.screen_share.is_some())
        };
        let seen = tokio::time::timeout(SEEN_WITHIN, async {
            while !friends_share() {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await;
        assert!(
            seen.is_ok(),
            "the friend's share was never seen ({SEEN_WITHIN:?})"
        );
        friend.disconnect().await;
        me.disconnect().await;
    })
    .await
    .expect("done within 30 s");
}
