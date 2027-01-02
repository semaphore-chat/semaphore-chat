//! The window's own rules, below `Core`: what each updater leaves in the rows, the ops a UI is
//! sent, and malformed or out-of-order input. `tests/client.rs` covers the same code end to end.
//!
//! Ids are `m000`, `m001`, ...: the server's order is their number.

use super::*;
use crate::e2ee::chat::opened::Chats;
use serde_json::json;

fn id(n: u32) -> String {
    format!("m{n:03}")
}

fn dto(n: u32) -> MessageDto {
    named(&id(n), &id(n))
}

fn named(id: &str, text: &str) -> MessageDto {
    serde_json::from_value(json!({
        "id": id,
        "channelId": "c",
        "authorId": "u",
        "spans": [{ "type": "PLAINTEXT", "text": text }],
        "attachments": [],
        "reactions": [],
        "pinned": false,
        "replyCount": 0,
        "sentAt": "2026-09-22T18:00:00.000Z",
    }))
    .unwrap()
}

/// A page as the server sends one: newest first.
fn page(newest_first: &[u32]) -> Vec<MessageDto> {
    newest_first.iter().copied().map(dto).collect()
}

/// A loaded window at the live edge holding `oldest..=newest`.
fn window(oldest: u32, newest: u32) -> Window {
    let mut window = Window::unloaded();
    window.apply_live_page(
        page(&(oldest..=newest).rev().collect::<Vec<_>>()),
        Some(id(oldest)),
    );
    window
}

fn ids(window: &Window) -> Vec<String> {
    window
        .rows()
        .map(|row| row.message.dto.id.clone())
        .collect()
}

fn texts(window: &Window) -> Vec<String> {
    window
        .rows()
        .map(|row| match row.message.dto.spans.first() {
            Some(span) => span.text.clone().unwrap_or_default(),
            None => String::new(),
        })
        .collect()
}

/// What must hold after anything: seqs strictly rising, every row indexed once under its seq.
fn assert_consistent(window: &Window) {
    let seqs: Vec<i64> = window.rows().map(|row| row.seq).collect();
    assert!(
        seqs.windows(2).all(|pair| pair[0] < pair[1]),
        "seqs out of order: {seqs:?}"
    );
    assert_eq!(
        window.by_id.len(),
        window.rows.len(),
        "index and rows disagree: {:?}",
        ids(window)
    );
    for row in window.rows() {
        assert_eq!(
            window.by_id.get(&row.message.dto.id),
            Some(&row.seq),
            "{} is not indexed under its seq",
            row.message.dto.id
        );
    }
}

/// Settled rows in the server's order.
fn assert_in_server_order(window: &Window) {
    let settled: Vec<String> = window
        .rows()
        .filter(|row| !row.message.is_placeholder())
        .map(|row| row.message.dto.id.clone())
        .collect();
    let mut sorted = settled.clone();
    sorted.sort();
    assert_eq!(settled, sorted);
}

fn project_row(row: &Row) -> MessageRow {
    let chats = Chats::default();
    project(
        row,
        "me",
        &mut |_| None,
        &HashMap::new(),
        &|_| None,
        &chats,
        None,
    )
}

/// The list a UI holds, kept up to date only through the ops it is sent.
#[derive(Default)]
struct Ui(Vec<MessageRow>);

impl Ui {
    fn sync(&mut self, window: &mut Window) {
        for op in window.take_ops(|row, _| project_row(row)) {
            match op {
                ListOp::Reset { rows } => self.0 = rows,
                ListOp::Insert { index, rows } => {
                    let at = index as usize;
                    assert!(at <= self.0.len(), "insert past the end");
                    self.0.splice(at..at, rows);
                }
                ListOp::Remove { index, count } => {
                    let (at, count) = (index as usize, count as usize);
                    assert!(count > 0, "an empty remove");
                    assert!(at + count <= self.0.len(), "remove past the end");
                    self.0.drain(at..at + count);
                }
                ListOp::Replace { index, rows } => {
                    let at = index as usize;
                    assert!(!rows.is_empty(), "an empty replace");
                    assert!(at + rows.len() <= self.0.len(), "replace past the end");
                    for (offset, row) in rows.into_iter().enumerate() {
                        self.0[at + offset] = row;
                    }
                }
            }
        }
        let shown: Vec<(i64, u64, Option<String>)> = self
            .0
            .iter()
            .map(|row| (row.seq, row.revision, row.id.clone()))
            .collect();
        let wanted: Vec<(i64, u64, Option<String>)> = window
            .rows()
            .map(project_row)
            .map(|row| (row.seq, row.revision, row.id))
            .collect();
        assert_eq!(shown, wanted, "the UI's list drifted from the window");
    }
}

// --- Paging ---

#[test]
fn older_pages_go_on_top_and_newer_pages_reattach_a_detached_window() {
    let mut window = Window::unloaded();
    window.apply_around_page(page(&[12, 11, 10]), Some(id(10)), true);
    assert!(window.is_detached_from_live_edge());
    assert_eq!(window.newer_cursor(), Some(id(12)));

    window.apply_older_page(page(&[9, 8]), Some(id(8)));
    assert_eq!(window.older_cursor(), Some(Some(id(8))));
    assert!(window.apply_newer_page(page(&[14, 13]), true));
    assert!(window.is_detached_from_live_edge());
    assert!(window.apply_newer_page(page(&[15]), false));

    assert!(!window.is_detached_from_live_edge());
    assert_eq!(window.newer_cursor(), None);
    assert_eq!(ids(&window), (8..=15).map(id).collect::<Vec<_>>());
    assert_consistent(&window);
}

#[test]
fn a_last_older_page_marks_the_start_and_there_is_nothing_more_to_ask_for() {
    let mut window = window(5, 9);
    window.apply_older_page(page(&[4, 3]), None);
    assert_eq!(window.older_cursor(), None);
    // An empty last page too.
    let mut window = self::window(5, 9);
    window.apply_older_page(Vec::new(), None);
    assert_eq!(window.older_cursor(), None);
    assert_eq!(ids(&window), (5..=9).map(id).collect::<Vec<_>>());
}

#[test]
fn an_unloaded_window_takes_nothing_and_asks_for_nothing() {
    let mut window = Window::unloaded();
    assert!(!window.prepend(StoredMessage::from_server(dto(1))));
    assert!(!window.reconcile_echo(dto(1)));
    assert!(!window.update(dto(1), None));
    assert!(!window.delete(&id(1)));
    assert_eq!(window.older_cursor(), None);
    assert_eq!(window.newer_cursor(), None);
    assert!(window.is_empty());
}

#[test]
fn overlapping_pages_update_the_rows_they_share_instead_of_repeating_them() {
    let mut window = window(5, 9);
    let mut edited = dto(5);
    edited.spans[0].text = Some("edited".into());
    window.apply_older_page(vec![edited, dto(4)], Some(id(4)));
    assert_eq!(ids(&window), (4..=9).map(id).collect::<Vec<_>>());
    assert_eq!(texts(&window)[1], "edited");

    let mut window = Window::unloaded();
    window.apply_around_page(page(&[7, 6, 5]), Some(id(5)), true);
    assert!(window.apply_newer_page(page(&[9, 8, 7]), false));
    assert_eq!(ids(&window), (5..=9).map(id).collect::<Vec<_>>());
    assert_consistent(&window);
}

#[test]
fn a_detached_window_takes_no_live_rows() {
    let mut window = Window::unloaded();
    window.apply_around_page(page(&[3, 2, 1]), Some(id(1)), true);
    assert!(!window.prepend(StoredMessage::from_server(dto(50))));
    assert!(!window.reconcile_echo(dto(50)));
    assert_eq!(ids(&window), (1..=3).map(id).collect::<Vec<_>>());
}

// --- Events ---

#[test]
fn an_event_for_a_row_that_is_not_loaded_changes_nothing() {
    let mut window = window(1, 3);
    assert!(!window.update(dto(9), None));
    assert!(!window.delete(&id(9)));
    assert!(!window.edit(&id(9), |dto| dto.pinned = true));
    assert!(!window.replace_optimistic("pending-x", StoredMessage::from_server(dto(9))));
    assert!(!window.remove_optimistic("pending-x"));
    assert!(!window.mark_failed(
        "pending-x",
        ErrorView {
            code: "X".into(),
            message: "x".into(),
            retryable: true,
            retry_after_ms: None
        }
    ));
    assert_eq!(ids(&window), (1..=3).map(id).collect::<Vec<_>>());
}

#[test]
fn a_repeated_new_message_merges_into_its_row() {
    let mut window = window(1, 3);
    let seq = window.rows().last().unwrap().seq;
    let mut again = dto(3);
    again.spans[0].text = Some("again".into());
    assert!(window.reconcile_echo(again));
    assert_eq!(ids(&window), (1..=3).map(id).collect::<Vec<_>>());
    assert_eq!(window.rows().last().unwrap().seq, seq);
    assert_eq!(texts(&window)[2], "again");
}

#[test]
fn an_update_before_its_message_is_dropped_and_the_message_still_arrives() {
    let mut window = window(1, 3);
    assert!(!window.update(named(&id(4), "edited"), None));
    assert!(window.reconcile_echo(named(&id(4), "first")));
    assert_eq!(texts(&window).last().unwrap(), "first");
}

#[test]
fn an_event_during_a_fetch_is_applied_again_over_its_answer() {
    let mut window = window(1, 3);
    window.begin_fetch();
    window.reconcile_echo(dto(4));
    window.note_upsert(&id(4), Some(dto(4)));
    window.note_delete(&id(2));
    window.delete(&id(2));
    // The answer predates both.
    window.apply_live_page(page(&[3, 2, 1]), None);
    window.end_fetch();
    assert_eq!(ids(&window), [id(1), id(3), id(4)]);
    assert_consistent(&window);
}

#[test]
fn overlapping_fetches_both_see_what_happened_during_either() {
    let mut window = window(1, 3);
    window.begin_fetch();
    window.begin_fetch();
    window.reconcile_echo(dto(4));
    window.note_upsert(&id(4), None);
    window.apply_live_page(page(&[3, 2, 1]), None);
    window.end_fetch();
    assert_eq!(ids(&window).last(), Some(&id(4)));
    window.apply_live_page(page(&[3, 2, 1]), None);
    window.end_fetch();
    assert_eq!(ids(&window).last(), Some(&id(4)));
    // Done: nothing is replayed any more.
    window.apply_live_page(page(&[3, 2, 1]), None);
    window.end_fetch();
    assert_eq!(ids(&window).last(), Some(&id(3)));
    assert_eq!(window.fetching, 0);
}

// --- Resync ---

#[test]
fn a_resync_merges_missed_rows_and_drops_rows_the_server_no_longer_has() {
    let mut window = window(1, 5);
    let seqs: HashMap<String, i64> = window
        .rows()
        .map(|row| (row.message.dto.id.clone(), row.seq))
        .collect();
    // 3 was deleted, 6 and 7 arrived.
    assert_eq!(
        window.apply_resync(page(&[7, 6, 5, 4, 2, 1]), true, false),
        ResyncOutcome::Merged
    );
    assert_eq!(ids(&window), [1, 2, 4, 5, 6, 7].map(id));
    for row in window.rows() {
        if let Some(seq) = seqs.get(&row.message.dto.id) {
            assert_eq!(row.seq, *seq, "{} moved", row.message.dto.id);
        }
    }
    assert_consistent(&window);
}

#[test]
fn a_resync_that_does_not_reach_the_oldest_row_keeps_what_it_did_not_cover() {
    let mut window = window(1, 6);
    assert_eq!(
        window.apply_resync(page(&[8, 7, 6, 4]), false, false),
        ResyncOutcome::Merged
    );
    // 5 is gone (between 4 and 6, inside what the server sent); 1-3 weren't covered.
    assert_eq!(ids(&window), [1, 2, 3, 4, 6, 7, 8].map(id));
    assert_in_server_order(&window);
}

#[test]
fn missed_rows_older_than_every_known_one_go_first() {
    // The server's page reached past the oldest loaded row: rows older than it come first.
    let mut window = window(5, 7);
    assert_eq!(
        window.apply_resync(page(&[8, 7, 6, 5, 4, 3]), true, false),
        ResyncOutcome::Merged
    );
    assert_eq!(ids(&window), (3..=8).map(id).collect::<Vec<_>>());
    assert_consistent(&window);
}

#[test]
fn missed_rows_older_than_the_first_known_one_go_after_older_rows_not_covered() {
    // Audit bug 7's case: a capped resync (`reaches_oldest` false) whose oldest rows are missed
    // ones. They are newer than every loaded row the server didn't cover, so they go after them.
    // A window is contiguous, so such rows can only be older than the oldest loaded one, where
    // the first-slot placement is right: this proves that, rather than a bug.
    let mut window = window(1, 4);
    assert_eq!(
        window.apply_resync(page(&[6, 5, 4, 0]), false, false),
        ResyncOutcome::Merged
    );
    assert_in_server_order(&window);
    assert_consistent(&window);
}

#[test]
fn a_resync_that_shares_no_row_asks_for_a_reset() {
    let mut window = window(1, 3);
    let before = ids(&window);
    assert_eq!(
        window.apply_resync(page(&[9, 8, 7]), false, false),
        ResyncOutcome::NeedsReset
    );
    assert_eq!(ids(&window), before, "nothing changed on the way");
    assert_eq!(
        window.apply_resync(Vec::new(), true, false),
        ResyncOutcome::NeedsReset
    );
}

#[test]
fn a_gap_with_no_seqs_left_between_two_rows_asks_for_a_reset() {
    let mut window = window(0, 1);
    let mut inserted: Vec<u32> = Vec::new();
    let mut outcome = ResyncOutcome::Merged;
    // Each round slots one row just after the oldest, halving the room there.
    for round in 0..64 {
        let fresh = 1000 - round;
        // Newest first: 1, the rows slotted so far (newest to oldest), the fresh one, then 0. The
        // fresh row goes between 0 and the last one slotted. Positions, not numbers, order these.
        let mut server = vec![1];
        server.extend(inserted.iter().rev().copied());
        server.push(fresh);
        server.push(0);
        outcome = window.apply_resync(server.iter().map(|n| dto(*n)).collect(), true, false);
        if outcome == ResyncOutcome::NeedsReset {
            break;
        }
        inserted.insert(0, fresh);
        assert_consistent(&window);
    }
    assert_eq!(outcome, ResyncOutcome::NeedsReset);
    assert!(inserted.len() >= 19, "only {} fitted", inserted.len());
}

// --- What a UI is sent ---

#[test]
fn ops_take_a_ui_from_what_it_has_to_what_is_there() {
    let mut window = window(1, 5);
    let mut ui = Ui::default();
    window.show();
    ui.sync(&mut window);
    assert_eq!(ui.0.len(), 5);

    // A removal, an insert at both ends, and two edits in one batch.
    window.delete(&id(3));
    window.apply_older_page(page(&[0]), Some(id(0)));
    window.reconcile_echo(dto(6));
    window.edit(&id(1), |dto| dto.pinned = true);
    window.edit(&id(5), |dto| dto.pinned = true);
    ui.sync(&mut window);

    // Nothing changed: nothing is sent.
    assert!(window.take_ops(|row, _| project_row(row)).is_empty());
}

#[test]
fn a_row_added_and_removed_in_one_batch_is_no_op() {
    let mut window = window(1, 3);
    let mut ui = Ui::default();
    window.show();
    ui.sync(&mut window);
    window.reconcile_echo(dto(4));
    window.delete(&id(4));
    assert!(window.take_ops(|row, _| project_row(row)).is_empty());
}

#[test]
fn a_hidden_window_sends_nothing_and_shows_again_from_a_reset() {
    let mut window = window(1, 3);
    assert!(
        window.take_ops(|row, _| project_row(row)).is_empty(),
        "never shown"
    );
    window.show();
    let mut ui = Ui::default();
    ui.sync(&mut window);
    window.hide();
    window.reconcile_echo(dto(4));
    assert!(window.take_ops(|row, _| project_row(row)).is_empty());
    window.show();
    let ops = window.take_ops(|row, _| project_row(row));
    assert!(matches!(ops.as_slice(), [ListOp::Reset { rows }] if rows.len() == 4));
}

#[test]
fn replacing_the_rows_while_shown_resets_the_ui() {
    let mut window = window(1, 3);
    window.show();
    let mut ui = Ui::default();
    ui.sync(&mut window);
    window.apply_live_page(page(&[9, 8]), Some(id(8)));
    let ops = window.take_ops(|row, _| project_row(row));
    assert!(matches!(ops.as_slice(), [ListOp::Reset { rows }] if rows.len() == 2));
}

// --- bug:seq-reuse ---

#[test]
fn a_row_slotted_where_one_was_just_deleted_reaches_the_ui() {
    // The resync deletes 2 and slots 9 between 1 and 3: 9 gets the seq 2 had. The UI must still
    // be told, or it keeps showing the deleted row.
    let mut window = window(1, 3);
    window.show();
    let mut ui = Ui::default();
    ui.sync(&mut window);

    assert_eq!(
        window.apply_resync(vec![dto(3), named("m009", "missed"), dto(1)], true, false),
        ResyncOutcome::Merged
    );

    ui.sync(&mut window);
    assert_eq!(ui.0[1].display, "missed");
}

// --- Properties ---

use proptest::prelude::*;
use proptest::test_runner::{Config, RngSeed};

/// A step a window can take, with ids drawn from a small pool so they collide.
#[derive(Debug, Clone)]
enum Step {
    /// A live page of these ids (sorted newest first before use).
    Live(Vec<u32>),
    /// A page of ids older than the oldest loaded, at most `.0` of them.
    Older(u8),
    /// A new message, newer than everything.
    New,
    /// A repeat of a message's echo.
    Echo(u32),
    Edit(u32),
    Delete(u32),
    /// The server's rows after a gap: a subset of the pool, possibly with a new one on top.
    Resync(Vec<u32>, bool, bool),
    Hold(bool),
    Show,
    Hide,
}

fn step() -> impl Strategy<Value = Step> {
    let ids =
        || prop::collection::btree_set(0u32..60, 0..12).prop_map(|set| set.into_iter().collect());
    prop_oneof![
        1 => ids().prop_map(Step::Live),
        2 => (0u8..5).prop_map(Step::Older),
        3 => Just(Step::New),
        1 => (0u32..80).prop_map(Step::Echo),
        2 => (0u32..80).prop_map(Step::Edit),
        2 => (0u32..80).prop_map(Step::Delete),
        1 => (ids(), any::<bool>(), any::<bool>()).prop_map(|(ids, new, reach)| Step::Resync(ids, new, reach)),
        1 => any::<bool>().prop_map(Step::Hold),
        1 => Just(Step::Show),
        1 => Just(Step::Hide),
    ]
}

struct Model {
    window: Window,
    ui: Ui,
    shown: bool,
    /// The next new message's number: above every id in the pool.
    next: u32,
}

impl Model {
    fn new() -> Self {
        Self {
            window: window(30, 39),
            ui: Ui::default(),
            shown: false,
            next: 100,
        }
    }

    fn apply(&mut self, step: Step) {
        match step {
            Step::Live(mut ids) => {
                ids.sort_unstable_by(|a, b| b.cmp(a));
                let token = ids.last().map(|oldest| id(*oldest));
                self.window.apply_live_page(page(&ids), token);
            }
            Step::Older(count) => {
                let oldest = self
                    .window
                    .rows()
                    .find_map(|row| row.message.dto.id[1..].parse::<u32>().ok())
                    .unwrap_or(0);
                let older: Vec<u32> = (oldest.saturating_sub(u32::from(count))..oldest)
                    .rev()
                    .collect();
                if self.window.older_cursor().is_some() && !older.is_empty() {
                    let token = older.last().map(|n| id(*n));
                    self.window.apply_older_page(page(&older), token);
                }
            }
            Step::New => {
                self.window.reconcile_echo(dto(self.next));
                self.window.evict_oldest();
                self.next += 1;
            }
            Step::Echo(n) => {
                if self.window.holds_id(&id(n)) {
                    self.window.reconcile_echo(dto(n));
                }
            }
            Step::Edit(n) => {
                self.window.update(named(&id(n), "edited"), None);
            }
            Step::Delete(n) => {
                self.window.delete(&id(n));
            }
            Step::Resync(mut ids, new, reaches) => {
                if new {
                    ids.push(self.next);
                    self.next += 1;
                }
                ids.sort_unstable_by(|a, b| b.cmp(a));
                // Any subset of the pool: loaded rows, rows never loaded, maybe one newer than all.
                // What doesn't connect is reset, as core does.
                if self.window.apply_resync(page(&ids), reaches, false) == ResyncOutcome::NeedsReset
                {
                    self.window
                        .apply_live_page(page(&ids), ids.last().map(|n| id(*n)));
                }
            }
            Step::Hold(on) => self.window.hold(on.then_some((i64::MIN, i64::MAX))),
            Step::Show => {
                self.window.show();
                self.shown = true;
            }
            Step::Hide => {
                self.window.hide();
                self.shown = false;
            }
        }
    }

    fn check(&mut self) {
        assert_consistent(&self.window);
        if self.shown {
            self.ui.sync(&mut self.window);
        } else {
            assert!(self.window.take_ops(|row, _| project_row(row)).is_empty());
            self.ui = Ui::default();
        }
    }
}

fn config() -> Config {
    Config {
        cases: 256,
        rng_seed: RngSeed::Fixed(0x5704_e001),
        ..Config::default()
    }
}

proptest! {
    #![proptest_config(config())]

    /// After any steps, the window is consistent, and a UI fed only the ops it was sent holds
    /// exactly the window's rows.
    #[test]
    fn any_steps_keep_the_window_consistent_and_the_ui_in_step(
        steps in prop::collection::vec(step(), 1..40),
    ) {
        let mut model = Model::new();
        for step in steps {
            model.apply(step);
            model.check();
        }
    }
}
// --- end bug:seq-reuse ---

// --- bug:duplicates ---

#[test]
fn a_page_that_repeats_a_row_holds_it_once() {
    let mut window = Window::unloaded();
    window.apply_live_page(page(&[3, 2, 2, 1, 3]), Some(id(1)));
    assert_eq!(ids(&window), [1, 2, 3].map(id));
    assert_consistent(&window);
    // Deleting it leaves nothing behind.
    window.delete(&id(2));
    assert_eq!(ids(&window), [1, 3].map(id));
    assert_consistent(&window);

    let mut window = self::window(5, 7);
    window.apply_older_page(page(&[4, 4, 3]), Some(id(3)));
    assert_eq!(ids(&window), (3..=7).map(id).collect::<Vec<_>>());
    assert_consistent(&window);

    let mut window = Window::unloaded();
    window.apply_around_page(page(&[7, 6, 5]), Some(id(5)), true);
    assert!(window.apply_newer_page(page(&[9, 9, 8]), false));
    assert_eq!(ids(&window), (5..=9).map(id).collect::<Vec<_>>());
    assert_consistent(&window);

    let mut window = self::window(1, 3);
    assert_eq!(
        window.apply_resync(page(&[5, 4, 4, 3, 2, 1]), true, false),
        ResyncOutcome::Merged
    );
    assert_eq!(ids(&window), (1..=5).map(id).collect::<Vec<_>>());
    assert_consistent(&window);
}

// --- end bug:duplicates ---

// --- bug:tombstones ---

#[test]
fn a_delete_that_arrives_before_its_message_wins() {
    let mut window = window(1, 3);
    assert!(!window.delete(&id(4)), "nothing to delete yet");
    assert!(!window.reconcile_echo(dto(4)), "the late message came back");
    assert!(!window.prepend(StoredMessage::from_server(dto(4))));
    assert_eq!(ids(&window), [1, 2, 3].map(id));

    // The usual order still works.
    window.reconcile_echo(dto(5));
    assert!(window.delete(&id(5)));
    assert!(
        !window.reconcile_echo(dto(5)),
        "nor does a repeat after the delete"
    );
    assert_eq!(ids(&window), [1, 2, 3].map(id));
}

#[test]
fn a_delete_during_a_fetch_still_wins_over_the_replay() {
    let mut window = window(1, 3);
    window.begin_fetch();
    window.note_delete(&id(4));
    window.delete(&id(4));
    window.note_upsert(&id(4), Some(dto(4)));
    window.reconcile_echo(dto(4));
    window.apply_live_page(page(&[3, 2, 1]), None);
    window.end_fetch();
    assert_eq!(ids(&window), [1, 2, 3].map(id));
}

#[test]
fn tombstones_are_bounded_and_the_oldest_go_first() {
    let mut window = window(1, 3);
    for n in 0..(TOMBSTONES as u32 + 10) {
        window.delete(&format!("gone-{n}"));
    }
    assert_eq!(window.tombstones.len(), TOMBSTONES);
    // The first deletes were forgotten; the last are still held.
    assert!(window.reconcile_echo(named("gone-0", "back")));
    assert!(!window.reconcile_echo(named(&format!("gone-{}", TOMBSTONES as u32 + 9), "x")));
    // Deleting the same id again doesn't use another place.
    let held = window.tombstones.len();
    window.delete(&format!("gone-{}", TOMBSTONES as u32 + 9));
    assert_eq!(window.tombstones.len(), held);
}

#[test]
fn a_page_from_the_server_is_not_filtered_by_tombstones() {
    // Pages are the server's word; a tombstone only stops a live event that came late.
    let mut window = window(1, 3);
    window.delete(&id(2));
    window.apply_live_page(page(&[3, 2, 1]), None);
    assert_eq!(ids(&window), [1, 2, 3].map(id));
}

// --- end bug:tombstones ---

// --- bug:resync-live ---
// What events.rs does while a resync read is in flight, then the answer, which predates it.

fn arrive(window: &mut Window, message: MessageDto) {
    window.note_upsert(&message.id, Some(message.clone()));
    window.reconcile_echo(message);
}

fn resync(window: &mut Window, newest_first: &[u32], during: impl FnOnce(&mut Window)) {
    window.begin_fetch();
    during(window);
    assert_eq!(
        window.apply_resync(page(newest_first), true, false),
        ResyncOutcome::Merged
    );
    window.end_fetch();
    assert_consistent(window);
}

#[test]
fn a_message_that_arrives_during_a_resync_stays_and_keeps_its_row() {
    let mut window = window(1, 3);
    let mut seq = 0;
    resync(&mut window, &[3, 2, 1], |window| {
        arrive(window, dto(4));
        seq = window.rows().last().unwrap().seq;
    });
    assert_eq!(ids(&window), [1, 2, 3, 4].map(id));
    assert_eq!(window.rows().last().unwrap().seq, seq);
}

#[test]
fn missed_rows_go_before_one_that_arrived_during_the_resync() {
    let mut window = window(1, 3);
    resync(&mut window, &[5, 4, 3, 2, 1], |window| {
        arrive(window, dto(6))
    });
    assert_eq!(ids(&window), (1..=6).map(id).collect::<Vec<_>>());
}

#[test]
fn a_first_message_arriving_during_the_resync_of_an_empty_window_needs_no_reset() {
    let mut window = Window::unloaded();
    window.apply_live_page(Vec::new(), None);
    resync(&mut window, &[], |window| arrive(window, dto(1)));
    assert_eq!(ids(&window), [id(1)]);
}

#[test]
fn a_message_deleted_during_the_resync_stays_gone() {
    let mut window = window(1, 3);
    resync(&mut window, &[3, 2, 1], |window| {
        arrive(window, dto(4));
        for gone in [4, 2] {
            window.note_delete(&id(gone));
            window.delete(&id(gone));
        }
    });
    assert_eq!(ids(&window), [1, 3].map(id));
}

#[test]
fn an_edit_during_the_resync_wins_over_its_answer() {
    let mut window = window(1, 3);
    resync(&mut window, &[3, 2, 1], |window| {
        arrive(window, dto(4));
        for n in [2, 4] {
            let edited = named(&id(n), "edited");
            window.note_update(&id(n), Some(edited.clone()));
            window.update(edited, None);
        }
    });
    assert_eq!(texts(&window), ["m001", "edited", "m003", "edited"]);
}

#[test]
fn a_missed_row_between_a_pending_one_and_a_later_known_one_gets_its_own_seq() {
    let mut window = window(1, 1);
    window.prepend(StoredMessage {
        dto: named("local", "local"),
        client_id: Some("local".into()),
        send: SendStatus::Pending,
    });
    window.reconcile_echo(dto(3));
    window.apply_resync(page(&[3, 2, 1]), true, false);
    assert_consistent(&window);
}

#[test]
fn a_message_from_before_the_gap_that_the_resync_lacks_was_deleted_during_it() {
    let mut window = window(1, 3);
    // A slow older page is out while the message arrives, and still out after the gap.
    window.begin_fetch();
    arrive(&mut window, dto(4));
    window.mark_stale();
    resync(&mut window, &[3, 2, 1], |_| {});
    window.end_fetch();
    assert_eq!(ids(&window), [1, 2, 3].map(id));
}

// --- end bug:resync-live ---

// --- bug:resync-review ---

/// An edit seen live, as events.rs applies one.
fn edit_live(window: &mut Window, n: u32, text: &str) {
    let edited = named(&id(n), text);
    window.note_update(&id(n), Some(edited.clone()));
    window.update(edited, None);
}

#[test]
fn an_edit_from_before_the_gap_does_not_come_back_over_the_answer() {
    let mut window = window(1, 3);
    window.begin_fetch(); // a slow older page
    edit_live(&mut window, 2, "old");
    window.mark_stale();
    window.begin_fetch();
    let mut answer = page(&[3, 2, 1]);
    answer[1] = named(&id(2), "new");
    window.apply_resync(answer, true, false);
    window.end_fetch();
    assert_eq!(texts(&window), ["m001", "new", "m003"]);
    window.end_fetch();
    assert_eq!(texts(&window), ["m001", "new", "m003"]);
}

#[test]
fn a_message_from_before_the_gap_does_not_come_back_over_a_live_page() {
    let mut window = window(1, 3);
    window.begin_fetch();
    arrive(&mut window, dto(4));
    window.mark_stale();
    window.begin_fetch();
    // What a reset after the gap does: message 4 was deleted unheard.
    window.apply_live_page(page(&[3, 2, 1]), None);
    window.drop_before_gap();
    window.end_fetch();
    window.end_fetch();
    assert_eq!(ids(&window), [1, 2, 3].map(id));
}

#[test]
fn one_live_message_does_not_connect_windows_a_large_gap_separated() {
    let mut window = window(1, 3);
    window.begin_fetch();
    arrive(&mut window, dto(90));
    assert_eq!(
        window.apply_resync(page(&[90, 89, 88]), false, false),
        ResyncOutcome::NeedsReset
    );
}

#[test]
fn our_message_acked_before_a_reset_stays() {
    let mut window = window(1, 3);
    window.begin_fetch();
    let mine = StoredMessage {
        dto: named(&id(4), "mine"),
        client_id: Some("local".into()),
        send: SendStatus::Settled,
    };
    window.note_sent(&mine);
    window.prepend(mine);
    window.apply_live_page(page(&[3, 2, 1]), None);
    window.end_fetch();
    assert_eq!(ids(&window), [1, 2, 3, 4].map(id));
    assert_eq!(
        window.rows().last().unwrap().message.client_id.as_deref(),
        Some("local")
    );
}

#[test]
fn missed_rows_do_not_follow_our_row_to_where_it_sat_while_pending() {
    let mut window = window(1, 3);
    window.prepend(StoredMessage {
        dto: named("local", "local"),
        client_id: Some("local".into()),
        send: SendStatus::Pending,
    });
    window.reconcile_echo(dto(4));
    // The server took ours after 4.
    window.replace_optimistic("local", StoredMessage::from_server(dto(5)));
    window.reconcile_echo(dto(7));
    window.apply_resync(page(&[7, 6, 5, 4, 3, 2, 1]), true, false);
    assert_eq!(ids(&window), [1, 2, 3, 5, 4, 6, 7].map(id));
    assert_consistent(&window);
}

#[test]
fn a_gap_mark_does_not_outlive_the_fetches_it_counted() {
    let mut window = window(1, 3);
    window.begin_fetch();
    arrive(&mut window, dto(4));
    window.mark_stale();
    window.end_fetch();
    // Nothing is noted yet: a mark left over would point past the end.
    resync(&mut window, &[4, 3, 2, 1], |_| {});
}

// --- end bug:resync-review ---

#[test]
fn a_live_row_after_the_gap_does_not_join_the_lists() {
    let mut window = window(1, 3);
    window.mark_stale();
    // It arrives once the socket is back, before the retry reads.
    window.prepend(StoredMessage::from_server(dto(9)));
    let outcome = window.apply_resync(page(&[9, 8, 7]), false, false);
    assert_eq!(outcome, ResyncOutcome::NeedsReset);
}

#[test]
fn a_live_row_joins_an_answer_back_to_the_start() {
    let mut window = window(1, 1);
    window.mark_stale();
    window.prepend(StoredMessage::from_server(dto(2)));
    let seq = window.seq_of(&id(2));
    // 1 was deleted unheard.
    let outcome = window.apply_resync(page(&[3, 2]), true, false);
    assert_eq!(outcome, ResyncOutcome::Merged);
    assert_eq!(ids(&window), [2, 3].map(id));
    assert_eq!(window.seq_of(&id(2)), seq);
}

fn dto_at(n: u32, second: u32) -> MessageDto {
    let mut dto = dto(n);
    dto.sent_at = format!("2026-09-22T18:00:{second:02}.000Z")
        .parse()
        .unwrap();
    dto
}

/// The page may end between two messages of the same time, so only an older one shows that it
/// went past a deleted row.
#[test]
fn a_page_passes_a_deleted_row_at_an_older_message_not_an_equal_one() {
    let mut window = Window::unloaded();
    window.apply_live_page(vec![dto_at(3, 6), dto_at(2, 5)], Some(id(2)));
    window.mark_stale();
    let floor = window.resync_floor();
    assert!(!floor.is_reached_by(&[dto_at(3, 6), dto_at(1, 5)]));
    assert!(floor.is_reached_by(&[dto_at(3, 6), dto_at(1, 4)]));
    assert!(floor.is_reached_by(&[dto_at(2, 5)]));
}

/// Its time is this device's, which says nothing about the server's order.
#[test]
fn a_send_settled_by_its_ack_gives_the_floor_no_date() {
    let mut window = Window::unloaded();
    window.apply_live_page(vec![dto_at(3, 6)], Some(id(3)));
    window.apply_older_page(Vec::new(), None);
    window.rows[0].message.client_id = Some("mine".into());
    let floor = window.resync_floor();
    assert_eq!(floor.sent_at, None);
}

/// My message, typed first and delivered after 20 of theirs, sits above them.
fn late_delivered_on_top() -> Window {
    let mut window = Window::unloaded();
    window.apply_live_page(Vec::new(), None);
    let mine = StoredMessage {
        client_id: Some("mine".into()),
        send: SendStatus::Pending,
        dto: named("mine", "x"),
    };
    window.prepend(mine);
    for n in 1..=20 {
        window.prepend(StoredMessage::from_server(dto_at(n, n)));
    }
    let delivered = StoredMessage {
        client_id: Some("mine".into()),
        ..StoredMessage::from_server(dto_at(21, 21))
    };
    window.replace_optimistic("mine", delivered);
    window.mark_stale();
    window
}

#[test]
fn a_late_delivered_send_on_top_is_not_the_floor() {
    let window = late_delivered_on_top();
    let floor = window.resync_floor();
    let page: Vec<_> = (21..=45).rev().map(|n| dto_at(n, n)).collect();
    assert!(!floor.is_reached_by(&page));
    assert_eq!(floor.id, Some(id(1)));
}

#[test]
fn an_answer_that_ends_on_a_late_delivered_send_deletes_nothing_before_it() {
    let mut window = late_delivered_on_top();
    window.apply_resync(
        (21..=45).rev().map(|n| dto_at(n, n)).collect(),
        false,
        false,
    );
    for n in 1..=20 {
        assert!(window.holds_id(&id(n)), "{n}: {:?}", ids(&window));
    }
}

/// 1 was there before the gap and is deleted since; 3 and 4 came live, 2 is mine and never did.
#[test]
fn what_a_gap_hid_begins_after_the_newest_row_loaded_before_it() {
    let mut window = Window::with_rows(vec![StoredMessage::from_server(dto(1))], false);
    window.mark_stale();
    window.push_back(StoredMessage::from_server(dto(3)));
    window.push_back(StoredMessage::from_server(dto(4)));
    let mut server: Vec<_> = (2..=40).rev().map(dto).collect();
    server.last_mut().unwrap().author_id = Some("me".into());
    let missed = window.missed_in(&server, "me");
    assert_eq!((missed.after, missed.count), (Some(id(4)), 36));
}

#[test]
fn a_newer_page_moves_a_send_acked_in_history_and_keeps_its_own_key() {
    let mut window = Window::with_rows(vec![StoredMessage::from_server(dto(1))], true);
    for (n, key) in [(3, "a"), (5, "b")] {
        window.push_back(StoredMessage {
            dto: dto(n),
            client_id: Some(key.into()),
            send: SendStatus::Settled,
        });
        window.note_off_path(&id(n));
    }
    assert!(window.apply_newer_page(page(&[3, 2]), true));
    assert_eq!(window.newer_cursor(), Some(id(3)));
    assert!(window.apply_newer_page(page(&[6, 5, 4]), false));
    assert_eq!(ids(&window), [1, 2, 3, 4, 5, 6].map(id));
    let key = |n: u32| window.find(&id(n)).unwrap().client_id.clone();
    assert_eq!((key(3), key(5)), (Some("a".into()), Some("b".into())));
}

/// A page takes a step a row, not an even share of the room, which would run out in five pages.
#[test]
fn rows_still_being_sent_leave_room_for_a_long_way_down() {
    let mut window = window(1, 1);
    window.prepend(StoredMessage {
        client_id: Some("mine".into()),
        send: SendStatus::Pending,
        dto: named("mine", "x"),
    });
    window.apply_around_page(page(&[2, 1]), None, true);
    for first in (3..900).step_by(25) {
        let rows: Vec<u32> = (first..first + 25).rev().collect();
        assert!(window.apply_newer_page(page(&rows), true), "{first}");
    }
    assert_eq!(ids(&window).last().map(String::as_str), Some("mine"));
}

/// Two sends in history, the first acked while the newest page is on its way: it is put back
/// before the one still waiting, not after.
#[test]
fn an_acked_send_put_back_after_a_reset_stays_above_the_ones_still_waiting() {
    let mut window = window(1, 1);
    window.prepend(StoredMessage {
        client_id: Some("second".into()),
        send: SendStatus::Pending,
        dto: named("second", "x"),
    });
    window.begin_fetch();
    window.note_sent(&StoredMessage {
        client_id: Some("first".into()),
        ..StoredMessage::from_server(dto(3))
    });
    window.apply_live_page(page(&[2, 1]), None);
    window.end_fetch();
    assert_eq!(ids(&window), [id(1), id(2), id(3), "second".into()]);
}
