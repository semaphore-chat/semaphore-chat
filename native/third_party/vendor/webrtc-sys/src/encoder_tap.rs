// Semaphore patch: a tap on the encoded video of one published track, for a recorder that keeps
// what is already being sent. `VideoEncoderWrapper` (video_encoder_factory.cpp) copies the top
// simulcast layer of an encoder whose format carries the tap's id, and hands it here. Nothing here
// runs the sink's code on the encoder's thread: frames go into a bounded channel with `try_send`,
// so a slow or vanished consumer drops frames and the share goes on. The lock is only held to
// look a tap up and to queue.

use std::collections::BTreeMap;
use std::hash::{BuildHasher, RandomState};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender, TrySendError};
use std::sync::{Arc, Mutex, MutexGuard};

#[cxx::bridge(namespace = "livekit_ffi")]
pub mod ffi {
    unsafe extern "C++" {
        include!("livekit/video_encoder_factory.h");

        fn webrtc_time_micros() -> i64;
    }

    extern "Rust" {
        /// Which attachment the tap has, or 0 while no sink is attached.
        fn encoder_tap_generation(id: u64) -> u64;

        /// Whether the sink waits for a keyframe and none has reached it since it started to.
        fn encoder_tap_wants_keyframe(id: u64) -> bool;

        fn encoder_tap_deliver(
            id: u64,
            data: &[u8],
            capture_time_us: i64,
            keyframe: bool,
            width: u32,
            height: u32,
            codec: &str,
        );
    }
}

/// One encoded frame of the tapped layer, before packetization and encryption.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncodedFrame {
    /// The bitstream (Annex B for H264).
    pub data: Vec<u8>,
    /// When the frame was captured, on libwebrtc's monotonic clock (`webrtc::TimeMicros`).
    pub capture_time_us: i64,
    /// For H264 read from the bytes (an IDR); for other codecs the encoder's word.
    pub keyframe: bool,
    pub width: u32,
    pub height: u32,
    /// The SDP codec name, "H264" or "VP8".
    pub codec: String,
    /// Frames before this one were lost because the sink was behind. Such a frame is always a
    /// keyframe, so the stream decodes from here.
    pub after_gap: bool,
}

/// libwebrtc's monotonic clock now, in microseconds (`webrtc::TimeMicros`): the clock of
/// [`EncodedFrame::capture_time_us`], for whoever stamps sound next to the video.
pub fn now_micros() -> i64 {
    ffi::webrtc_time_micros()
}

struct Sink {
    sender: SyncSender<EncodedFrame>,
    generation: u64,
    /// Nothing is queued until a keyframe: at the start, and after a drop.
    waiting_for_keyframe: bool,
    /// A keyframe reached the sink since it started waiting, and found the queue full.
    keyframe_came: bool,
    dropped: bool,
}

static SINKS: Mutex<BTreeMap<u64, Sink>> = Mutex::new(BTreeMap::new());

fn sinks() -> MutexGuard<'static, BTreeMap<u64, Sink>> {
    // A panic here would abort the process from C++; the map stays usable after a poisoning.
    SINKS.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[derive(Debug)]
struct Id(u64);

impl Drop for Id {
    fn drop(&mut self) {
        sinks().remove(&self.0);
    }
}

/// Names one tapped track. Clones share it; the last one dropped detaches the sink.
#[derive(Debug, Clone)]
pub struct EncoderTap(Arc<Id>);

impl Default for EncoderTap {
    fn default() -> Self {
        Self::new()
    }
}

impl EncoderTap {
    /// The id is a random 64-bit number, never 0: nothing outside the process can name a tap.
    pub fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        // The standard library's randomly keyed hasher, over a count.
        let id = RandomState::new().hash_one(NEXT.fetch_add(1, Ordering::Relaxed));
        Self(Arc::new(Id(id.max(1))))
    }

    /// What goes on the encoder's video format.
    pub fn id(&self) -> u64 {
        self.0 .0
    }

    /// Starts copying frames into a queue of `capacity` frames, replacing any earlier sink. The
    /// first frame is a keyframe, and while attached one is asked for every 4 s, and sooner if
    /// the one the sink waits for does not come.
    ///
    /// A share's first frames can be missed: libwebrtc makes its encoder without the tag, and
    /// the sender's encoder selector then replaces it with a tagged one.
    pub fn attach(&self, capacity: usize) -> Receiver<EncodedFrame> {
        static GENERATION: AtomicU64 = AtomicU64::new(1);
        let (sender, receiver) = sync_channel(capacity.max(1));
        let sink = Sink {
            sender,
            generation: GENERATION.fetch_add(1, Ordering::Relaxed),
            waiting_for_keyframe: true,
            keyframe_came: false,
            dropped: false,
        };
        sinks().insert(self.id(), sink);
        receiver
    }

    /// For tests: hands the tap a frame as the encoder's wrapper does, with a keyframe flag of
    /// the test's choosing.
    #[doc(hidden)]
    pub fn offer(&self, data: &[u8], keyframe: bool, codec: &str) {
        encoder_tap_deliver(self.id(), data, 0, keyframe, 0, 0, codec);
    }

    /// For tests: whether the sink waits for a keyframe and none has reached it.
    #[doc(hidden)]
    pub fn wants_keyframe(&self) -> bool {
        encoder_tap_wants_keyframe(self.id())
    }

    /// Stops copying. The receiver gets what was queued, then disconnects.
    pub fn detach(&self) {
        sinks().remove(&self.id());
    }
}

fn encoder_tap_generation(id: u64) -> u64 {
    sinks().get(&id).map_or(0, |sink| sink.generation)
}

fn encoder_tap_wants_keyframe(id: u64) -> bool {
    sinks()
        .get(&id)
        .is_some_and(|sink| sink.waiting_for_keyframe && !sink.keyframe_came)
}

/// Whether an Annex B H264 access unit is an IDR. It looks no further than the first slice.
fn h264_is_idr(data: &[u8]) -> bool {
    data.windows(4)
        .filter(|w| w[..3] == [0, 0, 1])
        .map(|w| w[3] & 0x1f)
        // 1 to 5 are slices and slice partitions; 5 is the IDR one.
        .find(|kind| (1..=5).contains(kind))
        == Some(5)
}

fn encoder_tap_deliver(
    id: u64,
    data: &[u8],
    capture_time_us: i64,
    keyframe: bool,
    width: u32,
    height: u32,
    codec: &str,
) {
    // An encoder's flag can say what it was asked for rather than what it made.
    let keyframe = if codec.eq_ignore_ascii_case("H264") {
        h264_is_idr(data)
    } else {
        keyframe
    };
    // Copied before the lock, so attaching never waits for it.
    let mut frame = EncodedFrame {
        data: data.to_vec(),
        capture_time_us,
        keyframe,
        width,
        height,
        codec: codec.to_owned(),
        after_gap: false,
    };
    let mut sinks = sinks();
    let Some(sink) = sinks.get_mut(&id) else {
        return;
    };
    if sink.waiting_for_keyframe && !keyframe {
        return;
    }
    frame.after_gap = sink.dropped;
    match sink.sender.try_send(frame) {
        Ok(()) => {
            sink.waiting_for_keyframe = false;
            sink.dropped = false;
        }
        Err(TrySendError::Full(_)) => {
            sink.waiting_for_keyframe = true;
            sink.keyframe_came = keyframe;
            sink.dropped = true;
        }
        // The receiver is gone: the sink is too.
        Err(TrySendError::Disconnected(_)) => {
            sinks.remove(&id);
        }
    }
}
