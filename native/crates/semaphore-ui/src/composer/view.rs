//! The composer view, after `MessageInput.tsx`.
//!
//! Editing, undo, IME and the field's accessibility node belong to the kit's `Textarea`. This owns
//! what surrounds it: which conversation it edits, the keys the web gives special meaning, the
//! dropdown, attachments, the reply banner, and whether posting is possible at all.
//!
//! It draws with the kit's chat pieces: the kit `Composer` (the field, attach, the emoji slot, Send,
//! the reply banner, the file tray, the notice, the drop look and the inline editor's hint) and the
//! `SuggestionList` for mentions. The keys the web gives a meaning (the list's ↑ ↓ Enter Tab and
//! Escape, Escape to cancel, ↑ to edit the last message) reach this through the kit's `on_key`, in
//! `useComposerKeys`' order; Ctrl/Cmd+B and I are this view's own key-down.

use super::edit::{KeptEmoji, edit_mentions, picked_from_draft};
use super::model::AttachmentSource;
use super::model::{
    Availability, ComposerEvent, ComposerMode, Draft, DraftStore, MentionSource, PendingAttachment,
    ReplyTarget,
};
use super::rules::{
    MentionTrigger, collapse_whitespace, format_role_list, format_time_left, get_current_mention,
    insert_mention, marker_for_shortcut, resolve_mentions, wrap_selection,
};
use crate::kit::overlays::type_text;
use crate::kit::{
    Alert, AttachmentKind, AttachmentTile, BannerKind, Composer as KitComposer, ComposerBanner,
    ComposerCap, ComposerCounter, ComposerKey, ComposerMode as KitMode, ComposerNotice, Icon,
    IconButton, IconButtonVariant, IconSize, PastedFile, Politeness, Severity, Suggestion,
    SuggestionList, ToastRequest, Toasts, WidthRange, announce,
};
use crate::theme::SemTheme;
use gpui_kit::component::input::{InputEvent as FieldEvent, TextareaState};
use gpui_kit::prelude::*;
use gpui_kit::*;
use semaphore_core::model::{
    AttachmentTypeCaps, AttachmentView, Conversation, DraftLength, MentionCandidate, MentionKind,
    MessageDraft, attachment_limit, mime_for,
};
use semaphore_design::LoungeIcon;
use semaphore_design::lounge::{AVATAR_XL, SPACE_MD, SPACE_SM, TEXT_SMALL};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// `MAX_FILES_PER_MESSAGE` and `MAX_FILE_SIZE` in `constants/messages.ts`.
const MAX_FILES: usize = 10;
const MAX_FILE_BYTES: u64 = 10 * 1024 * 1024;
/// The web's total limit on suggestions.
const MAX_SUGGESTIONS: usize = 10;
/// The toast a failed send or a refused file shows (one at a time: a new one replaces it).
const ERROR_TOAST: &str = "composer-error";
/// The same words, drawn above the field of a thread reply or an inline edit, which can sit far
/// from the window's toast (a different id from the toast's: both can be on screen at once).
const ERROR_ALERT: &str = "composer-error-alert";
/// What the thread's composer says when files are dragged over it, or dropped on it.
const THREAD_NO_FILES: &str = "Files can't be attached to a thread reply";
const SEND_FAILED: &str = "Failed to send message. Please try again.";
const EDIT_FAILED: &str = "Failed to save the edit. Please try again.";
/// A 1:1 DM with someone this user blocked (Discord's wording, as the web's).
pub const BLOCKED_NOTICE: &str = "You can't send messages to a user you blocked.";
const UNBLOCK_FAILED: &str = "Couldn't unblock. Try again.";

/// Decodes a queued picture into its small preview (`messages::media::thumbnail`). A field so a
/// test can finish decodes in an order it picks.
pub(super) type PreviewLoader =
    Rc<dyn Fn(&AttachmentSource, u32, f32, &mut App) -> Task<Option<Arc<RenderImage>>>>;

/// A file's name, its preview's (width, frames, first pixel) and whether it may still get one.
#[cfg(test)]
pub(super) type PreviewState = (String, Option<(i32, usize, [u8; 4])>, bool);

pub struct ComposerConfig {
    pub conversation: Conversation,
    pub source: Rc<dyn MentionSource>,
    pub drafts: Entity<DraftStore>,
    pub placeholder: SharedString,
    /// The instance's `maxFileSizeBytes`, when known.
    pub max_file_bytes: Option<u64>,
    /// The instance's per-type caps under that limit, when it says them.
    pub attachment_type_caps: Option<AttachmentTypeCaps>,
    pub mode: ComposerMode,
}

struct OpenMenu {
    start: usize,
    end: usize,
    query: String,
    candidates: Vec<MentionCandidate>,
    selected: usize,
}

/// A message on its way, so a failure can put it back.
struct InFlight {
    conversation: Conversation,
    draft: Draft,
}

pub struct Composer {
    text: Entity<TextareaState>,
    /// What the field shows while empty, as last given to it.
    placeholder: SharedString,
    conversation: Conversation,
    source: Rc<dyn MentionSource>,
    drafts: Entity<DraftStore>,
    availability: Availability,
    /// Unblock was pressed and core hasn't answered: the notice's button is busy.
    /// The user id whose Unblock is on its way.
    unblocking: Option<String>,
    max_file_bytes: u64,
    pub(super) attachment_type_caps: Option<AttachmentTypeCaps>,

    attachments: Vec<PendingAttachment>,
    /// The one decode under way, by `PendingAttachment::key`. Dropping it cancels it.
    preview: Option<(u64, Task<()>)>,
    load_preview: PreviewLoader,
    reply: Option<ReplyTarget>,
    picked: Vec<MentionCandidate>,

    menu: Option<OpenMenu>,
    /// What the field held when Esc closed the dropdown. It stays closed until that changes.
    dismissed_at: Option<(SharedString, usize)>,
    /// What the field held when last looked at; caret moves don't come with a `Change`.
    seen: (SharedString, usize),
    /// Whether a preedit was up then. Committing one changes neither the text nor the caret.
    seen_composing: bool,

    in_flight: Option<InFlight>,
    error: Option<SharedString>,
    slowmode: Option<Duration>,
    slowmode_until: Option<Instant>,
    /// The main/thread box sharing the server's slow mode; weak so closing it drops no owner.
    sibling: Option<WeakEntity<Composer>>,
    emoji_open: bool,
    /// The server offers GIF search (`ServerInfo::gif_search`): the GIF button shows.
    gifs_enabled: bool,
    /// The app's GIF picker is up, opened from this composer.
    gifs_open: bool,
    /// Files are dragged over the conversation (`set_dropping`), or over this thread composer.
    dropping: bool,
    ticker: Option<Task<()>>,
    mode: ComposerMode,
    /// Edit mode: the message's attachments still kept, whether any was removed, its custom emoji,
    /// and the message it replies to.
    edit_attachments: Vec<AttachmentView>,
    edit_removed_attachment: bool,
    edit_emoji: Vec<KeptEmoji>,
    edit_reply_to: Option<String>,
    /// An edit's text and kept attachment ids as sent, until the server answers.
    edit_saving: Option<(String, Vec<String>)>,
    /// The spellcheck's pending check, ignored words and suggestions (`spell.rs`).
    pub(super) spell: super::spell::SpellState,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<ComposerEvent> for Composer {}

impl Composer {
    /// U-freeze (UG): show the GIF button (the server offers GIF search). Drawn by UG.
    pub fn set_gifs_enabled(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if !enabled {
            self.gifs_open = false;
        }
        if self.gifs_enabled == enabled {
            return;
        }
        self.gifs_enabled = enabled;
        cx.notify();
    }

    pub fn new(config: ComposerConfig, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let placeholder = config.placeholder;
        // The kit composer draws the placeholder, takes Enter and sets how far the field grows.
        let text = cx.new(|cx| TextareaState::new(window, cx).auto_grow(1, 1));
        let subscriptions = vec![
            cx.subscribe_in(&text, window, Self::on_field_event),
            cx.observe_in(&text, window, |this, _, window, cx| {
                this.field_changed(window, cx)
            }),
            // Spelling turned on or off, a language loaded, or the personal words changed.
            cx.observe_global_in::<crate::spell::Spelling>(window, |this, window, cx| {
                this.spelling_changed(window, cx)
            }),
        ];
        let mut this = Self {
            text,
            placeholder,
            conversation: config.conversation,
            source: config.source,
            drafts: config.drafts,
            availability: Availability::default(),
            unblocking: None,
            max_file_bytes: config.max_file_bytes.unwrap_or(MAX_FILE_BYTES),
            attachment_type_caps: config.attachment_type_caps,
            attachments: Vec::new(),
            preview: None,
            load_preview: Rc::new(|source, side, scale, cx| {
                crate::messages::thumbnail(source, side, scale, cx)
            }),
            reply: None,
            picked: Vec::new(),
            menu: None,
            dismissed_at: None,
            seen: (SharedString::default(), 0),
            seen_composing: false,
            in_flight: None,
            error: None,
            slowmode: None,
            slowmode_until: None,
            sibling: None,
            emoji_open: false,
            gifs_enabled: false,
            gifs_open: false,
            dropping: false,
            ticker: None,
            mode: config.mode,
            edit_attachments: Vec::new(),
            edit_removed_attachment: false,
            edit_emoji: Vec::new(),
            edit_reply_to: None,
            edit_saving: None,
            spell: Default::default(),
            _subscriptions: subscriptions,
        };
        this.load_draft(window, cx);
        this.focus(window, cx);
        this
    }

    // ---- What the owner calls. ----

    /// The text as it stands, preedit included.
    pub fn value(&self, cx: &App) -> SharedString {
        self.text.read(cx).value()
    }

    /// What the empty field shows.
    pub fn placeholder(&self) -> &SharedString {
        &self.placeholder
    }

    /// The field, for the spellcheck.
    pub(super) fn field(&self) -> &Entity<TextareaState> {
        &self.text
    }

    #[cfg(test)]
    pub(super) fn field_state(&self) -> Entity<TextareaState> {
        self.text.clone()
    }

    pub fn mode(&self) -> &ComposerMode {
        &self.mode
    }

    /// What this composer may do now: the owner's to read back.
    pub fn availability(&self) -> &Availability {
        &self.availability
    }

    /// Edit mode: the message as `Core::edit_draft` gives it, and its attachments. The caret goes
    /// to the end, as the web's `autoFocus` leaves it.
    pub fn set_edit_content(
        &mut self,
        draft: MessageDraft,
        attachments: Vec<AttachmentView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (picked, emoji) = picked_from_draft(&draft);
        self.picked = picked;
        self.edit_emoji = emoji;
        self.edit_reply_to = draft.reply_to_message_id.clone();
        self.edit_attachments = attachments;
        self.edit_removed_attachment = false;
        let end = draft.text.len();
        self.text.update(cx, |field, cx| {
            field.set_value(draft.text, window, cx);
            field.set_selected_range(end..end, cx);
        });
        self.field_changed(window, cx);
        self.focus(window, cx);
        cx.notify();
    }

    fn is_editing(&self) -> bool {
        matches!(self.mode, ComposerMode::Edit { .. })
    }

    fn may_save_edit(&self, cx: &App) -> bool {
        (!self.value(cx).trim().is_empty() || !self.edit_attachments.is_empty())
            && !self.draft_length(cx).over
    }

    /// The text as it would go, counted as the server counts it against its limit
    /// (`semaphore_core::text::draft_length`): what the counter shows and what holds Send back.
    pub fn draft_length(&self, cx: &App) -> DraftLength {
        let text = self.value(cx).trim().to_owned();
        let source = self.source.clone();
        let find = |token: &str| {
            source
                .candidates(&token[1..])
                .into_iter()
                .find(|candidate| candidate.insert_text == token)
        };
        let mentions = if self.is_editing() {
            edit_mentions(&text, &self.picked, &self.edit_emoji, find)
        } else {
            resolve_mentions(&text, &self.picked, find)
        };
        let draft = MessageDraft {
            text,
            mentions,
            ..MessageDraft::default()
        };
        semaphore_core::text::draft_length(&draft, self.source.max_message_length())
    }

    fn save_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ComposerMode::Edit { message_id } = self.mode.clone() else {
            return;
        };
        // A second Enter while the first save is out would send the edit twice.
        if self.edit_saving.is_some() || !self.may_save_edit(cx) || self.is_composing(window, cx) {
            return;
        }
        let text = self.value(cx).trim().to_owned();
        let kept: Vec<String> = self
            .edit_attachments
            .iter()
            .map(|attachment| attachment.file_id.clone())
            .collect();
        self.edit_saving = Some((text.clone(), kept));
        self.error = None;
        cx.notify();
        let source = self.source.clone();
        let mentions = edit_mentions(&text, &self.picked, &self.edit_emoji, |token| {
            source
                .candidates(&token[1..])
                .into_iter()
                .find(|candidate| candidate.insert_text == token)
        });
        let keep_attachment_ids = self.edit_removed_attachment.then(|| {
            self.edit_attachments
                .iter()
                .map(|attachment| attachment.file_id.clone())
                .collect()
        });
        cx.emit(ComposerEvent::SaveEdit {
            message_id,
            draft: MessageDraft {
                text,
                mentions,
                reply_to_message_id: self.edit_reply_to.clone(),
                files: Vec::new(),
            },
            keep_attachment_ids,
        });
    }

    /// Answers a `SaveEdit`. Returns whether the editor should close: on success unless the text
    /// or kept files changed after Save; on failure never, so the text, mentions and removed files
    /// stay and the reason shows above the field (Save again retries).
    pub fn edit_settled(
        &mut self,
        result: Result<(), String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some((sent, sent_attachments)) = self.edit_saving.take() else {
            return false;
        };
        let close = match result {
            Ok(()) => {
                self.value(cx).trim() == sent
                    && self
                        .edit_attachments
                        .iter()
                        .map(|attachment| attachment.file_id.as_str())
                        .eq(sent_attachments.iter().map(String::as_str))
            }
            Err(message) => {
                let error = if message.is_empty() {
                    EDIT_FAILED.to_owned()
                } else {
                    message
                };
                self.show_error(error, window, cx);
                false
            }
        };
        cx.notify();
        close
    }

    fn cancel_edit(&mut self, cx: &mut Context<Self>) {
        if let ComposerMode::Edit { message_id } = self.mode.clone() {
            cx.emit(ComposerEvent::CancelEdit { message_id });
        }
    }

    fn remove_edit_attachment(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if index < self.edit_attachments.len() {
            self.edit_attachments.remove(index);
            self.edit_removed_attachment = true;
            self.focus(window, cx);
            cx.notify();
        }
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.text.update(cx, |text, cx| text.focus(window, cx));
    }

    /// Whether this composer's field holds the caret in `window`.
    pub fn has_focus(&self, window: &Window, cx: &App) -> bool {
        self.text.read(cx).focus_handle(cx).is_focused(window)
    }

    /// Moves to another conversation, keeping this one's draft.
    pub fn set_conversation(
        &mut self,
        conversation: Conversation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if conversation == self.conversation {
            return;
        }
        self.save_draft(cx);
        self.conversation = conversation;
        self.sibling = None;
        self.error = None;
        self.unblocking = None;
        self.load_draft(window, cx);
        self.focus(window, cx);
        cx.notify();
    }

    /// Files are dragged over the conversation (ChatPane's `on_files_over`): drawn as where they
    /// go, or as why they can't.
    pub fn set_dropping(&mut self, dropping: bool, cx: &mut Context<Self>) {
        if self.dropping != dropping {
            self.dropping = dropping;
            cx.notify();
        }
    }

    /// What the empty field shows ("Message #general"). The owner sets it with each conversation.
    pub fn set_placeholder(
        &mut self,
        placeholder: impl Into<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let placeholder = placeholder.into();
        if self.placeholder == placeholder {
            return;
        }
        self.placeholder = placeholder;
        let _ = window;
        cx.notify();
    }

    pub fn set_availability(
        &mut self,
        availability: Availability,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let was_open = self.can_compose();
        let same_user = matches!((&availability, &self.unblocking),
            (Availability::Blocked { user_id }, Some(pending)) if user_id == pending);
        if !same_user {
            self.unblocking = None;
        }
        // A block landing ends a reply: the notice takes its place, and it shouldn't come back
        // after an unblock.
        if matches!(availability, Availability::Blocked { .. }) && self.reply.take().is_some() {
            self.save_draft(cx);
        }
        self.availability = availability;
        if self.can_compose() && !was_open && !self.sibling_has_focus(window, cx) {
            self.focus(window, cx);
        }
        self.refresh_menu(window, cx);
        self.start_ticker(window, cx);
        cx.notify();
    }

    /// Core answered the Unblock: on success the owner's next availability opens the field; a
    /// failure says so and lets Unblock be pressed again.
    pub fn unblock_settled(
        &mut self,
        user_id: &str,
        result: Result<(), String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.unblocking.as_deref() != Some(user_id) {
            return;
        }
        if result.is_err() {
            self.unblocking = None;
            self.show_error(UNBLOCK_FAILED.to_owned(), window, cx);
        }
        cx.notify();
    }

    /// Whether Unblock is on its way.
    pub fn is_unblocking(&self) -> bool {
        self.unblocking.is_some()
    }

    pub(super) fn unblock(&mut self, cx: &mut Context<Self>) {
        let Availability::Blocked { user_id } = &self.availability else {
            return;
        };
        if self.unblocking.is_some() {
            return;
        }
        let user_id = user_id.clone();
        self.unblocking = Some(user_id.clone());
        cx.emit(ComposerEvent::Unblock { user_id });
        cx.notify();
    }

    /// The channel's `slowmodeSeconds`: the gap the server enforces after each message.
    pub fn set_slowmode(&mut self, seconds: Option<u32>, cx: &mut Context<Self>) {
        self.slowmode = seconds
            .filter(|seconds| *seconds > 0)
            .map(|seconds| Duration::from_secs(seconds.into()));
        if self.slowmode.is_none() {
            self.slowmode_until = None;
        }
        cx.notify();
    }

    /// Starts the wait now, for when the server says more time is left than this client knows,
    /// and in the sibling when a thread is open.
    pub fn start_slowmode_wait(
        &mut self,
        left: Duration,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.start_slowmode_wait_here(left, window, cx);
        if let Some(sibling) = self.sibling.as_ref().and_then(WeakEntity::upgrade) {
            sibling.update(cx, |sibling, cx| {
                sibling.start_slowmode_wait_here(left, window, cx)
            });
        }
    }

    fn start_slowmode_wait_here(
        &mut self,
        left: Duration,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.slowmode_until = Some(cx.background_executor().now() + left);
        self.start_ticker(window, cx);
        cx.notify();
    }

    /// How long the slow-mode wait has left, if it is running.
    pub fn slowmode_left(&self, cx: &App) -> Option<Duration> {
        let until = self.slowmode_until?;
        let now = cx.background_executor().now();
        (until > now).then(|| until - now)
    }

    /// Links the main and thread boxes, carrying a running wait across to the other.
    pub fn set_sibling(
        &mut self,
        sibling: Option<WeakEntity<Composer>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sibling = sibling;
        let Some(other) = self.sibling.as_ref().and_then(WeakEntity::upgrade) else {
            return;
        };
        if let Some(left) = self.slowmode_left(cx) {
            if other.read(cx).slowmode_left(cx).is_none() {
                other.update(cx, |other, cx| {
                    other.start_slowmode_wait_here(left, window, cx)
                });
            }
        } else if let Some(left) = other.read(cx).slowmode_left(cx) {
            self.start_slowmode_wait_here(left, window, cx);
        }
    }

    fn sibling_has_focus(&self, window: &Window, cx: &App) -> bool {
        self.sibling
            .as_ref()
            .and_then(WeakEntity::upgrade)
            .is_some_and(|sibling| sibling.read(cx).has_focus(window, cx))
    }

    /// The message being replied to, if any.
    pub fn reply(&self) -> Option<&ReplyTarget> {
        self.reply.as_ref()
    }

    pub fn set_reply(
        &mut self,
        reply: Option<ReplyTarget>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.reply = reply.map(|reply| ReplyTarget {
            snippet: collapse_whitespace(&reply.snippet),
            ..reply
        });
        self.save_draft(cx);
        self.focus(window, cx);
        cx.notify();
    }

    /// Adds files, from the file dialog, a drop or a paste. All or none, as `useFileAttachments`.
    pub fn add_attachments(
        &mut self,
        files: Vec<PendingAttachment>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Nothing can be typed here (the notice says why), so a drop adds nothing and says
        // nothing: it is not about attaching.
        if files.is_empty() || !self.can_compose() {
            return;
        }
        match self.attachment_problem(&files) {
            Some(problem) => self.show_error(problem, window, cx),
            None => {
                self.error = None;
                self.attachments.extend(files);
                self.start_previews(window, cx);
                self.save_draft(cx);
            }
        }
        self.focus(window, cx);
        cx.notify();
    }

    /// Files pasted into the field: pictures and copied files, as a drop or the file dialog.
    fn add_pasted(&mut self, files: Vec<PastedFile>, window: &mut Window, cx: &mut Context<Self>) {
        let files = files
            .into_iter()
            .map(|file| match file {
                PastedFile::Image(image) => PendingAttachment::from_clipboard_image(image),
                PastedFile::Path(path) => PendingAttachment::from_path(&path),
            })
            .collect();
        self.add_attachments(files, window, cx);
    }

    /// The error as a danger toast (`ChatComposer`'s `onError`); kept until the text changes.
    fn show_error(&mut self, error: String, window: &mut Window, cx: &mut Context<Self>) {
        self.error = Some(error.clone().into());
        // The window's toast floats at the foot of the conversation. A thread's composer is a
        // narrow panel and an inline edit sits inside the list, so those draw their error above
        // the field instead (`render`): one notice, where the message would go.
        if self.mode == ComposerMode::Send
            && let Some(toasts) = Toasts::of(window, cx)
        {
            toasts.show(ToastRequest::new(error).id(ERROR_TOAST).danger(), cx);
        }
        cx.notify();
    }

    /// The last error shown, until the text changes or a send goes.
    pub fn error(&self) -> Option<&SharedString> {
        self.error.as_ref()
    }

    /// Inserts where the caret was when the picker opened: the field keeps its selection while blurred.
    pub fn insert_at_caret(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.text
            .update(cx, |field, cx| field.replace(text.to_owned(), window, cx));
        self.focus(window, cx);
        cx.emit(ComposerEvent::Typing);
    }

    /// Tells the composer whether the picker is showing, for the button's expanded state.
    pub fn set_emoji_picker_open(&mut self, open: bool, cx: &mut Context<Self>) {
        self.emoji_open = open;
        cx.notify();
    }

    /// Answers a `Send`. On failure the message comes back to its conversation, unless the user has
    /// already started another there, and the error shows.
    pub fn send_settled(
        &mut self,
        result: Result<(), String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(sent) = self.in_flight.take() else {
            return;
        };
        match result {
            Ok(()) => {
                if let Some(gap) = self.slowmode {
                    self.start_slowmode_wait(gap, window, cx);
                }
            }
            Err(message) => {
                let error = if message.is_empty() {
                    SEND_FAILED.to_owned()
                } else {
                    message
                };
                self.show_error(error, window, cx);
                if sent.conversation == self.conversation {
                    let empty = self.value(cx).is_empty()
                        && self.attachments.is_empty()
                        && self.reply.is_none();
                    if empty {
                        self.apply_draft(sent.draft, window, cx);
                    }
                } else {
                    self.drafts.update(cx, |drafts, _| {
                        if drafts.get(&sent.conversation).is_none() {
                            drafts.put(sent.conversation, sent.draft);
                        }
                    });
                }
            }
        }
        cx.notify();
    }

    // ---- Drafts. ----

    fn current_draft(&self, cx: &App) -> Draft {
        let text = self.text.read(cx);
        Draft {
            text: text.value().to_string(),
            selection: text.selected_range(),
            attachments: self.attachments.clone(),
            reply: self.reply.clone(),
            picked: self.picked.clone(),
        }
    }

    fn save_draft(&self, cx: &mut Context<Self>) {
        // An edit isn't the conversation's draft.
        if self.is_editing() {
            return;
        }
        let draft = self.current_draft(cx);
        let conversation = self.conversation.clone();
        self.drafts
            .update(cx, |drafts, _| drafts.put(conversation, draft));
    }

    fn load_draft(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_editing() {
            return;
        }
        let draft = self
            .drafts
            .read(cx)
            .get(&self.conversation)
            .cloned()
            .unwrap_or_default();
        self.apply_draft(draft, window, cx);
    }

    fn apply_draft(&mut self, draft: Draft, window: &mut Window, cx: &mut Context<Self>) {
        self.attachments = draft.attachments;
        // A decode for a file that left (another conversation, or sent) is cancelled; a draft
        // coming back decodes again what has no preview.
        let attachments = &self.attachments;
        if self
            .preview
            .as_ref()
            .is_some_and(|(key, _)| !attachments.iter().any(|file| file.key == *key))
        {
            self.preview = None;
        }
        self.start_previews(window, cx);
        self.reply = draft.reply;
        self.picked = draft.picked;
        self.dismissed_at = None;
        self.reset_spelling();
        let selection = draft.selection;
        self.text.update(cx, |field, cx| {
            field.set_value(draft.text, window, cx);
            field.set_selected_range(selection, cx);
        });
        self.field_changed(window, cx);
    }

    // ---- The field. ----

    fn is_composing(&self, window: &mut Window, cx: &mut App) -> bool {
        self.text
            .update(cx, |field, cx| field.marked_text_range(window, cx))
            .is_some()
    }

    fn on_field_event(
        &mut self,
        _: &Entity<TextareaState>,
        event: &FieldEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            FieldEvent::Change => {
                self.error = None;
                self.field_changed(window, cx);
                // Clearing the field is a change too: the owner tells its readers nobody is
                // typing here any more.
                cx.emit(ComposerEvent::Typing);
            }
            // The kit composer takes Enter before the field sees it.
            FieldEvent::PressEnter { .. } => {}
            FieldEvent::Focus | FieldEvent::Blur => cx.notify(),
        }
    }

    /// The field notifies on anything, a caret blink included, so this looks before it works.
    fn field_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let field = self.text.read(cx);
        let now = (field.value(), field.cursor());
        let composing = self.is_composing(window, cx);
        if now != self.seen || composing != self.seen_composing {
            self.seen = now;
            self.seen_composing = composing;
            self.dismissed_at = None;
            self.refresh_menu(window, cx);
            self.save_draft(cx);
            self.schedule_spellcheck(window, cx);
            cx.notify();
        }
    }

    fn refresh_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (value, cursor) = self.seen.clone();
        let current = if !self.can_compose()
            || self.is_composing(window, cx)
            || self
                .dismissed_at
                .as_ref()
                .is_some_and(|at| *at == self.seen)
        {
            None
        } else {
            get_current_mention(&value, cursor)
        };
        let next = current.and_then(|current| {
            let candidates: Vec<_> = self
                .source
                .candidates(&current.query)
                .into_iter()
                .filter(|candidate| {
                    candidate.insert_text.starts_with(match current.trigger {
                        MentionTrigger::At => '@',
                        MentionTrigger::Hash => '#',
                    })
                })
                .take(MAX_SUGGESTIONS)
                .collect();
            (!candidates.is_empty()).then_some(OpenMenu {
                start: current.start,
                end: current.end,
                selected: 0,
                query: current.query,
                candidates,
            })
        });
        // The web keeps the highlight while the same list stays open.
        self.menu = match (self.menu.take(), next) {
            (Some(old), Some(mut new)) if old.start == new.start && old.query == new.query => {
                new.selected = old.selected.min(new.candidates.len() - 1);
                Some(new)
            }
            (_, next) => next,
        };
        cx.notify();
    }

    fn move_selection(&mut self, down: bool, cx: &mut Context<Self>) {
        if let Some(menu) = &mut self.menu {
            let len = menu.candidates.len();
            menu.selected = if down {
                (menu.selected + 1) % len
            } else {
                (menu.selected + len - 1) % len
            };
            cx.notify();
        }
    }

    fn pick(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = self.menu.take() else {
            return;
        };
        let Some(candidate) = open.candidates.get(index).cloned() else {
            return;
        };
        let (value, _) = self.seen.clone();
        let (new_text, caret) = insert_mention(&value, open.end, &candidate.insert_text);
        self.picked.push(candidate);
        self.replace_keeping_undo(new_text, caret..caret, window, cx);
    }

    /// Replaces the text so that Ctrl+Z still works, unlike `set_value`.
    fn replace_keeping_undo(
        &mut self,
        text: String,
        selection: std::ops::Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.text.update(cx, |field, cx| {
            field.replace_all(text, window, cx);
            field.set_selected_range(selection, cx);
        });
        self.focus(window, cx);
        self.field_changed(window, cx);
    }

    /// Replaces only `range` (bytes) with `text`, as one undoable edit, and puts the caret after
    /// it. The rest of the text, and its underlines, stay where they are (they shift with it).
    pub(super) fn replace_range_keeping_undo(
        &mut self,
        range: std::ops::Range<usize>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = text.to_owned();
        self.text.update(cx, |field, cx| {
            field.set_selected_range(range, cx);
            field.replace(text, window, cx);
        });
        self.focus(window, cx);
        self.field_changed(window, cx);
    }

    // ---- Keys. ----

    /// The kit composer's keys, in `useComposerKeys`' order: the open list, then Escape, then ↑.
    /// Never called while an input method composes. True claims the key.
    fn on_composer_key(
        &mut self,
        key: ComposerKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let selected = self.menu.as_ref().map(|open| open.selected);
        match (key, selected) {
            (ComposerKey::Up, Some(_)) => self.move_selection(false, cx),
            (ComposerKey::Down, Some(_)) => self.move_selection(true, cx),
            (ComposerKey::Enter { shift: false } | ComposerKey::Tab, Some(selected)) => {
                self.pick(selected, window, cx)
            }
            (ComposerKey::Escape, Some(_)) => self.dismiss_menu(cx),
            (ComposerKey::Escape, None) if self.is_editing() => self.cancel_edit(cx),
            (ComposerKey::Escape, None) if self.reply.is_some() => self.cancel_reply(window, cx),
            (ComposerKey::Up, None)
                if self.mode == ComposerMode::Send
                    && self.value(cx).is_empty()
                    && self.attachments.is_empty() =>
            {
                cx.emit(ComposerEvent::EditLastMessage)
            }
            _ => return false,
        }
        true
    }

    /// Closes the dropdown until the text or the caret changes.
    fn dismiss_menu(&mut self, cx: &mut Context<Self>) {
        if self.menu.take().is_some() {
            self.dismissed_at = Some(self.seen.clone());
        }
        cx.notify();
    }

    fn cancel_reply(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.reply = None;
        self.save_draft(cx);
        self.focus(window, cx);
        cx.notify();
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let keys = &event.keystroke;
        let modifiers = keys.modifiers;
        if !modifiers.secondary(cx) || modifiers.alt || modifiers.shift {
            return;
        }
        // An input method owns every key while it composes.
        if self.is_composing(window, cx) {
            return;
        }
        let Some(marker) = marker_for_shortcut(&keys.key) else {
            return;
        };
        cx.stop_propagation();
        let field = self.text.read(cx);
        let wrapped = wrap_selection(&field.value(), field.selected_range(), marker);
        self.replace_keeping_undo(wrapped.text, wrapped.selection, window, cx);
    }

    // ---- Sending. ----

    /// Whether there is a message box to type in (not a read-only or timed-out notice).
    pub fn can_compose(&self) -> bool {
        matches!(self.availability, Availability::Open { .. })
    }

    fn can_attach(&self) -> bool {
        self.mode == ComposerMode::Send
            && matches!(
                self.availability,
                Availability::Open {
                    can_attach: true,
                    ..
                }
            )
    }

    fn has_content(&self, cx: &App) -> bool {
        !self.value(cx).trim().is_empty() || !self.attachments.is_empty()
    }

    fn may_send(&self, cx: &App) -> bool {
        self.can_compose()
            && self.in_flight.is_none()
            && self.slowmode_left(cx).is_none()
            && self.has_content(cx)
            && !self.draft_length(cx).over
    }

    fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_editing() {
            return self.save_edit(window, cx);
        }
        // An input method that lets Enter through is confirming a candidate, not sending.
        if !self.may_send(cx) || self.is_composing(window, cx) {
            return;
        }
        let snapshot = self.current_draft(cx);
        let text = snapshot.text.trim().to_owned();
        let source = self.source.clone();
        let mentions = resolve_mentions(&text, &snapshot.picked, |token| {
            source
                .candidates(&token[1..])
                .into_iter()
                .find(|candidate| candidate.insert_text == token)
        });
        let draft = MessageDraft {
            text,
            mentions,
            reply_to_message_id: snapshot
                .reply
                .as_ref()
                .map(|reply| reply.message_id.clone()),
            files: Vec::new(),
        };
        let attachments = snapshot.attachments.clone();
        // The upload has the files now; their small copies leave the atlas.
        for file in &attachments {
            self.release_preview(file.preview.as_ref(), window, cx);
        }
        let conversation = self.conversation.clone();
        self.in_flight = Some(InFlight {
            conversation: conversation.clone(),
            draft: snapshot,
        });
        self.apply_draft(Draft::default(), window, cx);
        self.error = None;
        self.focus(window, cx);
        cx.emit(ComposerEvent::Send {
            conversation,
            draft,
            attachments,
        });
        cx.notify();
    }

    fn attachment_problem(&self, files: &[PendingAttachment]) -> Option<String> {
        if !self.can_attach() {
            return Some(self.attach_disabled_hint());
        }
        // The instance's limit and the file's own type cap, whichever is smaller, as the server
        // checks them.
        if let Some((big, limit)) = files.iter().find_map(|file| {
            let limit = attachment_limit(
                Some(self.max_file_bytes),
                self.attachment_type_caps.as_ref(),
                &mime_for(&file.name),
            )
            .unwrap_or(self.max_file_bytes);
            file.size_bytes
                .is_some_and(|size| size > limit)
                .then_some((file, limit))
        }) {
            return Some(format!(
                "File \"{}\" exceeds the {} size limit",
                big.name,
                crate::format::file_size(limit)
            ));
        }
        (self.attachments.len() + files.len() > MAX_FILES)
            .then(|| format!("Maximum {MAX_FILES} files per message"))
    }

    fn attach_disabled_hint(&self) -> String {
        if self.mode == ComposerMode::Thread {
            return THREAD_NO_FILES.to_owned();
        }
        match &self.availability {
            Availability::Open {
                channel_name: Some(name),
                ..
            } => format!("Attaching files is turned off in #{name}"),
            _ => "Attaching files is turned off in this channel".to_owned(),
        }
    }

    // ---- The clock. ----

    /// One tick a second while a countdown shows, and none otherwise.
    fn start_ticker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.ticker.is_some() {
            return;
        }
        self.ticker = Some(cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let keep_going = this.update_in(cx, |this, window, cx| this.tick(window, cx));
                if !matches!(keep_going, Ok(true)) {
                    break;
                }
            }
        }));
    }

    fn tick(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let now = cx.background_executor().now();
        if self.slowmode_until.is_some_and(|until| until <= now) {
            self.slowmode_until = None;
        }
        let mut counting = self.slowmode_until.is_some();
        if let Availability::TimedOut {
            until: Some(until), ..
        } = self.availability
        {
            if until <= now {
                self.set_availability(Availability::default(), window, cx);
                cx.emit(ComposerEvent::TimeoutEnded);
            } else {
                counting = true;
            }
        }
        if !counting {
            self.ticker = None;
        }
        cx.notify();
        counting
    }

    // ---- Drawing. ----

    /// Why the reader cannot write, as `ComposerUnavailableNotice` words it, with the web
    /// Lounge's icon for each kind.
    fn notice_copy(&self, cx: &App) -> (LoungeIcon, String, Option<String>) {
        let in_channel = |name: &Option<String>| match name {
            Some(name) => format!("#{name}"),
            None => "This channel".to_owned(),
        };
        match &self.availability {
            Availability::ReadOnly {
                channel_name,
                posting_roles,
            } => {
                let copy = if posting_roles.is_empty() {
                    format!("{} is read-only.", in_channel(channel_name))
                } else {
                    format!(
                        "{} is read-only. Only {} can post.",
                        in_channel(channel_name),
                        format_role_list(posting_roles)
                    )
                };
                (LoungeIcon::Megaphone, copy, None)
            }
            Availability::NoPermission { channel_name } => (
                LoungeIcon::Lock,
                match channel_name {
                    Some(name) => format!("You can't send messages in #{name}"),
                    None => "You can't send messages in this channel".to_owned(),
                },
                None,
            ),
            Availability::TimedOut { until, reason } => {
                let now = cx.background_executor().now();
                let copy = match until {
                    Some(until) => format!(
                        "Timed out, {} left",
                        format_time_left(until.saturating_duration_since(now))
                    ),
                    None => "You're timed out in this community".to_owned(),
                };
                (LoungeIcon::Shield, copy, reason.clone())
            }
            Availability::Banned { reason } => (
                LoungeIcon::Lock,
                "You're banned from this community".to_owned(),
                reason.clone(),
            ),
            Availability::Blocked { .. } => (LoungeIcon::Lock, BLOCKED_NOTICE.to_owned(), None),
            Availability::Open { .. } => (LoungeIcon::Lock, String::new(), None),
        }
    }

    fn notice(&self, cx: &mut Context<Self>) -> ComposerNotice {
        let (icon, copy, reason) = self.notice_copy(cx);
        let text = match reason {
            Some(reason) => format!("{copy}. Reason: {reason}"),
            None => copy,
        };
        let notice = ComposerNotice::new(text).icon(icon);
        if !matches!(self.availability, Availability::Blocked { .. }) {
            return notice;
        }
        let this = cx.entity().downgrade();
        notice
            .action("Unblock", move |_, cx| {
                this.update(cx, |this, cx| this.unblock(cx)).ok();
            })
            .busy(self.unblocking.is_some())
    }

    fn open_emoji(&mut self, cx: &mut Context<Self>) {
        self.emoji_open = true;
        cx.emit(ComposerEvent::OpenEmojiPicker);
        cx.notify();
    }

    /// The app says when its GIF picker for this composer opens and closes.
    pub fn set_gifs_open(&mut self, open: bool, cx: &mut Context<Self>) {
        if self.gifs_open != open {
            self.gifs_open = open;
            cx.notify();
        }
    }

    fn open_gifs(&mut self, cx: &mut Context<Self>) {
        cx.emit(ComposerEvent::OpenGifs);
        cx.notify();
    }

    #[cfg(test)]
    pub(super) fn set_preview_loader(&mut self, load: PreviewLoader) {
        self.load_preview = load;
    }

    /// Each file's name, its preview's (width, frames, first pixel) if it has one, and whether it
    /// may still get one.
    #[cfg(test)]
    pub(super) fn preview_state(&self) -> Vec<PreviewState> {
        self.attachments
            .iter()
            .map(|file| {
                let info = match &file.preview {
                    Some(ImageSource::Render(image)) => {
                        let pixel = image
                            .as_bytes(0)
                            .map_or([0; 4], |bytes| [bytes[0], bytes[1], bytes[2], bytes[3]]);
                        Some((image.size(0).width.0, image.frame_count(), pixel))
                    }
                    _ => None,
                };
                (file.name.to_string(), info, file.is_picture)
            })
            .collect()
    }

    #[cfg(test)]
    pub(super) fn decodes_pending(&self) -> usize {
        usize::from(self.preview.is_some())
    }

    #[cfg(test)]
    pub(super) fn preview_image(&self, index: usize) -> Option<Arc<RenderImage>> {
        match self.attachments.get(index)?.preview.as_ref()? {
            ImageSource::Render(image) => Some(image.clone()),
            _ => None,
        }
    }

    /// Starts the next picture's decode if none is running: one at a time per composer.
    fn start_previews(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.preview.is_some() {
            return;
        }
        let scale = window.scale_factor();
        let next = self
            .attachments
            .iter()
            .find(|file| file.is_picture && file.preview.is_none())
            .map(|file| (file.key, file.source.clone()));
        let Some((key, source)) = next else {
            return;
        };
        let decode = (self.load_preview)(&source, AVATAR_XL as u32, scale, cx);
        let job = cx.spawn_in(window, async move |this, cx| {
            let image = decode.await;
            this.update_in(cx, |this, window, cx| {
                this.preview_ready(key, image, window, cx)
            })
            .ok();
        });
        self.preview = Some((key, job));
    }

    /// A decode finished. It goes to the file it was started for, found by key: earlier files may
    /// have been removed meanwhile. No picture means it can't be decoded: the paperclip stays.
    fn preview_ready(
        &mut self,
        key: u64,
        image: Option<Arc<RenderImage>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .preview
            .as_ref()
            .is_some_and(|(running, _)| *running == key)
        {
            self.preview = None;
        }
        let Some(file) = self.attachments.iter_mut().find(|file| file.key == key) else {
            if let Some(image) = image {
                self.release_preview(Some(&ImageSource::Render(image)), window, cx);
            }
            self.start_previews(window, cx);
            return;
        };
        match image {
            Some(image) => file.preview = Some(ImageSource::Render(image)),
            None => file.is_picture = false,
        }
        self.save_draft(cx);
        self.start_previews(window, cx);
        cx.notify();
    }

    /// Takes a preview's atlas tile back, for a file that was removed or sent.
    fn release_preview(
        &mut self,
        preview: Option<&ImageSource>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(ImageSource::Render(image)) = preview {
            cx.drop_image(image.clone(), Some(window));
        }
    }

    fn open_files(&mut self, cx: &mut Context<Self>) {
        cx.emit(ComposerEvent::OpenFilePicker);
        cx.notify();
    }

    fn remove_attachment(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if index < self.attachments.len() {
            let file = self.attachments.remove(index);
            if self
                .preview
                .as_ref()
                .is_some_and(|(key, _)| *key == file.key)
            {
                self.preview = None;
            }
            self.release_preview(file.preview.as_ref(), window, cx);
            self.save_draft(cx);
            self.start_previews(window, cx);
            // The button that had focus is gone.
            self.focus(window, cx);
            cx.notify();
        }
    }

    /// The field's name: what it is for ("Message #general"), as the kit's label and placeholder.
    fn label(&self) -> SharedString {
        if self.placeholder.is_empty() {
            if self.is_editing() {
                "Edit message".into()
            } else {
                "Message".into()
            }
        } else {
            self.placeholder.clone()
        }
    }

    /// The open mention list, as the kit's SuggestionList.
    fn suggestions(&self, cx: &mut Context<Self>) -> Option<SuggestionList> {
        let open = self.menu.as_ref()?;
        let options = open
            .candidates
            .iter()
            .map(|candidate| {
                let key = format!("{:?}:{}", candidate.kind, candidate.id);
                // A person reads as their name over their handle; anything else as what is
                // inserted over what it does ("@here", "Notify online members").
                if candidate.kind == MentionKind::User {
                    return Suggestion::new(key, candidate.label.clone())
                        .detail(candidate.insert_text.clone())
                        .avatar(None, semaphore_design::person_colour(Some(&candidate.id)))
                        .avatar_file(candidate.avatar_file_id.as_deref());
                }
                // Core's label for @here and @channel is the word again: say who hears it.
                let detail = match (candidate.kind, candidate.id.as_str()) {
                    (MentionKind::Special, "here") => "Notify online members in this channel",
                    (MentionKind::Special, "channel") => "Notify all members in this channel",
                    _ => candidate.label.as_str(),
                };
                let suggestion =
                    Suggestion::new(key, candidate.insert_text.clone()).detail(detail.to_owned());
                match candidate.kind {
                    MentionKind::User => suggestion,
                    MentionKind::Alias => suggestion.icon(LoungeIcon::Users),
                    MentionKind::Special => suggestion.icon(LoungeIcon::Megaphone),
                    MentionKind::Channel => suggestion.icon(LoungeIcon::Hash),
                    MentionKind::Community | MentionKind::Emoji => suggestion,
                }
            })
            .collect();
        let this = cx.entity().downgrade();
        Some(
            SuggestionList::new(
                "mention-list",
                "Mention suggestions",
                options,
                Some(open.selected),
            )
            .on_pick(move |index, window, cx| {
                this.update(cx, |this, cx| this.pick(index, window, cx))
                    .ok();
            }),
        )
    }

    /// The queued files (send) or the message's kept files (edit), each with Remove.
    fn tray(&self, cx: &mut Context<Self>) -> Vec<AttachmentTile> {
        let this = cx.entity().downgrade();
        if self.is_editing() {
            return self
                .edit_attachments
                .iter()
                .enumerate()
                .map(|(index, file)| {
                    let this = this.clone();
                    AttachmentTile::new(
                        ElementId::NamedInteger("composer-kept".into(), index as u64),
                        AttachmentKind::File,
                        file.filename.clone(),
                    )
                    .detail(crate::format::file_size(file.size_bytes))
                    .on_remove(move |window, cx| {
                        this.update(cx, |this, cx| {
                            this.remove_edit_attachment(index, window, cx)
                        })
                        .ok();
                    })
                })
                .collect();
        }
        if self.mode != ComposerMode::Send {
            return Vec::new();
        }
        self.attachments
            .iter()
            .enumerate()
            .map(|(index, file)| {
                let this = this.clone();
                let tile = AttachmentTile::new(
                    ElementId::NamedInteger("composer-file".into(), index as u64),
                    AttachmentKind::File,
                    file.name.clone(),
                );
                let tile = match &file.preview {
                    Some(preview) => tile.src(preview.clone()),
                    None => tile,
                };
                let tile = match file.size_bytes {
                    Some(bytes) => tile.detail(crate::format::file_size(bytes)),
                    None => tile,
                };
                tile.on_remove(move |window, cx| {
                    this.update(cx, |this, cx| this.remove_attachment(index, window, cx))
                        .ok();
                })
            })
            .collect()
    }

    /// The emoji slot: the GIF button (when the server has GIF search) and the emoji button.
    fn slot(&self, cx: &mut Context<Self>) -> Vec<IconButton> {
        let this = cx.entity().downgrade();
        let gif = self.gifs_enabled.then(|| {
            let this = this.clone();
            IconButton::new("composer-gif", LoungeIcon::ImagePlay, "Send a GIF")
                .variant(IconButtonVariant::Soft)
                .popup_open(self.gifs_open)
                .on_click(move |_, _, cx| {
                    this.update(cx, |this, cx| this.open_gifs(cx)).ok();
                })
        });
        let emoji = IconButton::new("composer-emoji", LoungeIcon::Smile, "Add emoji")
            .variant(IconButtonVariant::Soft)
            .selected(self.emoji_open)
            .popup_open(self.emoji_open)
            .on_click(move |_, _, cx| {
                this.update(cx, |this, cx| this.open_emoji(cx)).ok();
            });
        gif.into_iter().chain([emoji]).collect()
    }

    /// The slow-mode wait, a quiet line above the field (the web Lounge has none yet).
    fn slowmode_line(&self, cx: &App) -> Option<AnyElement> {
        let left = self.slowmode_left(cx)?;
        let copy = format!(
            "Slow mode: you can send again in {}",
            format_time_left(left)
        );
        let secondary = cx.sem().role.text_secondary;
        Some(
            div()
                .flex()
                .items_center()
                .gap(px(SPACE_SM))
                .px(px(SPACE_MD))
                .pt(px(SPACE_SM))
                .text_color(secondary)
                .child(
                    Icon::new(LoungeIcon::Info)
                        .size(IconSize::Sm.px())
                        .color(secondary)
                        .into_any_element(),
                )
                .child(
                    type_text(TEXT_SMALL, copy.clone())
                        .id("composer-slowmode")
                        .test_support()
                        .role(Role::Status)
                        .aria_label(copy),
                )
                .into_any_element(),
        )
    }

    /// The thread's composer is its own drop zone (the conversation's is the ChatPane): files
    /// dragged over it show why they can't go, and a drop says so.
    fn thread_drop(&self, root: Stateful<Div>, cx: &mut Context<Self>) -> Stateful<Div> {
        if self.mode != ComposerMode::Thread {
            return root;
        }
        // A drag that ends with neither a drop nor an exit: the first move without the button
        // held, or a release, clears the look (as ChatPane does).
        let clear = cx.listener(|this, event: &MouseMoveEvent, _, cx| {
            if event.pressed_button.is_none() {
                this.set_dropping(false, cx);
            }
        });
        root.on_drag_move(
            cx.listener(|this, event: &DragMoveEvent<ExternalPaths>, _, cx| {
                let inside = event.bounds.contains(&event.event.position);
                this.set_dropping(inside, cx);
            }),
        )
        .on_file_drop_exit(cx.listener(|this, _, _, cx| this.set_dropping(false, cx)))
        .on_mouse_move(clear)
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(|this, _, _, cx| this.set_dropping(false, cx)),
        )
        .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
            this.set_dropping(false, cx);
            let files = paths
                .paths()
                .iter()
                .map(|path| PendingAttachment::from_path(path))
                .collect();
            this.add_attachments(files, window, cx);
        }))
    }
}

impl Render for Composer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity().downgrade();
        let phone = WidthRange::current(window).is_phone();
        let root = div()
            .id("composer-host")
            .relative()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col();
        let composer =
            KitComposer::new("composer", self.label(), self.text.clone()).cap(if phone {
                ComposerCap::Phone
            } else {
                ComposerCap::Desktop
            });
        // A thread reply and an inline edit sit away from the window's toast anchor: they show
        // the error where the message would go (`show_error` sends the rest to a toast).
        let error = (self.mode != ComposerMode::Send)
            .then(|| self.error.clone())
            .flatten()
            .map(|error| {
                div()
                    .pb(px(SPACE_SM))
                    .child(Alert::new(ERROR_ALERT, Severity::Danger, error))
            });
        if !self.can_compose() {
            return root.children(error).child(composer.notice(self.notice(cx)));
        }
        let editing = self.is_editing();
        let length = self.draft_length(cx);
        let sendable = if editing {
            self.may_save_edit(cx)
        } else {
            self.has_content(cx) && self.slowmode_left(cx).is_none() && !length.over
        };
        let keys = this.clone();
        let submit = this.clone();
        let mut composer = composer
            .counter(
                length
                    .show_counter
                    .then(|| ComposerCounter::new(length.remaining)),
            )
            .can_send(sendable)
            .sending(self.in_flight.is_some() || self.edit_saving.is_some())
            .on_key(move |key, window, cx| {
                keys.update(cx, |this, cx| this.on_composer_key(key, window, cx))
                    .unwrap_or(false)
            })
            .on_submit(move |window, cx| {
                submit.update(cx, |this, cx| this.send(window, cx)).ok();
            })
            .emoji(self.slot(cx))
            .attachments(self.tray(cx));
        // A thread reply has no attach button, so a paste there is the only way to hear why its
        // files go nowhere. An inline edit takes no new files at all and keeps the field's own
        // paste (its text, and nothing for a file alone).
        if !matches!(self.mode, ComposerMode::Edit { .. }) {
            let paste = this.clone();
            composer = composer.on_paste_files(move |files, window, cx| {
                paste
                    .update(cx, |this, cx| this.add_pasted(files, window, cx))
                    .ok();
            });
        }
        if editing {
            let cancel = this.clone();
            composer = composer
                .mode(KitMode::Save)
                .inline()
                .on_cancel(move |_, cx| {
                    cancel.update(cx, |this, cx| this.cancel_edit(cx)).ok();
                });
        }
        if self.mode == ComposerMode::Send {
            let files = this.clone();
            let hint = self.attach_disabled_hint();
            composer = composer
                .on_attach(move |_, cx| {
                    files.update(cx, |this, cx| this.open_files(cx)).ok();
                })
                .attach_unavailable(!self.can_attach())
                .on_attach_unavailable_press(move |window, cx| {
                    announce(hint.clone(), Politeness::Polite, window, cx)
                });
            if let Some(reply) = &self.reply {
                let cancel = this.clone();
                composer = composer.banner(
                    ComposerBanner::new(
                        BannerKind::Reply,
                        format!("Replying to {}", reply.author_name),
                        "Cancel reply",
                        move |window, cx| {
                            cancel
                                .update(cx, |this, cx| this.cancel_reply(window, cx))
                                .ok();
                        },
                    )
                    .detail(reply.snippet.clone()),
                );
            }
        }
        if self.dropping {
            composer = composer.drop_target(if self.can_attach() {
                "Drop files to attach them".to_owned()
            } else {
                self.attach_disabled_hint()
            });
        }
        if let Some(list) = self.suggestions(cx) {
            composer = composer.suggestions(list);
        }
        let menu = this.clone();
        composer = composer.context_menu(move |native, _, cx| match menu.upgrade() {
            Some(this) => this.update(cx, |this, cx| this.spelling_menu(native, cx)),
            None => native,
        });
        let root = self
            .thread_drop(root, cx)
            .on_key_down(cx.listener(Self::on_key_down));
        let root = self.spelling_actions(root, cx);
        root.children(self.slowmode_line(cx))
            .children(error)
            .child(composer)
    }
}

#[cfg(feature = "stories")]
impl Composer {
    /// An edit saved and still waiting (`failed` None), or refused with that reason: the two
    /// looks of an edit in flight, for a screenshot.
    pub(super) fn save_for_story(
        &mut self,
        failed: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.save_edit(window, cx);
        if let Some(reason) = failed {
            self.edit_settled(Err(reason.to_owned()), window, cx);
        }
    }

    /// A preedit in the field, as an input method would leave it, for a screenshot.
    pub(super) fn compose_for_story(
        &mut self,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.text.update(cx, |field, cx| {
            field.replace_and_mark_text_in_range(
                None,
                text,
                Some(0..text.encode_utf16().count()),
                window,
                cx,
            );
        });
        self.field_changed(window, cx);
    }
}
