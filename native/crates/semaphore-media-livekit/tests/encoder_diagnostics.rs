//! The encoder diagnostics ring reaches the voice log: what a Windows machine's
//! `voice.log` is made of. The C++ encoder factory records a few lines for
//! every `PeerConnectionFactory`, on every platform, so this needs no GPU and
//! no Windows.

use std::sync::Mutex;

use livekit::webrtc::peer_connection_factory::PeerConnectionFactory;

static LINES: Mutex<Vec<String>> = Mutex::new(Vec::new());

struct Capture;

impl log::Log for Capture {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        metadata.target() == "voice" || metadata.target().starts_with("libwebrtc")
    }

    fn log(&self, record: &log::Record<'_>) {
        if self.enabled(record.metadata()) {
            LINES.lock().unwrap().push(format!(
                "{} {}: {}",
                record.level(),
                record.target(),
                record.args()
            ));
        }
    }

    fn flush(&self) {}
}

#[test]
fn encoder_diagnostics_drain_to_the_voice_target() {
    let _ = log::set_logger(&Capture);
    log::set_max_level(log::LevelFilter::Info);
    // Anything an earlier factory in this binary recorded is not this test's.
    semaphore_media_livekit::encoder_log::drain();
    LINES.lock().unwrap().clear();

    // The factory the app's PeerConnectionFactory makes records its backend
    // list and full codec list in the C++ encoder factory's constructor.
    let _factory = PeerConnectionFactory::default();
    semaphore_media_livekit::encoder_log::drain();

    let lines = LINES.lock().unwrap().clone();
    assert!(
        lines
            .iter()
            .any(|line| line.starts_with("INFO voice: encoder factory formats: ")),
        "no encoder factory line reached the voice target: {lines:#?}"
    );
    assert!(
        lines
            .iter()
            .any(|line| line.starts_with("INFO voice: encoder backend ")),
        "no backend line reached the voice target: {lines:#?}"
    );
    assert!(
        lines
            .iter()
            .filter(|line| line.contains("encoder"))
            .all(|line| line.starts_with("INFO voice: ")),
        "an encoder diagnostic did not reach the voice target at info: {lines:#?}"
    );
}
