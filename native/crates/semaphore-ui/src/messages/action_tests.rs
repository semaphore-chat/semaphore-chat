//! The list's message actions in-process: hover, the menu, delete and removal, the unread divider.

use super::fixture::{self, Body, NOW_MS};
use super::format::TimeFormat;
use super::media::NoMedia;
use super::selection::{Pos, Selection};
use super::view::{
    ListData, ListOptions, ListStatus, MessageList, MessageListEvent, RowStep, init,
};
use super::{ListPermissions, MessageAction};
use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::*;
use semaphore_core::model::{ListOp, MessageRow, UnreadMarker};
use semaphore_design::lounge::{CONTROL_MD, SPACE_XS};
use std::cell::RefCell;
use std::prelude::v1::test;
use std::rc::Rc;

const MEMBER: ListPermissions = ListPermissions {
    reply: true,
    react: true,
    threads: true,
    pin: false,
    unpin: false,
    remove_any: false,
};

const MODERATOR: ListPermissions = ListPermissions {
    reply: true,
    react: true,
    threads: true,
    pin: true,
    unpin: true,
    remove_any: true,
};

fn rows() -> Vec<MessageRow> {
    let sam = fixture::user("u-sam", "sam", None);
    let mut mine = fixture::message(
        2,
        fixture::me(),
        NOW_MS - 60_000,
        Body::default().text("mine"),
    );
    mine.mine = true;
    vec![
        fixture::message(
            1,
            sam.clone(),
            NOW_MS - 120_000,
            Body::default().text("theirs"),
        ),
        mine,
        fixture::message(3, sam, NOW_MS - 30_000, Body::default().text("later")),
    ]
}

fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.run_until_parked();
}

fn open(
    cx: &mut TestAppContext,
) -> (
    Entity<MessageList>,
    &mut VisualTestContext,
    Rc<RefCell<Vec<MessageListEvent>>>,
) {
    open_rows(cx, rows())
}

fn open_rows(
    cx: &mut TestAppContext,
    rows: Vec<MessageRow>,
) -> (
    Entity<MessageList>,
    &mut VisualTestContext,
    Rc<RefCell<Vec<MessageListEvent>>>,
) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::theme::init(cx);
        init(cx);
    });
    let (view, cx) = cx.add_window_view(|_, cx| {
        let mut list = MessageList::new(
            ListData {
                me_id: fixture::me().id,
                rows,
                replies: Default::default(),
                status: ListStatus::Ready,
            },
            Rc::new(NoMedia),
            ListOptions {
                time: TimeFormat::fixed(NOW_MS),
                scrollbar: false,
                ..ListOptions::default()
            },
            cx,
        );
        list.set_permissions(MODERATOR, cx);
        list
    });
    draw(cx);
    let events = Rc::new(RefCell::new(Vec::new()));
    let sink = events.clone();
    cx.update(|_, cx| {
        cx.subscribe(&view, move |_, event: &MessageListEvent, _| {
            sink.borrow_mut().push(event.clone());
        })
        .detach();
    });
    (view, cx, events)
}

fn id(seq: i64) -> String {
    rows()[seq as usize - 1].id.clone().unwrap()
}

#[gpui_kit::test]
fn hovering_a_row_shows_its_toolbar_and_right_click_opens_the_menu(cx: &mut TestAppContext) {
    let (view, cx, events) = open(cx);
    let at = view
        .read_with(cx, |view, _| view.point_of(Pos { seq: 1, byte: 2 }))
        .expect("row 1 is painted");
    cx.simulate_mouse_move(at, None, Modifiers::default());
    draw(cx);
    assert_eq!(view.read_with(cx, |view, _| view.hovered()), Some(1));

    cx.simulate_mouse_down(at, MouseButton::Right, Modifiers::default());
    cx.simulate_mouse_up(at, MouseButton::Right, Modifiers::default());
    draw(cx);
    assert_eq!(view.read_with(cx, |view, _| view.menu_open()), Some(1));
    assert!(
        view.read_with(cx, |view, _| view.selection()).is_none(),
        "a right click doesn't select"
    );

    cx.update(|window, cx| {
        view.update(cx, |list, cx| {
            list.run_action(1, MessageAction::Pin, at, window, cx)
        })
    });
    draw(cx);
    assert_eq!(view.read_with(cx, |view, _| view.menu_open()), None);
    assert!(
        events
            .borrow()
            .contains(&MessageListEvent::Pin { message_id: id(1) })
    );
}

#[gpui_kit::test]
fn the_author_confirms_a_delete_in_the_toolbar(cx: &mut TestAppContext) {
    let (view, cx, events) = open(cx);
    cx.update(|window, cx| {
        view.update(cx, |list, cx| {
            list.run_action(2, MessageAction::Delete, Point::default(), window, cx)
        })
    });
    draw(cx);
    assert_eq!(view.read_with(cx, |view, _| view.staged_delete()), Some(2));
    assert!(
        events
            .borrow()
            .iter()
            .all(|e| !matches!(e, MessageListEvent::Delete { .. }))
    );

    view.update(cx, |list, cx| list.confirm_delete(2, None, cx));
    draw(cx);
    assert_eq!(view.read_with(cx, |view, _| view.staged_delete()), None);
    assert!(events.borrow().contains(&MessageListEvent::Delete {
        message_id: id(2),
        reason: None
    }));
}

#[gpui_kit::test]
fn escape_cancels_a_staged_delete(cx: &mut TestAppContext) {
    let (view, cx, events) = open(cx);
    cx.update(|window, cx| {
        view.update(cx, |list, cx| {
            list.run_action(2, MessageAction::Delete, Point::default(), window, cx);
            window.focus(list.focus_handle(), cx);
        })
    });
    draw(cx);
    cx.simulate_keystrokes("escape");
    draw(cx);
    assert_eq!(view.read_with(cx, |view, _| view.staged_delete()), None);
    assert!(
        events
            .borrow()
            .iter()
            .all(|e| !matches!(e, MessageListEvent::Delete { .. }))
    );
}

#[gpui_kit::test]
fn a_moderator_removes_someone_elses_message_with_a_reason(cx: &mut TestAppContext) {
    let (view, cx, events) = open(cx);
    cx.update(|window, cx| {
        view.update(cx, |list, cx| {
            list.run_action(1, MessageAction::Delete, Point::default(), window, cx)
        })
    });
    draw(cx);
    assert!(view.read_with(cx, |view, _| view.remove_dialog_open()));
    assert_eq!(view.read_with(cx, |view, _| view.staged_delete()), None);

    view.update(cx, |list, cx| {
        list.confirm_delete(1, Some("  spam  ".into()), cx)
    });
    draw(cx);
    assert!(!view.read_with(cx, |view, _| view.remove_dialog_open()));
    assert!(events.borrow().contains(&MessageListEvent::Delete {
        message_id: id(1),
        reason: Some("spam".into())
    }));
}

fn has_id(cx: &mut VisualTestContext, id: &'static str) -> bool {
    use gpui_kit::test::TestWindowExt as _;
    cx.update(|window, _| window.try_find(id).is_some())
}

fn label_of(cx: &mut VisualTestContext, id: &'static str) -> Option<String> {
    use gpui_kit::test::TestWindowExt as _;
    cx.update(|window, _| window.find(id).label().map(str::to_owned))
}

#[gpui_kit::test]
fn the_menu_shows_the_actions_the_permissions_allow(cx: &mut TestAppContext) {
    let (view, cx, _) = open(cx);
    let open_menu = |view: &Entity<MessageList>, seq, cx: &mut VisualTestContext| {
        view.update(cx, |list, cx| {
            list.open_menu(seq, point(px(320.), px(60.)), cx)
        });
        draw(cx);
    };

    // A member on someone else's message: reply, thread, reaction and copy.
    view.update(cx, |list, cx| list.set_permissions(MEMBER, cx));
    open_menu(&view, 1, cx);
    for id in [
        "message-menu-reply",
        "message-menu-thread",
        "message-menu-react",
        "message-menu-copy",
    ] {
        assert!(has_id(cx, id), "{id}");
    }
    for id in [
        "message-menu-edit",
        "message-menu-pin",
        "message-menu-delete",
    ] {
        assert!(!has_id(cx, id), "{id} is not offered");
    }
    assert_eq!(
        label_of(cx, "message-menu-copy").as_deref(),
        Some("Copy text")
    );
    view.update(cx, |list, cx| list.close_menu(cx));

    // Their own message: Edit and Delete as well.
    open_menu(&view, 2, cx);
    assert!(has_id(cx, "message-menu-edit"));
    assert_eq!(
        label_of(cx, "message-menu-delete").as_deref(),
        Some("Delete message")
    );
    view.update(cx, |list, cx| list.close_menu(cx));

    // A moderator on someone else's message: pin, and Remove in place of Delete.
    view.update(cx, |list, cx| list.set_permissions(MODERATOR, cx));
    open_menu(&view, 1, cx);
    assert_eq!(
        label_of(cx, "message-menu-pin").as_deref(),
        Some("Pin message")
    );
    assert_eq!(
        label_of(cx, "message-menu-delete").as_deref(),
        Some("Remove message")
    );
    assert!(!has_id(cx, "message-menu-edit"));
    assert!(has_id(cx, "message-menu-copy"));
}

#[gpui_kit::test]
fn a_phone_opens_the_actions_in_the_kit_sheet(cx: &mut TestAppContext) {
    use gpui_kit::test::TestWindowExt as _;
    let (view, cx, _) = open(cx);
    cx.simulate_resize(size(px(380.), px(700.)));
    draw(cx);
    draw(cx);
    view.update(cx, |list, cx| list.open_menu(1, Point::default(), cx));
    draw(cx);
    assert!(
        cx.update(|window, _| window.try_find("sheet-panel").is_some()),
        "the kit sheet"
    );
    assert_eq!(label_of(cx, "dialog-0").as_deref(), Some("Message actions"));
    assert!(
        cx.update(|window, _| window
            .try_find(ElementId::NamedInteger("quick-reaction".into(), 0))
            .is_some()),
        "the quick reactions stay"
    );
    for id in [
        "message-menu-reply",
        "message-menu-thread",
        "message-menu-react",
        "message-menu-pin",
        "message-menu-copy",
        "message-menu-delete",
    ] {
        assert!(has_id(cx, id), "{id}");
    }

    cx.update(|window, cx| window.click("sheet-close", cx));
    draw(cx);
    assert_eq!(view.read_with(cx, |view, _| view.menu_open()), None);
}

/// A window with the kit's behaviour host, as the app's root has: the dialog's layer returns
/// focus to what had it.
struct HostedList {
    list: Entity<MessageList>,
}

impl Render for HostedList {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        crate::kit::BehaviourRoot::new(self.list.clone())
    }
}

fn open_hosted(
    cx: &mut TestAppContext,
) -> (
    Entity<MessageList>,
    &mut VisualTestContext,
    Rc<RefCell<Vec<MessageListEvent>>>,
) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::theme::init(cx);
        init(cx);
    });
    let (host, cx) = cx.add_window_view(|_, cx| {
        let list = cx.new(|cx| {
            let mut list = MessageList::new(
                ListData {
                    me_id: fixture::me().id,
                    rows: rows(),
                    replies: Default::default(),
                    status: ListStatus::Ready,
                },
                Rc::new(NoMedia),
                ListOptions {
                    time: TimeFormat::fixed(NOW_MS),
                    scrollbar: false,
                    ..ListOptions::default()
                },
                cx,
            );
            list.set_permissions(MODERATOR, cx);
            list
        });
        HostedList { list }
    });
    let view = host.read_with(cx, |host, _| host.list.clone());
    draw(cx);
    let events = Rc::new(RefCell::new(Vec::new()));
    let sink = events.clone();
    cx.update(|_, cx| {
        cx.subscribe(&view, move |_, event: &MessageListEvent, _| {
            sink.borrow_mut().push(event.clone());
        })
        .detach();
    });
    (view, cx, events)
}

fn focus_list(view: &Entity<MessageList>, cx: &mut VisualTestContext) {
    let handle = view.read_with(cx, |view, _| view.focus_handle().clone());
    cx.update(|window, cx| window.focus(&handle, cx));
}

#[gpui_kit::test]
fn the_remove_dialog_cancels_and_confirms_and_focus_returns(cx: &mut TestAppContext) {
    use gpui_kit::test::TestWindowExt as _;
    let (view, cx, events) = open_hosted(cx);
    let open = |view: &Entity<MessageList>, cx: &mut VisualTestContext| {
        cx.update(|window, cx| view.update(cx, |list, cx| list.open_remove_dialog(1, window, cx)));
        draw(cx);
        draw(cx);
    };

    focus_list(&view, cx);
    open(&view, cx);
    assert!(view.read_with(cx, |view, _| view.remove_dialog_open()));
    assert!(!list_is_focused(&view, cx), "the dialog holds focus");

    cx.update(|window, cx| window.click("remove-cancel", cx));
    draw(cx);
    draw(cx);
    assert!(!view.read_with(cx, |view, _| view.remove_dialog_open()));
    assert!(
        events
            .borrow()
            .iter()
            .all(|event| !matches!(event, MessageListEvent::Delete { .. })),
        "cancel removes nothing"
    );
    assert!(list_is_focused(&view, cx), "focus comes back to the list");

    focus_list(&view, cx);
    open(&view, cx);
    cx.update(|window, cx| window.click("remove-confirm", cx));
    draw(cx);
    draw(cx);
    assert!(!view.read_with(cx, |view, _| view.remove_dialog_open()));
    assert!(events.borrow().contains(&MessageListEvent::Delete {
        message_id: id(1),
        reason: None
    }));
    assert!(list_is_focused(&view, cx), "focus comes back after Remove");
}

#[gpui_kit::test]
fn the_unread_divider_waits_for_its_row(cx: &mut TestAppContext) {
    let (view, cx, _) = open(cx);
    let marker = |after_seq| UnreadMarker {
        after_message_id: id(1),
        after_seq,
        unread_count: 2,
        mention_count: 0,
    };
    view.update(cx, |list, cx| {
        list.set_unread_marker(Some(&marker(None)), cx)
    });
    assert_eq!(view.read_with(cx, |view, _| view.unread_divider()), None);
    view.update(cx, |list, cx| {
        list.set_unread_marker(Some(&marker(Some(1))), cx)
    });
    draw(cx);
    let divider = view.read_with(cx, |view, _| view.unread_divider()).unwrap();
    assert_eq!((divider.after_seq, divider.count), (1, 2));
    view.update(cx, |list, cx| list.set_unread_marker(None, cx));
    assert_eq!(view.read_with(cx, |view, _| view.unread_divider()), None);
}

#[gpui_kit::test]
fn the_row_after_the_divider_shows_its_name_again(cx: &mut TestAppContext) {
    let (view, cx, _) = open(cx);
    let sam = fixture::user("u-sam", "sam", None);
    let next = fixture::message(4, sam, NOW_MS - 20_000, Body::default().text("again"));
    view.update(cx, |list, cx| {
        list.apply(
            semaphore_core::model::ListOp::Insert {
                index: 3,
                rows: vec![next],
            },
            cx,
        )
    });
    draw(cx);
    let grouped = |view: &Entity<MessageList>, cx: &mut VisualTestContext| {
        view.read_with(cx, |view, _| {
            let rows = view.shared.rows.borrow();
            view.shared
                .decor_at(&rows, rows.index_of(4).unwrap())
                .grouped
        })
    };
    assert!(grouped(&view, cx), "sam's second message continues his run");
    view.update(cx, |list, cx| {
        list.set_unread_marker(
            Some(&UnreadMarker {
                after_message_id: id(3),
                after_seq: Some(3),
                unread_count: 1,
                mention_count: 0,
            }),
            cx,
        )
    });
    draw(cx);
    assert!(
        !grouped(&view, cx),
        "the divider between them starts a new run"
    );
}

#[gpui_kit::test]
fn a_row_reached_by_moving_up_is_not_under_the_unread_bar(cx: &mut TestAppContext) {
    // One-line rows of one run: all but the run's first are as short as a row gets.
    let rows: Vec<MessageRow> = (1..=60)
        .map(|seq| {
            let sam = fixture::user("u-sam", "sam", None);
            let sent = NOW_MS - 60_000 + seq * 100;
            fixture::message(seq, sam, sent, Body::default().text("a line"))
        })
        .collect();
    let first = rows[0].clone();
    let seqs: Vec<i64> = rows.iter().map(|row| row.seq).collect();
    let (view, cx, _) = open_rows(cx, rows);
    let marker = UnreadMarker {
        after_message_id: first.id.clone().unwrap(),
        after_seq: Some(first.seq),
        unread_count: 59,
        mention_count: 0,
    };
    view.update(cx, |list, cx| list.set_unread_marker(Some(&marker), cx));
    view.update(cx, |list, cx| {
        list.scroll_to_seq(seqs[30], 0.);
        cx.notify();
    });
    draw(cx);
    draw(cx);
    assert!(view.read_with(cx, |view, _| view.unread_bar_label().is_some()));

    let under = SPACE_XS + CONTROL_MD;
    for at in (10..=30).rev() {
        cx.update(|window, cx| {
            view.update(cx, |list, cx| {
                list.move_row_focus(seqs[at], RowStep::Previous, window, cx)
            });
        });
        draw(cx);
        draw(cx);
        let row = seqs[at - 1];
        let top = view.read_with(cx, |view, _| {
            view.painted_blocks()
                .iter()
                .filter(|(seq, _)| *seq == row)
                .map(|(_, bounds)| bounds.top())
                .reduce(|a, b| a.min(b))
        });
        let top = top.expect("the focused row is drawn");
        assert!(top >= px(under), "row {} at {top:?}", at - 1);
    }
}

#[gpui_kit::test]
fn the_thread_separator_follows_its_parent_and_names_the_count(cx: &mut TestAppContext) {
    let (view, cx, _) = open(cx);
    view.update(cx, |list, cx| {
        list.set_separator_after(Some((1, "No replies yet".into())), cx)
    });
    draw(cx);
    assert_eq!(
        view.read_with(cx, |view, _| view.separator_after()),
        Some((1, "No replies yet".to_owned()))
    );
    assert!(
        cx.update(|window, _| !window.find_all_by_label("No replies yet").is_empty()),
        "the count is drawn"
    );
    let bounds = |cx: &mut VisualTestContext, id: ElementId| {
        let named = format!("{id:?}");
        cx.update(|window, _| {
            window
                .try_find(id)
                .unwrap_or_else(|| panic!("{named} not drawn"))
                .bounds()
        })
    };
    let parent = bounds(cx, ElementId::NamedInteger("message".into(), 1));
    let separator = bounds(cx, "thread-separator".into());
    let next = bounds(cx, ElementId::NamedInteger("message".into(), 2));
    assert!(
        parent.bottom() <= separator.top() && separator.bottom() <= next.top(),
        "between the parent and the first reply"
    );
    // A count that changes is redrawn.
    view.update(cx, |list, cx| {
        list.set_separator_after(Some((1, "3 replies".into())), cx)
    });
    draw(cx);
    assert!(
        cx.update(|window, _| window.find_all_by_label("No replies yet").is_empty()),
        "the old count is gone"
    );
    assert!(!cx.update(|window, _| window.find_all_by_label("3 replies").is_empty()));
}

#[gpui_kit::test]
fn the_first_pending_reply_sits_after_the_separator(cx: &mut TestAppContext) {
    let (view, cx, _) = open(cx);
    let mut pending = fixture::message(4, fixture::me(), NOW_MS, Body::default().text("first!"));
    pending.id = None;
    pending.client_nonce = Some("n-first".into());
    pending.send_state = semaphore_core::model::SendState::Pending;
    view.update(cx, |list, cx| {
        list.apply(
            semaphore_core::model::ListOp::Insert {
                index: 3,
                rows: vec![pending],
            },
            cx,
        )
    });
    view.update(cx, |list, cx| {
        list.set_separator_after(Some((3, "1 reply".into())), cx)
    });
    draw(cx);
    let separator =
        cx.update(|window, _| window.try_find("thread-separator").expect("drawn").bounds());
    let reply = cx.update(|window, _| {
        window
            .try_find(ElementId::NamedInteger("message".into(), 4))
            .expect("drawn")
            .bounds()
    });
    assert!(
        separator.bottom() <= reply.top(),
        "the pending reply is drawn after the count"
    );
}

#[gpui_kit::test]
fn the_row_after_the_thread_separator_starts_a_new_group(cx: &mut TestAppContext) {
    let (view, cx, _) = open(cx);
    let sam = fixture::user("u-sam", "sam", None);
    let next = fixture::message(4, sam, NOW_MS - 20_000, Body::default().text("again"));
    view.update(cx, |list, cx| {
        list.apply(
            semaphore_core::model::ListOp::Insert {
                index: 3,
                rows: vec![next],
            },
            cx,
        )
    });
    draw(cx);
    let grouped = |view: &Entity<MessageList>, cx: &mut VisualTestContext| {
        view.read_with(cx, |view, _| {
            let rows = view.shared.rows.borrow();
            view.shared
                .decor_at(&rows, rows.index_of(4).unwrap())
                .grouped
        })
    };
    assert!(grouped(&view, cx), "sam's second message continues his run");
    view.update(cx, |list, cx| {
        list.set_separator_after(Some((3, "1 reply".into())), cx)
    });
    draw(cx);
    assert!(
        !grouped(&view, cx),
        "the thread's count between them starts a new run"
    );
}

#[gpui_kit::test]
fn closing_a_thread_gives_focus_to_the_rows_replies_button(cx: &mut TestAppContext) {
    let (view, cx, _) = open(cx);
    let mut opener = rows()[2].clone();
    opener.reply_count = 2;
    view.update(cx, |list, cx| {
        list.apply(
            semaphore_core::model::ListOp::Replace {
                index: 2,
                rows: vec![opener],
            },
            cx,
        )
    });
    draw(cx);
    let message_id = id(3);
    view.update_in(cx, |list, window, cx| {
        assert!(list.focus_thread_opener(&message_id, true, window, cx));
    });
    draw(cx);
    draw(cx);
    let focused = cx.update(|window, _| {
        window
            .try_find(ElementId::NamedInteger("thread".into(), 3))
            .is_some_and(|button| button.focused() == Some(true))
    });
    assert!(focused, "the \"2 replies\" button takes focus back");
}

#[gpui_kit::test]
fn the_reply_action_that_opened_a_thread_keeps_the_focus_once_replies_come(
    cx: &mut TestAppContext,
) {
    let (view, cx, _) = open(cx);
    let mut opener = rows()[2].clone();
    opener.reply_count = 2;
    view.update(cx, |list, cx| {
        list.apply(
            semaphore_core::model::ListOp::Replace {
                index: 2,
                rows: vec![opener],
            },
            cx,
        )
    });
    draw(cx);
    let message_id = id(3);
    view.update_in(cx, |list, window, cx| {
        assert!(list.focus_thread_opener(&message_id, false, window, cx));
    });
    draw(cx);
    draw(cx);
    let focused = cx.update(|window, _| {
        window
            .try_find("message-action-thread")
            .is_some_and(|button| button.focused() == Some(true))
    });
    assert!(focused, "the action takes focus, not the replies button");
}

#[gpui_kit::test]
fn closing_a_thread_with_no_replies_gives_focus_to_its_reply_action(cx: &mut TestAppContext) {
    let (view, cx, _) = open(cx);
    let message_id = id(1);
    view.update_in(cx, |list, window, cx| {
        assert!(list.focus_thread_opener(&message_id, false, window, cx));
    });
    draw(cx);
    draw(cx);
    let focused = cx.update(|window, _| {
        window
            .try_find("message-action-thread")
            .is_some_and(|button| button.focused() == Some(true))
    });
    assert!(focused, "the \"Reply in thread\" action takes focus back");
}

/// On a phone the toolbar is one "More actions" button, not "Reply in thread" (that lives in the
/// sheet): closing a thread opened from the action gives focus to the row itself, which is drawn.
#[gpui_kit::test]
fn closing_a_thread_at_a_phone_width_with_the_pointer_focuses_the_row(cx: &mut TestAppContext) {
    let (view, cx, _) = open(cx);
    cx.simulate_resize(size(px(390.), px(800.)));
    draw(cx);
    draw(cx);
    let at = view
        .read_with(cx, |view, _| view.point_of(Pos { seq: 3, byte: 1 }))
        .expect("row 3 is painted");
    cx.simulate_mouse_move(at, None, Modifiers::default());
    draw(cx);
    let message_id = id(3);
    view.update_in(cx, |list, window, cx| {
        assert!(list.focus_thread_opener(&message_id, false, window, cx));
    });
    draw(cx);
    draw(cx);
    let handle = view
        .read_with(cx, |view, _| {
            view.shared.row_focus.borrow().get(&3).cloned()
        })
        .expect("the row has a focus handle");
    let focused = cx.update(|window, _| handle.is_focused(window));
    assert!(
        focused,
        "the row takes focus: the action is in a sheet, not a button"
    );
}

#[gpui_kit::test]
fn hovering_a_reaction_asks_who_reacted_once(cx: &mut TestAppContext) {
    let (view, cx, events) = open(cx);
    // The shared state the chip's hover handler drives.
    let shared = view.read_with(cx, |list, _| list.shared.clone());
    for _ in 0..2 {
        cx.update(|_, cx| shared.hover_reaction(3, Some(&id(3)), "\u{1F44D}", true, cx));
    }
    let asked = events
        .borrow()
        .iter()
        .filter(|e| matches!(e, MessageListEvent::ReactionHovered { .. }))
        .count();
    assert_eq!(asked, 1);
}

/// How many toolbars hold this button now.
fn buttons(cx: &mut VisualTestContext, id: &'static str) -> usize {
    use gpui_kit::test::TestWindowExt as _;
    cx.update(|window, _| window.find_all(id).len())
}

/// W1: the toolbar's Edit is pressed with the pointer (its button keeps focus), the row turns
/// into the editor and back, and the pointer moves to another row: only that row's toolbar shows.
#[gpui_kit::test]
fn a_toolbar_taken_away_under_the_pointer_does_not_come_back(cx: &mut TestAppContext) {
    use gpui_kit::test::TestWindowExt as _;
    let (view, cx, _) = open(cx);
    let at = view
        .read_with(cx, |view, _| view.point_of(Pos { seq: 2, byte: 1 }))
        .expect("row 2 is painted");
    cx.simulate_mouse_move(at, None, Modifiers::default());
    draw(cx);
    cx.update(|window, cx| window.click("message-action-edit", cx));
    draw(cx);
    let editor: AnyView = cx.update(|_, cx| cx.new(|_| EmptyView).into());
    view.update(cx, |list, cx| list.set_editing(Some((2, editor)), cx));
    draw(cx);
    view.update(cx, |list, cx| list.set_editing(None, cx));
    draw(cx);
    let other = view
        .read_with(cx, |view, _| view.point_of(Pos { seq: 3, byte: 1 }))
        .expect("row 3 is painted");
    cx.simulate_mouse_move(other, None, Modifiers::default());
    draw(cx);
    assert_eq!(buttons(cx, "message-action-reply"), 1);
}

/// The same, with Edit pressed on its top part, which overhangs the row above: the row has the
/// pointer again when it comes back onto its words, and shows its toolbar.
#[gpui_kit::test]
fn a_press_on_the_toolbars_overhang_does_not_swallow_the_next_hover(cx: &mut TestAppContext) {
    use gpui_kit::test::TestWindowExt as _;
    let (view, cx, _) = open(cx);
    let at = view
        .read_with(cx, |view, _| view.point_of(Pos { seq: 2, byte: 1 }))
        .expect("row 2 is painted");
    cx.simulate_mouse_move(at, None, Modifiers::default());
    draw(cx);
    let button = cx.update(|window, _| window.find("message-action-edit").bounds());
    let top = point(button.center().x, button.top() + px(2.));
    cx.simulate_mouse_move(top, None, Modifiers::default());
    draw(cx);
    cx.simulate_mouse_down(top, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(top, MouseButton::Left, Modifiers::default());
    draw(cx);
    let editor: AnyView = cx.update(|_, cx| cx.new(|_| EmptyView).into());
    view.update(cx, |list, cx| list.set_editing(Some((2, editor)), cx));
    draw(cx);
    view.update(cx, |list, cx| list.set_editing(None, cx));
    draw(cx);
    let at = view
        .read_with(cx, |view, _| view.point_of(Pos { seq: 2, byte: 1 }))
        .expect("row 2 is painted");
    cx.simulate_mouse_move(at, None, Modifiers::default());
    draw(cx);
    assert_eq!(view.read_with(cx, |view, _| view.hovered()), Some(2));
    assert_eq!(buttons(cx, "message-action-reply"), 1);
}

fn list_is_focused(view: &Entity<MessageList>, cx: &mut VisualTestContext) -> bool {
    let list = view.read_with(cx, |view, _| view.focus_handle().clone());
    cx.update(|window, _| list.is_focused(window))
}

/// A pointer press on a toolbar button, or on a reaction chip, leaves focus on the list: the
/// toolbar goes when the pointer leaves, and the list's shortcuts must keep working.
#[gpui_kit::test]
fn pressing_a_toolbar_button_or_a_chip_leaves_focus_on_the_list(cx: &mut TestAppContext) {
    use gpui_kit::test::TestWindowExt as _;
    let (view, cx, events) = open(cx);
    let at = view
        .read_with(cx, |view, _| view.point_of(Pos { seq: 1, byte: 1 }))
        .expect("row 1 is painted");
    cx.simulate_mouse_move(at, None, Modifiers::default());
    draw(cx);
    let pin = cx.update(|window, _| window.find("message-action-pin").bounds().center());
    cx.simulate_mouse_move(pin, None, Modifiers::default());
    cx.simulate_mouse_down(pin, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(pin, MouseButton::Left, Modifiers::default());
    draw(cx);
    assert!(
        events
            .borrow()
            .contains(&MessageListEvent::Pin { message_id: id(1) })
    );
    assert!(list_is_focused(&view, cx), "after the toolbar");

    let mut with_reaction = rows()[2].clone();
    with_reaction.reactions = vec![semaphore_core::model::ReactionView {
        emoji: "\u{1F44D}".into(),
        count: 1,
        me: false,
        user_ids: vec!["u-sam".into()],
        custom_emoji_id: None,
    }];
    with_reaction.revision += 1;
    view.update(cx, |list, cx| {
        list.apply(
            semaphore_core::model::ListOp::Replace {
                index: 2,
                rows: vec![with_reaction],
            },
            cx,
        )
    });
    draw(cx);
    cx.update(|window, cx| window.blur(cx));
    let chip = cx.update(|window, _| {
        window
            .find(ElementId::NamedInteger("reaction".into(), 3u64 << 8))
            .bounds()
            .center()
    });
    cx.simulate_mouse_move(chip, None, Modifiers::default());
    cx.simulate_mouse_down(chip, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(chip, MouseButton::Left, Modifiers::default());
    draw(cx);
    assert!(list_is_focused(&view, cx), "after a chip");
}

/// Below 600 px the keyboard still gets every action as a button (and Copy), not "More actions",
/// whose sheet takes no keys.
#[gpui_kit::test]
fn a_narrow_list_gives_the_keyboard_the_whole_toolbar(cx: &mut TestAppContext) {
    use gpui_kit::test::TestWindowExt as _;
    let (view, cx, _) = open(cx);
    cx.simulate_resize(size(px(380.), px(700.)));
    draw(cx);
    draw(cx);
    cx.update(|window, cx| window.focus_next(cx));
    draw(cx);
    // A key on the newest row: it stays there, and the last input is now the keyboard's.
    cx.simulate_keystrokes("down");
    draw(cx);
    assert_eq!(view.read_with(cx, |view, _| view.focused_row()), Some(3));
    let has = |cx: &mut VisualTestContext, id: &'static str| {
        cx.update(|window, _| window.try_find(id).is_some())
    };
    assert!(has(cx, "message-action-reply"), "the actions as buttons");
    assert!(has(cx, "message-action-copy"), "Copy for the keyboard");
    assert!(
        !has(cx, "message-action-more"),
        "no sheet the keyboard can't use"
    );
}

const THUMBS_UP: &str = "\u{1F44D}";

fn open_menu_at(view: &Entity<MessageList>, seq: i64, cx: &mut VisualTestContext) {
    view.update(cx, |list, cx| {
        list.open_menu(seq, point(px(320.), px(60.)), cx)
    });
    draw(cx);
}

#[gpui_kit::test]
fn the_menu_leads_with_quick_reactions_that_toggle_and_close(cx: &mut TestAppContext) {
    let (view, cx, events) = open(cx);
    open_menu_at(&view, 1, cx);
    assert!(has_id(cx, "message-menu-quick-reactions"));
    for emoji in crate::emoji::QUICK_REACTIONS {
        let id: &'static str = Box::leak(format!("message-menu-quick-{emoji}").into_boxed_str());
        assert!(has_id(cx, id), "{emoji} is in the row");
    }
    let id: &'static str = Box::leak(format!("message-menu-quick-{THUMBS_UP}").into_boxed_str());
    assert_eq!(label_of(cx, id).as_deref(), Some("React with thumbs up"));

    cx.update(|window, cx| window.click(id, cx));
    draw(cx);
    assert!(events.borrow().contains(&MessageListEvent::ToggleReaction {
        message_id: self::id(1),
        emoji: THUMBS_UP.into(),
    }));
    assert_eq!(view.read_with(cx, |view, _| view.menu_open()), None);
}

fn reacted(events: &Rc<RefCell<Vec<MessageListEvent>>>) -> bool {
    events
        .borrow()
        .iter()
        .any(|event| matches!(event, MessageListEvent::ToggleReaction { .. }))
}

/// The Enter that follows a right-click by reflex must not post a reaction: it is Reply's.
#[gpui_kit::test]
fn enter_right_after_the_menu_opens_replies_and_reacts_to_nothing(cx: &mut TestAppContext) {
    let (view, cx, events) = open(cx);
    open_menu_at(&view, 1, cx);
    cx.update(|window, _| window.activate_window());
    cx.update(|window, cx| window.press("enter", cx));
    draw(cx);
    assert!(!reacted(&events), "{:?}", events.borrow());
    assert!(events.borrow().contains(&MessageListEvent::Reply {
        message_id: self::id(1),
    }));
}

/// Enter still down as the menu appears: its repeats and release choose nothing.
#[gpui_kit::test]
fn a_held_enter_chooses_nothing_in_the_message_menu(cx: &mut TestAppContext) {
    let (view, cx, events) = open(cx);
    open_menu_at(&view, 1, cx);
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    let keystroke = Keystroke::parse("enter").unwrap();
    cx.update(|window, cx| {
        window.dispatch_event(
            KeyDownEvent {
                keystroke: keystroke.clone(),
                is_held: true,
                prefer_character_input: false,
            }
            .to_platform_input(),
            cx,
        );
    });
    draw(cx);
    cx.update(|window, cx| {
        window.dispatch_event(KeyUpEvent { keystroke }.to_platform_input(), cx);
    });
    draw(cx);
    assert!(events.borrow().is_empty(), "{:?}", events.borrow());
    assert_eq!(view.read_with(cx, |view, _| view.menu_open()), Some(1));
}

#[gpui_kit::test]
fn a_reaction_i_already_used_reads_as_removable(cx: &mut TestAppContext) {
    let mut rows = rows();
    rows[0].reactions = vec![semaphore_core::model::ReactionView {
        emoji: THUMBS_UP.into(),
        count: 1,
        me: true,
        user_ids: vec![fixture::me().id],
        custom_emoji_id: None,
    }];
    let (view, cx, _) = open_rows(cx, rows);
    open_menu_at(&view, 1, cx);
    let id: &'static str = Box::leak(format!("message-menu-quick-{THUMBS_UP}").into_boxed_str());
    assert_eq!(
        label_of(cx, id).as_deref(),
        Some("Remove your thumbs up reaction")
    );
}

#[gpui_kit::test]
fn a_list_that_may_not_react_has_no_quick_reaction_row(cx: &mut TestAppContext) {
    let (view, cx, _) = open(cx);
    view.update(cx, |list, cx| {
        list.set_permissions(ListPermissions::default(), cx)
    });
    open_menu_at(&view, 1, cx);
    assert!(!has_id(cx, "message-menu-quick-reactions"));
    assert!(!has_id(cx, "message-menu-divider-quick"));
    assert!(has_id(cx, "message-menu-copy"));
}

fn thread_row(replies: u32) -> Vec<MessageRow> {
    let mut rows = rows();
    rows[1].reply_count = replies;
    rows
}

fn delete_mine(view: &Entity<MessageList>, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        view.update(cx, |list, cx| {
            list.run_action(2, MessageAction::Delete, Point::default(), window, cx)
        })
    });
    draw(cx);
    draw(cx);
}

#[gpui_kit::test]
fn deleting_my_message_with_replies_asks_first_and_names_the_count(cx: &mut TestAppContext) {
    assert_eq!(
        super::view::delete_thread_text(3),
        "This message has 3 replies in a thread. Deleting it deletes them too."
    );
    assert_eq!(
        super::view::delete_thread_text(1),
        "This message has 1 reply in a thread. Deleting it deletes it too."
    );
    assert_eq!(super::view::delete_thread_text(0), "Delete this message?");
    for replies in [3, 1] {
        let (view, cx, events) = open_rows(cx, thread_row(replies));
        view.update(cx, |list, cx| list.set_permissions(MEMBER, cx));
        delete_mine(&view, cx);
        assert_eq!(view.read_with(cx, |v, _| v.delete_thread_open()), Some(2));
        assert_eq!(view.read_with(cx, |v, _| v.staged_delete()), None);
        assert!(has_id(cx, "delete-thread-cancel"));
        assert!(has_id(cx, "delete-thread-confirm"));
        assert!(events.borrow().is_empty(), "nothing is deleted yet");
    }
}

#[gpui_kit::test]
fn the_thread_dialog_cancels_confirms_and_follows_the_count(cx: &mut TestAppContext) {
    let (view, cx, events) = open_rows(cx, thread_row(2));
    view.update(cx, |list, cx| list.set_permissions(MEMBER, cx));
    delete_mine(&view, cx);
    cx.update(|window, cx| window.click("delete-thread-cancel", cx));
    draw(cx);
    assert_eq!(view.read_with(cx, |v, _| v.delete_thread_open()), None);
    assert!(events.borrow().is_empty());

    // Escape closes it too.
    delete_mine(&view, cx);
    cx.simulate_keystrokes("escape");
    draw(cx);
    assert_eq!(view.read_with(cx, |v, _| v.delete_thread_open()), None);
    assert!(events.borrow().is_empty());

    delete_mine(&view, cx);
    let changed = thread_row(5);
    view.update(cx, |list, cx| {
        list.apply(
            ListOp::Replace {
                index: 1,
                rows: vec![changed[1].clone()],
            },
            cx,
        )
    });
    draw(cx);
    assert_eq!(
        label_of(cx, "delete-thread-body").as_deref(),
        Some("This message has 5 replies in a thread. Deleting it deletes them too.")
    );
    cx.update(|window, cx| window.click("delete-thread-cancel", cx));
    draw(cx);
    assert_eq!(view.read_with(cx, |v, _| v.delete_thread_open()), None);

    delete_mine(&view, cx);
    cx.update(|window, cx| window.click("delete-thread-confirm", cx));
    draw(cx);
    assert_eq!(view.read_with(cx, |v, _| v.delete_thread_open()), None);
    assert!(events.borrow().contains(&MessageListEvent::Delete {
        message_id: id(2),
        reason: None
    }));
}

#[gpui_kit::test]
fn a_staged_delete_asks_in_the_thread_dialog_when_replies_arrive_before_the_tick(
    cx: &mut TestAppContext,
) {
    let (view, cx, events) = open_rows(cx, thread_row(0));
    view.update(cx, |list, cx| list.set_permissions(MEMBER, cx));
    delete_mine(&view, cx);
    assert_eq!(view.read_with(cx, |v, _| v.staged_delete()), Some(2));
    assert_eq!(view.read_with(cx, |v, _| v.delete_thread_open()), None);

    let replied = thread_row(1);
    view.update(cx, |list, cx| {
        list.apply(
            ListOp::Replace {
                index: 1,
                rows: vec![replied[1].clone()],
            },
            cx,
        )
    });
    draw(cx);
    cx.update(|window, cx| window.click("message-action-confirm-delete", cx));
    draw(cx);
    assert_eq!(view.read_with(cx, |v, _| v.staged_delete()), None);
    assert_eq!(view.read_with(cx, |v, _| v.delete_thread_open()), Some(2));
    assert!(
        events
            .borrow()
            .iter()
            .all(|event| !matches!(event, MessageListEvent::Delete { .. })),
        "nothing is deleted yet"
    );
    assert_eq!(
        label_of(cx, "delete-thread-body").as_deref(),
        Some("This message has 1 reply in a thread. Deleting it deletes it too.")
    );

    cx.update(|window, cx| window.click("delete-thread-confirm", cx));
    draw(cx);
    assert_eq!(view.read_with(cx, |v, _| v.delete_thread_open()), None);
    assert!(events.borrow().contains(&MessageListEvent::Delete {
        message_id: id(2),
        reason: None
    }));
}

#[gpui_kit::test]
fn the_thread_dialog_offers_a_plain_delete_when_its_count_drops_to_zero(cx: &mut TestAppContext) {
    let (view, cx, events) = open_rows(cx, thread_row(2));
    view.update(cx, |list, cx| list.set_permissions(MEMBER, cx));
    delete_mine(&view, cx);
    let quiet = thread_row(0);
    view.update(cx, |list, cx| {
        list.apply(
            ListOp::Replace {
                index: 1,
                rows: vec![quiet[1].clone()],
            },
            cx,
        )
    });
    draw(cx);
    assert_eq!(view.read_with(cx, |v, _| v.delete_thread_open()), Some(2));
    assert_eq!(
        label_of(cx, "delete-thread-body").as_deref(),
        Some("Delete this message?")
    );
    assert_eq!(
        label_of(cx, "delete-thread-confirm").as_deref(),
        Some("Delete")
    );
    cx.update(|window, cx| window.click("delete-thread-confirm", cx));
    draw(cx);
    assert!(events.borrow().contains(&MessageListEvent::Delete {
        message_id: id(2),
        reason: None
    }));
}

#[gpui_kit::test]
fn the_thread_dialog_closes_when_its_row_is_removed_and_escape_clears_selection(
    cx: &mut TestAppContext,
) {
    for op in [
        ListOp::Remove { index: 1, count: 1 },
        ListOp::Replace {
            index: 1,
            rows: vec![{
                let mut removed = thread_row(2);
                removed[1].removed = true;
                removed[1].revision += 1;
                removed[1].clone()
            }],
        },
    ] {
        let (view, cx, events) = open_rows(cx, thread_row(2));
        view.update(cx, |list, cx| list.set_permissions(MEMBER, cx));
        delete_mine(&view, cx);
        view.update(cx, |list, cx| list.apply(op, cx));
        draw(cx);
        assert_eq!(view.read_with(cx, |v, _| v.delete_thread_open()), None);
        assert!(!has_id(cx, "delete-thread-cancel"));
        let selection = Selection {
            anchor: Pos { seq: 1, byte: 0 },
            cursor: Pos { seq: 1, byte: 3 },
        };
        view.update(cx, |view, cx| view.set_selection(Some(selection), cx));
        focus_list(&view, cx);
        cx.simulate_keystrokes("escape");
        draw(cx);
        assert_eq!(
            view.read_with(cx, |v, _| v.selection()),
            None,
            "Escape isn't eaten by a stale dialog"
        );
        assert!(
            events
                .borrow()
                .iter()
                .all(|event| !matches!(event, MessageListEvent::Delete { .. }))
        );
    }
}

#[gpui_kit::test]
fn the_thread_dialog_closes_with_its_message(cx: &mut TestAppContext) {
    let (view, cx, _) = open_rows(cx, thread_row(2));
    view.update(cx, |list, cx| list.set_permissions(MEMBER, cx));
    delete_mine(&view, cx);
    assert_eq!(view.read_with(cx, |v, _| v.delete_thread_open()), Some(2));
    let rest: Vec<_> = rows().into_iter().filter(|row| row.seq != 2).collect();
    view.update(cx, |list, cx| {
        list.apply(semaphore_core::model::ListOp::Reset { rows: rest }, cx)
    });
    draw(cx);
    assert_eq!(view.read_with(cx, |v, _| v.delete_thread_open()), None);
    assert!(!has_id(cx, "delete-thread-cancel"));
}

#[gpui_kit::test]
fn deleting_without_replies_and_a_moderators_removal_keep_their_flows(cx: &mut TestAppContext) {
    let (view, cx, _) = open_rows(cx, thread_row(0));
    view.update(cx, |list, cx| list.set_permissions(MEMBER, cx));
    delete_mine(&view, cx);
    assert_eq!(view.read_with(cx, |v, _| v.staged_delete()), Some(2));
    assert_eq!(view.read_with(cx, |v, _| v.delete_thread_open()), None);

    // A moderator removing someone else's message that has replies: the removal dialog, no warning.
    let mut rows = rows();
    rows[0].reply_count = 3;
    let (view, cx, _) = open_rows(cx, rows);
    cx.update(|window, cx| {
        view.update(cx, |list, cx| {
            list.run_action(1, MessageAction::Delete, Point::default(), window, cx)
        })
    });
    draw(cx);
    assert!(view.read_with(cx, |v, _| v.remove_dialog_open()));
    assert_eq!(view.read_with(cx, |v, _| v.delete_thread_open()), None);
}

#[cfg(any(target_os = "linux", target_os = "freebsd"))]
fn primary(cx: &mut VisualTestContext) -> Option<String> {
    cx.update(|_, cx| {
        cx.read_from_primary().and_then(|item| {
            item.entries().iter().find_map(|entry| match entry {
                ClipboardEntry::String(string) => Some(string.text.clone()),
                _ => None,
            })
        })
    })
}

#[cfg(any(target_os = "linux", target_os = "freebsd"))]
#[gpui_kit::test]
fn a_mouse_selection_is_written_to_the_primary_selection_on_release(cx: &mut TestAppContext) {
    let (view, cx, _) = open(cx);
    cx.update(|_, cx| cx.write_to_primary(ClipboardItem::new_string("old".into())));
    let from = view
        .read_with(cx, |v, _| v.point_of(Pos { seq: 1, byte: 0 }))
        .expect("row 1 is painted");
    let to = view
        .read_with(cx, |v, _| v.point_of(Pos { seq: 1, byte: 6 }))
        .expect("row 1 is painted");
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
    draw(cx);
    cx.simulate_mouse_move(to, Some(MouseButton::Left), Modifiers::default());
    draw(cx);
    assert_eq!(
        primary(cx).as_deref(),
        Some("old"),
        "nothing is written mid-drag"
    );
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
    draw(cx);
    let selected = view.read_with(cx, |v, _| v.selected_text());
    assert!(!selected.is_empty());
    let earlier = selected.clone();
    assert_eq!(primary(cx), Some(selected));
    let clipboard = cx.update(|_, cx| cx.read_from_clipboard());
    assert!(clipboard.is_none(), "the normal clipboard is not touched");

    // Select All, extending with the keyboard and `set_selection` leave primary as it was.
    view.update(cx, |view, cx| view.select_all(cx));
    draw(cx);
    assert_eq!(primary(cx).as_deref(), Some(earlier.as_str()));
    focus_list(&view, cx);
    cx.simulate_keystrokes("shift-left");
    draw(cx);
    assert_eq!(primary(cx).as_deref(), Some(earlier.as_str()));
    view.update(cx, |view, cx| {
        view.set_selection(
            Some(Selection {
                anchor: Pos { seq: 1, byte: 0 },
                cursor: Pos { seq: 1, byte: 2 },
            }),
            cx,
        )
    });
    draw(cx);
    assert_eq!(primary(cx).as_deref(), Some(earlier.as_str()));

    // A plain click selects nothing and leaves primary as it was.
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(from, MouseButton::Left, Modifiers::default());
    draw(cx);
    assert_eq!(primary(cx).as_deref(), Some(earlier.as_str()));
}

#[gpui_kit::test]
fn more_actions_has_no_tooltip_while_its_sheet_is_open(cx: &mut TestAppContext) {
    use gpui_kit::test::TestWindowExt as _;
    let (view, cx, _) = open(cx);
    cx.simulate_resize(size(px(390.), px(800.)));
    draw(cx);
    draw(cx);
    let at = view
        .read_with(cx, |view, _| view.point_of(Pos { seq: 3, byte: 1 }))
        .expect("row 3 is painted");
    cx.simulate_mouse_move(at, None, Modifiers::default());
    draw(cx);
    cx.update(|window, cx| window.hover("message-action-more", cx));
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(2));
    draw(cx);
    let tip = |cx: &mut VisualTestContext| {
        cx.update(|window, _| {
            window
                .try_find("tooltip")
                .map(|tip| tip.label().unwrap_or_default().to_owned())
        })
    };
    assert_eq!(tip(cx).as_deref(), Some("More actions"));
    open_menu_at(&view, 3, cx);
    draw(cx);
    assert_eq!(tip(cx), None);
}
