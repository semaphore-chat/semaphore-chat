//! The film strip and loudness of the open capture dialog's snapshot, for a replay recorded on
//! this computer (`crate::replay_overview` makes them on a thread of its own).
//!
//! One is made at a time (the next waits for the last to end), held by the dialog's `LocalCapture`: a newer snapshot, a closed dialog
//! and a sign-out drop it, which stops the thread and everything it would still have said. What
//! is ready goes to the dialog at most every [`BATCH`].
//!
//! A newer snapshot starts with the last one's stills and loudness moved to where their moments
//! are now (those no longer in it are dropped); each new still takes the old ones' place around it.

use super::super::server_root::ServerRoot;
use crate::replay_overview::{
    self, DEFAULT_STILLS, LOUDNESS_SLICES, ReplayOverviewHandle, ReplayOverviewUpdate,
};
use gpui_kit::*;
use semaphore_ui::replay::{FilmStill, ReplayOverview};
use std::sync::mpsc::{self, TryRecvError};
use std::time::Duration;

/// How often what is ready goes to the dialog.
const BATCH: Duration = Duration::from_millis(100);

pub(in crate::root) struct Film {
    snapshot_id: String,
    strip: Strip,
    _build: ReplayOverviewHandle,
    _batches: Task<()>,
    /// Which sound the loudness is of: raised when it changes.
    sound: u64,
    /// The loudness made again for a changed sound.
    _again: Option<(ReplayOverviewHandle, Task<()>)>,
}

/// What the dialog is given, on one snapshot's times.
struct Strip {
    /// The snapshot's second 0 on the recording's clock.
    start_us: u64,
    length_ms: u64,
    /// In the order of time; `true` for this snapshot's own, `false` for the last one's.
    stills: Vec<(bool, FilmStill)>,
    loudness: Vec<f32>,
}

impl Strip {
    /// The strip of a new snapshot, holding what `before` had of the same moments.
    fn after(before: Option<&Strip>, start_us: u64, length_ms: u64) -> Self {
        let mut strip = Self {
            start_us,
            length_ms,
            stills: Vec::new(),
            loudness: Vec::new(),
        };
        let Some(before) = before else {
            return strip;
        };
        // How much later the new snapshot has a moment than the old one did.
        let by = (i128::from(before.start_us) - i128::from(start_us)) / 1_000;
        strip.stills = before
            .stills
            .iter()
            .filter_map(|(_, still)| {
                let at = u64::try_from(i128::from(still.at_ms) + by).ok()?;
                (at <= length_ms).then(|| {
                    let mut still = still.clone();
                    still.at_ms = at;
                    (false, still)
                })
            })
            .collect();
        let count = before.loudness.len();
        if count > 0 && before.length_ms > 0 {
            strip.loudness = (0..LOUDNESS_SLICES)
                .map(|slice| {
                    let at = (slice as f64 + 0.5) / LOUDNESS_SLICES as f64 * length_ms as f64;
                    let was = (at - by as f64) / before.length_ms as f64;
                    if (0. ..1.).contains(&was) {
                        before.loudness[((was * count as f64) as usize).min(count - 1)]
                    } else {
                        0.
                    }
                })
                .collect();
        }
        strip
    }

    fn take(&mut self, update: ReplayOverviewUpdate) {
        match update {
            ReplayOverviewUpdate::Still { still, .. } => {
                // Half the room between two stills of this snapshot.
                let near = self.length_ms / (2 * (DEFAULT_STILLS as u64 - 1));
                self.stills
                    .retain(|(own, had)| *own || had.at_ms.abs_diff(still.at_ms) > near);
                let at = self
                    .stills
                    .partition_point(|(_, had)| had.at_ms <= still.at_ms);
                self.stills.insert(at, (true, still));
            }
            ReplayOverviewUpdate::Loudness(loudness) => self.loudness = loudness,
        }
    }

    fn overview(&self) -> ReplayOverview {
        ReplayOverview {
            // The pictures' bytes are shared, not copied.
            stills: self.stills.iter().map(|(_, still)| still.clone()).collect(),
            loudness: self.loudness.clone(),
        }
    }
}

impl ServerRoot {
    /// Starts the strip of the snapshot the open dialog's trim has just taken up.
    pub(super) fn start_film(&mut self, cx: &mut Context<Self>) {
        let Some(capture) = &mut self.replay.capture else {
            return;
        };
        let dialog = capture.dialog.clone();
        let Some(local) = &mut capture.local else {
            return;
        };
        let Some(trim) = local.trim.clone() else {
            return;
        };
        // An answer the trimmer didn't take (an older request's) gets no strip.
        if dialog.read(cx).trim().read(cx).snapshot_id() != Some(trim.id.as_str())
            || local
                .film
                .as_ref()
                .is_some_and(|film| film.snapshot_id == trim.id)
        {
            return;
        }
        let strip = Strip::after(
            local.film.as_ref().map(|film| &film.strip),
            trim.start_us,
            u64::from(trim.seconds) * 1_000,
        );
        let (said, updates) = mpsc::channel();
        let files = trim.files.clone();
        let build = replay_overview::build(
            &self.replay.film_lane,
            trim.files.snapshot().clone(),
            trim.start_us,
            Duration::from_secs(u64::from(trim.seconds)),
            DEFAULT_STILLS,
            (local.replays.clip_sound(), trim.files.volumes().clone()),
            move |update| {
                // The worker holds the files until it ends.
                let _ = &files;
                let _ = said.send(update);
            },
        );
        let batches = follow(updates, 0, cx);
        let overview = strip.overview();
        local.film = Some(Film {
            snapshot_id: trim.id.clone(),
            strip,
            _build: build,
            _batches: batches,
            sound: 0,
            _again: None,
        });
        dialog.update(cx, |dialog, cx| dialog.set_overview(Some(overview), cx));
    }

    /// The sound in the clip changed: the loudness is made again, the stills stay.
    pub(super) fn remake_loudness(&mut self, cx: &mut Context<Self>) {
        let Some(local) = self
            .replay
            .capture
            .as_mut()
            .and_then(|capture| capture.local.as_mut())
        else {
            return;
        };
        let (Some(trim), Some(film)) = (&local.trim, &mut local.film) else {
            return;
        };
        film.snapshot_id.clone_from(&trim.id);
        film.sound += 1;
        let (said, updates) = mpsc::channel();
        // It waits for whoever holds the lane: one worker at a time, the stills' one first.
        let files = trim.files.clone();
        let build = replay_overview::build(
            &self.replay.film_lane,
            trim.files.snapshot().clone(),
            trim.start_us,
            Duration::from_secs(u64::from(trim.seconds)),
            0,
            (local.replays.clip_sound(), trim.files.volumes().clone()),
            move |update| {
                // The worker holds the files until it ends.
                let _ = &files;
                let _ = said.send(update);
            },
        );
        film._again = Some((build, follow(updates, film.sound, cx)));
    }

    /// `sound`: which sound the worker that said these heard.
    pub(super) fn take_film(
        &mut self,
        updates: Vec<ReplayOverviewUpdate>,
        sound: u64,
        cx: &mut Context<Self>,
    ) {
        let Some(capture) = &mut self.replay.capture else {
            return;
        };
        let Some(film) = capture.local.as_mut().and_then(|local| local.film.as_mut()) else {
            return;
        };
        for update in updates {
            let of_old_sound =
                matches!(update, ReplayOverviewUpdate::Loudness(_)) && sound != film.sound;
            if !of_old_sound {
                film.strip.take(update);
            }
        }
        let overview = film.strip.overview();
        capture
            .dialog
            .update(cx, |dialog, cx| dialog.set_overview(Some(overview), cx));
    }
}

/// Hands the dialog what a worker makes, in batches.
fn follow(
    updates: mpsc::Receiver<ReplayOverviewUpdate>,
    sound: u64,
    cx: &mut Context<ServerRoot>,
) -> Task<()> {
    // Looked at on a timer rather than woken: that is the batching too.
    cx.spawn(async move |this, cx| {
        let mut over = false;
        while !over {
            cx.background_executor().timer(BATCH).await;
            let mut ready = Vec::new();
            loop {
                match updates.try_recv() {
                    Ok(update) => ready.push(update),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        over = true;
                        break;
                    }
                }
            }
            if !ready.is_empty()
                && this
                    .update(cx, |root, cx| root.take_film(ready, sound, cx))
                    .is_err()
            {
                break;
            }
        }
    })
}

#[cfg(test)]
mod tests;
