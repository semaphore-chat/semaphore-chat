//! #1415 on the desktop: the pane and its list over a real core with a fake server, so what core
//! marks as read and where the list lands are what a user would get. The fakes are core's own.

#[path = "../../../semaphore-core/tests/common/mod.rs"]
pub(crate) mod common;

use super::side::tests::{PaneRig, pane_rig_sized};
use super::*;
use common::{
    CHANNEL, Rig, connected, dropped, history, message, new_message, refusal, subscribed,
};
use gpui_kit::TestAppContext;
use gpui_kit::test::TestWindowExt as _;
use semaphore_core::cache::keys;
use semaphore_core::model::{GifView, MessageDraft};
use semaphore_core::realtime::RealtimeEvent;
use semaphore_ui::gifs::GifPickerEvent;
use semaphore_wire::events::MARK_AS_READ;
use serde_json::{Value, json};
use std::prelude::rust_2024::test;

const OTHER: &str = "other";

fn here() -> Conversation {
    Conversation::Channel { id: CHANNEL.into() }
}

fn there() -> Conversation {
    Conversation::Channel { id: OTHER.into() }
}

struct Reader {
    core: Rig,
    pane: PaneRig,
}

/// A server with `len` messages (`m-0` the oldest) in the channel, `unread` of them after
/// `last_read`, and another channel with messages of its own, all read.
pub(crate) fn fake_server(len: usize, last_read: usize, unread: usize) -> Rig {
    fake_server_on(Rig::new(), len, last_read, unread)
}

/// [`history`] with a second between messages, all before the fakes' own time (18:00), so what
/// arrives later is newer.
fn timed_history(len: usize) -> Vec<semaphore_wire::types::MessageDto> {
    (0..len)
        .rev()
        .map(|n| {
            let mut row = common::message_json(&format!("m-{n}"), "someone", &format!("m {n}"));
            row["sentAt"] = json!(format!("2026-09-22T17:{:02}:{:02}.000Z", n / 60, n % 60));
            serde_json::from_value(row).expect("a message")
        })
        .collect()
}

/// [`fake_server`] over a rig of the caller's, such as one with a media engine.
pub(crate) fn fake_server_on(rig: Rig, len: usize, last_read: usize, unread: usize) -> Rig {
    for id in [CHANNEL, OTHER] {
        rig.backend.channels.lock().unwrap().push(json!({
            "id": id, "name": id, "communityId": "comm", "type": "TEXT", "position": 1,
            "slowmodeSeconds": 0, "preset": "PUBLIC", "isPrivate": false,
            "createdAt": "2026-09-22T18:00:00.000Z",
        }));
    }
    let counts = |id: &str, last: String, unread: usize| -> Value {
        json!({
            "channelId": id, "unreadCount": unread, "mentionCount": 0, "lastReadMessageId": last,
        })
    };
    *rig.backend.unread.lock().unwrap() = vec![
        counts(CHANNEL, format!("m-{last_read}"), unread),
        counts(OTHER, "o-2".into(), 0),
    ];
    rig.backend.set_messages(timed_history(len));
    let mut others = history("o", 3);
    for row in &mut others {
        row.channel_id = Some(OTHER.into());
    }
    rig.backend
        .messages
        .lock()
        .unwrap()
        .insert(OTHER.into(), others);
    rig
}

/// Signed in, the channels and the unread counts read.
pub(crate) async fn ready(rig: Rig) -> Rig {
    let rig = rig.signed_in().await;
    rig.core.channels("comm".into());
    rig.core.invalidate(&keys::op(keys::UNREAD));
    rig.core.run_until_idle().await;
    rig.events.take();
    rig
}

/// The reads sent, as the newest message of each.
pub(crate) fn marks(rig: &Rig) -> Vec<String> {
    rig.realtime
        .emitted
        .lock()
        .unwrap()
        .iter()
        .filter(|(name, _)| name == MARK_AS_READ)
        .filter_map(|(_, payload)| payload["lastReadMessageId"].as_str().map(str::to_owned))
        .collect()
}

fn reader(cx: &mut TestAppContext, len: usize, last_read: usize, unread: usize) -> Reader {
    reader_sized(cx, len, last_read, unread, size(px(900.), px(800.)), true)
}

fn reader_sized(
    cx: &mut TestAppContext,
    len: usize,
    last_read: usize,
    unread: usize,
    window: Size<Pixels>,
    focused: bool,
) -> Reader {
    let rig = fake_server(len, last_read, unread);
    let core = Arc::new(rig.core.clone());
    let open: OpenAttachment = Rc::new(|_, _, _: OpenHow, _, _| {});
    let pane = pane_rig_sized(cx, window, focused, core, open);
    let core = pane.runtime.block_on(ready(rig));
    // A test window isn't active yet while the pane is made: the root's activation observer is
    // what says so in the app.
    if focused {
        core.core.set_focused(true);
    }
    Reader { core, pane }
}

impl Reader {
    /// Runs what's queued on both sides until it settles: commands, core's effects, its events to
    /// the pane, and a frame.
    fn pump(&mut self, cx: &mut TestAppContext) {
        for _ in 0..4 {
            self.pane.runtime.block_on(async {
                for _ in 0..16 {
                    tokio::task::yield_now().await;
                }
                self.core.core.run_until_idle().await;
            });
            cx.run_until_parked();
            for event in self.core.events.take() {
                self.pane.send_core(cx, event);
            }
            self.pane.draw(cx);
        }
    }

    fn show(&mut self, cx: &mut TestAppContext, conversation: Conversation) {
        cx.update_window(self.pane.window, |_, window, cx| {
            self.pane.pane.update(cx, |pane, cx| {
                pane.show(conversation, None, None, window, cx)
            });
        })
        .expect("window");
    }

    fn open(&mut self, cx: &mut TestAppContext, conversation: Conversation) {
        self.show(cx, conversation);
        self.pump(cx);
    }

    fn hide(&mut self, cx: &mut TestAppContext, to: Hidden) {
        self.pane.pane.update(cx, |pane, cx| pane.hide(to, cx));
    }

    fn list(&self, cx: &mut TestAppContext) -> Entity<MessageList> {
        self.pane
            .pane
            .read_with(cx, |pane, _| pane.list.clone().expect("a list"))
    }

    fn seq(&self, cx: &mut TestAppContext, id: &str) -> i64 {
        self.pane.pane.read_with(cx, |pane, _| {
            pane.rows
                .iter()
                .find(|row| row.id.as_deref() == Some(id))
                .map(|row| row.seq)
                .expect("the row")
        })
    }

    /// Whether the row is drawn in the list's viewport.
    fn on_screen(&self, cx: &mut TestAppContext, id: &str) -> bool {
        let seq = self.seq(cx, id);
        self.list(cx).read_with(cx, |list, _| {
            list.painted_blocks().iter().any(|(on, _)| *on == seq)
        })
    }

    /// What is drawn in the list's viewport, and exactly where.
    fn drawn(&self, cx: &mut TestAppContext) -> Vec<(i64, Bounds<Pixels>)> {
        self.list(cx).read_with(cx, |list, _| list.painted_blocks())
    }

    fn scroll_up_to(&mut self, cx: &mut TestAppContext, id: &str) {
        let seq = self.seq(cx, id);
        self.list(cx).update(cx, |list, cx| {
            list.scroll_to_seq(seq, 0.);
            cx.notify();
        });
        self.pump(cx);
    }

    fn jump_to_latest(&mut self, cx: &mut TestAppContext) {
        self.list(cx).update(cx, |list, cx| list.jump_to_latest(cx));
        self.pump(cx);
    }

    fn arrives(&mut self, cx: &mut TestAppContext, id: &str) {
        self.core.core.ingest(new_message(id, "someone", id));
        self.pump(cx);
    }

    fn marks(&self) -> Vec<String> {
        marks(&self.core)
    }

    fn status(&self, cx: &mut TestAppContext) -> ListStatus {
        self.list(cx).read_with(cx, |list, _| list.status())
    }

    /// A jump or a link, from the pane.
    fn pane_does(
        &mut self,
        cx: &mut TestAppContext,
        act: impl FnOnce(&mut ConversationPane, &mut Window, &mut Context<ConversationPane>),
    ) {
        cx.update_window(self.pane.window, |_, window, cx| {
            self.pane.pane.update(cx, |pane, cx| act(pane, window, cx));
        })
        .expect("window");
        self.pump(cx);
    }

    fn jump(&mut self, cx: &mut TestAppContext, to: Conversation, message_id: &str) {
        self.pane_does(cx, |pane, window, cx| {
            pane.jump(to, Some("comm".into()), message_id.into(), None, window, cx)
        });
    }
}

fn message_elsewhere(id: &str) -> RealtimeEvent {
    let mut payload = common::message_json(id, "someone", id);
    payload["channelId"] = json!(OTHER);
    common::event("newMessage", json!({ "message": payload }))
}

#[gpui_kit::test]
fn a_new_visit_lands_at_the_divider_and_reads_nothing_until_the_bottom(cx: &mut TestAppContext) {
    let mut reader = reader(cx, 45, 4, 40);
    reader.open(cx, here());
    assert!(reader.on_screen(cx, "m-4"), "the divider's row");
    assert!(
        !reader
            .list(cx)
            .read_with(cx, |list, _| list.is_following_tail())
    );
    assert!(reader.marks().is_empty(), "{:?}", reader.marks());

    reader.jump_to_latest(cx);
    assert_eq!(reader.marks(), ["m-44"]);
}

#[gpui_kit::test]
fn messages_arriving_while_scrolled_up_are_unread_on_the_next_visit(cx: &mut TestAppContext) {
    let mut reader = reader(cx, 40, 39, 0);
    reader.open(cx, here());
    assert_eq!(reader.marks(), ["m-39"]);

    reader.scroll_up_to(cx, "m-5");
    reader.arrives(cx, "new-1");
    assert!(reader.on_screen(cx, "m-5"), "the reader isn't moved");
    assert_eq!(reader.marks(), ["m-39"], "not seen, so not read");

    reader.hide(cx, Hidden::Left);
    reader.open(cx, there());
    reader.open(cx, here());
    let divider = reader
        .list(cx)
        .read_with(cx, |list, _| list.unread_divider().map(|d| d.count));
    assert_eq!(divider, Some(1));
    assert_eq!(reader.marks().last().unwrap(), "new-1");
}

#[gpui_kit::test]
fn switching_channels_fast_ends_on_the_last_one_and_reads_only_what_showed(
    cx: &mut TestAppContext,
) {
    let mut reader = reader(cx, 45, 4, 40);
    reader.show(cx, here());
    reader.show(cx, there());
    reader.show(cx, here());
    reader.pump(cx);
    let (conversation, rows, status) = reader.pane.pane.read_with(cx, |pane, cx| {
        (
            pane.conversation.clone(),
            pane.rows.len(),
            pane.list.as_ref().unwrap().read(cx).status(),
        )
    });
    assert_eq!(conversation, Some(here()));
    assert_eq!((rows, status), (45, ListStatus::Ready));
    assert!(reader.on_screen(cx, "m-4"));
    assert!(reader.marks().is_empty(), "{:?}", reader.marks());
}

#[gpui_kit::test]
fn a_thread_beside_the_channel_leaves_the_channel_being_read(cx: &mut TestAppContext) {
    let mut reader = reader(cx, 10, 9, 0);
    reader.open(cx, here());
    reader.pane.open_thread(cx, "m-9", here());
    reader.pump(cx);
    reader.arrives(cx, "new-1");
    assert_eq!(reader.marks().last().unwrap(), "new-1");
}

#[gpui_kit::test]
fn an_unfocused_window_reads_nothing(cx: &mut TestAppContext) {
    let mut reader = reader(cx, 10, 9, 0);
    reader.open(cx, here());
    // As the root does on the window's activation.
    reader.core.core.set_focused(false);
    reader
        .pane
        .pane
        .update(cx, |pane, cx| pane.set_focused(false, cx));
    reader.arrives(cx, "new-1");
    assert_eq!(reader.marks(), ["m-9"]);

    reader.core.core.set_focused(true);
    reader.pump(cx);
    assert_eq!(reader.marks(), ["m-9", "new-1"]);
}

#[gpui_kit::test]
fn a_covered_conversation_keeps_its_list_and_place_and_reads_on_return(cx: &mut TestAppContext) {
    let mut reader = reader(cx, 40, 39, 0);
    reader.open(cx, here());
    reader.scroll_up_to(cx, "m-5");
    let list = reader.list(cx);

    reader.hide(cx, Hidden::Covered);
    reader.arrives(cx, "new-1");
    reader.open(cx, here());
    assert_eq!(reader.list(cx).entity_id(), list.entity_id());
    assert!(reader.on_screen(cx, "m-5"));
    assert_eq!(reader.marks(), ["m-39"]);

    // The landing on return took a new report: reaching the bottom reads.
    reader.jump_to_latest(cx);
    assert_eq!(reader.marks(), ["m-39", "new-1"]);
}

#[gpui_kit::test]
fn a_covered_conversation_at_the_newest_reads_what_came_when_it_returns(cx: &mut TestAppContext) {
    let mut reader = reader(cx, 10, 9, 0);
    reader.open(cx, here());
    reader.hide(cx, Hidden::Covered);
    reader.arrives(cx, "new-1");
    assert_eq!(reader.marks(), ["m-9"], "covered");
    reader.open(cx, here());
    assert_eq!(reader.marks(), ["m-9", "new-1"]);
}

/// The list follows the tail while it isn't drawn, so what arrived is under it on return: it has
/// to be put at the divider before anything is reported.
#[gpui_kit::test]
fn a_covered_conversation_at_the_newest_returns_to_the_divider_of_more_than_a_screenful(
    cx: &mut TestAppContext,
) {
    let mut reader = reader(cx, 40, 39, 0);
    reader.open(cx, here());
    assert_eq!(reader.marks(), ["m-39"]);
    let list = reader.list(cx);

    reader.hide(cx, Hidden::Covered);
    for n in 0..40 {
        reader.arrives(cx, &format!("new-{n}"));
    }
    reader.open(cx, here());
    assert_eq!(reader.list(cx).entity_id(), list.entity_id());
    assert!(reader.on_screen(cx, "m-39"), "the divider's row");
    assert!(!reader.on_screen(cx, "new-39"));
    assert_eq!(reader.marks(), ["m-39"], "nothing unseen is read");

    reader.jump_to_latest(cx);
    assert_eq!(reader.marks(), ["m-39", "new-39"]);
}

/// The open runs off the UI's thread: the pane can be hidden before core has heard it.
#[gpui_kit::test]
fn an_open_that_reaches_core_after_the_pane_was_hidden_ends_hidden(cx: &mut TestAppContext) {
    for hidden in [Hidden::Left, Hidden::Covered] {
        let mut reader = reader(cx, 10, 9, 0);
        reader.show(cx, here());
        reader.hide(cx, hidden);
        reader.pump(cx);
        reader.arrives(cx, "new-1");
        let unread = reader
            .core
            .core
            .channels("comm".into())
            .iter()
            .find(|channel| channel.id == CHANNEL)
            .map(|channel| channel.unread_count);
        assert_eq!(unread, Some(1), "nobody is looking: {hidden:?}");
    }
}

#[gpui_kit::test]
fn a_left_conversation_comes_back_as_a_new_visit_in_a_new_list(cx: &mut TestAppContext) {
    let mut reader = reader(cx, 40, 39, 0);
    reader.open(cx, here());
    reader.scroll_up_to(cx, "m-5");
    let list = reader.list(cx);

    reader.hide(cx, Hidden::Covered);
    // Covered turns into left; left doesn't turn back into covered.
    reader.hide(cx, Hidden::Left);
    reader.hide(cx, Hidden::Covered);
    reader.open(cx, here());
    assert_ne!(reader.list(cx).entity_id(), list.entity_id());
    assert!(reader.on_screen(cx, "m-39"), "the newest");
}

#[gpui_kit::test]
fn a_reconnect_while_reading_history_moves_nothing(cx: &mut TestAppContext) {
    let mut reader = reader(cx, 40, 39, 0);
    reader.open(cx, here());
    reader.scroll_up_to(cx, "m-5");

    reader.core.core.ingest(dropped());
    reader
        .core
        .backend
        .messages
        .lock()
        .unwrap()
        .get_mut(CHANNEL)
        .unwrap()
        .insert(0, message("new-1", "someone", "while offline"));
    reader.pump(cx);
    let place = reader.drawn(cx);
    reader.core.core.ingest(connected());
    reader.pump(cx);
    assert_eq!(reader.drawn(cx), place, "connected, before the answer");
    // The answer, and one that comes after the limit.
    for _ in 0..2 {
        reader.core.core.ingest(subscribed());
        reader.pump(cx);
        assert_eq!(reader.drawn(cx), place, "after the answer");
        assert_eq!(reader.marks(), ["m-39"]);
    }
    assert!(reader.on_screen(cx, "m-5"));

    reader.jump_to_latest(cx);
    assert_eq!(reader.marks(), ["m-39", "new-1"]);
}

#[gpui_kit::test]
fn a_channel_left_in_history_and_reopened_offline_offers_try_again(cx: &mut TestAppContext) {
    let mut reader = reader(cx, 200, 199, 0);
    reader.open(cx, here());
    reader.pane.runtime.block_on(async {
        reader
            .core
            .core
            .open_conversation_at(here(), "m-20".into())
            .await
            .unwrap();
    });
    // Left before the pane draws the history: a drawn list would page on to the newest.
    assert!(!reader.core.core.at_live_edge(here()));
    reader.hide(cx, Hidden::Left);
    reader.core.events.take();

    *reader.core.backend.page_error.lock().unwrap() = Some(refusal(500, "INTERNAL"));
    reader.open(cx, here());
    let (rows, failure) = reader
        .list(cx)
        .read_with(cx, |list, _| (list.row_count(), list.failure()));
    assert_eq!((rows, failure), (0, Some(OpenFailure::Other)));
    // A change with nothing in it doesn't take "Try again" away.
    reader.pane.send_core(
        cx,
        CoreEvent::MessagesChanged {
            conversation: here(),
            ops: Vec::new(),
        },
    );
    assert_eq!(reader.status(cx), ListStatus::Failed(OpenFailure::Other));
    cx.update_window(reader.pane.window, |_, window, _| {
        assert!(window.try_find("composer").is_none());
    })
    .expect("window");

    // Try again.
    cx.update_window(reader.pane.window, |_, window, cx| {
        reader
            .pane
            .pane
            .update(cx, |pane, cx| pane.retry_load(window, cx));
    })
    .expect("window");
    reader.pump(cx);
    assert!(reader.on_screen(cx, "m-199"));
}

#[gpui_kit::test]
fn a_failed_jump_elsewhere_leaves_this_conversation_being_read(cx: &mut TestAppContext) {
    let mut reader = reader(cx, 10, 9, 0);
    reader.open(cx, here());
    cx.update_window(reader.pane.window, |_, window, cx| {
        reader.pane.pane.update(cx, |pane, cx| {
            pane.jump(
                there(),
                Some("comm".into()),
                "gone".into(),
                None,
                window,
                cx,
            )
        });
    })
    .expect("window");
    reader.pump(cx);
    reader.arrives(cx, "new-1");
    assert_eq!(reader.marks().last().unwrap(), "new-1");
}

#[gpui_kit::test]
fn a_page_that_fits_a_tall_pane_does_not_follow_newer_rows_while_detached(cx: &mut TestAppContext) {
    for height in [800., 1000., 1400.] {
        let mut reader = reader_sized(cx, 200, 99, 100, size(px(900.), px(height)), true);
        reader.open(cx, here());
        assert!(!reader.core.core.at_live_edge(here()), "{height}: detached");
        assert!(reader.on_screen(cx, "m-99"), "{height}: the divider's row");
        assert!(reader.marks().is_empty(), "{height}: {:?}", reader.marks());
    }
}

#[gpui_kit::test]
fn a_phones_thread_search_and_pins_leave_what_arrives_under_them_unread(cx: &mut TestAppContext) {
    let covers: [fn(&mut ConversationPane, &mut Window, &mut Context<ConversationPane>); 3] = [
        |pane, window, cx| pane.open_thread_in("m-9".into(), here(), window, cx),
        ConversationPane::show_search,
        ConversationPane::show_pins,
    ];
    for cover in covers {
        let mut reader = reader_sized(cx, 10, 9, 0, size(px(390.), px(800.)), true);
        reader.open(cx, here());
        reader.pane_does(cx, cover);
        reader.arrives(cx, "new-1");
        assert_eq!(reader.marks(), ["m-9"], "covered");
        reader.pane_does(cx, |pane, _, cx| pane.close_side(cx));
        assert_eq!(reader.marks(), ["m-9", "new-1"]);
    }
}

#[gpui_kit::test]
fn a_landing_under_a_phones_cover_still_counts_what_arrives(cx: &mut TestAppContext) {
    let mut reader = reader_sized(cx, 10, 9, 0, size(px(390.), px(800.)), true);
    reader.open(cx, here());
    reader.pane_does(cx, ConversationPane::show_pins);
    // A reconnect that adds rows lands the channel again.
    reader.core.core.ingest(dropped());
    reader
        .core
        .backend
        .messages
        .lock()
        .unwrap()
        .get_mut(CHANNEL)
        .unwrap()
        .insert(0, message("new-1", "someone", "while offline"));
    reader.core.core.ingest(connected());
    reader.core.core.ingest(subscribed());
    reader.pump(cx);
    reader.arrives(cx, "new-2");
    reader.hide(cx, Hidden::Left);
    reader.open(cx, there());
    reader.open(cx, here());
    let divider = reader
        .list(cx)
        .read_with(cx, |list, _| list.unread_divider().map(|d| d.count));
    assert_eq!(divider, Some(1));
}

#[gpui_kit::test]
fn a_jump_into_a_hidden_conversation_asks_to_be_shown(cx: &mut TestAppContext) {
    for to in [Hidden::Covered, Hidden::Left] {
        let mut reader = reader(cx, 40, 39, 0);
        reader.open(cx, here());
        let asked = Rc::new(std::cell::RefCell::new(Vec::new()));
        let into = asked.clone();
        let pane = reader.pane.pane.clone();
        let _subscription = cx.update(|cx| {
            cx.subscribe(&pane, move |_, event: &PaneEvent, _| {
                if let PaneEvent::Navigate { channel_id, .. } = event {
                    into.borrow_mut().push(channel_id.clone());
                }
            })
        });
        reader.hide(cx, to);
        reader.jump(cx, here(), "m-5");
        assert_eq!(*asked.borrow(), [CHANNEL.to_owned()], "{to:?}");
        // The shell shows it, and the message is there: a left pane's new list too.
        reader.open(cx, here());
        assert!(reader.on_screen(cx, "m-5"), "{to:?}");
    }
}

#[gpui_kit::test]
fn a_jump_that_fails_behind_another_screen_shows_nothing_in_core(cx: &mut TestAppContext) {
    let mut reader = reader(cx, 10, 9, 0);
    reader.open(cx, here());
    reader.hide(cx, Hidden::Left);
    reader.jump(cx, there(), "gone");
    reader.core.events.take();
    reader.core.core.ingest(message_elsewhere("new-1"));
    reader
        .pane
        .runtime
        .block_on(reader.core.core.run_until_idle());
    let events = reader.core.events.take();
    assert!(
        !events.iter().any(|event| matches!(
            event,
            CoreEvent::MessagesChanged { conversation, .. } if *conversation == there()
        )),
        "{events:?}"
    );
}

#[gpui_kit::test]
fn a_jump_that_fails_over_a_covered_conversation_covers_it_again(cx: &mut TestAppContext) {
    let mut reader = reader(cx, 10, 9, 0);
    reader.open(cx, here());
    reader.hide(cx, Hidden::Covered);
    reader.jump(cx, here(), "gone");
    reader.arrives(cx, "new-1");
    reader.hide(cx, Hidden::Left);
    reader.open(cx, there());
    reader.open(cx, here());
    let divider = reader
        .list(cx)
        .read_with(cx, |list, _| list.unread_divider().map(|d| d.count));
    assert_eq!(divider, Some(1));
}

#[gpui_kit::test]
fn a_link_that_fails_leaves_this_conversation_being_read(cx: &mut TestAppContext) {
    let mut reader = reader(cx, 10, 9, 0);
    reader.pane.pane.update(cx, |pane, _| {
        pane.server_url = Rc::new(|| Some("http://server".into()));
    });
    reader.open(cx, here());
    let link = format!("http://server/community/comm/channel/{OTHER}?highlight=gone");
    reader.pane_does(cx, |pane, window, cx| pane.open_link(link, window, cx));
    reader.arrives(cx, "new-1");
    assert_eq!(reader.marks().last().unwrap(), "new-1");
}

#[gpui_kit::test]
fn a_pane_made_in_an_unfocused_window_reads_nothing(cx: &mut TestAppContext) {
    let mut reader = reader_sized(cx, 10, 9, 0, size(px(900.), px(800.)), false);
    reader.open(cx, here());
    assert!(reader.marks().is_empty(), "{:?}", reader.marks());
}

#[gpui_kit::test]
fn a_message_waited_for_elsewhere_is_forgotten_on_the_next_open(cx: &mut TestAppContext) {
    let mut reader = reader(cx, 40, 39, 0);
    reader
        .pane
        .pane
        .update(cx, |pane, _| pane.flash = Some((here(), "m-5".into())));
    reader.open(cx, there());
    reader.open(cx, here());
    assert!(reader.on_screen(cx, "m-39"), "the newest");
}

#[gpui_kit::test]
fn an_open_that_succeeds_leaves_the_list_to_its_rows(cx: &mut TestAppContext) {
    let mut reader = reader(cx, 10, 9, 0);
    reader.show(cx, here());
    // As for an open that was superseded: its rows are still to come.
    reader
        .pane
        .pane
        .update(cx, |pane, cx| pane.open_settled(&here(), Ok(()), cx));
    assert_eq!(reader.status(cx), ListStatus::Loading);
    reader.pump(cx);
    assert_eq!(reader.status(cx), ListStatus::Ready);
}

#[gpui_kit::test]
fn an_empty_conversation_shows_its_empty_state(cx: &mut TestAppContext) {
    let mut reader = reader(cx, 0, 0, 0);
    reader.open(cx, here());
    assert_eq!(reader.status(cx), ListStatus::Ready);
}

#[gpui_kit::test]
fn a_failure_with_rows_on_screen_keeps_them(cx: &mut TestAppContext) {
    let mut reader = reader(cx, 10, 9, 0);
    reader.open(cx, here());
    reader.pane.pane.update(cx, |pane, cx| {
        let error = semaphore_core::CoreError::Failed {
            message: "offline".into(),
        };
        pane.open_settled(&here(), Err(error), cx)
    });
    assert_eq!(reader.status(cx), ListStatus::Ready);
}

// UnreadBar (#1238)

impl Reader {
    fn bar(&self, cx: &mut TestAppContext) -> Option<String> {
        self.list(cx)
            .read_with(cx, |list, _| list.unread_bar_label())
    }

    fn click(&mut self, cx: &mut TestAppContext, id: impl Into<ElementId>) {
        let id = id.into();
        cx.update_window(self.pane.window, |_, window, cx| window.click(id, cx))
            .expect("window");
        self.pump(cx);
    }

    /// A click without what follows it.
    fn press(&mut self, cx: &mut TestAppContext, id: impl Into<ElementId>) {
        let id = id.into();
        cx.update_window(self.pane.window, |_, window, cx| window.click(id, cx))
            .expect("window");
    }

    /// Someone deletes a message: the server loses it and says so.
    fn delete(&mut self, cx: &mut TestAppContext, id: &str) {
        self.core
            .backend
            .messages
            .lock()
            .unwrap()
            .get_mut(CHANNEL)
            .unwrap()
            .retain(|row| row.id != id);
        self.core.core.ingest(common::event(
            "deleteMessage",
            json!({ "messageId": id, "channelId": CHANNEL, "directMessageGroupId": null }),
        ));
        self.pump(cx);
    }

    fn notice(&self, cx: &mut TestAppContext) -> Option<String> {
        self.pane.pane.read_with(cx, |pane, _| pane.notice.clone())
    }

    fn list_has_focus(&self, cx: &mut TestAppContext) -> bool {
        let list = self.list(cx);
        cx.update_window(self.pane.window, |_, window, cx| {
            list.read(cx).focus_handle().is_focused(window)
        })
        .expect("window")
    }

    fn has_divider(&self, cx: &mut TestAppContext) -> bool {
        self.list(cx)
            .read_with(cx, |list, _| list.unread_divider().is_some())
    }
}

fn mark_read_button() -> ElementId {
    ElementId::NamedChild(Arc::new("unread-bar".into()), "mark-read".into())
}

#[gpui_kit::test]
fn the_unread_bar_shows_below_the_divider_and_goes_back_to_it(cx: &mut TestAppContext) {
    let mut reader = reader(cx, 80, 4, 75);
    reader.open(cx, here());
    assert_eq!(reader.bar(cx), None, "the divider is in view");

    reader.scroll_up_to(cx, "m-20");
    let label = reader.bar(cx).expect("the divider is above");
    assert!(label.starts_with("75 new messages since "), "{label}");

    reader.click(cx, "unread-bar");
    assert!(reader.on_screen(cx, "m-4"));
    assert_eq!(reader.bar(cx), None);
    assert!(reader.marks().is_empty(), "{:?}", reader.marks());
}

#[gpui_kit::test]
fn an_unloaded_first_unread_keeps_its_time_and_is_loaded_on_a_press(cx: &mut TestAppContext) {
    let mut reader = reader(cx, 200, 40, 159);
    reader.open(cx, here());
    reader.jump(cx, here(), "m-150");
    let label = reader.bar(cx).expect("the first unread is above");
    assert!(label.starts_with("159 new messages since "), "{label}");

    reader.click(cx, "unread-bar");
    assert!(
        reader.on_screen(cx, "m-40"),
        "loaded around the first unread"
    );
    assert_eq!(reader.bar(cx), None);
    assert!(reader.marks().is_empty(), "{:?}", reader.marks());
    assert!(reader.list_has_focus(cx));
}

#[gpui_kit::test]
fn a_first_unread_never_loaded_is_counted_without_a_time(cx: &mut TestAppContext) {
    let mut reader = reader(cx, 200, 40, 159);
    // A link straight to a later message: the list never holds the last one read.
    reader.jump(cx, here(), "m-150");
    reader.open(cx, here());
    assert_eq!(reader.bar(cx).as_deref(), Some("159 new messages"));
}

#[gpui_kit::test]
fn a_jump_to_before_the_first_unread_shows_no_bar(cx: &mut TestAppContext) {
    let mut reader = reader(cx, 400, 300, 99);
    reader.open(cx, here());
    reader.jump(cx, here(), "m-60");
    assert!(reader.on_screen(cx, "m-60"));
    assert_eq!(reader.bar(cx), None, "the first unread is below");
}

#[gpui_kit::test]
fn a_deleted_last_read_message_leaves_the_bar_to_the_first_unread(cx: &mut TestAppContext) {
    let mut reader = reader(cx, 80, 4, 75);
    reader.open(cx, here());
    assert!(reader.on_screen(cx, "m-5"));
    reader.delete(cx, "m-4");
    assert!(!reader.has_divider(cx));
    assert_eq!(reader.bar(cx), None, "the first unread is in view");

    reader.scroll_up_to(cx, "m-20");
    let label = reader.bar(cx).expect("the first unread is above");
    assert!(label.starts_with("75 new messages since "), "{label}");
    reader.click(cx, "unread-bar");
    assert!(reader.on_screen(cx, "m-5"));
    assert_eq!(reader.bar(cx), None);
    assert_eq!(reader.notice(cx), None);
}

#[gpui_kit::test]
fn a_last_read_message_deleted_while_unloaded_gives_a_plain_message(cx: &mut TestAppContext) {
    let mut reader = reader(cx, 200, 40, 159);
    reader.open(cx, here());
    reader.jump(cx, here(), "m-150");
    reader.delete(cx, "m-40");

    reader.click(cx, "unread-bar");
    assert_eq!(
        reader.notice(cx).as_deref(),
        Some("Couldn't find your last read message. It may have been deleted.")
    );
}

#[gpui_kit::test]
fn a_held_selection_does_not_stop_the_bar(cx: &mut TestAppContext) {
    let mut reader = reader(cx, 200, 40, 159);
    reader.open(cx, here());
    reader.jump(cx, here(), "m-150");
    reader.list(cx).update(cx, |list, cx| list.select_all(cx));
    reader.pump(cx);

    reader.click(cx, "unread-bar");
    assert_eq!(reader.notice(cx), None);
    assert!(reader.on_screen(cx, "m-40"));
}

#[gpui_kit::test]
fn two_presses_during_the_load_land_once(cx: &mut TestAppContext) {
    let mut reader = reader(cx, 200, 40, 159);
    reader.open(cx, here());
    reader.jump(cx, here(), "m-150");

    reader.press(cx, "unread-bar");
    reader.press(cx, "unread-bar");
    reader.pump(cx);
    assert_eq!(reader.notice(cx), None);
    assert!(reader.on_screen(cx, "m-40"));
    assert!(reader.marks().is_empty(), "{:?}", reader.marks());
}

#[gpui_kit::test]
fn a_switch_during_the_load_stays_on_the_new_conversation(cx: &mut TestAppContext) {
    let mut reader = reader(cx, 200, 40, 159);
    reader.open(cx, here());
    reader.jump(cx, here(), "m-150");

    reader.press(cx, "unread-bar");
    reader.open(cx, there());
    assert_eq!(reader.notice(cx), None);
    assert_eq!(reader.bar(cx), None);
    let shown = reader
        .pane
        .pane
        .read_with(cx, |pane, _| pane.conversation.clone());
    assert_eq!(shown, Some(there()));
}

#[gpui_kit::test]
fn the_divider_returns_when_its_row_is_paged_back_in(cx: &mut TestAppContext) {
    let mut reader = reader(cx, 40, 4, 35);
    reader.open(cx, here());
    let first = reader.seq(cx, "m-4");
    // More than a window holds arrives, so the oldest rows leave it.
    for n in 0..1100 {
        let id = format!("new-{n}");
        reader
            .core
            .backend
            .messages
            .lock()
            .unwrap()
            .get_mut(CHANNEL)
            .unwrap()
            .insert(0, message(&id, "someone", &id));
        reader.core.core.ingest(new_message(&id, "someone", &id));
    }
    reader.pump(cx);
    let loaded = |reader: &Reader, cx: &mut TestAppContext| {
        reader.pane.pane.read_with(cx, |pane, _| {
            pane.rows.iter().any(|row| row.id.as_deref() == Some("m-4"))
        })
    };
    assert!(!loaded(&reader, cx), "evicted");

    for _ in 0..10 {
        if loaded(&reader, cx) {
            break;
        }
        reader.list(cx).update(cx, |_, cx| {
            cx.emit(semaphore_ui::messages::MessageListEvent::LoadOlder)
        });
        reader.pump(cx);
    }
    assert!(loaded(&reader, cx), "paged back in");
    let divider = reader
        .list(cx)
        .read_with(cx, |list, _| list.unread_divider().map(|d| d.after_seq));
    let now = reader.seq(cx, "m-4");
    assert_ne!(now, first, "a new row");
    assert_eq!(divider, Some(now));
}

#[gpui_kit::test]
fn mark_as_read_reads_to_the_newest_and_takes_the_bar_and_divider(cx: &mut TestAppContext) {
    let mut reader = reader(cx, 80, 4, 75);
    reader.open(cx, here());
    reader.scroll_up_to(cx, "m-20");

    reader.click(cx, mark_read_button());
    assert_eq!(reader.marks(), ["m-79"]);
    assert_eq!(reader.bar(cx), None);
    assert!(!reader.has_divider(cx));
    assert!(reader.on_screen(cx, "m-20"), "the reader isn't moved");
}

#[gpui_kit::test]
fn escape_takes_the_bar_with_the_read(cx: &mut TestAppContext) {
    let mut reader = reader(cx, 80, 4, 75);
    reader.open(cx, here());
    reader.scroll_up_to(cx, "m-20");
    assert!(reader.bar(cx).is_some());

    reader.pane_does(cx, |pane, window, cx| pane.escape(window, cx));
    assert_eq!(reader.marks(), ["m-79"]);
    assert_eq!(reader.bar(cx), None);
    assert!(!reader.has_divider(cx));
}

#[gpui_kit::test]
fn the_bar_is_done_once_the_reader_has_been_at_the_newest(cx: &mut TestAppContext) {
    let mut reader = reader(cx, 80, 4, 75);
    reader.open(cx, here());
    for _ in 0..4 {
        reader.jump_to_latest(cx);
    }
    assert_eq!(reader.marks().last().map(String::as_str), Some("m-79"));
    reader.scroll_up_to(cx, "m-60");
    assert_eq!(reader.bar(cx), None);
}

#[gpui_kit::test]
fn the_bar_goes_with_the_conversation(cx: &mut TestAppContext) {
    let mut reader = reader(cx, 80, 4, 75);
    reader.open(cx, here());
    reader.scroll_up_to(cx, "m-20");
    assert!(reader.bar(cx).is_some());
    reader.open(cx, there());
    assert_eq!(reader.bar(cx), None);
}

/// Role styles that colour `ann` with `hex`.
fn styled(hex: &str) -> Value {
    json!({ "roles": [{
        "id": "admin", "name": "Admin", "position": 1, "colour": hex, "hoist": false,
        "userIds": ["ann"],
    }] })
}

fn ann(hex: &str) -> std::collections::HashMap<String, String> {
    std::collections::HashMap::from([("ann".to_owned(), hex.to_owned())])
}

impl Reader {
    fn show_in(&mut self, cx: &mut TestAppContext, to: Conversation, community: Option<&str>) {
        let community = community.map(str::to_owned);
        self.pane_does(cx, |pane, window, cx| {
            pane.show(to, community, None, window, cx)
        });
    }

    /// The server's styles change; core reads them again and says so to the pane.
    fn restyle(&mut self, cx: &mut TestAppContext, hex: &str) {
        *self.core.backend.role_styles.lock().unwrap() = Some(styled(hex));
        self.core
            .core
            .invalidate(&keys::scoped(keys::ROLE_STYLES, "comm"));
        self.pump(cx);
    }

    /// The colours each thing on screen draws from: the list, the thread's, the pins, the search.
    fn drawn_colours(
        &self,
        cx: &mut TestAppContext,
    ) -> Vec<std::collections::HashMap<String, String>> {
        self.pane.pane.read_with(cx, |pane, cx| {
            let lists = [pane.list.as_ref(), pane.thread_list()];
            let mut drawn: Vec<_> = lists
                .into_iter()
                .flatten()
                .map(|list| list.read(cx).author_colours())
                .collect();
            match &pane.side {
                Some(side::Side::Pins { panel, .. }) => {
                    drawn.push(panel.read(cx).author_colours().clone());
                }
                Some(side::Side::Search { panel, .. }) => {
                    drawn.push(panel.read(cx).author_colours().clone());
                }
                _ => {}
            }
            drawn
        })
    }
}

#[gpui_kit::test]
fn names_follow_their_communitys_role_colours(cx: &mut TestAppContext) {
    let mut reader = reader(cx, 3, 2, 0);
    *reader.core.backend.role_styles.lock().unwrap() = Some(styled("#111111"));
    reader.show_in(cx, here(), Some("comm"));
    assert_eq!(reader.drawn_colours(cx), [ann("#111111")]);

    // A thread, then each panel in its place: what is open follows, as the list does.
    reader.pane_does(cx, |pane, window, cx| {
        pane.open_thread("m-1".into(), window, cx)
    });
    assert_eq!(reader.drawn_colours(cx), vec![ann("#111111"); 2]);
    reader.restyle(cx, "#222222");
    assert_eq!(reader.drawn_colours(cx), vec![ann("#222222"); 2]);
    reader.pane_does(cx, |pane, window, cx| pane.show_pins(window, cx));
    assert_eq!(reader.drawn_colours(cx), vec![ann("#222222"); 2]);
    reader.restyle(cx, "#333333");
    assert_eq!(reader.drawn_colours(cx), vec![ann("#333333"); 2]);
    reader.pane_does(cx, |pane, window, cx| pane.show_search(window, cx));
    assert_eq!(reader.drawn_colours(cx), vec![ann("#333333"); 2]);
    reader.restyle(cx, "#444444");
    assert_eq!(reader.drawn_colours(cx), vec![ann("#444444"); 2]);

    // Only this community's event is acted on: with the pane's copy emptied, another's leaves it.
    let restyled = |id: &str| CoreEvent::ViewChanged {
        view: ViewKey::RoleStyles {
            community_id: id.into(),
        },
    };
    reader
        .pane
        .pane
        .update(cx, |pane, _| pane.author_colours.clear());
    reader.pane.send_core(cx, restyled("other"));
    assert!(
        reader
            .pane
            .pane
            .read_with(cx, |pane, _| pane.author_colours.is_empty())
    );
    reader.pane.send_core(cx, restyled("comm"));
    assert_eq!(reader.drawn_colours(cx), vec![ann("#444444"); 2]);

    // Another community, its styles already read: its colours at once. A DM has none.
    *reader.core.backend.role_styles.lock().unwrap() = Some(styled("#555555"));
    reader.core.core.author_colours("comm2".into());
    reader
        .pane
        .runtime
        .block_on(reader.core.core.run_until_idle());
    reader.core.events.take();
    reader.show_in(cx, there(), Some("comm2"));
    assert!(!reader.drawn_colours(cx).is_empty());
    assert!(
        reader
            .drawn_colours(cx)
            .iter()
            .all(|c| *c == ann("#555555"))
    );
    reader.show_in(cx, Conversation::DirectMessage { id: "dm".into() }, None);
    assert!(!reader.drawn_colours(cx).is_empty());
    assert!(reader.drawn_colours(cx).iter().all(HashMap::is_empty));
}

/// The GIF button of the main box, then a pick.
fn pick_gif(reader: &mut Reader, cx: &mut TestAppContext, composer: &Entity<Composer>) {
    reader.pane_does(cx, |pane, window, cx| {
        pane.media_open_gifs(composer, window, cx)
    });
    let picker = reader.pane.pane.read_with(cx, |pane, _| {
        pane.gif.as_ref().expect("the picker").picker.clone()
    });
    picker.update(cx, |_, cx| {
        cx.emit(GifPickerEvent::Pick(GifView {
            id: "g".into(),
            title: "GIF".into(),
            url: "https://media.giphy.com/media/x/giphy.gif".into(),
            medium_url: None,
            preview_url: "https://media.giphy.com/media/x/preview.gif".into(),
            width: 480,
            height: 270,
        }))
    });
    reader.pump(cx);
}

/// `here` waits an hour between messages and `there` five seconds.
fn slow_reader(cx: &mut TestAppContext) -> Reader {
    let rig = fake_server(5, 4, 0);
    {
        let mut channels = rig.backend.channels.lock().unwrap();
        channels[0]["slowmodeSeconds"] = json!(3600);
        channels[1]["slowmodeSeconds"] = json!(5);
    }
    let core = Arc::new(rig.core.clone());
    let open: OpenAttachment = Rc::new(|_, _, _: OpenHow, _, _| {});
    let pane = pane_rig_sized(cx, size(px(900.), px(800.)), true, core, open);
    let core = pane.runtime.block_on(ready(rig));
    core.core.set_focused(true);
    Reader { core, pane }
}

/// Shows the channel as the app does, with its community and row.
fn show_channel(reader: &mut Reader, cx: &mut TestAppContext, id: &str) -> Entity<Composer> {
    let row = reader
        .core
        .core
        .channels("comm".into())
        .into_iter()
        .find(|row| row.id == id)
        .expect("the channel");
    let conversation = Conversation::Channel { id: id.into() };
    reader.pane_does(cx, |pane, window, cx| {
        pane.show(conversation, Some("comm".into()), Some(row), window, cx)
    });
    reader.pump(cx);
    reader
        .pane
        .pane
        .read_with(cx, |pane, _| pane.composer().cloned())
        .expect("the composer")
}

/// Types into `composer` and presses Enter.
fn say(reader: &mut Reader, cx: &mut TestAppContext, composer: &Entity<Composer>, text: &str) {
    cx.update_window(reader.pane.window, |_, window, cx| {
        composer.update(cx, |composer, cx| composer.focus(window, cx));
        window.render_frame(cx);
        window.input(text, cx);
        window.render_frame(cx);
        window.press("enter", cx);
    })
    .expect("window");
    reader.pump(cx);
}

/// The slow-mode line on screen.
fn wait_line(reader: &mut Reader, cx: &mut TestAppContext) -> Option<String> {
    cx.update_window(reader.pane.window, |_, window, cx| {
        window.render_frame(cx);
        window
            .try_find("composer-slowmode")
            .map(|line| line.label().unwrap_or_default().to_owned())
    })
    .expect("window")
}

fn sends(reader: &Reader) -> usize {
    reader.core.realtime.sent.lock().unwrap().len()
}

#[gpui_kit::test]
fn a_refused_send_starts_no_slow_mode_wait(cx: &mut TestAppContext) {
    let mut reader = slow_reader(cx);
    let composer = show_channel(&mut reader, cx, CHANNEL);
    reader.core.realtime.ack(common::Ack::Now(Ok(vec![
        json!({ "ok": false, "error": "No." }),
    ])));
    say(&mut reader, cx, &composer, "one");
    assert_eq!(sends(&reader), 1);
    assert_eq!(wait_line(&mut reader, cx), None);
}

#[gpui_kit::test]
fn each_channel_has_its_own_slow_mode_wait(cx: &mut TestAppContext) {
    let mut reader = slow_reader(cx);
    let composer = show_channel(&mut reader, cx, CHANNEL);
    reader.core.realtime.ack_ok("real");
    say(&mut reader, cx, &composer, "one");
    let hour = wait_line(&mut reader, cx).expect("the hour's wait");

    // The other channel is free: the hour is not its.
    let composer = show_channel(&mut reader, cx, OTHER);
    assert_eq!(wait_line(&mut reader, cx), None);
    reader.core.realtime.ack_ok("real-2");
    say(&mut reader, cx, &composer, "two");
    assert_eq!(sends(&reader), 2);

    show_channel(&mut reader, cx, CHANNEL);
    assert_eq!(wait_line(&mut reader, cx), Some(hour));
}

/// Both boxes ask core, so they agree; a thread reply counts against its channel.
#[gpui_kit::test]
fn a_thread_reply_starts_the_channels_wait(cx: &mut TestAppContext) {
    let mut reader = slow_reader(cx);
    show_channel(&mut reader, cx, CHANNEL);
    reader.pane.open_thread(cx, "m-4", here());
    reader.pump(cx);
    let thread = reader.pane.pane.read_with(cx, |pane, _| {
        pane.thread.as_ref().expect("the thread").composer.clone()
    });
    assert_eq!(wait_line(&mut reader, cx), None);
    reader.core.realtime.ack_ok("reply");
    let reply = MessageDraft {
        text: "reply".into(),
        ..MessageDraft::default()
    };
    let in_thread = Conversation::Thread {
        parent_message_id: "m-4".into(),
    };
    reader
        .pane
        .runtime
        .block_on(reader.core.core.send_message(in_thread, reply))
        .expect("sent");
    reader.pump(cx);
    let line = wait_line(&mut reader, cx).expect("the channel's box waits");
    assert_eq!(
        thread.read_with(cx, |thread, _| thread.slowmode_wait()),
        Some(line)
    );
}

#[gpui_kit::test]
fn a_gif_picked_during_the_slow_mode_wait_is_not_sent(cx: &mut TestAppContext) {
    let mut reader = slow_reader(cx);
    let composer = show_channel(&mut reader, cx, CHANNEL);
    reader.core.realtime.ack_ok("real");
    say(&mut reader, cx, &composer, "one");
    pick_gif(&mut reader, cx, &composer);
    assert_eq!(sends(&reader), 1);
}

#[gpui_kit::test]
fn a_sent_gif_starts_the_slow_mode_wait(cx: &mut TestAppContext) {
    let mut reader = slow_reader(cx);
    let composer = show_channel(&mut reader, cx, CHANNEL);
    reader.core.realtime.ack_ok("real");
    pick_gif(&mut reader, cx, &composer);
    assert_eq!(sends(&reader), 1);
    assert!(
        wait_line(&mut reader, cx).is_some(),
        "the wait runs after a GIF"
    );
}
