//! Closing a player cancels its reads: what fails because of that is not logged. Its own test
//! binary, for the process's one logger.

use semaphore_core::player::{AttachmentSource, PlaybackSource, PlayerError};
use semaphore_media_livekit::audio::virtual_io::VirtualIo;
use semaphore_player::{DesktopPlayers, Opener};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

static LINES: Mutex<Vec<String>> = Mutex::new(Vec::new());

struct Capture;

impl log::Log for Capture {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        metadata.level() <= log::Level::Warn
    }

    fn log(&self, record: &log::Record<'_>) {
        if self.enabled(record.metadata()) {
            LINES.lock().unwrap().push(record.args().to_string());
        }
    }

    fn flush(&self) {}
}

#[test]
fn a_player_closed_while_it_opens_logs_no_failure() {
    log::set_logger(&Capture).unwrap();
    log::set_max_level(log::LevelFilter::Warn);
    let (opening_tx, opening) = mpsc::channel();
    let (done_tx, done) = mpsc::channel();
    let opening_tx = Mutex::new(opening_tx);
    // Fails only once the player is closed, as a cancelled read does.
    let opener: Opener = Arc::new(move |_, cancel, _| {
        opening_tx.lock().unwrap().send(()).unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        while !cancel.is_cancelled() && Instant::now() < deadline {
            std::thread::yield_now();
        }
        Err(PlayerError::Network)
    });
    let players = DesktopPlayers::new(Arc::new(VirtualIo::new()), opener);
    let done_tx = Mutex::new(done_tx);
    let player = players.open_with_sink(
        PlaybackSource::Attachment(AttachmentSource {
            file_id: "file".into(),
            filename: "file.mp4".into(),
            mime_type: "video/mp4".into(),
            size: 0,
            has_thumbnail: false,
        }),
        Arc::new(move |event| {
            let _ = done_tx.lock().unwrap().send(event);
        }),
        None,
    );
    opening.recv_timeout(Duration::from_secs(10)).unwrap();
    drop(player);
    // The thread lets go of its events when it ends.
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        match done.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(_) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Err(mpsc::RecvTimeoutError::Timeout) => panic!("the player's thread did not end"),
        }
    }
    let lines = LINES.lock().unwrap().clone();
    assert!(lines.is_empty(), "{lines:?}");
}
