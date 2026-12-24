//! The thread pane's stories, with a real list for the parent and the replies and a real composer,
//! docked or full-screen as the shell draws it.

use super::ThreadPane;
use crate::composer::{Composer, ComposerConfig, DraftStore, MentionSource};
use crate::messages::fixture::{self, Body, FixtureMedia, NOW_MS};
use crate::messages::{ListData, ListOptions, ListStatus, MessageList, TimeFormat, init};
use crate::panel::stories::framed;
use crate::stories::Story;
use gpui_kit::*;
use semaphore_core::model::{
    Conversation, ErrorView, LoadState, MentionCandidate, MessageRow, ThreadInfo,
};
use std::collections::HashMap;
use std::rc::Rc;

const MINUTE: i64 = 60_000;

struct NoMentions;

impl MentionSource for NoMentions {
    fn candidates(&self, _: &str) -> Vec<MentionCandidate> {
        Vec::new()
    }
}

/// The thread's one list: the parent at row 0, then a separator with the count, then the replies.
fn list(parent: MessageRow, replies: Vec<MessageRow>, reply_count: u32, cx: &mut App) -> AnyView {
    init(cx);
    let parent_seq = parent.seq;
    let count = reply_count.max(replies.len() as u32);
    let mut rows = Vec::with_capacity(replies.len() + 1);
    rows.push(parent);
    rows.extend(replies);
    cx.new(|cx| {
        let mut list = MessageList::new(
            ListData {
                me_id: fixture::me().id,
                rows,
                replies: HashMap::new(),
                status: ListStatus::Ready,
            },
            Rc::new(FixtureMedia::new()),
            ListOptions {
                time: TimeFormat::fixed(NOW_MS),
                scrollbar: false,
                ..ListOptions::default()
            },
            cx,
        );
        list.set_thread_footers(false, cx);
        list.set_start_at_top(true, cx);
        list.set_separator_after(Some((parent_seq, replies_label(count))), cx);
        list
    })
    .into()
}

/// "No replies yet", "1 reply", "3 replies".
fn replies_label(count: u32) -> String {
    match count {
        0 => "No replies yet".to_owned(),
        1 => "1 reply".to_owned(),
        n => format!("{n} replies"),
    }
}

fn parent_row() -> MessageRow {
    let mut row = fixture::message(
        1,
        fixture::user("u-ava", "ava", Some("Ava Chen")),
        NOW_MS - 90 * MINUTE,
        Body::default().text("Deploy notes are up. Shout if I missed anything in the checklist."),
    );
    row.reply_count = 3;
    row
}

fn replies() -> Vec<MessageRow> {
    vec![
        fixture::message(
            2,
            fixture::user("u-ben", "ben", None),
            NOW_MS - 80 * MINUTE,
            Body::default().text("Looks good to me."),
        ),
        fixture::message(
            3,
            fixture::user("u-cleo", "cleo", Some("Cleo")),
            NOW_MS - 30 * MINUTE,
            Body::default().text("The migration step should come before the backend restart."),
        ),
        fixture::message(
            4,
            fixture::me(),
            NOW_MS - 5 * MINUTE,
            Body::default().text("Fixed, thanks both."),
        ),
    ]
}

fn composer(window: &mut Window, cx: &mut App) -> AnyView {
    composer_with(window, cx, |_, _, _| {})
}

fn composer_with(
    window: &mut Window,
    cx: &mut App,
    setup: impl FnOnce(&mut Composer, &mut Window, &mut gpui_kit::Context<Composer>),
) -> AnyView {
    let drafts = cx.new(|_| DraftStore::default());
    cx.new(|cx| {
        let mut composer = Composer::new(
            ComposerConfig {
                conversation: Conversation::Thread {
                    parent_message_id: "parent-1".into(),
                },
                source: Rc::new(NoMentions),
                drafts,
                placeholder: "Reply in thread...".into(),
                max_file_bytes: None,
                attachment_type_caps: None,
                mode: crate::composer::ComposerMode::Thread,
            },
            window,
            cx,
        );
        setup(&mut composer, window, cx);
        composer
    })
    .into()
}

fn pane(
    info: ThreadInfo,
    reply_rows: Vec<MessageRow>,
    window: &mut Window,
    cx: &mut App,
) -> AnyView {
    let count = info.reply_count;
    let list = list(parent_row(), reply_rows, count, cx);
    let composer = composer(window, cx);
    let pane = cx.new(|cx| {
        let mut pane = ThreadPane::new(list, composer, cx);
        pane.set_channel(Some("#general".into()), cx);
        pane.set_info(info, cx);
        pane
    });
    framed(pane.into(), cx)
}

/// A real thread pane, unframed, for the shell's side panel story (`shell-side-panel-thread`).
pub(crate) fn in_shell(window: &mut Window, cx: &mut App) -> AnyView {
    let reply_rows = replies();
    let count = reply_rows.len() as u32;
    let list = list(parent_row(), reply_rows, count, cx);
    let composer = composer(window, cx);
    cx.new(|cx| {
        let mut pane = ThreadPane::new(list, composer, cx);
        pane.set_channel(Some("#general".into()), cx);
        pane.set_info(ready(true, count), cx);
        pane
    })
    .into()
}

fn ready(subscribed: bool, reply_count: u32) -> ThreadInfo {
    ThreadInfo {
        state: LoadState::Ready,
        subscribed,
        reply_count,
        last_reply_at_ms: (reply_count > 0).then_some(NOW_MS - 5 * MINUTE),
    }
}

fn failed(code: &str) -> ThreadInfo {
    ThreadInfo {
        state: LoadState::Failed {
            error: ErrorView {
                code: code.into(),
                message: format!("{code} (404): not found"),
                retryable: code != "NOT_FOUND",
                retry_after_ms: None,
            },
        },
        ..ThreadInfo::default()
    }
}

pub fn stories() -> Vec<Story> {
    vec![
        Story::new("thread-subscribed", |_, window, cx| {
            pane(ready(true, 3), replies(), window, cx)
        }),
        Story::new("thread-unsubscribed", |_, window, cx| {
            pane(ready(false, 3), replies(), window, cx)
        }),
        Story::new("thread-long-draft", |_, window, cx| {
            let reply_rows = replies();
            let count = reply_rows.len() as u32;
            let list = list(parent_row(), reply_rows, count, cx);
            let composer = composer_with(window, cx, |composer, window, cx| {
                composer.insert_at_caret(
                    "Agreed, and before we ship it can somebody check the migration on a copy of \
                     the real database? Last time the index build took far longer than we expected.",
                    window,
                    cx,
                )
            });
            let pane = cx.new(|cx| {
                let mut pane = ThreadPane::new(list, composer, cx);
                pane.set_channel(Some("#general".into()), cx);
                pane.set_info(ready(true, count), cx);
                pane
            });
            framed(pane.into(), cx)
        }),
        Story::new("thread-no-replies", |_, window, cx| {
            pane(ready(false, 0), Vec::new(), window, cx)
        }),
        // A first reply on its way: the server's count is still 0, the row shows anyway.
        Story::new("thread-first-reply-pending", |_, window, cx| {
            let mut reply =
                fixture::message(2, fixture::me(), NOW_MS, Body::default().text("First!"));
            reply.id = None;
            reply.client_nonce = Some("n-first".into());
            reply.send_state = semaphore_core::model::SendState::Pending;
            pane(ready(false, 0), vec![reply], window, cx)
        }),
        Story::new("thread-loading", |_, window, cx| {
            pane(ThreadInfo::default(), Vec::new(), window, cx)
        }),
        // The replies and the composer stay while the channel's copy of the parent is missing.
        Story::new("thread-parent-not-loaded", |_, window, cx| {
            let count = replies().len() as u32;
            let list = list(parent_row(), replies(), count, cx);
            let composer = composer(window, cx);
            let pane = cx.new(|cx| {
                let mut pane = ThreadPane::new(list, composer, cx);
                pane.set_channel(Some("#general".into()), cx);
                pane.set_info(ready(true, count), cx);
                pane.set_parent_loaded(false, cx);
                pane
            });
            framed(pane.into(), cx)
        }),
        Story::new("thread-replies-failed", |_, window, cx| {
            let count = replies().len() as u32;
            let list = list(parent_row(), Vec::new(), count, cx);
            let composer = composer(window, cx);
            let pane = cx.new(|cx| {
                let mut pane = ThreadPane::new(list, composer, cx);
                pane.set_channel(Some("#general".into()), cx);
                pane.set_info(ready(true, count), cx);
                pane.set_replies_failed(true, cx);
                pane
            });
            framed(pane.into(), cx)
        }),
        Story::new("thread-missing-parent", |_, window, cx| {
            pane(failed("NOT_FOUND"), Vec::new(), window, cx)
        }),
        Story::new("thread-failed", |_, window, cx| {
            pane(failed("UNAVAILABLE"), Vec::new(), window, cx)
        }),
    ]
}
