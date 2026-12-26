//! Cisco's OpenH264 in the app: the background job ([`crate::openh264::run`]) started at app
//! start while the voice settings' switch is on, stopped when it is turned off, and its status on
//! the switch's line. About credits Cisco while the switch is on (`root/about.rs`).

use super::AppRoot;
use gpui_kit::*;
use semaphore_ui::settings::Openh264Status;

#[derive(Default)]
pub(super) struct Openh264 {
    pub(super) status: Openh264Status,
    /// The running job: aborting it cancels the download and removes its temporary files.
    job: Option<tokio::task::JoinHandle<()>>,
    /// Counts jobs, so a stopped job's last reports, still on their way, are dropped.
    generation: u64,
    /// The setting as last applied: only a change starts or stops anything.
    applied: Option<bool>,
    /// Turns the running job's switch off: a load it hasn't started yet then won't start.
    on: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
}

impl Drop for Openh264 {
    fn drop(&mut self) {
        if let Some(job) = self.job.take() {
            job.abort();
        }
    }
}

impl AppRoot {
    /// Starts or stops the job to match the setting. Called at start and on every voice settings
    /// change; only the switch changing does anything, so a failure is tried again at the next
    /// start or when the switch is turned off and on, not on every other change.
    pub(super) fn sync_openh264(&mut self, cx: &mut Context<Self>) {
        let on = self.settings.get().voice.openh264;
        if self.services(cx).is_none() || self.openh264.applied == Some(on) {
            return;
        }
        self.openh264.applied = Some(on);
        if !on {
            if let Some(on) = self.openh264.on.take() {
                on.store(false, std::sync::atomic::Ordering::SeqCst);
            }
            if let Some(job) = self.openh264.job.take() {
                job.abort();
            }
            self.openh264.generation += 1;
            self.on_openh264_status(Self::openh264_off_status(), cx);
            return;
        }
        let Some(services) = self.services(cx) else {
            return;
        };
        // Nothing to fetch (already loaded, not needed, nothing published): say so without starting anything.
        if let Err(status) = crate::openh264::plan() {
            self.on_openh264_status(status, cx);
            return;
        }
        let client = match crate::openh264::client() {
            Ok(client) => client,
            Err(error) => {
                self.on_openh264_status(
                    Openh264Status::Failed {
                        reason: format!("no HTTP client: {error}").into(),
                    },
                    cx,
                );
                return;
            }
        };
        let dir = crate::openh264::library_dir(&services.data_dir);
        let user_agent = format!("Semaphore-Chat-Native/{}", env!("SEMAPHORE_VERSION"));
        self.openh264.generation += 1;
        let generation = self.openh264.generation;
        let (sender, receiver) = async_channel::unbounded();
        let (switch, on, gone) = crate::openh264::Switch::new();
        self.openh264.on = Some(on);
        let activity = self.activity.clone();
        let job_activity = activity.clone();
        self.openh264.job = Some(services.exec.handle().spawn(async move {
            let mut report = |status: Openh264Status| {
                let _ = sender.try_send(status);
                job_activity.bump();
            };
            crate::openh264::run(&client, &dir, &user_agent, &switch, &mut report).await;
        }));
        // A load already running when the switch went off still finishes. Once nothing of this
        // job is left, an off line says again whether a library is loaded.
        cx.spawn(async move |this, cx| {
            let _ = gone.recv().await;
            activity.bump();
            let _ = this.update(cx, |this, cx| {
                if this.openh264.applied == Some(false) {
                    let status = Self::openh264_off_status();
                    if this.openh264.status != status {
                        this.on_openh264_status(status, cx);
                    }
                }
            });
        })
        .detach();
        cx.spawn(async move |this, cx| {
            while let Ok(status) = receiver.recv().await {
                if this
                    .update(cx, |this, cx| {
                        // A job stopped while its last report was on the way says nothing.
                        if this.openh264.generation == generation {
                            this.on_openh264_status(status, cx)
                        }
                    })
                    .is_err()
                {
                    return;
                }
            }
        })
        .detach();
    }

    /// Off, and whether a library is loaded anyway (it stays until the app restarts).
    fn openh264_off_status() -> Openh264Status {
        if semaphore_media_livekit::openh264::loaded_version().is_some() {
            Openh264Status::OffUntilRestart
        } else {
            Openh264Status::Off
        }
    }

    /// Listens, for the app's life, for the library becoming needed mid-session: a share's
    /// probe found no VA-API encoder where files said there would be one. If the switch is on
    /// and the line said "not needed", the job starts. Call once.
    pub(super) fn watch_openh264_needed(&mut self, cx: &mut Context<Self>) {
        let (sender, receiver) = async_channel::bounded::<()>(1);
        let activity = self.activity.clone();
        semaphore_media_livekit::openh264::set_needed_listener(move || {
            let _ = sender.try_send(());
            activity.bump();
        });
        cx.spawn(async move |this, cx| {
            while receiver.recv().await.is_ok() {
                let updated = this.update(cx, |this, cx| {
                    if this.openh264.applied == Some(true)
                        && matches!(this.openh264.status, Openh264Status::NotNeeded(_))
                    {
                        log::info!("no hardware H.264 encoder after all: getting OpenH264");
                        this.openh264.applied = None;
                        this.sync_openh264(cx);
                    }
                });
                if updated.is_err() {
                    return;
                }
            }
        })
        .detach();
    }

    fn on_openh264_status(&mut self, status: Openh264Status, cx: &mut Context<Self>) {
        self.openh264.status = status.clone();
        if let Some(tab) = self.voice_tab(cx) {
            tab.update(cx, |tab, cx| tab.set_openh264_status(status, cx));
        }
    }
}
