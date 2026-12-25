//! Hooks for the tests (`*_for_test`): hold points, faults and counters.

use super::*;

/// Tests: where the engine can be made to wait ([`LiveKitEngine::hold_for_test`]).
#[doc(hidden)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TestPoint {
    /// A join's `Room::connect` has returned.
    Connected,
    /// A room, joined or rejoined, is about to be set up.
    SetUp,
    /// A room the call is done with is about to be closed.
    Close,
    /// A rejoin is about to publish the camera or screen again.
    Republish,
    /// A camera or screen start is about to publish.
    VideoPublish,
    /// A camera or screen start has published, and is about to answer.
    VideoPublished,
    /// A share is about to publish its audio.
    ShareAudioPublish,
    /// A share's audio is published, and the engine is about to note which track it is.
    ShareAudioPublished,
    /// A play is about to publish the soundboard's track.
    SoundboardPublish,
    /// `drop_room_for_test` has closed the room, and the rejoin is about to begin.
    LostClosed,
}

/// Tests: one wait made by [`LiveKitEngine::hold_for_test`].
#[doc(hidden)]
pub struct TestHold {
    /// Sent once the engine is waiting there.
    pub entered: tokio::sync::oneshot::Receiver<()>,
    /// Sending on it, or dropping it, lets the engine go on.
    pub release: tokio::sync::oneshot::Sender<()>,
}

pub(super) type PendingHold = (
    TestPoint,
    tokio::sync::oneshot::Sender<()>,
    tokio::sync::oneshot::Receiver<()>,
);

impl LiveKitEngine {
    /// Tests: connects given up on that are still running.
    #[doc(hidden)]
    pub fn abandoned_connects_for_test(&self) -> usize {
        lock(&self.inner.abandoned).running.len()
    }

    /// Tests and rigs: closes the room as if the network had dropped it for good, so the engine
    /// rejoins as it would after the SDK gives up.
    #[doc(hidden)]
    pub fn drop_room_for_test(&self) {
        self.inner.lose_room.notify_one();
    }

    /// Tests: says the room is reconnecting, as the SDK's own event does.
    #[doc(hidden)]
    pub fn report_reconnecting_for_test(&self) {
        let call = self.snapshot().call;
        self.inner.set_status(call, VoiceStatus::Reconnecting, None);
    }

    /// Tests: mic publishes begun so far, and under way now.
    #[doc(hidden)]
    pub fn mic_publishes_for_test(&self) -> (u64, u64) {
        (
            self.inner.mic_publishes_started.load(Ordering::SeqCst),
            self.inner.mic_publishes_in_flight.load(Ordering::SeqCst),
        )
    }

    /// Tests: the next mic publish waits this long before it is sent (counted as under way), so
    /// a grant can change while it is in flight.
    #[doc(hidden)]
    pub fn delay_next_mic_publish_for_test(&self, ms: u64) {
        self.inner.delay_mic_publish_ms.store(ms, Ordering::SeqCst);
    }

    /// Tests: event sounds asked for or playing now.
    #[doc(hidden)]
    pub fn event_sounds_for_test(&self) -> usize {
        lock(&self.inner.event_sounds).len()
    }

    /// Tests: a mic the room took away is taken down here too, and nothing is still at it.
    #[doc(hidden)]
    pub fn mic_withdrawn_for_test(&self) -> bool {
        let gate = lock(&self.inner.mic_reconcile).clone();
        self.inner
            .current_room()
            .is_some_and(|room| !has_mic_publication(&room))
            && gate.try_lock().is_ok()
    }

    /// Tests: the next rejoin's publish of the camera (or the screen) fails.
    #[doc(hidden)]
    pub fn fail_next_republish_for_test(&self, screen: bool) {
        *lock(&self.inner.fail_republish) = Some(camera_or_screen(screen));
    }

    /// Tests: the next rejoin's publish of the screen (or of its audio) gets no answer from the
    /// server, as when the network drops again while it waits.
    #[doc(hidden)]
    pub fn leave_next_republish_unanswered_for_test(&self, audio: bool) {
        *lock(&self.inner.unanswered_republish) = Some(if audio {
            TrackSource::ScreenshareAudio
        } else {
            TrackSource::Screenshare
        });
    }

    /// Tests: publishes a second camera (or screen) track with nothing behind it, which is what
    /// the SDK's full reconnect leaves of one that was stopped or replaced while it had it down.
    #[doc(hidden)]
    pub async fn publish_stray_video_for_test(&self, screen: bool) {
        let inner = self.inner.clone();
        let task = self.inner.runtime.handle().spawn(async move {
            let room = inner.current_room().expect("in a call");
            let source = NativeVideoSource::new(
                livekit::webrtc::video_source::VideoResolution {
                    width: 640,
                    height: 360,
                },
                screen,
            );
            let options = TrackPublishOptions {
                source: camera_or_screen(screen),
                ..camera_publish_options()
            };
            let published = publish_video(&room, "stray", source, options, &Mutex::new(None)).await;
            assert!(published.is_ok(), "the stray track is published");
        });
        task.await.expect("the stray track is published");
    }

    /// Tests: publishes our camera (or screen) anew, as when the server dropped it and lets us
    /// send it again.
    #[doc(hidden)]
    pub fn publish_anew_for_test(&self, screen: bool) {
        let room = self.inner.current_room().expect("in a call");
        let _runtime = self.inner.runtime.handle().enter();
        self.inner
            .publish_anew_in_background(&room, camera_or_screen(screen));
    }

    /// Tests: the SDK reconnects and our camera (or screen) isn't published afterwards, as when
    /// its own republish fails.
    #[doc(hidden)]
    pub async fn reconnect_without_for_test(&self, screen: bool) {
        let inner = self.inner.clone();
        let task = self.inner.runtime.handle().spawn(async move {
            let room = inner.current_room().expect("in a call");
            unpublish_source(&room, camera_or_screen(screen)).await;
            room.simulate_scenario(livekit::SimulateScenario::SignalReconnect)
                .await
                .expect("the SDK reconnects");
        });
        task.await.expect("the reconnect is asked for");
    }

    /// Tests: what the room we're in says about our camera (or screen) right now.
    #[doc(hidden)]
    pub fn may_send_for_test(&self, screen: bool) -> bool {
        self.inner
            .current_room()
            .is_some_and(|room| may_send(&room, camera_or_screen(screen)))
    }

    /// Tests: has the SDK reconnect on its own, quickly or with a new peer connection.
    #[doc(hidden)]
    pub async fn sdk_reconnect_for_test(&self, full: bool) {
        let inner = self.inner.clone();
        let task = self.inner.runtime.handle().spawn(async move {
            let room = inner.current_room().expect("in a call");
            let scenario = if full {
                livekit::SimulateScenario::FullReconnect
            } else {
                livekit::SimulateScenario::SignalReconnect
            };
            room.simulate_scenario(scenario)
                .await
                .expect("the SDK reconnects");
        });
        task.await.expect("the reconnect is asked for");
    }

    /// Tests: how often the SDK has said it reconnected.
    #[doc(hidden)]
    pub fn sdk_reconnects_for_test(&self) -> u64 {
        self.inner.sdk_reconnects.load(Ordering::SeqCst)
    }

    /// Tests: the next `count` mic publishes fail at once, as a publish that errors would.
    #[doc(hidden)]
    pub fn fail_mic_publishes_for_test(&self, count: u64) {
        self.inner.fail_mic_publishes.store(count, Ordering::SeqCst);
    }

    /// Tests: the next time the engine reaches `point` it waits there.
    #[doc(hidden)]
    pub fn hold_for_test(&self, point: TestPoint) -> TestHold {
        let (entered_tx, entered) = tokio::sync::oneshot::channel();
        let (release, release_rx) = tokio::sync::oneshot::channel();
        lock(&self.inner.test_holds).push((point, entered_tx, release_rx));
        TestHold { entered, release }
    }
}

impl Inner {
    /// Waits here if a test asked for it (`hold_for_test`).
    pub(super) async fn held(&self, point: TestPoint) {
        let hold = {
            let mut holds = lock(&self.test_holds);
            holds
                .iter()
                .position(|(at, ..)| *at == point)
                .map(|index| holds.remove(index))
        };
        if let Some((_, entered, release)) = hold {
            let _ = entered.send(());
            let _ = release.await;
        }
    }
}
