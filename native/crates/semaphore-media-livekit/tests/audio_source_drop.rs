//! An audio source can be dropped while it plays (`third_party/PATCHES.md`). No server needed.

use futures_util::FutureExt;
use livekit::webrtc::audio_frame::AudioFrame;
use livekit::webrtc::audio_source::{AudioSourceOptions, native::NativeAudioSource};
use std::sync::mpsc;
use std::time::Duration;

#[test]
fn an_audio_source_can_be_dropped_while_it_plays() {
    let (done, finished) = mpsc::channel();
    let rounds = std::thread::spawn(move || {
        play_and_drop();
        let _ = done.send(());
    });
    // A limit, so that a run that gets stuck fails instead of hanging.
    let waited = finished.recv_timeout(Duration::from_secs(60));
    assert_ne!(waited, Err(mpsc::RecvTimeoutError::Timeout), "it got stuck");
    rounds.join().expect("every source was dropped");
}

fn play_and_drop() {
    const RATE: u32 = 48_000;
    const QUEUE_MS: u32 = 1_000;
    let samples = RATE / 1_000 * QUEUE_MS;
    let frame = AudioFrame {
        data: vec![0; samples as usize].into(),
        sample_rate: RATE,
        num_channels: 1,
        samples_per_channel: samples,
    };
    for round in 0..200 {
        let source = NativeAudioSource::new(AudioSourceOptions::default(), RATE, 1, QUEUE_MS);
        source
            .capture_frame(&frame)
            .now_or_never()
            .expect("a frame that fits the queue is taken at once")
            .expect("queued");
        std::thread::sleep(Duration::from_millis(round % 12));
    }
}
