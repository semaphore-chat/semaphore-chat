//! Helpers that the tests of more than one file share.

use super::*;

pub(super) fn mic_shut(engine: &LiveKitEngine) -> bool {
    !engine.inner.mic_gate.load(Ordering::SeqCst)
}

/// The report stream as the app hands it to core: the whole snapshot as one `(call, voice)`
/// report, read at every `ViewChanged { Voice }`. That is exactly every point a reader can wake
/// up between two writes, so a pairing the reader could ever see is recorded here.
#[derive(Default)]
pub(super) struct Reports {
    stream: Mutex<Option<watch::Receiver<MediaSnapshot>>>,
    seen: Mutex<Vec<(u64, VoiceStatus, Option<String>)>>,
}

impl Reports {
    fn new(engine: &LiveKitEngine) -> Arc<Self> {
        Arc::new(Self {
            stream: Mutex::new(Some(engine.subscribe())),
            seen: Mutex::new(Vec::new()),
        })
    }

    pub(super) fn seen(&self) -> Vec<(u64, VoiceStatus, Option<String>)> {
        lock(&self.seen).clone()
    }
}

impl EventSink for Reports {
    fn on_event(&self, event: CoreEvent) {
        let CoreEvent::ViewChanged {
            view: ViewKey::Voice,
        } = event
        else {
            return;
        };
        let mut stream = lock(&self.stream);
        let Some(stream) = stream.as_mut() else {
            return;
        };
        let snapshot = stream.borrow_and_update().clone();
        lock(&self.seen).push((snapshot.call, snapshot.voice.status, snapshot.voice.error));
    }
}

/// An engine on a virtual sound card, so a test never opens the machine's own.
pub(super) fn engine() -> (LiveKitEngine, Arc<Reports>) {
    let engine = LiveKitEngine::new(EngineOptions {
        audio_io: Arc::new(crate::audio::virtual_io::VirtualIo::new()),
        ..EngineOptions::default()
    });
    let reports = Reports::new(&engine);
    engine.set_event_sink(reports.clone());
    (engine, reports)
}

/// Nothing answers there, so call 2's own connect fails; how the reports on the way there are
/// stamped is the point of these tests.
pub(super) async fn join_2(engine: &LiveKitEngine) -> Result<(), CoreError> {
    let join = engine.inner.next_join();
    engine
        .inner
        .clone()
        .join("ws://127.0.0.1:1".into(), "token".into(), 2, join)
        .await
}
