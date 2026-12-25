//! Turning the camera on and off.

use super::*;

/// Counts a `set_camera(true)` as under way until it returns, however it returns.
struct CameraStarting<'a>(&'a AtomicUsize);

impl<'a> CameraStarting<'a> {
    fn new(count: &'a AtomicUsize) -> Self {
        count.fetch_add(1, Ordering::SeqCst);
        Self(count)
    }
}

impl Drop for CameraStarting<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Inner {
    /// The call sends the camera, or a `set_camera(true)` is on its way to: no camera test then.
    pub(super) fn call_wants_camera(&self) -> bool {
        self.camera_starting.load(Ordering::SeqCst) > 0 || lock(&self.camera).is_some()
    }

    pub(super) async fn set_camera(self: Arc<Self>, on: bool) -> Result<(), String> {
        // Announced before waiting for our turn: a camera test starting meanwhile is refused.
        let _starting = on.then(|| CameraStarting::new(&self.camera_starting));
        // Taken before any wait: a call that ends meanwhile takes this start with it.
        let mut call_over = self.captures_dropped.subscribe();
        let _one_at_a_time = self.local_ops.lock().await;
        if ended(&call_over) {
            return if on { Err(CALL_OVER.into()) } else { Ok(()) };
        }
        if on {
            // A settings-page test lets the camera go before the call opens it, and one still
            // opening its camera finishes (and closes it) first: the two never hold it at once.
            let test = lock(&self.camera_test).take();
            if let Some(test) = test.and_then(|test| test.upgrade()) {
                test.stop();
                let _ = tokio::task::spawn_blocking(move || test.wait_started()).await;
            }
        }
        *lock(&self.camera_lost) = None;
        if !on {
            self.stop_video(TrackSource::Camera).await;
            return Ok(());
        }
        if lock(&self.camera).is_some() {
            return Ok(());
        }
        let room = self.current_room().ok_or("not in a call")?;
        let permission = room.local_participant().permission();
        if !may_publish(permission.as_ref(), ProtoSource::Camera) {
            return Err("this call doesn't let you send video".into());
        }
        let device = lock(&self.wanted).camera_device.clone();
        log::debug!("video device pick kind=camera default={}", device.is_none());
        let source = self.video_sources.camera(device.as_deref())?;
        let video = self
            .clone()
            .start_video(
                source,
                TrackSource::Camera,
                None,
                None,
                livekit::webrtc::rtp_sender::VideoEncoderBackend::Auto,
                &mut call_over,
            )
            .await
            .map_err(String::from)?;
        self.go_live(video, &mut call_over).await.map(|_| ())
    }
}
