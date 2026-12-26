//! Queued clips' bookkeeping: which jobs this session waits for, ends
//! that came before their job's 202 reached here, and where an end goes. The core event can
//! reach the UI before the queue call's answer does, so the app keeps its own early ends.

use semaphore_core::model::ReplayClipResult;

/// Ends kept for jobs not yet heard of.
pub(super) const EARLY_KEPT: usize = 8;

#[derive(Default)]
pub(super) struct ClipJobs {
    /// Queued clips whose end hasn't come.
    jobs: Vec<String>,
    /// Ends that came before their job's 202 reached here, oldest first.
    early: Vec<(String, ReplayClipResult)>,
}

impl ClipJobs {
    /// The server took `job_id`: its end, if that came first; else it's waited for.
    pub(super) fn queued(&mut self, job_id: &str) -> Option<ReplayClipResult> {
        if let Some(at) = self.early.iter().position(|(id, _)| id == job_id) {
            return Some(self.early.remove(at).1);
        }
        self.jobs.push(job_id.to_owned());
        None
    }

    /// `CoreEvent::ReplayClipFinished`: the end to act on now, or `None` when its 202 hasn't
    /// reached here (kept for it, the oldest dropped past [`EARLY_KEPT`]).
    pub(super) fn finished(
        &mut self,
        job_id: &str,
        result: ReplayClipResult,
    ) -> Option<ReplayClipResult> {
        if let Some(at) = self.jobs.iter().position(|id| id == job_id) {
            self.jobs.remove(at);
            return Some(result);
        }
        if self.early.len() >= EARLY_KEPT {
            self.early.remove(0);
        }
        self.early.push((job_id.to_owned(), result));
        None
    }
}

/// Where a queued clip's end goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum ClipEnd {
    /// Its dialog is open: it shows the saved clip (this id).
    ShowSaved(String),
    /// Its dialog is open: the failure in it.
    DialogFailed(String),
    /// No dialog waits for it (closed, or a newer one): "Recording saved" as a toast.
    SavedToast,
    /// No dialog waits for it: the failure as a toast.
    FailureToast(String),
}

/// `waiting`: the job the open dialog waits for, if one is open and waits.
pub(super) fn route(job_id: &str, result: ReplayClipResult, waiting: Option<&str>) -> ClipEnd {
    let ours = waiting == Some(job_id);
    match result {
        ReplayClipResult::Saved { clip } if ours => ClipEnd::ShowSaved(clip.clip_id),
        ReplayClipResult::Saved { .. } => ClipEnd::SavedToast,
        ReplayClipResult::Failed { message } if ours => ClipEnd::DialogFailed(message),
        ReplayClipResult::Failed { message } => ClipEnd::FailureToast(message),
    }
}

/// Closing the dialog: while its clip is still made, say so (its end comes as a toast).
pub(super) fn closing_toast(processing: bool) -> Option<&'static str> {
    processing.then_some(semaphore_ui::replay::PROCESSING)
}

#[cfg(test)]
mod tests {
    use super::*;
    use semaphore_core::model::CapturedClip;

    fn saved() -> ReplayClipResult {
        ReplayClipResult::Saved {
            clip: CapturedClip {
                clip_id: "c".into(),
                file_id: "f".into(),
                duration_seconds: 30,
                size_bytes: 1,
                download_url: "/file/f".into(),
                message_id: None,
            },
        }
    }

    fn failed(message: &str) -> ReplayClipResult {
        ReplayClipResult::Failed {
            message: message.into(),
        }
    }

    #[test]
    fn an_end_before_its_202_is_kept_and_acted_on_once_queued() {
        let mut jobs = ClipJobs::default();
        assert_eq!(jobs.finished("job-1", saved()), None, "not ours yet");
        assert_eq!(jobs.queued("job-1"), Some(saved()));
        // Once: a repeat of the event is for a job no longer waited for.
        assert_eq!(jobs.finished("job-1", saved()), None);
        assert_eq!(jobs.queued("job-2"), None);
        assert_eq!(jobs.finished("job-2", failed("x")), Some(failed("x")));
        assert_eq!(
            route("job-2", failed("x"), Some("job-2")),
            ClipEnd::DialogFailed("x".into())
        );
        assert_eq!(
            route("job-1", saved(), Some("job-1")),
            ClipEnd::ShowSaved("c".into())
        );
    }

    #[test]
    fn cancel_while_processing_says_so_and_the_end_comes_as_a_toast() {
        assert_eq!(closing_toast(true), Some(semaphore_ui::replay::PROCESSING));
        assert_eq!(closing_toast(false), None);
        let mut jobs = ClipJobs::default();
        assert_eq!(jobs.queued("job-1"), None);
        // The dialog is gone: nothing waits.
        let end = jobs.finished("job-1", saved()).unwrap();
        assert_eq!(route("job-1", end, None), ClipEnd::SavedToast);
        assert_eq!(jobs.queued("job-2"), None);
        let end = jobs.finished("job-2", failed("Encoding failed")).unwrap();
        assert_eq!(
            route("job-2", end, None),
            ClipEnd::FailureToast("Encoding failed".into())
        );
    }

    #[test]
    fn an_older_jobs_end_leaves_a_reopened_dialog_alone() {
        let mut jobs = ClipJobs::default();
        assert_eq!(jobs.queued("old"), None);
        // Closed, reopened: the new dialog waits for nothing, then for its own job.
        let end = jobs.finished("old", saved()).unwrap();
        assert_eq!(route("old", end.clone(), None), ClipEnd::SavedToast);
        assert_eq!(route("old", end, Some("new")), ClipEnd::SavedToast);
        assert_eq!(
            route("old", failed("x"), Some("new")),
            ClipEnd::FailureToast("x".into())
        );
    }

    #[test]
    fn early_ends_are_bounded_and_the_oldest_goes() {
        let mut jobs = ClipJobs::default();
        for n in 0..=EARLY_KEPT {
            assert_eq!(jobs.finished(&format!("job-{n}"), saved()), None);
        }
        assert_eq!(jobs.early.len(), EARLY_KEPT);
        assert_eq!(jobs.queued("job-0"), None, "dropped: waited for instead");
        assert_eq!(jobs.queued(&format!("job-{EARLY_KEPT}")), Some(saved()));
        assert_eq!(jobs.queued("job-1"), Some(saved()));
    }
}
