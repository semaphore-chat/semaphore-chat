//! What the pane's lists and composers ask for, answered by calling core: W1's message actions
//! (edit in place, delete and removal, pins, reactions through the emoji picker), links and jumps
//! to a message, and the notice that shows what the server refused, in its own words.

use super::{ConversationPane, FileSource, OpenHow, PaneEvent, Which, read_files};
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::CoreError;
use semaphore_core::cache::keys;
use semaphore_core::commands::messages::{OpenFailure, open_failure};
use semaphore_core::model::{
    AttachmentKind, AttachmentView, Conversation, MessageDraft, MessageRow,
};
use semaphore_ui::composer::{
    AttachmentSource, Composer, ComposerConfig, ComposerEvent, ComposerMode, PendingAttachment,
    ReplyTarget,
};
use semaphore_ui::emoji::{EmojiPick, EmojiPicker, EmojiPickerEvent};
use semaphore_ui::kit::LiveElement;
use semaphore_ui::kit::Toast;
use semaphore_ui::messages::{MessageListEvent, Page, author_label};
use semaphore_ui::theme::SemTheme as _;
use std::time::Duration;

/// How long a row the user jumped to stays tinted.
const FLASH_FOR: Duration = Duration::from_secs(2);

/// A message being edited in place: the edit-mode composer drawn in its row.
pub(crate) struct Editing {
    pub which: Which,
    pub message_id: String,
    pub composer: Entity<Composer>,
    _subscription: Subscription,
}

/// What a pick from the emoji picker goes to.
#[derive(Clone)]
pub(crate) enum PickFor {
    React { message_id: String },
    Insert(WeakEntity<Composer>),
}

/// The emoji picker, open in a popover at `anchor` (window coordinates).
pub(crate) struct OpenPicker {
    pub picker: Entity<EmojiPicker>,
    pub anchor: Point<Pixels>,
    pub target: PickFor,
    _subscription: Subscription,
}

/// Up in an empty composer: the newest row of mine that can be edited, reading from the bottom.
/// In a thread row 0 is the channel's parent, which the thread's composer can't edit: `skip_parent`
/// leaves it out, so a thread with no replies of mine gives nothing.
pub(crate) fn last_editable(rows: &[MessageRow], skip_parent: bool) -> Option<&MessageRow> {
    let rows = rows.get(if skip_parent { 1 } else { 0 }..)?;
    rows.iter().rev().find(|row| {
        row.mine
            && !row.removed
            && row.send_state == semaphore_core::model::SendState::Sent
            && row.id.is_some()
    })
}

/// What the app opens for a pressed attachment: for the viewer, the pictures of the pressed one's
/// message and its place among them (a PDF beside them is not in the set); otherwise the file alone.
pub(crate) fn attachment_set(
    rows: &[MessageRow],
    file_id: &str,
    how: OpenHow,
) -> Option<(Vec<AttachmentView>, usize)> {
    let all = rows
        .iter()
        .map(|row| &row.attachments)
        .find(|attachments| attachments.iter().any(|a| a.file_id == file_id))?;
    let pressed = all.iter().find(|a| a.file_id == file_id)?;
    if how == OpenHow::View && pressed.kind == AttachmentKind::Image {
        let pictures: Vec<AttachmentView> = all
            .iter()
            .filter(|a| a.kind == AttachmentKind::Image)
            .cloned()
            .collect();
        let index = pictures.iter().position(|a| a.file_id == file_id)?;
        return Some((pictures, index));
    }
    Some((vec![pressed.clone()], 0))
}

impl ConversationPane {
    // ---- What the rig reads. ----

    /// The message being edited in place, if one is.
    pub fn editing_message(&self) -> Option<&str> {
        self.editing
            .as_ref()
            .map(|editing| editing.message_id.as_str())
    }

    pub fn editing_composer(&self) -> Option<&Entity<Composer>> {
        self.editing.as_ref().map(|editing| &editing.composer)
    }

    pub fn picker_open(&self) -> bool {
        self.picker.is_some()
    }

    /// The last refusal shown, until dismissed.
    pub fn notice(&self) -> Option<&str> {
        self.notice.as_deref()
    }

    // ---- The notice. ----

    /// Shows what went wrong, in the server's words.
    pub(crate) fn report(&mut self, what: &str, error: &CoreError, cx: &mut Context<Self>) {
        log::warn!("{what} failed: {error}");
        self.notice = Some(error.line_or(&format!("Couldn't finish {what}.")));
        cx.notify();
    }

    /// Runs a command whose result arrives as core events, showing a refusal if there is one.
    pub(crate) fn command(
        &mut self,
        what: &'static str,
        window: &Window,
        cx: &mut Context<Self>,
        work: impl std::future::Future<Output = Result<(), CoreError>> + Send + 'static,
    ) {
        self.exec.run(window, cx, work, move |this, result, _, cx| {
            if let Err(error) = result {
                this.report(what, &error, cx);
            }
        });
    }

    pub(crate) fn notice_element(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let notice = self.notice.clone()?;
        let dismiss = cx.entity().downgrade();
        Some(
            // A refusal the server sent: the web shows it as a toast (`role="alert"`).
            div()
                .id("pane-notice")
                .role(Role::Alert)
                .aria_label(notice.clone())
                .aria_live(gpui_kit::accesskit::Live::Assertive)
                .flex_shrink_0()
                .flex()
                .justify_center()
                .px(px(16.))
                .pb(px(8.))
                .child(
                    // The wrapper above announces it, so the toast stays quiet; its dismiss button
                    // is `pane-notice-dismiss`.
                    Toast::new("pane-notice", notice)
                        .announce(false)
                        .on_close(move |_, cx| {
                            dismiss
                                .update(cx, |pane, cx| {
                                    pane.notice = None;
                                    cx.notify();
                                })
                                .ok();
                        }),
                )
                .into_any_element(),
        )
    }

    // ---- The lists. ----

    /// Fetches a page of a list's history, the list saying so meanwhile.
    fn load_page(
        &mut self,
        which: Which,
        page: Page,
        work: impl Future<Output = Result<(), CoreError>> + Send + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(list) = self.list_of(which) else {
            return;
        };
        list.update(cx, |list, cx| list.set_loading_page(page, true, cx));
        self.exec.run(window, cx, work, move |_, result, _, cx| {
            let what = match page {
                Page::Older => "loading older rows",
                Page::Newer => "loading newer rows",
            };
            log_failure(what, result);
            list.update(cx, |list, cx| list.set_loading_page(page, false, cx));
        });
    }

    pub(crate) fn on_list_event(
        &mut self,
        which: Which,
        event: &MessageListEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let core = self.core.clone();
        let paged = self.conversation_of(which);
        match event.clone() {
            // UI freeze: WM's and WP's hub files.
            MessageListEvent::SeenByHovered { message_id } => {
                self.seen_by_hovered(which, message_id, cx)
            }
            MessageListEvent::LoadOlder => {
                // At the conversation's start there is no page to wait for.
                if let Some(conversation) = paged
                    && !core.at_history_start(conversation.clone())
                {
                    let work = async move { core.load_older(conversation).await };
                    self.load_page(which, Page::Older, work, window, cx);
                }
            }
            // The thread beside the channel reads nothing: core marks the conversation itself.
            MessageListEvent::AtNewest { landing, at } => {
                // Search and pins are the shell's drawer: the list under it still draws and reports.
                let seen = !(at && self.covered);
                if let Some(conversation) = paged.filter(|_| which == Which::Main && seen) {
                    core.set_at_newest(conversation, landing, at);
                }
            }
            MessageListEvent::LoadNewer => {
                if let Some(conversation) = paged {
                    let work = async move { core.load_newer(conversation).await };
                    self.load_page(which, Page::Newer, work, window, cx);
                }
            }
            MessageListEvent::FocusComposer => {
                let composer = match which {
                    Which::Main => self.composer.clone(),
                    Which::Thread => self.thread.as_ref().map(|thread| thread.composer.clone()),
                };
                match composer.filter(|composer| composer.read(cx).can_compose()) {
                    Some(composer) => {
                        composer.update(cx, |composer, cx| composer.focus(window, cx))
                    }
                    // No box to go to: Escape does what it does elsewhere in the pane.
                    None => self.escape(window, cx),
                }
            }
            // "Jump to latest" came, went or counts something else: it is drawn by the pane.
            MessageListEvent::JumpChanged => cx.notify(),
            MessageListEvent::JumpToPresent => {
                if let Some(conversation) = paged {
                    self.exec.fire(async move {
                        log_failure(
                            "jumping to the present",
                            core.jump_to_present(conversation).await,
                        );
                    });
                }
            }
            MessageListEvent::JumpToUnread { message_id } => {
                if which == Which::Main
                    && let Some(conversation) = paged
                {
                    self.exec.run(
                        window,
                        cx,
                        async move { core.open_conversation_at(conversation, message_id).await },
                        |this, result, _, cx| {
                            let Err(error) = result else { return };
                            if open_failure(&error) == OpenFailure::NotFound {
                                log::warn!("going to the first unread message failed: {error}");
                                this.notice = Some(
                                    "Couldn't find your last read message. It may have been deleted."
                                        .into(),
                                );
                                cx.notify();
                            } else {
                                this.report("going to the first unread message", &error, cx);
                            }
                        },
                    );
                }
            }
            MessageListEvent::MarkRead => {
                if which == Which::Main {
                    self.mark_read(window, cx);
                }
            }
            MessageListEvent::HoldRows(range) => {
                if let Some(conversation) = paged {
                    core.hold_rows(conversation, range);
                }
            }
            MessageListEvent::OpenLink { url } => self.open_link(url, window, cx),
            MessageListEvent::OpenProfile { user_id } => cx.emit(PaneEvent::OpenProfile {
                user_id: user_id.clone(),
            }),
            MessageListEvent::OpenChannel {
                community_id,
                channel_id,
            } => cx.emit(PaneEvent::Navigate {
                community_id,
                channel_id,
            }),
            MessageListEvent::RetryLoad => {
                if which == Which::Main {
                    self.retry_load(window, cx);
                }
            }
            MessageListEvent::OpenReply { message_id } => {
                let Some(conversation) = self.conversation.clone() else {
                    return;
                };
                let target = message_id.clone();
                self.exec.run(
                    window,
                    cx,
                    async move { core.open_conversation_at(conversation, message_id).await },
                    move |this, result, _, cx| match result {
                        Err(error) => this.report("opening the message answered", &error, cx),
                        // Already loaded: core sends nothing, and the list scrolls there itself.
                        Ok(()) => this.scroll_to(Which::Main, &target, false, cx),
                    },
                );
            }
            MessageListEvent::ToggleReaction { message_id, emoji } => {
                self.command("reacting", window, cx, async move {
                    core.toggle_reaction(message_id, emoji).await
                })
            }
            MessageListEvent::RetrySend { client_nonce } => {
                self.refocus_composer(which, window, cx);
                self.command("retrying a send", window, cx, async move {
                    core.retry_send(client_nonce).await
                })
            }
            MessageListEvent::DiscardFailed { client_nonce } => {
                self.refocus_composer(which, window, cx);
                self.exec.fire(async move {
                    log_failure(
                        "discarding a failed send",
                        core.discard_failed_send(client_nonce).await,
                    );
                })
            }
            MessageListEvent::OpenAttachment { file_id }
            | MessageListEvent::OpenExternally { file_id } => {
                let how = match event {
                    MessageListEvent::OpenExternally { .. } => OpenHow::Externally,
                    _ => OpenHow::View,
                };
                if let Some((set, index)) = attachment_set(self.rows_of(which), &file_id, how) {
                    (self.open_attachment)(set, index, how, window, cx);
                }
            }
            MessageListEvent::RetryUpload {
                client_nonce,
                upload_id,
            } => self.command("retrying an upload", window, cx, async move {
                core.retry_upload(client_nonce, upload_id).await
            }),
            MessageListEvent::RemoveUpload {
                client_nonce,
                upload_id,
            } => self.exec.fire(async move {
                log_failure(
                    "removing an upload",
                    core.remove_upload(client_nonce, upload_id).await,
                );
            }),
            MessageListEvent::OpenThread {
                message_id,
                from_replies,
            } => {
                self.open_thread(message_id.clone(), window, cx);
                // Where focus goes back to when the thread closes: this row's "N replies" button,
                // or its "Reply in thread" action.
                if which == Which::Main
                    && let Some(thread) = &mut self.thread
                    && thread.parent_id == message_id
                {
                    thread.opener = Some((
                        message_id,
                        if from_replies {
                            super::side::ThreadOpener::Replies
                        } else {
                            super::side::ThreadOpener::Action
                        },
                    ));
                }
            }
            MessageListEvent::Reply { message_id } => {
                let row = self
                    .rows_of(which)
                    .iter()
                    .find(|row| row.id.as_deref() == Some(message_id.as_str()))
                    .cloned();
                if let (Some(row), Some(composer)) = (row, self.composer.clone()) {
                    let reply = ReplyTarget {
                        message_id,
                        author_name: author_label(&row).to_string(),
                        snippet: row.display.clone(),
                    };
                    composer.update(cx, |composer, cx| {
                        composer.set_reply(Some(reply), window, cx)
                    });
                }
            }
            MessageListEvent::Edit { message_id } => self.start_edit(which, message_id, window, cx),
            MessageListEvent::Delete { message_id, reason } => {
                self.command("deleting the message", window, cx, async move {
                    core.delete_message(message_id, reason).await
                })
            }
            MessageListEvent::Pin { message_id } => {
                self.command("pinning the message", window, cx, async move {
                    core.pin_message(message_id, None).await
                })
            }
            MessageListEvent::Unpin { message_id } => {
                self.command("unpinning the message", window, cx, async move {
                    core.unpin_message(message_id, None).await
                })
            }
            MessageListEvent::OpenReactionPicker { message_id, anchor } => {
                self.open_picker(PickFor::React { message_id }, anchor, window, cx)
            }
            MessageListEvent::ReactionHovered { message_id, emoji } => {
                self.hovered_reaction = Some((which, message_id.clone(), emoji.clone()));
                self.refresh_reaction_users(&message_id, &emoji, cx);
            }
        }
    }

    /// Who reacted, for the tooltip of the reaction under the pointer.
    pub(crate) fn refresh_reaction_users(
        &mut self,
        message_id: &str,
        emoji: &str,
        cx: &mut Context<Self>,
    ) {
        let Some((which, hovered_id, hovered_emoji)) = self.hovered_reaction.clone() else {
            return;
        };
        if hovered_id != message_id || hovered_emoji != emoji {
            return;
        }
        let users = self
            .core
            .reaction_users(hovered_id.clone(), hovered_emoji.clone());
        if let Some(list) = self.list_of(which) {
            list.update(cx, |list, cx| {
                list.set_reaction_users(hovered_id, hovered_emoji, users, cx)
            });
        }
    }

    // ---- Edit in place. ----

    /// Opens the edit composer in the row of `message_id`, in the list it's in. Anything already
    /// being edited is put away first.
    pub(crate) fn start_edit(
        &mut self,
        which: Which,
        message_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(row) = self
            .rows_of(which)
            .iter()
            .find(|row| row.id.as_deref() == Some(message_id.as_str()))
            .cloned()
        else {
            return;
        };
        let Some(draft) = self.core.edit_draft(message_id.clone()) else {
            return;
        };
        let _ = self.open_edit(which, message_id, draft, row.attachments, window, cx);
    }

    fn open_edit(
        &mut self,
        which: Which,
        message_id: String,
        draft: MessageDraft,
        attachments: Vec<AttachmentView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<Composer>> {
        let conversation = match which {
            Which::Main => self.conversation.clone(),
            Which::Thread => self.conversation_of(Which::Thread),
        }?;
        self.finish_edit(window, cx);
        let config = ComposerConfig {
            conversation,
            source: self.mentions.clone(),
            drafts: self.drafts.clone(),
            placeholder: "Edit message".into(),
            max_file_bytes: self.max_file_bytes(),
            attachment_type_caps: self.attachment_type_caps(),
            mode: ComposerMode::Edit {
                message_id: message_id.clone(),
            },
        };
        let composer = cx.new(|cx| {
            let mut composer = Composer::new(config, window, cx);
            composer.set_edit_content(draft, attachments, window, cx);
            composer
        });
        let subscription = cx.subscribe_in(&composer, window, Self::on_composer_event);
        let seq = self
            .rows_of(which)
            .iter()
            .find(|row| row.id.as_deref() == Some(message_id.as_str()))
            .map(|row| row.seq);
        if let (Some(list), Some(seq)) = (self.list_of(which), seq) {
            let view: AnyView = composer.clone().into();
            list.update(cx, |list, cx| list.set_editing(Some((seq, view)), cx));
        }
        self.editing = Some(Editing {
            which,
            message_id,
            composer: composer.clone(),
            _subscription: subscription,
        });
        cx.notify();
        Some(composer)
    }

    #[cfg(test)]
    pub(crate) fn begin_edit_for_test(
        &mut self,
        which: Which,
        message_id: &str,
        draft: MessageDraft,
        attachments: Vec<AttachmentView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<Composer> {
        self.open_edit(which, message_id.to_owned(), draft, attachments, window, cx)
            .expect("the edit's conversation")
    }

    /// Puts the edit composer away, and the caret back in the composer the edit came from.
    pub(crate) fn finish_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.finish_edit_with(true, window, cx);
    }

    fn finish_edit_with(
        &mut self,
        restore_focus: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editing) = self.editing.take() else {
            return;
        };
        if let Some(list) = self.list_of(editing.which) {
            list.update(cx, |list, cx| list.set_editing(None, cx));
        }
        if restore_focus {
            let back = match editing.which {
                Which::Thread => self.thread.as_ref().map(|thread| thread.composer.clone()),
                _ => self.composer.clone(),
            };
            if let Some(composer) = back {
                composer.update(cx, |composer, cx| composer.focus(window, cx));
            }
        }
        cx.notify();
    }

    /// Closes the editor only when it still holds the caret; a late answer must not steal focus.
    pub(crate) fn finish_edit_if_focused(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let focused = self
            .editing
            .as_ref()
            .is_some_and(|editing| editing.composer.read(cx).has_focus(window, cx));
        self.finish_edit_with(focused, window, cx);
    }

    fn edited_row_is_loaded(&self) -> bool {
        self.editing.as_ref().is_some_and(|editing| {
            self.rows_of(editing.which)
                .iter()
                .any(|row| row.id.as_deref() == Some(editing.message_id.as_str()))
        })
    }

    /// Answers a `SaveEdit`. The notice shows a refusal nobody would see in the editor: it was
    /// closed, or its row is gone. A row that is gone may only have left the window (a reload, or
    /// scrolling a long history), so the editor and its text stay for when it comes back.
    pub(crate) fn save_edit_settled(
        &mut self,
        composer: &Entity<Composer>,
        result: Result<(), CoreError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let same = self
            .editing
            .as_ref()
            .is_some_and(|editing| editing.composer == *composer);
        if !same {
            if let Err(error) = result {
                self.report("editing the message", &error, cx);
            }
            return;
        }
        if let Err(error) = &result
            && !self.edited_row_is_loaded()
        {
            self.report("editing the message", error, cx);
        }
        let result = result.map_err(|error| error.line_or(""));
        let close = composer.update(cx, |composer, cx| composer.edit_settled(result, window, cx));
        if close {
            self.finish_edit_if_focused(window, cx);
        }
    }

    /// Up in an empty composer: the newest message of mine that can be edited, in that list.
    fn edit_last(&mut self, which: Which, window: &mut Window, cx: &mut Context<Self>) {
        let newest = last_editable(self.rows_of(which), which == Which::Thread)
            .and_then(|row| row.id.clone());
        if let Some(message_id) = newest {
            self.start_edit(which, message_id, window, cx);
        }
    }

    // ---- The composers. ----

    pub(crate) fn on_composer_event(
        &mut self,
        composer: &Entity<Composer>,
        event: &ComposerEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let core = self.core.clone();
        let mode = composer.read(cx).mode().clone();
        match event.clone() {
            // UI freeze: WM's hub file.
            ComposerEvent::OpenGifs => self.media_open_gifs(composer, window, cx),
            ComposerEvent::Send {
                conversation,
                draft,
                attachments,
            } => {
                if mode == ComposerMode::Send {
                    self.stop_typing_for(conversation.clone());
                }
                // The rows show these pictures while they upload.
                for file in &attachments {
                    if let (Some(ImageSource::Render(image)), Some(size_bytes)) =
                        (&file.preview, file.size_bytes)
                    {
                        let dropped = self.media.upload_previews.borrow_mut().keep(
                            file.name.to_string(),
                            size_bytes,
                            image.clone(),
                        );
                        if let Some(dropped) = dropped {
                            cx.drop_image(dropped, Some(window));
                        }
                    }
                }
                let composer = composer.downgrade();
                let handle = self.exec.handle().clone();
                // What can cross threads: a path to read, or the bytes a paste brought.
                let attachments: Vec<FileSource> = attachments
                    .iter()
                    .map(|file| match &file.source {
                        AttachmentSource::Path(path) => {
                            FileSource::Path(file.name.to_string(), path.clone())
                        }
                        AttachmentSource::Image(image) => {
                            FileSource::Bytes(file.name.to_string(), image.bytes.clone())
                        }
                    })
                    .collect();
                // Until core has them, the files count as on their way (`root::quit`).
                let preparing = (!attachments.is_empty()).then(|| crate::root::quit::preparing(cx));
                self.exec.run(
                    window,
                    cx,
                    async move {
                        let _preparing = preparing;
                        // Reading the files is blocking work, off the async workers too.
                        let files = handle
                            .spawn_blocking(move || read_files(attachments))
                            .await
                            .map_err(|error| CoreError::Failed {
                                message: error.to_string(),
                            })??;
                        let mut draft = draft;
                        draft.files = files;
                        core.send_message(conversation, draft).await
                    },
                    move |_, result, window, cx| {
                        let result = result.map(|_| ()).map_err(|error| error.line_or(""));
                        composer
                            .update(cx, |composer, cx| composer.send_settled(result, window, cx))
                            .ok();
                    },
                );
            }
            ComposerEvent::Typing => {
                // Only the conversation's own composer says someone is typing, as on the web.
                if mode != ComposerMode::Send {
                    return;
                }
                let Some(conversation) = self.conversation.clone() else {
                    return;
                };
                // The field was cleared: nobody is typing here any more.
                if composer.read(cx).value(cx).is_empty() {
                    self.stop_typing_for(conversation);
                    return;
                }
                self.typed(cx);
            }
            ComposerEvent::TimeoutEnded => {
                if let Some(community_id) = &self.community_id {
                    core.invalidate(&keys::scoped(keys::CAPABILITIES, community_id));
                }
            }
            ComposerEvent::OpenEmojiPicker => {
                let anchor = window.mouse_position();
                self.open_picker(PickFor::Insert(composer.downgrade()), anchor, window, cx);
                composer.update(cx, |composer, cx| composer.set_emoji_picker_open(true, cx));
            }
            ComposerEvent::OpenFilePicker => {
                let picked = crate::pick_files(
                    crate::PickRequest {
                        multiple: true,
                        prompt: "Attach",
                    },
                    cx,
                );
                let composer = composer.downgrade();
                cx.spawn_in(window, async move |_, cx| {
                    let Some(paths) = picked.await else {
                        return;
                    };
                    let files: Vec<PendingAttachment> = paths
                        .iter()
                        .map(|path| PendingAttachment::from_path(path))
                        .collect();
                    composer
                        .update_in(cx, |composer, window, cx| {
                            composer.add_attachments(files, window, cx)
                        })
                        .ok();
                })
                .detach();
            }
            ComposerEvent::EditLastMessage => {
                let which = if mode == ComposerMode::Thread {
                    Which::Thread
                } else {
                    Which::Main
                };
                self.edit_last(which, window, cx);
            }
            ComposerEvent::SaveEdit {
                message_id,
                draft,
                keep_attachment_ids,
            } => {
                // The editor stays open and busy until the server answers, so a refusal keeps
                // what was typed. Core shows the edit at once and puts it back on a refusal.
                let composer = composer.clone();
                self.exec.run(
                    window,
                    cx,
                    async move {
                        core.edit_message(message_id, draft, keep_attachment_ids)
                            .await
                    },
                    move |this, result, window, cx| {
                        this.save_edit_settled(&composer, result, window, cx);
                    },
                );
            }
            ComposerEvent::CancelEdit { .. } => self.finish_edit(window, cx),
            // Unblock on a blocked DM's notice. Core's block list changes with it, and
            // `ViewKey::Friends` opens the composer again (`on_core`).
            ComposerEvent::Unblock { user_id } => {
                let composer = composer.downgrade();
                let settled_id = user_id.clone();
                self.exec.run(
                    window,
                    cx,
                    async move { core.unblock_user(user_id).await },
                    move |_, result, window, cx| {
                        let result = result.map_err(|error| error.to_string());
                        composer
                            .update(cx, |composer, cx| {
                                composer.unblock_settled(&settled_id, result, window, cx)
                            })
                            .ok();
                    },
                );
            }
            // The user's own dictionary: core shows it at once, and the app's spelling hears of
            // it through `ViewChanged { Dictionary }` (`root/spelling.rs`).
            ComposerEvent::AddToDictionary { word } => {
                self.command(
                    "adding the word to your dictionary",
                    window,
                    cx,
                    async move { core.add_dictionary_word(&word).await },
                );
            }
        }
    }

    // ---- The emoji picker. ----

    pub(crate) fn open_picker(
        &mut self,
        target: PickFor,
        anchor: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_picker(cx);
        let custom = self
            .community_id
            .clone()
            .map(|community_id| self.core.custom_emojis(community_id))
            .unwrap_or_default();
        let media: std::rc::Rc<dyn semaphore_ui::messages::MediaSource> = self.media.clone();
        let picker = cx.new(|cx| EmojiPicker::new(custom, media, window, cx));
        let recent = self.recent_emoji.clone();
        picker.update(cx, |picker, cx| {
            picker.set_recent(recent, cx);
            picker.focus_search(window, cx)
        });
        let subscription = cx.subscribe_in(&picker, window, Self::on_picker_event);
        self.picker = Some(OpenPicker {
            picker,
            anchor,
            target,
            _subscription: subscription,
        });
        cx.notify();
    }

    pub(crate) fn close_picker(&mut self, cx: &mut Context<Self>) {
        let Some(open) = self.picker.take() else {
            return;
        };
        if let PickFor::Insert(composer) = &open.target {
            composer
                .update(cx, |composer, cx| composer.set_emoji_picker_open(false, cx))
                .ok();
        }
        cx.notify();
    }

    fn on_picker_event(
        &mut self,
        _: &Entity<EmojiPicker>,
        event: &EmojiPickerEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(target) = self.picker.as_ref().map(|open| open.target.clone()) else {
            return;
        };
        self.close_picker(cx);
        let EmojiPickerEvent::Picked(pick) = event else {
            return;
        };
        // Only the picker's picks count, as on the web: the quick reactions don't.
        self.recent_emoji =
            semaphore_core::emoji::note_recent(&self.recent_emoji, &pick.reaction_key());
        cx.emit(PaneEvent::RecentEmoji(self.recent_emoji.clone()));
        match target {
            PickFor::React { message_id } => {
                let core = self.core.clone();
                let emoji = pick.reaction_key();
                self.command("reacting", window, cx, async move {
                    core.add_reaction(message_id, emoji).await
                });
            }
            PickFor::Insert(composer) => {
                let text = match pick {
                    EmojiPick::Unicode(emoji) => emoji.clone(),
                    EmojiPick::Custom { name, .. } => format!(":{name}:"),
                };
                composer
                    .update(cx, |composer, cx| {
                        composer.insert_at_caret(&text, window, cx)
                    })
                    .ok();
            }
        }
    }

    /// The community's emoji changed while the picker is open.
    pub(crate) fn refresh_picker_emoji(&mut self, cx: &mut Context<Self>) {
        let (Some(open), Some(community_id)) = (&self.picker, self.community_id.clone()) else {
            return;
        };
        let custom = self.core.custom_emojis(community_id);
        open.picker
            .update(cx, |picker, cx| picker.set_custom(custom, cx));
    }

    pub(crate) fn picker_element(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let open = self.picker.as_ref()?;
        let close = cx.entity().downgrade();
        Some(
            deferred(
                anchored()
                    .position(open.anchor)
                    .snap_to_window_with_margin(px(8.))
                    .child(
                        div()
                            .id("emoji-picker-popover")
                            // The web popover's size; the picker fills what it's given.
                            .w(px(300.))
                            .h(px(400.))
                            .bg(cx.sem().role.surface)
                            .border_1()
                            .border_color(cx.sem().role.hairline)
                            .occlude()
                            .rounded(px(4.))
                            .shadow_lg()
                            .on_mouse_down_out(move |_, _, cx| {
                                close.update(cx, |pane, cx| pane.close_picker(cx)).ok();
                            })
                            .child(open.picker.clone()),
                    ),
            )
            .with_priority(2)
            .into_any_element(),
        )
    }

    // ---- Links and jumps. ----

    /// A link in a message: one to a message on this server opens it here, anything else goes to
    /// the system's browser.
    /// The failed row's Retry and Delete are buttons and take focus; the caret goes back to the
    /// composer of the list they were in, where the user was typing, as before.
    fn refocus_composer(&self, which: Which, window: &mut Window, cx: &mut Context<Self>) {
        let composer = match which {
            Which::Main => self.composer.clone(),
            _ => self.thread.as_ref().map(|thread| thread.composer.clone()),
        };
        if let Some(composer) = composer {
            composer.update(cx, |composer, cx| composer.focus(window, cx));
        }
    }

    pub(crate) fn open_link(&mut self, url: String, window: &mut Window, cx: &mut Context<Self>) {
        let ours = (self.server_url)()
            .and_then(|server| semaphore_core::links::parse_message_link(&server, &url));
        let Some(link) = ours else {
            // The list hands over `check_link`'s address; check again, so nothing else reaches the
            // OS: only http(s) with no user info, as parsed, never as written.
            match semaphore_core::links::check_link(&url) {
                Some(checked) => crate::open_url(&checked.href, cx),
                None => log::warn!("not opening {url:?} from a message: not a checked link"),
            }
            return;
        };
        let core = self.core.clone();
        let target = link.message_id.clone();
        let community_id = link.community_id.clone().or(self.community_id.clone());
        self.exec.run(
            window,
            cx,
            async move { core.open_message_link(url, None).await },
            move |this, result, window, cx| match result {
                Err(error) => {
                    this.take_back(&link.conversation, window, cx);
                    this.report("opening the link", &error, cx)
                }
                Ok(conversation) => this.landed(conversation, community_id, target, cx),
            },
        );
    }

    /// A pin or a search hit: opens its conversation at the message (at its parent, then the
    /// thread, for a thread reply), and tints it once it's on screen.
    pub(crate) fn jump(
        &mut self,
        conversation: Conversation,
        community_id: Option<String>,
        message_id: String,
        parent_message_id: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let core = self.core.clone();
        let at = parent_message_id
            .clone()
            .unwrap_or_else(|| message_id.clone());
        let opening = conversation.clone();
        self.exec.run(
            window,
            cx,
            async move { core.open_conversation_at(opening, at).await },
            move |this, result, window, cx| {
                if let Err(error) = result {
                    // No thread opened: the next one is not from this result.
                    this.from_result = None;
                    this.take_back(&conversation, window, cx);
                    this.report("opening the message", &error, cx);
                    return;
                }
                match parent_message_id {
                    Some(parent) => {
                        this.landed(conversation.clone(), community_id, Some(parent.clone()), cx);
                        this.open_thread_in(parent, conversation, window, cx);
                        let from_result = this.from_result.take();
                        if let Some(thread) = &mut this.thread {
                            thread.flash = Some(message_id);
                            if from_result.is_some() {
                                thread.from_result = from_result;
                            }
                        }
                        this.flash_if_loaded(cx);
                    }
                    None => {
                        this.from_result = None;
                        this.landed(conversation, community_id, Some(message_id), cx)
                    }
                }
            },
        );
    }

    /// Core has opened `conversation` at a message: show that conversation, and the message in it.
    fn landed(
        &mut self,
        conversation: Conversation,
        community_id: Option<String>,
        message_id: Option<String>,
        cx: &mut Context<Self>,
    ) {
        // Hidden, the jump has to bring the conversation on screen, even the one the pane holds.
        if self.conversation.as_ref() != Some(&conversation) || self.hidden.is_some() {
            match (&conversation, community_id) {
                (Conversation::Channel { id }, Some(community_id)) => {
                    cx.emit(PaneEvent::Navigate {
                        community_id,
                        channel_id: id.clone(),
                    })
                }
                (Conversation::DirectMessage { id }, _) => {
                    cx.emit(PaneEvent::OpenDm { dm_id: id.clone() })
                }
                _ => {
                    log::warn!("a jump to {conversation:?} with no community to show it in");
                    return;
                }
            }
        }
        if let Some(message_id) = message_id {
            self.flash = Some((conversation, message_id));
            self.flash_if_loaded(cx);
        }
    }

    /// Scrolls to and tints a message waiting for its rows, once they're here.
    pub(crate) fn flash_if_loaded(&mut self, cx: &mut Context<Self>) {
        // A left pane gets a new list when it's shown, and the message waits for that one.
        if let Some((conversation, message_id)) = self.flash.clone()
            && self.hidden != Some(super::Hidden::Left)
            && self.conversation.as_ref() == Some(&conversation)
            && self
                .rows
                .iter()
                .any(|row| row.id.as_deref() == Some(message_id.as_str()))
        {
            self.flash = None;
            self.scroll_to(Which::Main, &message_id, true, cx);
        }
        let waiting = self
            .thread
            .as_ref()
            .and_then(|thread| thread.flash.clone())
            .filter(|message_id| {
                self.rows_of(Which::Thread)
                    .iter()
                    .any(|row| row.id.as_deref() == Some(message_id.as_str()))
            });
        if let Some(message_id) = waiting {
            if let Some(thread) = &mut self.thread {
                thread.flash = None;
            }
            self.scroll_to(Which::Thread, &message_id, true, cx);
        }
    }

    /// Scrolls a list to a loaded message, and tints it for a moment if `flash`.
    pub(crate) fn scroll_to(
        &mut self,
        which: Which,
        message_id: &str,
        flash: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(seq) = self
            .rows_of(which)
            .iter()
            .find(|row| row.id.as_deref() == Some(message_id))
            .map(|row| row.seq)
        else {
            return;
        };
        let Some(list) = self.list_of(which) else {
            return;
        };
        list.update(cx, |list, cx| {
            // A row already on screen stays where it is, and the list keeps following new ones.
            let shown = list
                .painted_blocks()
                .iter()
                .any(|(painted, _)| *painted == seq);
            if !shown {
                list.scroll_to_seq(seq, 0.);
            }
            if flash {
                list.set_highlight(Some(seq), cx);
            }
            cx.notify();
        });
        if flash {
            let list = list.downgrade();
            self.flash_timer = Some(cx.spawn(async move |_, cx| {
                cx.background_executor().timer(FLASH_FOR).await;
                list.update(cx, |list, cx| list.set_highlight(None, cx))
                    .ok();
            }));
        }
    }
}

fn log_failure(what: &str, result: Result<(), CoreError>) {
    if let Err(error) = result {
        log::warn!("{what} failed: {error}");
    }
}
