//! A control sent again with the same id runs once (#1621): the Android emulator's network loses
//! answers, so its tests repeat a control they heard nothing back from.

use crate::lock;
use axum::body::{Body, Bytes, to_bytes};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use std::collections::VecDeque;
use std::future::Future;
use std::sync::{Arc, Mutex};
use tokio::sync::OnceCell;

/// The header with the caller's id for one control call; its repeats carry the same one.
pub(super) const CONTROL_ID: &str = "x-control-id";

/// How many calls' answers are kept. A repeat follows its first try within seconds.
const KEPT: usize = 64;

type Answer = (StatusCode, HeaderMap, Bytes);

/// The answers of the latest control calls with an id, newest last. A call still running has an
/// empty cell.
#[derive(Default)]
pub(crate) struct ControlIds(Mutex<VecDeque<(String, Arc<OnceCell<Answer>>)>>);

impl ControlIds {
    /// The answer of the control called with `id`: from `run` the first time, and that same answer
    /// from then on. A repeat that comes while the first still runs waits for it.
    pub(super) async fn once(
        &self,
        id: &str,
        name: &str,
        run: impl Future<Output = Response> + Send + 'static,
    ) -> Response {
        let (cell, repeat) = self.cell(id);
        if repeat {
            // In a device test's log: the first try arrived, so it was its answer that got lost.
            eprintln!(
                "fake-server: control {name} was sent again, id {id}: {}",
                if cell.initialized() {
                    "answered before"
                } else {
                    "still running"
                }
            );
        }
        // Its own task: a caller that gives up drops this request, not the control half-way.
        let answer = tokio::spawn(async move {
            cell.get_or_init(|| async { whole(run.await).await })
                .await
                .clone()
        });
        match answer.await {
            Ok(answer) => answer.into_response(),
            Err(failed) => (StatusCode::INTERNAL_SERVER_ERROR, failed.to_string()).into_response(),
        }
    }

    /// The cell for `id`'s answer, and whether the id was here before.
    fn cell(&self, id: &str) -> (Arc<OnceCell<Answer>>, bool) {
        let mut calls = lock(&self.0);
        if let Some((_, cell)) = calls.iter().find(|(kept, _)| kept == id) {
            return (cell.clone(), true);
        }
        if calls.len() == KEPT {
            calls.pop_front();
        }
        let cell = Arc::new(OnceCell::new());
        calls.push_back((id.to_owned(), cell.clone()));
        (cell, false)
    }
}

/// A response read to its end, so it can be given again.
async fn whole(response: Response<Body>) -> Answer {
    let (parts, body) = response.into_parts();
    let body = to_bytes(body, usize::MAX).await.unwrap_or_default();
    (parts.status, parts.headers, body)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;
    use tokio::sync::Notify;

    /// Longer than any answer here takes: a control that wrongly runs again waits at its gate.
    const LIMIT: Duration = Duration::from_secs(5);

    struct Counter {
        ids: ControlIds,
        runs: Arc<AtomicUsize>,
        gate: Arc<Notify>,
    }

    impl Counter {
        fn new() -> Self {
            Self {
                ids: ControlIds::default(),
                runs: Arc::default(),
                gate: Arc::default(),
            }
        }

        /// A control that answers how often it has run, once the gate lets it.
        async fn call(&self, id: &str, gated: bool) -> String {
            let (runs, gate) = (self.runs.clone(), self.gate.clone());
            let run = async move {
                let run = runs.fetch_add(1, Ordering::SeqCst) + 1;
                if gated {
                    gate.notified().await;
                }
                run.to_string().into_response()
            };
            let (_, _, body) = whole(self.ids.once(id, "count", run).await).await;
            String::from_utf8(body.to_vec()).unwrap()
        }
    }

    #[tokio::test]
    async fn a_repeat_while_the_first_still_runs_waits_for_its_answer() {
        let counter = Counter::new();
        let both = async {
            tokio::join!(counter.call("a", true), counter.call("a", true), async {
                while counter.runs.load(Ordering::SeqCst) == 0 {
                    tokio::task::yield_now().await;
                }
                counter.gate.notify_one();
            })
        };
        let (first, second, ()) = tokio::time::timeout(LIMIT, both)
            .await
            .expect("the repeat waits for the first run, not for one of its own");
        assert_eq!((first.as_str(), second.as_str()), ("1", "1"));
    }

    #[tokio::test]
    async fn a_caller_that_gives_up_does_not_stop_the_control_or_make_it_run_twice() {
        let counter = Counter::new();
        let gave_up =
            tokio::time::timeout(Duration::from_millis(50), counter.call("a", true)).await;
        assert!(gave_up.is_err());
        counter.gate.notify_one();
        let repeat = tokio::time::timeout(LIMIT, counter.call("a", true))
            .await
            .expect("the repeat gets the first run's answer");
        assert_eq!(repeat, "1");
    }

    #[tokio::test]
    async fn only_the_latest_answers_are_kept() {
        let counter = Counter::new();
        for id in 0..=KEPT {
            counter.call(&id.to_string(), false).await;
        }
        assert_eq!(lock(&counter.ids.0).len(), KEPT);
        assert_eq!(
            counter.call(&KEPT.to_string(), false).await,
            (KEPT + 1).to_string()
        );
        assert_eq!(counter.call("0", false).await, (KEPT + 2).to_string());
    }
}
