//! The replay preview as the server serves it: a "virtual MP4", an index over the recorder's
//! Matroska chunks, read over HTTP ranges. The fixture is chunk 0, chunk 3 (no sound, so the
//! server fills it with silent frames) and chunk 1, 2 s each at 30 fps with a 440 Hz tone, made
//! by the backend's own code: `backend/src/livekit/replay-player-fixture.spec.ts` says how, and
//! fails when the committed file no longer equals what that code makes. Every picture is compared
//! with the one FFmpeg decodes from the chunk itself, so a frame pointed at the wrong bytes shows.

// The preview's sound is AAC, which a build without the feature refuses.
#![cfg(feature = "aac")]

use semaphore_core::backend::SessionBackend;
use semaphore_core::platform::{CoreError, SecretStore};
use semaphore_core::player::{
    MediaPlayer, PlaybackSource, PlaybackState, PlayerError, PlayerEvent,
};
use semaphore_media_livekit::audio::virtual_io::VirtualIo;
use semaphore_net::{ClientInfo, HttpBackend};
use semaphore_player::range::{BlockCache, http_opener};
use semaphore_player::{DesktopPlayers, Frame, Media, Nv12Frame, Player, VideoSink};
use std::collections::HashSet;
use std::hash::{DefaultHasher, Hasher};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const DEADLINE: Duration = Duration::from_secs(15);
const SNAPSHOT: &str = "5b0c2f4e-9a57-4d0e-8f55-0f6f3b0c9a11";
const DURATION: Duration = Duration::from_secs(6);
const FPS: f64 = 30.0;

fn file(path: &str) -> Vec<u8> {
    let path = format!("{}/../../../{path}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read(&path).unwrap_or_else(|error| panic!("{path}: {error}"))
}

/// A picture, by its visible luma.
fn picture(y: &[u8], stride: usize, width: usize, height: usize) -> u64 {
    let mut hash = DefaultHasher::new();
    for row in 0..height {
        hash.write(&y[row * stride..][..width]);
    }
    hash.finish()
}

/// The pictures of the fixture's chunks, decoded from the chunks themselves: 60 each.
fn pictures() -> Vec<u64> {
    let mut all = Vec::new();
    for seq in [0, 3, 1] {
        let chunk = file(&format!(
            "backend/test/fixtures/replay-chunks/c-00000{seq}.mkv"
        ));
        let mut media = Media::open_bytes(chunk).expect("opens the chunk");
        media.enable(0).expect("video");
        while let Some(frame) = media.next_frame().expect("decodes the chunk") {
            if let Frame::Video(frame) = frame {
                let y = &frame.planes[0];
                let (width, height) = (frame.width as usize, frame.height as usize);
                all.push(picture(y.data, y.stride, width, height));
            }
        }
        assert_eq!(all.len() % 60, 0, "60 pictures in chunk {seq}");
    }
    assert_eq!(all.len(), 180);
    // Every picture of a chunk is different, or matching one would say nothing. (The chunks
    // show the same pictures as each other.)
    assert_eq!(all[..60].iter().collect::<HashSet<_>>().len(), 60);
    all
}

#[derive(Default)]
struct Surface(Mutex<Vec<u64>>);

impl VideoSink for Surface {
    fn upload(&self, frame: &Nv12Frame<'_>) {
        let (width, height) = (frame.width as usize, frame.height as usize);
        let hash = picture(frame.y, frame.y_stride as usize, width, height);
        self.0.lock().unwrap().push(hash);
    }

    fn remove(&self) {}
}

#[derive(Default)]
struct NoSecrets;

impl SecretStore for NoSecrets {
    fn load(&self, _: String) -> Result<Option<String>, CoreError> {
        Ok(None)
    }
    fn save(&self, _: String, _: String) -> Result<(), CoreError> {
        Ok(())
    }
    fn delete(&self, _: String) -> Result<(), CoreError> {
        Ok(())
    }
}

/// The snapshot's GET, answering as `sendPreview` does (replay-preview-response.ts): one range
/// with 206, one past the end with 416, none with 200, the same headers, and the body written
/// 64 KiB at a time. Each answer's status is kept.
async fn serve(body: Arc<Vec<u8>>, answered: Arc<Mutex<Vec<u16>>>) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        loop {
            let (mut stream, _) = listener.accept().await.unwrap();
            let (body, answered) = (body.clone(), answered.clone());
            tokio::spawn(async move {
                let mut request = Vec::new();
                let mut buf = [0u8; 4096];
                while !request.windows(4).any(|w| w == b"\r\n\r\n") {
                    match stream.read(&mut buf).await {
                        Ok(read) if read > 0 => request.extend_from_slice(&buf[..read]),
                        _ => return,
                    }
                }
                let request = String::from_utf8_lossy(&request).to_ascii_lowercase();
                let path = format!("/api/livekit/replay/preview/snapshot/{SNAPSHOT} ");
                let size = body.len();
                let range = request
                    .lines()
                    .find_map(|line| line.strip_prefix("range: bytes="))
                    .and_then(|range| range.trim().split_once('-'))
                    .and_then(|(start, end)| {
                        Some((start.parse::<usize>().ok()?, end.parse::<usize>().ok()))
                    });
                let (status, sent, content_range) = if !request.starts_with(&format!("get {path}"))
                {
                    ("404 Not Found", 0..0, None)
                } else {
                    match range {
                        Some((start, _)) if start >= size => (
                            "416 Range Not Satisfiable",
                            0..0,
                            Some(format!("bytes */{size}")),
                        ),
                        Some((start, end)) => {
                            let end = end.unwrap_or(size - 1).min(size - 1);
                            (
                                "206 Partial Content",
                                start..end + 1,
                                Some(format!("bytes {start}-{end}/{size}")),
                            )
                        }
                        None => ("200 OK", 0..size, None),
                    }
                };
                answered.lock().unwrap().push(status[..3].parse().unwrap());
                let mut head = format!(
                    "HTTP/1.1 {status}\r\n\
                     content-type: video/mp4\r\n\
                     x-content-type-options: nosniff\r\n\
                     cache-control: private, max-age=3600\r\n\
                     accept-ranges: bytes\r\n\
                     etag: \"{SNAPSHOT}\"\r\n\
                     content-length: {}\r\n\
                     connection: close\r\n",
                    sent.len()
                );
                if let Some(value) = content_range {
                    head += &format!("content-range: {value}\r\n");
                }
                head += "\r\n";
                if stream.write_all(head.as_bytes()).await.is_err() {
                    return;
                }
                for piece in body[sent].chunks(64 * 1024) {
                    if stream.write_all(piece).await.is_err() {
                        return;
                    }
                }
                let _ = stream.shutdown().await;
            });
        }
    });
    url
}

struct Preview {
    player: Player,
    events: Receiver<PlayerEvent>,
    surface: Arc<Surface>,
    speaker: Arc<Mutex<Vec<i16>>>,
    answered: Arc<Mutex<Vec<u16>>>,
    opened: Instant,
    _players: DesktopPlayers,
    _runtime: tokio::runtime::Runtime,
}

/// The fixture opened as the trim dialog opens a snapshot, over HTTP.
fn open() -> Preview {
    semaphore_net::install_crypto_provider();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let answered = Arc::new(Mutex::new(Vec::new()));
    let body = Arc::new(file("shared/fixtures/replay-preview.mp4"));
    let url = runtime.block_on(serve(body, answered.clone()));
    let backend = HttpBackend::new(Arc::new(NoSecrets), ClientInfo::desktop());
    backend.set_server_url(url);

    let io = VirtualIo::new();
    let speaker = Arc::new(Mutex::new(Vec::new()));
    let heard = speaker.clone();
    io.set_speaker(Box::new(move |frame| {
        heard.lock().unwrap().extend_from_slice(frame);
    }));
    let cache = Arc::new(BlockCache::default());
    let players = DesktopPlayers::new(
        Arc::new(io),
        http_opener(
            semaphore_core::servers::ServerId::try_from("00000000000000a0".to_owned()).unwrap(),
            backend,
            cache,
            runtime.handle().clone(),
        ),
    );
    let (tx, events) = mpsc::channel();
    let tx = Mutex::new(tx);
    let surface = Arc::new(Surface::default());
    let opened = Instant::now();
    let player = players.open_with_sink(
        PlaybackSource::replay_snapshot(SNAPSHOT, Duration::ZERO),
        Arc::new(move |event| {
            let _ = tx.lock().unwrap().send(event);
        }),
        Some(surface.clone()),
    );
    Preview {
        player,
        events,
        surface,
        speaker,
        answered,
        opened,
        _players: players,
        _runtime: runtime,
    }
}

impl Preview {
    /// Events until one matches. A failed player, or the deadline, fails the test.
    fn until(&self, what: &str, done: impl Fn(&PlayerEvent) -> bool) -> Vec<PlayerEvent> {
        let deadline = Instant::now() + DEADLINE;
        let mut seen = Vec::new();
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let event = self
                .events
                .recv_timeout(left)
                .unwrap_or_else(|_| panic!("timed out waiting for {what}; saw {seen:?}"));
            if let PlayerEvent::State(PlaybackState::Failed(error)) = &event {
                let error: &PlayerError = error;
                panic!("failed waiting for {what}: {error:?}; saw {seen:?}");
            }
            let matched = done(&event);
            seen.push(event);
            if matched {
                return seen;
            }
        }
    }

    /// Waits for the picture asked for (the poster, or a seek's) to be on the surface.
    fn landed(&self) -> Vec<PlayerEvent> {
        self.until("the picture", |e| *e == PlayerEvent::Seeking(false))
    }

    fn shown(&self) -> u64 {
        *self.surface.0.lock().unwrap().last().expect("a picture")
    }

    fn assert_only_ranges(&self) {
        let answered = self.answered.lock().unwrap();
        assert!(
            !answered.is_empty() && answered.iter().all(|s| *s == 206),
            "{answered:?}"
        );
    }
}

#[test]
fn a_preview_opens_on_its_first_frame_and_seeks_both_ways() {
    let pictures = pictures();
    let preview = open();
    let events = preview.landed();
    eprintln!("open to first frame: {:?}", preview.opened.elapsed());
    let metadata = events
        .iter()
        .find_map(|e| match e {
            PlayerEvent::Metadata(metadata) => Some(metadata),
            _ => None,
        })
        .expect("metadata");
    assert_eq!(metadata.duration, Some(DURATION));
    assert!(metadata.has_video && metadata.has_audio, "{metadata:?}");
    assert_eq!(preview.shown(), pictures[0], "the first frame");

    // Forwards past the silent chunk, back into the first, into the silent one, then around
    // both joins, ahead and behind.
    for target in [4.5, 1.2, 2.7, 5.5, 3.9, 4.1, 2.1, 1.9, 0.0] {
        let started = Instant::now();
        preview.player.seek(Duration::from_secs_f64(target));
        let events = preview.landed();
        eprintln!("seek to {target} s: {:?}", started.elapsed());
        let at = events
            .iter()
            .rev()
            .find_map(|e| match e {
                PlayerEvent::Position(at) => Some(at.as_secs_f64()),
                _ => None,
            })
            .expect("a position");
        assert!((at - target).abs() < 1.0 / FPS, "{target} s: at {at} s");
        let frame = (target * FPS).round() as usize;
        assert!(
            preview.shown() == pictures[frame],
            "{target} s: not frame {frame} but {:?}",
            pictures.iter().position(|p| *p == preview.shown())
        );
    }
    preview.assert_only_ranges();
}

#[test]
fn a_preview_plays_across_both_joins_and_the_silence() {
    let pictures = pictures();
    let preview = open();
    preview.landed();
    preview.player.play();
    let events = preview.until("the end", |e| {
        *e == PlayerEvent::State(PlaybackState::Ended)
    });

    let positions: Vec<Duration> = events
        .iter()
        .filter_map(|e| match e {
            PlayerEvent::Position(at) => Some(*at),
            _ => None,
        })
        .collect();
    assert!(positions.windows(2).all(|w| w[0] <= w[1]), "{positions:?}");
    let end = *positions.last().expect("positions");
    assert!(
        end.abs_diff(DURATION) <= Duration::from_millis(100),
        "{end:?}"
    );

    // Every picture is one of the chunks', in order; a busy machine may drop some.
    let uploads = preview.surface.0.lock().unwrap().clone();
    let mut next = 0;
    for (n, upload) in uploads.iter().enumerate() {
        let found = pictures[next..].iter().position(|p| p == upload);
        next += found.unwrap_or_else(|| panic!("upload {n} is no frame from {next} on")) + 1;
    }
    assert!(next >= 178, "ended at frame {next}");
    assert!(uploads.len() >= 150, "{} of 180 shown", uploads.len());

    // Two seconds of tone, two of silence, two of tone: stereo at 48 kHz.
    let speaker = preview.speaker.lock().unwrap().clone();
    let first = speaker.iter().position(|s| *s != 0).expect("a sound");
    let last = speaker.iter().rposition(|s| *s != 0).expect("a sound");
    let (mut run, mut longest, mut silence_ends) = (0, 0, 0);
    for (i, sample) in speaker[first..=last].iter().enumerate() {
        run = if *sample == 0 { run + 1 } else { 0 };
        if run > longest {
            (longest, silence_ends) = (run, i + 1);
        }
    }
    let seconds = |samples: usize| samples as f64 / 2.0 / 48_000.0;
    let before = seconds(silence_ends - longest);
    let silence = seconds(longest);
    let after = seconds(last + 1 - first - silence_ends);
    eprintln!("sound {before:.3} s, silence {silence:.3} s, sound {after:.3} s");
    for (what, got) in [("before", before), ("silence", silence), ("after", after)] {
        assert!((got - 2.0).abs() < 0.15, "{what}: {got} s");
    }
    preview.assert_only_ranges();
}
