//! What the mic really sends at a channel's bitrate, through a real SFU, and that a change takes
//! effect with no republish.
//!
//!   native/crates/semaphore-media-livekit/proof/test-voice.sh
//!
//! The rates are the publisher transport's, so they include the redundant copy of each frame and
//! the packet headers. Skips, loudly, without `LK_URL`.

#[path = "../examples/common/token.rs"]
mod token;

use semaphore_core::platform::{MediaEngine, MicStart};
use semaphore_media_livekit::audio::apm::AudioProcessing;
use semaphore_media_livekit::audio::virtual_io::VirtualIo;
use semaphore_media_livekit::{EngineOptions, LiveKitEngine};
use std::sync::Arc;
use std::time::Duration;

/// Long enough for the encoder to reach a new rate.
const SETTLE: Duration = Duration::from_secs(4);
const MEASURE: Duration = Duration::from_secs(5);

/// The average rate out over [`MEASURE`], in kbps.
async fn sent_kbps(engine: &LiveKitEngine) -> u32 {
    tokio::time::sleep(SETTLE).await;
    engine.diagnostics().await.expect("in a call");
    tokio::time::sleep(MEASURE).await;
    let after = engine.diagnostics().await.expect("in a call");
    after.bitrate_out_kbps.expect("a rate since the last read")
}

#[tokio::test(flavor = "multi_thread")]
async fn the_mic_sends_at_the_channels_rate_and_follows_a_change() {
    let Ok(url) = std::env::var("LK_URL") else {
        eprintln!("SKIPPED: no LK_URL");
        return;
    };
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .subsec_nanos();
    let room = format!("mic-bitrate-{nanos}");
    tokio::time::timeout(Duration::from_secs(150), async {
        let io = VirtualIo::new();
        // White noise: nothing an encoder can spend fewer bits on.
        let mut seed = 0x2545_f491_u32;
        io.set_mic(Box::new(move |frame| {
            for sample in frame.iter_mut() {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                *sample = (seed >> 18) as i16 - 8192;
            }
        }));
        let engine = LiveKitEngine::new(EngineOptions {
            audio_io: Arc::new(io),
            processing: AudioProcessing::OFF,
            ..EngineOptions::default()
        });
        engine.start_with(
            1,
            MicStart {
                channel_kbps: Some(32),
                ..MicStart::default()
            },
        );
        engine
            .connect(url, token::dev_token(&room, "me", "me"), 1)
            .await
            .expect("joins");
        let mut sent = Vec::new();
        sent.push((Some(32), sent_kbps(&engine).await));
        for kbps in [Some(96), Some(256), Some(320), Some(384), None, Some(8)] {
            engine.set_channel_bitrate(kbps);
            sent.push((kbps, sent_kbps(&engine).await));
        }
        println!("channel kbps (None: the High preset, 96) -> sent kbps: {sent:?}");
        let at = |i: usize| sent[i].1;
        assert!(at(0) < at(1) && at(1) < at(2), "{sent:?}");
        assert!(at(6) < at(5), "{sent:?}");
        engine.disconnect().await;
    })
    .await
    .expect("finishes");
}
