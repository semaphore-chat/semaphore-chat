//! Core's `MediaEngine` over [`LiveKitEngine`].

use super::*;
use semaphore_core::model::ReplayVoiceRules;

#[async_trait]
impl MediaEngine for LiveKitEngine {
    /// Returns once joined, with the mic published if there is one. A failure here isn't retried:
    /// the app is still on its join screen and can say so. Only a call in progress rejoins.
    async fn connect(&self, url: String, token: String, call: u64) -> Result<(), CoreError> {
        // Numbered before any wait, so joins and leaves count in the order they were asked.
        let join = self.inner.next_join();
        let inner = self.inner.clone();
        self.inner
            .runtime
            .handle()
            .spawn(async move { inner.join(url, token, call, join).await })
            .await
            .map_err(failed)?
    }

    /// Everything is stopped when this returns; the room may still be closing.
    async fn disconnect(&self) {
        let join = self.inner.next_join();
        // Never started: never joined.
        let Some(runtime) = self.inner.runtime.started() else {
            return;
        };
        let inner = self.inner.clone();
        let _ = runtime.spawn(async move { inner.leave(join).await }).await;
    }

    fn set_muted(&self, muted: bool) {
        LiveKitEngine::set_muted(self, muted);
    }

    fn set_room_muted(&self) {
        LiveKitEngine::set_room_muted(self);
    }

    fn start_with(&self, call: u64, start: MicStart) {
        LiveKitEngine::start_with(self, call, start);
    }

    fn set_replay_rules(&self, rules: &ReplayVoiceRules) {
        self.apply_replay_rules(rules);
    }

    fn delete_replay_voices(&self, rules: &ReplayVoiceRules) {
        self.delete_refused(rules);
    }

    fn set_deafened(&self, deafened: bool) {
        LiveKitEngine::set_deafened(self, deafened);
    }

    fn set_channel_bitrate(&self, kbps: Option<u32>) {
        LiveKitEngine::set_channel_bitrate(self, kbps);
    }

    fn set_video_demands(&self, demands: Vec<VideoDemand>) {
        LiveKitEngine::set_video_demands(self, demands);
    }

    fn set_watched_streams(&self, watched: Vec<WatchedStream>) {
        LiveKitEngine::set_watched_streams(self, watched);
    }

    fn connectivity_changed(&self, available: bool) {
        LiveKitEngine::connectivity_changed(self, available);
    }

    async fn set_camera(&self, on: bool) -> Result<(), CoreError> {
        let inner = self.inner.clone();
        self.inner
            .runtime
            .handle()
            .spawn(async move { inner.set_camera(on).await })
            .await
            .map_err(failed)?
            .map_err(failed)
    }

    async fn start_screen_share(
        &self,
        request: ScreenShareRequest,
    ) -> Result<ScreenShareStarted, CoreError> {
        let inner = self.inner.clone();
        self.inner
            .runtime
            .handle()
            .spawn(async move { inner.start_screen_share(request).await })
            .await
            .map_err(failed)?
            .map_err(share_start_error)
    }

    async fn stop_screen_share(&self) {
        let Some(runtime) = self.inner.runtime.started() else {
            return;
        };
        let inner = self.inner.clone();
        let _ = runtime
            .spawn(async move { inner.stop_screen_share().await })
            .await;
    }

    async fn play_soundboard(&self, sound_id: String, bytes: Vec<u8>) -> Result<(), CoreError> {
        let inner = self.inner.clone();
        // Taken now, so a stop that comes right after this call cancels it.
        let generation = self.inner.soundboard_generation();
        self.inner
            .runtime
            .handle()
            .spawn(async move { inner.play_soundboard(generation, sound_id, bytes).await })
            .await
            .map_err(failed)?
            .map_err(failed)
    }

    fn stop_soundboard(&self) {
        self.inner.stop_soundboard();
    }

    fn plays_sound_events(&self) -> bool {
        true
    }

    async fn play_sound_event(
        &self,
        play_id: String,
        identity: String,
        file_id: String,
        bytes: Vec<u8>,
        start_within_ms: u64,
    ) -> Result<Option<u32>, CoreError> {
        let inner = self.inner.clone();
        // Registered now, so a stop that comes right after this call cancels it.
        let Some(ticket) = inner.expect_sound(&play_id) else {
            return Ok(None);
        };
        let deadline = Instant::now() + Duration::from_millis(start_within_ms);
        self.inner
            .runtime
            .handle()
            .spawn(async move {
                inner
                    .play_sound_event(ticket, play_id, identity, file_id, bytes, deadline)
                    .await
            })
            .await
            .map_err(failed)?
            .map_err(failed)
    }

    fn stop_sound_event(&self, play_id: String) {
        self.inner.stop_sound_event(&play_id);
    }

    fn set_soundboard_volume(&self, percent: u32) {
        self.inner.mixer.set_soundboard_volume(percent);
    }

    fn set_soundboard_muted(&self, identity: String, muted: bool) {
        self.inner.mixer.set_soundboard_muted(&identity, muted);
    }

    fn can_send_soundboard_track(&self) -> bool {
        // A reconnecting room keeps its `Room`, and may not get the track out.
        self.snapshot().voice.status == VoiceStatus::Connected
            && self.inner.current_room().is_some_and(|room| {
                may_publish_source(
                    room.local_participant().permission().as_ref(),
                    TrackSource::Unknown,
                )
            })
    }

    fn set_participant_volume(&self, identity: String, percent: u32) {
        LiveKitEngine::set_participant_volume(self, &identity, percent);
    }

    fn set_screen_share_volume(&self, identity: String, percent: u32) {
        LiveKitEngine::set_screen_share_volume(self, &identity, percent);
    }

    async fn diagnostics(&self) -> Option<MediaDiagnostics> {
        let runtime = self.inner.runtime.started()?;
        let inner = self.inner.clone();
        runtime
            .spawn(async move { inner.diagnostics().await })
            .await
            .ok()
            .flatten()
    }
}
