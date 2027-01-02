//! Message rows and their parts, list changes, mentions and the composer's draft.

use super::{ErrorView, OutgoingFile, UploadView, UserView};

/// Inline formatting from a span's `bold`, `italic`, `strikethrough` and `code` flags.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TextStyle {
    pub bold: bool,
    pub italic: bool,
    pub strikethrough: bool,
    pub code: bool,
}

/// A channel the reader can see, for resolving a `#channel` mention.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChannelRef {
    pub community_id: String,
    pub name: String,
}

/// What a run of the display string is. A kind this build doesn't know becomes `Text`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SegKind {
    Text,
    Link {
        url: String,
    },
    UserMention {
        user_id: String,
    },
    /// `specialKind` as sent: `here`, `everyone`, or a newer one.
    SpecialMention {
        kind: String,
    },
    CommunityMention {
        community_id: String,
    },
    AliasMention {
        alias_id: String,
    },
    ChannelMention {
        channel_id: String,
        /// `Some` when the reader can see the channel; `None` means hidden (`#private-channel`).
        community_id: Option<String>,
    },
    /// One placeholder character in the display string, painted over with the emoji image.
    Emoji {
        emoji_id: String,
        name: String,
    },
    CodeBlock,
}

/// One run of `MessageRow::display`. Runs are contiguous and in order: each starts where the
/// last ended, and `end` is a byte offset, the coordinate selection uses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextSeg {
    pub end: u32,
    pub kind: SegKind,
    pub style: TextStyle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttachmentKind {
    Image,
    Video,
    Audio,
    Document,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttachmentView {
    pub file_id: String,
    pub filename: String,
    pub mime_type: String,
    pub size_bytes: u64,
    pub kind: AttachmentKind,
    pub has_thumbnail: bool,
    /// Pixels, sent by the server from the uploaded file's own metadata. `None` when it has
    /// none (a document, or a file uploaded before it measured them). With no size, a late load
    /// moves the rows below it (T2 measured 360 px), so reserve a fixed box and don't resize it.
    pub width: Option<u32>,
    pub height: Option<u32>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReactionView {
    pub emoji: String,
    pub count: u32,
    pub me: bool,
    /// Who reacted, in the server's order. `Core::reaction_users` names them.
    pub user_ids: Vec<String>,
    /// Set for a community emoji, which the server spells `custom:{emojiId}` in `emoji`.
    pub custom_emoji_id: Option<String>,
}

/// What a reply shows of the message it answers.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct ReplyToView {
    pub message_id: String,
    pub author: UserView,
    /// Who the quote is shown as (`quote_author_name`): the webhook's name for a webhook's post.
    pub author_name: String,
    /// What follows the name, never cut with it: `APP_MARK` for a webhook's post, else blank.
    pub author_mark: String,
    /// Plain text. Blank when the message was removed.
    pub text: String,
    pub deleted: bool,
    /// The quoted message is encrypted and not open here: `text` says so.
    pub closed: bool,
}

/// The text can be that of an encrypted message, so it is never printed.
impl std::fmt::Debug for ReplyToView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ReplyToView")
            .field("message_id", &self.message_id)
            .field("deleted", &self.deleted)
            .field("closed", &self.closed)
            .finish_non_exhaustive()
    }
}

/// Who posted a message that came through a webhook. Such a message has no author.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WebhookView {
    pub id: String,
    pub name: String,
    pub avatar_url: Option<String>,
}

/// A webhook's name without bidi or control characters (line breaks included), or `None` when
/// none is left to show.
pub fn webhook_name(name: &str) -> Option<String> {
    let name: String = crate::links::strip_bidi(name)
        .chars()
        .filter(|c| !c.is_control())
        .collect();
    (!name.is_empty()).then_some(name)
}

/// Says a name is an integration's, not a person's, where the APP tag isn't drawn.
pub const APP_MARK: &str = "(APP)";

/// The mark after a quoted name (`ReplyToView::author_mark`).
pub fn quote_author_mark(webhook: Option<&str>) -> String {
    webhook.map(|_| APP_MARK.to_owned()).unwrap_or_default()
}

/// Who a quote is shown as: named as the message it quotes is (`author_name`).
pub fn quote_author_name(webhook: Option<&str>, author: &UserView) -> String {
    super::row_facts::name_to_show(webhook, author)
}

/// As sent. The image and favicon are third-party URLs: core passes them on and loads nothing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LinkPreviewView {
    pub url: String,
    pub title: Option<String>,
    pub description: Option<String>,
    pub image_url: Option<String>,
    /// The host the picture would load from, lower-case ("giphy.com"), so a blocked one can say
    /// where it is from: "Image from example.com: Load".
    pub image_host: Option<String>,
    pub site_name: Option<String>,
    pub favicon_url: Option<String>,
    pub author_name: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum SendState {
    #[default]
    Sent,
    Pending,
    Failed {
        error: ErrorView,
    },
}

/// How far an encrypted message is open on this device.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SealedState {
    #[default]
    Open,
    /// Its key, or what that is checked against, is not here yet.
    Waiting,
    /// This app is too old for it.
    TooNew,
    Damaged,
}

/// What a row says of an encrypted message.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SealedRow {
    pub state: SealedState,
    /// What stands where the text would be. The row's `display` and `segs` hold it too.
    pub text: Option<String>,
    /// `Core::e2ee_open_again` may help.
    pub can_try_again: bool,
    /// It was edited, and the new text isn't open here yet: the row shows the old one.
    pub newer_waits: bool,
    /// Written by a device its owner has removed since.
    pub removed_device: bool,
    /// How many files it has.
    pub files: u32,
}

/// One row of a message list. Rows are values: to change one, core sends a replacement.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct MessageRow {
    /// Order within its conversation, and a row's identity for selection. Assigned by core,
    /// never reused, and unchanged when an ack turns a pending row into a real message. Message
    /// ids are UUIDs, so they give no order. Not stable across restarts or a window reset.
    pub seq: i64,
    /// `None` until the server accepts it.
    pub id: Option<String>,
    pub client_nonce: Option<String>,
    pub author: UserView,
    pub sent_at_ms: i64,
    pub edited: bool,
    /// The author is the signed-in user.
    pub mine: bool,
    /// An edit of this client's is on its way: the row shows the new text already.
    pub edit_pending: bool,
    /// Removed by a moderator. The server blanks what a reader may not see, so a removed row shows
    /// whatever text it was sent: none for most readers, the original for moderators.
    pub removed: bool,
    /// Who removed it and why, sent only to readers who may see removed messages.
    pub removed_by: Option<UserView>,
    pub removed_reason: Option<String>,
    /// What is laid out and selected.
    pub display: String,
    pub segs: Vec<TextSeg>,
    pub attachments: Vec<AttachmentView>,
    pub reactions: Vec<ReactionView>,
    pub reply_count: u32,
    pub last_reply_at_ms: Option<i64>,
    /// As the server sent it: blank on a removed message, except for moderators.
    pub reply_to: Option<ReplyToView>,
    pub link_previews: Vec<LinkPreviewView>,
    /// W7: the whole text is one GIF URL: draw the GIF (or its "Load" card), not the link and
    /// its preview card. Filled by `text::gif::lone_gif_url`; `None` for any other message.
    pub gif: Option<super::GifEmbed>,
    pub pinned: bool,
    pub pinned_by: Option<UserView>,
    pub pinned_at_ms: Option<i64>,
    pub webhook: Option<WebhookView>,
    pub send_state: SendState,
    /// Files the server still expects for this message (`pendingAttachments`), from anyone.
    pub pending_attachments: u32,
    /// This client's uploads to it, in the order they were picked.
    pub uploads: Vec<UploadView>,
    /// Bumped whenever the row changes, so a view can keep its shaped text until then.
    pub revision: u64,
    /// The name to show (`author_name`).
    pub author_name: String,
    /// It addresses the signed-in user (`mentions_user`).
    pub mentions_me: bool,
    /// `None`: a readable message. Of an encrypted one, `author`, `display`, `segs` and
    /// `reply_to` come from what was opened, and nothing the server says of files, links or
    /// webhooks is shown.
    pub sealed: Option<SealedRow>,
}

/// Of an encrypted message only the id is printed, never what was opened.
impl std::fmt::Debug for MessageRow {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.sealed.is_some() {
            return f
                .debug_struct("MessageRow")
                .field("seq", &self.seq)
                .field("id", &self.id)
                .field("sealed", &self.sealed)
                .finish_non_exhaustive();
        }
        // Taken apart, so that a new field is not left out.
        let Self {
            seq,
            id,
            client_nonce,
            author,
            sent_at_ms,
            edited,
            mine,
            edit_pending,
            removed,
            removed_by,
            removed_reason,
            display,
            segs,
            attachments,
            reactions,
            reply_count,
            last_reply_at_ms,
            reply_to,
            link_previews,
            gif,
            pinned,
            pinned_by,
            pinned_at_ms,
            webhook,
            send_state,
            pending_attachments,
            uploads,
            revision,
            author_name,
            mentions_me,
            sealed: _,
        } = self;
        macro_rules! all {
            ($($field:ident),*) => {
                f.debug_struct("MessageRow")$(.field(stringify!($field), $field))*.finish()
            };
        }
        all!(
            seq,
            id,
            client_nonce,
            author,
            sent_at_ms,
            edited,
            mine,
            edit_pending,
            removed,
            removed_by,
            removed_reason,
            display,
            segs,
            attachments,
            reactions,
            reply_count,
            last_reply_at_ms,
            reply_to,
            link_previews,
            gif,
            pinned,
            pinned_by,
            pinned_at_ms,
            webhook,
            send_state,
            pending_attachments,
            uploads,
            revision,
            author_name,
            mentions_me
        )
    }
}

/// How a conversation's rows changed. Indices are into the list after the earlier ops.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ListOp {
    /// Replaces everything: first load, or a detached window reset.
    Reset {
        rows: Vec<MessageRow>,
    },
    Insert {
        index: u32,
        rows: Vec<MessageRow>,
    },
    Remove {
        index: u32,
        count: u32,
    },
    /// Replaces the rows starting at `index`. A list, because UniFFI records can't hold a `Box`.
    Replace {
        index: u32,
        rows: Vec<MessageRow>,
    },
}

/// A completion offered while typing `@` or `#`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MentionKind {
    User,
    Special,
    Alias,
    Channel,
    /// In a draft only, as an edit keeps it: core offers no community candidates.
    Community,
    /// A custom emoji in a draft: `id` is the emoji's id and the range covers `:name:`.
    Emoji,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MentionCandidate {
    pub kind: MentionKind,
    pub id: String,
    pub label: String,
    /// What goes in the composer, for example `@ava`.
    pub insert_text: String,
    pub avatar_file_id: Option<String>,
}

/// A mention the composer inserted, by byte range in `MessageDraft::text`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DraftMention {
    pub start: u32,
    pub end: u32,
    pub kind: MentionKind,
    pub id: String,
}

/// How long a draft is against the server's limit (`Core::draft_length`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DraftLength {
    /// Code points as the server counts them (`text::message_text_length`).
    pub count: u32,
    /// The server's `maxMessageLength`, or the default.
    pub limit: u32,
    /// `limit - count`: negative once over.
    pub remaining: i64,
    /// Show `remaining` by the Send button: in the last tenth of the limit, and over it.
    pub show_counter: bool,
    /// Over the limit: the counter is red and Send (or Save) is off.
    pub over: bool,
}

/// What the user typed, ready to send or save.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct MessageDraft {
    pub text: String,
    pub mentions: Vec<DraftMention>,
    pub reply_to_message_id: Option<String>,
    /// Sent after the message, as the web does: the message goes with `pendingAttachments` set to
    /// how many, then each file uploads against it. Core holds the bytes only until each one has.
    pub files: Vec<OutgoingFile>,
}

/// An edit's draft can be the text of an encrypted message, so it is never printed.
impl std::fmt::Debug for MessageDraft {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MessageDraft")
            .field("reply_to_message_id", &self.reply_to_message_id)
            .field("files", &self.files.len())
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_quote_of_a_deleted_account_is_named_as_its_message_would_be() {
        assert_eq!(
            quote_author_name(None, &UserView::default()),
            super::super::DELETED_USER
        );
        // A profile not read yet has its id, and no name to show yet.
        let unread = UserView {
            id: "u1".into(),
            ..UserView::default()
        };
        assert_eq!(quote_author_name(None, &unread), "");
    }
}
