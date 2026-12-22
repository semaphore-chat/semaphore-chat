//! The thread `ThreadView.tsx`: one list holding the parent at row 0, the replies' count as a
//! separator under it, then the replies; a header (Back on a phone, the heading, Follow and
//! Close), and the thread composer. It goes in the shell's side panel at compact and wide, and
//! on a phone over the channel as a `ChatPane` cover (the app draws that).
//!
//! The parent is row 0 of the same list, so it scrolls with the replies, and the owner shifts
//! core's reply ops past it. The separator says "No replies yet", "1 reply" or "N replies" and
//! starts a new author group, as a day separator does.
//!
//! While core reads the thread (`ThreadInfo::state` loading) the list region shows skeletons;
//! when it failed, an error with "Try again" (`Retry`), or, for a parent that is gone, the
//! web's "This thread is no longer available." A parent that the channel's loaded rows don't
//! have yet is its own error (`thread-parent-error`), not an empty row.

#[cfg(feature = "stories")]
pub(crate) mod stories;
#[cfg(test)]
mod tests;

use crate::kit::{ChatPane, Skeleton, Variant, spacing, text, type_text};
use crate::panel::common::{empty_block, error_block, icon_button, is_phone};
use crate::theme::SemTheme;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::model::{LoadState, ThreadInfo};
use semaphore_design::LoungeIcon;
use semaphore_design::lounge::TEXT_TITLE;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ThreadPaneEvent {
    /// The subscribe toggle: `Core::set_thread_subscribed`.
    SetSubscribed(bool),
    /// The parent or the replies failed to load and the user asked again.
    Retry,
    Close,
}

pub struct ThreadPane {
    /// The one list: the parent at row 0, then the replies.
    list: AnyView,
    composer: AnyView,
    info: ThreadInfo,
    /// The parent's real row is known (not a stand-in for one still loading).
    parent_loaded: bool,
    /// The last load of the replies failed.
    replies_failed: bool,
    /// "#general", for the heading's "in #general" and Back's name. None until known.
    channel: Option<SharedString>,
    /// The pane's own handle, so the app can tell whether the caret is in it (a phone's cover).
    focus: FocusHandle,
}

impl ThreadPane {
    pub fn new(list: AnyView, composer: AnyView, cx: &mut Context<Self>) -> Self {
        Self {
            list,
            composer,
            info: ThreadInfo::default(),
            parent_loaded: true,
            replies_failed: false,
            channel: None,
            focus: cx.focus_handle(),
        }
    }

    /// Whether the caret is on something in this pane (its list, its composer, its buttons).
    pub fn has_focus(&self, window: &Window, cx: &App) -> bool {
        self.focus.contains_focused(window, cx)
    }

    /// `Core::thread_info`, read again on `ViewChanged { Thread }`.
    pub fn set_info(&mut self, info: ThreadInfo, cx: &mut Context<Self>) {
        self.info = info;
        cx.notify();
    }

    /// Whether the parent's row is known. False shows the parent error as a placeholder over the
    /// list, which keeps the replies and the composer: core reads the message through the
    /// channel's rows, so a jump into a channel still loading has no parent to draw for a moment.
    pub fn set_parent_loaded(&mut self, loaded: bool, cx: &mut Context<Self>) {
        if self.parent_loaded != loaded {
            self.parent_loaded = loaded;
            cx.notify();
        }
    }

    /// The replies could not be fetched: the pane says so under the rows, with Try again.
    pub fn set_replies_failed(&mut self, failed: bool, cx: &mut Context<Self>) {
        if self.replies_failed != failed {
            self.replies_failed = failed;
            cx.notify();
        }
    }

    /// The channel the thread is in ("#general"), for the heading and Back.
    pub fn set_channel(&mut self, channel: Option<SharedString>, cx: &mut Context<Self>) {
        if self.channel != channel {
            self.channel = channel;
            cx.notify();
        }
    }

    /// Escape that nothing inside the pane took first: the list clears its own menu, staged
    /// delete or selection, and the composer its dropdown, edit or reply, all before this. With
    /// nothing of theirs to do, the key closes the thread, as its Close or Back does.
    fn on_key_down(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.key == "escape" {
            cx.emit(ThreadPaneEvent::Close);
            cx.stop_propagation();
        }
    }

    fn back_label(&self) -> SharedString {
        match &self.channel {
            Some(channel) if channel.starts_with('#') => format!("Back to {channel}").into(),
            Some(_) => "Back to the conversation".into(),
            None => "Back to the channel".into(),
        }
    }

    /// "Thread" and the channel, as the heading. It is a screen's `h2`: the channel's name is
    /// the `h1` above it.
    fn heading(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let sem = cx.sem();
        let secondary = sem.role.text_secondary;
        let label: SharedString = match &self.channel {
            Some(channel) => format!("Thread in {channel}").into(),
            None => "Thread".into(),
        };
        div()
            .id("thread-heading")
            .test_support()
            .role(Role::Heading)
            .aria_label(label)
            .flex()
            .items_baseline()
            .gap(px(6.))
            .min_w_0()
            .flex_1()
            .child(
                type_text(TEXT_TITLE, "Thread")
                    .flex_shrink_0()
                    .text_color(sem.role.text),
            )
            .children(self.channel.as_ref().map(|channel| {
                text(Variant::Caption, format!("in {channel}"))
                    .min_w_0()
                    .truncate()
                    .text_color(secondary)
            }))
    }

    fn header(&self, touch: bool, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let sem = cx.sem();
        let (secondary, accent) = (sem.role.text_secondary, sem.role.accent);
        let ready = self.info.state == LoadState::Ready && self.parent_loaded;
        let subscribed = self.info.subscribed;
        let follow = ready.then(|| {
            icon_button(
                "thread-subscribe",
                if subscribed {
                    LoungeIcon::Bell
                } else {
                    LoungeIcon::BellOff
                },
                "Follow thread",
                touch,
                if subscribed { accent } else { secondary },
                cx,
            )
            .selected(subscribed)
            .on_click(cx.listener(move |_, _, _, cx| {
                cx.emit(ThreadPaneEvent::SetSubscribed(!subscribed));
            }))
        });
        // A phone's cover has no Close: Back leaves the thread, as it leaves a screen.
        let back = icon_button(
            "thread-close",
            LoungeIcon::ArrowLeft,
            self.back_label(),
            touch,
            secondary,
            cx,
        )
        .on_click(cx.listener(|_, _, _, cx| cx.emit(ThreadPaneEvent::Close)));
        let close = icon_button(
            "thread-close",
            LoungeIcon::X,
            "Close thread",
            touch,
            secondary,
            cx,
        )
        .on_click(cx.listener(|_, _, _, cx| cx.emit(ThreadPaneEvent::Close)));
        let row = div()
            .id("thread-header")
            .test_support()
            .flex()
            .items_center()
            .gap(spacing(1.))
            .min_w_0()
            .min_h(px(if touch { 44. } else { 40. }));
        if touch {
            row.child(back).child(self.heading(cx)).children(follow)
        } else {
            row.child(self.heading(cx)).children(follow).child(close)
        }
    }

    /// What the list region shows instead of the list, or None when the list shows.
    fn state(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        match &self.info.state {
            LoadState::Failed { error } => {
                // Core reads a deleted parent as `NOT_FOUND`: nothing to try again.
                let missing = error.code == "NOT_FOUND";
                if missing {
                    Some(
                        empty_block(
                            LoungeIcon::CircleAlert,
                            "This thread is no longer available.",
                            "The original message was deleted.",
                            cx,
                        )
                        .id("thread-missing")
                        .test_support()
                        .role(Role::Status)
                        .into_any_element(),
                    )
                } else {
                    Some(
                        error_block(
                            "thread-retry",
                            "Couldn't load this thread",
                            "Check your connection and try again.",
                            cx.listener(|_, _, _, cx| cx.emit(ThreadPaneEvent::Retry)),
                            cx,
                        )
                        .into_any_element(),
                    )
                }
            }
            LoadState::Loading => Some(
                div()
                    .id("thread-replies-loading")
                    .test_support()
                    .role(Role::ProgressIndicator)
                    .aria_label("Loading replies")
                    .flex()
                    .flex_col()
                    .gap(spacing(2.))
                    .child(
                        div()
                            .id("thread-parent-loading")
                            .test_support()
                            .role(Role::ProgressIndicator)
                            .aria_label("Loading the original message")
                            .flex()
                            .flex_col()
                            .gap(px(8.))
                            .child(
                                Skeleton::text("thread-parent-name", 1)
                                    .width(relative(0.4))
                                    .line(crate::kit::SkeletonLine::Meta),
                            )
                            .child(
                                Skeleton::text("thread-parent-line", 1)
                                    .width(relative(0.9))
                                    .line(crate::kit::SkeletonLine::Meta),
                            )
                            .child(
                                Skeleton::text("thread-parent-line-2", 1)
                                    .width(relative(0.7))
                                    .line(crate::kit::SkeletonLine::Meta),
                            ),
                    )
                    .children((0..3usize).map(|index| {
                        Skeleton::block(("thread-reply-loading", index), relative(1.), 60.)
                    }))
                    .into_any_element(),
            ),
            LoadState::Ready => None,
        }
    }
}

impl EventEmitter<ThreadPaneEvent> for ThreadPane {}

impl Render for ThreadPane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let touch = is_phone(window);
        let sem = cx.sem();
        let (canvas, paper) = (sem.role.ground, sem.role.surface);
        let state = self.state(cx);
        let interactive = state.is_none();
        let parent_missing = interactive && !self.parent_loaded;
        let mut pane = ChatPane::new("thread-chat").header(self.header(touch, cx));
        pane = match state {
            Some(state) => pane.state(state),
            // A parent the channel has not loaded yet is a row-shaped placeholder over the list,
            // and replies that failed to load say so under it: the list and the composer stay
            // there, whatever either is doing.
            None if parent_missing || self.replies_failed => {
                let parent_error = parent_missing.then(|| {
                    div()
                        .id("thread-parent-error")
                        .test_support()
                        .flex_shrink_0()
                        .child(error_block(
                            "thread-parent-retry",
                            "Couldn't load the original message",
                            "Check your connection and try again.",
                            cx.listener(|_, _, _, cx| cx.emit(ThreadPaneEvent::Retry)),
                            cx,
                        ))
                });
                let replies_error = self.replies_failed.then(|| {
                    div()
                        .id("thread-replies-error")
                        .test_support()
                        .flex_shrink_0()
                        .child(error_block(
                            "thread-replies-retry",
                            "Couldn't load the replies",
                            "Check your connection and try again.",
                            cx.listener(|_, _, _, cx| cx.emit(ThreadPaneEvent::Retry)),
                            cx,
                        ))
                });
                pane.list(
                    div()
                        .flex()
                        .flex_col()
                        .size_full()
                        .min_h_0()
                        .children(parent_error)
                        .child(div().flex_1().min_h_0().child(self.list.clone()))
                        .children(replies_error),
                )
            }
            None => pane.list(self.list.clone()),
        };
        if interactive {
            pane = pane.composer(
                div()
                    .id("thread-composer")
                    .test_support()
                    .flex_shrink_0()
                    .when(touch, |slot| slot.bg(paper))
                    .child(self.composer.clone()),
            );
        }
        div()
            .id("thread-pane")
            .test_support()
            .role(Role::Complementary)
            .aria_label("Thread")
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(canvas)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key_down))
            .child(pane)
    }
}

#[cfg(feature = "stories")]
pub fn stories() -> Vec<crate::stories::Story> {
    stories::stories()
}
