// Semaphore Chat's Android screens. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens

import app.semaphorechat.android.kit.chat.ReceivedContent
import app.semaphorechat.android.kit.chat.ChatPiece

/**
 * What the chat screen draws, as plain Kotlin: the app's ConversationStore builds it from core's
 * rows (cutting each message's words with the FFI's `message_pieces`), and the stories build it by
 * hand.
 */

/** Where a message is on its way to the server. */
sealed interface MessageState {
    data object Sent : MessageState
    /** On its way: dimmed, "Sending…". */
    data object Pending : MessageState
    /** Not sent: [reason] is the line to show, already worded. [retrying] while Retry runs. */
    data class Failed(val reason: String, val retrying: Boolean = false) : MessageState
}

/**
 * A link's preview as a card draws it: the site (its name, else the link's host), the page's
 * title and summary, and its picture's address (fetched only while pictures from other sites are on).
 */
data class LinkCardModel(
    val url: String,
    val site: String,
    val title: String?,
    val description: String?,
    val imageUrl: String?,
)

/** The message a reply answers, shown above its words. */
data class QuoteItem(
    val author: String,
    val text: String,
    val deleted: Boolean = false,
    /** Whose message it is, for their name's role colour. */
    val authorId: String? = null,
    /** Core's `author_mark`: "(APP)" for a webhook's post, else blank. */
    val mark: String = "",
    /** The message quoted, for a tap on it; null when there is nothing to go to. */
    val messageId: String? = null,
)

data class ChatMessage(
    /** Core's `seq`: the row's key, stable for as long as the row is in the list. */
    val key: Long,
    val id: String?,
    val authorId: String,
    val author: String,
    val sentAtMs: Long,
    val pieces: List<ChatPiece>,
    val edited: Boolean = false,
    /** Removed by a moderator or its author: [pieces] are not drawn. */
    val removed: Boolean = false,
    val state: MessageState = MessageState.Sent,
    /** It mentions the reader (by name, or @here, @channel, @everyone): drawn with the mention rail. */
    val mentionsMe: Boolean = false,
    val replyTo: QuoteItem? = null,
    val replyCount: Int = 0,
    /** Files sent with it, drawn under its words. */
    val attachments: List<AttachmentModel> = emptyList(),
    /** Its files still on their way (a send from this device), each by core's upload id. */
    val uploads: List<UploadModel> = emptyList(),
    /** One line for each thing this build does not draw yet, so nothing in a message is silently missing. */
    val extras: List<String> = emptyList(),
    /** Its links' previews, in the server's order: drawn as cards unless the message is a GIF that draws. */
    val linkCards: List<LinkCardModel> = emptyList(),
    /** The whole message is one GIF link (core's `gif`): drawn as the GIF while pictures from other sites are on. */
    val gif: String? = null,
    /** A send from this device (core's `client_nonce`): what Retry and Delete of a failed one name. */
    val clientNonce: String? = null,
    /** The reader wrote it (core's `mine`): they may delete it. */
    val mine: Boolean = false,
    val pinned: Boolean = false,
    /** What Copy puts on the clipboard: the words as displayed. */
    val copyText: String = "",
    /** Under the words, in the server's order, those with at least one person. */
    val reactions: List<ReactionModel> = emptyList(),
    /** The author's avatar file id; null for none, and for a webhook (its avatar is another site's). */
    val authorAvatarFileId: String? = null,
    /** It continues the row before it in its list (core's `continuations`): no avatar or name of its own. */
    val continues: Boolean = false,
    /** An integration's post: tagged "APP", and its name opens no profile. */
    val webhook: Boolean = false,
    /** When its thread was last answered. */
    val lastReplyAtMs: Long? = null,
    /** "Removed by Ada: spam" (core's `removed_line`): only moderators are sent who and why. */
    val removedBy: String? = null,
)

/**
 * One reaction under a message. [key] is what the server stores (`custom:{id}` for a community
 * emoji) and what a toggle names; [emoji] is what is drawn and [label] says it in words. [busy]
 * while this reader's toggle is on its way to the server.
 */
data class ReactionModel(
    val key: String,
    val emoji: String,
    val label: String,
    val count: Int,
    val mine: Boolean,
    val busy: Boolean = false,
    /** A community emoji's image (its file id), when it is known: drawn instead of [emoji]. */
    val customFileId: String? = null,
)

/** One person in the "who reacted" list. */
data class ReactionPerson(val id: String, val name: String, val avatarFileId: String? = null)

/** The people who used one reaction: the first few by name, then how many more. */
data class ReactionPeopleGroup(
    val key: String,
    val emoji: String,
    val label: String,
    val count: Int,
    val people: List<ReactionPerson>,
    val more: Int,
    val customFileId: String? = null,
)

/** The "who reacted" sheet of a message (its groups, the asked one first). */
data class ReactionPeopleModel(val messageId: String, val groups: List<ReactionPeopleGroup>)

/**
 * What the reader may do to messages here, besides their own: [canReact] (a read-only channel or
 * a timeout takes it away), and in a channel the moderation rights (core's `channel_moderation`,
 * all false until they are known). [inDm]: pinning does not exist and only the author may delete.
 */
data class MessageRights(
    val inDm: Boolean = false,
    val canReact: Boolean = true,
    val pin: Boolean = false,
    val unpin: Boolean = false,
    val removeAny: Boolean = false,
)

/** What an attachment is drawn as (core's `AttachmentKind`: audio and documents are files here). */
enum class AttachmentLook { Image, Video, File }

/**
 * A file sent with a message (core's `AttachmentView`). [boxWidth] and [boxHeight] are the dp box an
 * image or a video's still is drawn in (`image_box`); [thumbnail] says the server has a small copy.
 */
data class AttachmentModel(
    val fileId: String,
    val name: String,
    val mimeType: String,
    val sizeBytes: Long,
    val look: AttachmentLook,
    val boxWidth: Float = 240f,
    val boxHeight: Float = 160f,
    val thumbnail: Boolean = false,
)

/**
 * A file on its way (core's `UploadView`): [id] names it for Retry and Remove while the rest come
 * and go, [failed] is why it stopped, already worded.
 */
data class UploadModel(val id: ULong, val name: String, val sizeBytes: Long, val sentBytes: Long, val failed: String? = null)

/** A file picked in the composer, not sent yet. */
data class PickedFileModel(
    val name: String,
    val sizeBytes: Long,
    /** The path of the app's copy, for a picture: the tray draws it small. */
    val picture: String? = null,
)

/** The words and the accessible name of the "Jump to latest" control (the FFI's `jump_text`). */
data class JumpLabel(val text: String, val name: String, val counted: Boolean)

/** How the first page went. */
sealed interface ChatFace {
    data object Loading : ChatFace
    data class Failed(val message: String) : ChatFace
    data object Ready : ChatFace
}

/** The connection line under the header, when the socket is not up. */
enum class ChatConnection { Live, Reconnecting, Offline }

/**
 * A thread's header (core's `thread_info`): whether the reader follows it, how many replies it
 * has, and why it can't be read (a parent that is gone reads as [failed]).
 */
data class ThreadHeaderModel(
    val following: Boolean = false,
    val replyCount: Int = 0,
    val loading: Boolean = true,
    val failed: String? = null,
    /** The Follow/Unfollow tap is on its way to the server. */
    val toggling: Boolean = false,
)

/**
 * Where the unread messages started when the conversation opened (core's `unread_marker`), which
 * stays put while it is open. [afterKey] is the row the divider goes below, null while that row
 * isn't loaded; [count] how many were unread then.
 */
data class UnreadModel(val afterKey: Long?, val count: Int)

/**
 * "Seen by" under the reader's own newest message in a DM (core's `seen_by`): the row it goes
 * under ([messageKey], [messageId]), the first readers by name (at most 15, earliest first), and
 * [count], everyone who read it, named or not. Null when nobody has.
 */
data class SeenByModel(
    val messageKey: Long,
    val messageId: String,
    val readers: List<ReactionPerson>,
    val count: Int,
) {
    /** Readers counted but not named. */
    val more: Int get() = (count - readers.size).coerceAtLeast(0)
}

data class ChatModel(
    val face: ChatFace = ChatFace.Loading,
    /** Oldest first. */
    val messages: List<ChatMessage> = emptyList(),
    /** The newest rows loaded are the newest there are. */
    val atLiveEdge: Boolean = true,
    /** The oldest row loaded is the conversation's first. */
    val atStart: Boolean = false,
    val loadingOlder: Boolean = false,
    /** Loading older rows failed: the top of the list offers a retry. */
    val olderFailed: String? = null,
    /** "Ava is typing…", or empty. */
    val typing: String = "",
    /** The jump control, when it shows: the reader is away from the newest, or the list is. */
    val jump: JumpLabel? = null,
    val connection: ChatConnection = ChatConnection.Live,
    val rights: MessageRights = MessageRights(),
    /** Who reacted, while that sheet is open. */
    val people: ReactionPeopleModel? = null,
    /** Why the last reaction, delete or pin failed, until dismissed or the next action. */
    val actionProblem: String? = null,
    /** A thread's header; null outside a thread. */
    val thread: ThreadHeaderModel? = null,
    /**
     * A message the list should show (a mention's, a thread reply's), by its row key: the screen
     * scrolls to it and then clears it ([focusShown]).
     */
    val focusKey: Long? = null,
    /** The message a jump just went to, tinted for a moment. */
    val highlightedId: String? = null,
    /** The unread divider and bar; null with nothing unread, in a thread, or once marked read. */
    val unread: UnreadModel? = null,
    /**
     * Core's number for the newest landing (`CoreEvent.Landed`), 0 before the first one of a visit.
     * The list places itself once per landing, at [landingAt], and then says whether the newest row
     * is in view ([ChatActions.onAtNewest]).
     */
    val landing: Long = 1,
    /** Where the list goes for [landing]. */
    val landingAt: LandingAt = LandingAt.Unread,
    /** One more each time the conversation is left for good: the screen opens it again. */
    val visit: Int = 0,
    /** "Seen by" under the reader's own newest message; DMs only. */
    val seen: SeenByModel? = null,
)

/** Where a landing puts the list (core's `Landing`). */
enum class LandingAt {
    /** Nothing moves. */
    Kept,
    Newest,
    /** The unread divider at the top, or on screen when everything below it fits. */
    Unread,
    /** A message a jump asked for: [ChatModel.focusKey] scrolls to it. */
    Message,
}

/**
 * The chat screen's header: a channel's (its icon, name and community), or with [dm] a
 * conversation's (its people's avatars, its name, and "Online" or "3 members").
 */
data class ChatHeaderModel(
    val name: String,
    val icon: ChannelIcon = ChannelIcon.Hash,
    val community: String = "",
    val dm: DmHeaderModel? = null,
    /** A DM's call, for the header's call buttons and the prompt under it; null for a channel. */
    val call: DmCallModel? = null,
    /** A community channel's header: Members opens the community's members. */
    val members: Boolean = false,
    /** A community channel's header: the title and "Channel options" open the channel sheet. */
    val menu: Boolean = false,
    /**
     * The page is the first one over its list (a channel or conversation opened from it): with
     * the list beside it, the header's Back is left out, as the list is what it would go to.
     */
    val firstLevel: Boolean = false,
    /**
     * Whether the members (or a DM's details) show beside the chat: Members (or Details) is then a
     * toggle, pressed while they do. Null where it opens a sheet.
     */
    val listShown: Boolean? = null,
)

/**
 * A DM's call as its conversation shows it (the web's `dmCallMode`, without the recovery and
 * "someone is in it" states the app can't read yet): in it, joining it, ringing you, or nothing.
 */
enum class DmCallMode { Idle, Ringing, Joining, InCall }

/**
 * Pure, in the web's order: in (or joining) this DM's call first, then its ring, then nothing.
 * [joiningHere] is a join on its way to this DM's room, or the call there still connecting.
 */
fun dmCallMode(inHere: Boolean, joiningHere: Boolean, ringingHere: Boolean): DmCallMode = when {
    joiningHere -> DmCallMode.Joining
    inHere -> DmCallMode.InCall
    ringingHere -> DmCallMode.Ringing
    else -> DmCallMode.Idle
}

/**
 * [mode], who is calling while it rings ([caller]), and the call you are in elsewhere, when you
 * are: joining this one moves you from it.
 */
data class DmCallModel(
    val mode: DmCallMode = DmCallMode.Idle,
    val caller: String? = null,
    val isGroup: Boolean = false,
    val elsewhere: String? = null,
)

/** The notice in place of the composer in a one-to-one DM with someone the reader blocked (#1259). */
object BlockedDmText {
    const val NOTICE = "You can't send messages to a user you blocked."
    const val UNBLOCK = "Unblock"

    /** A refused Unblock: the chat's problem line, in words about the unblock. */
    const val UNBLOCK_FAILED = "Couldn't unblock. Try again."
}

/** The call buttons' names (TalkBack reads them; the header shows only icons). */
object DmCallText {
    const val VOICE = "Start voice call"
    const val VIDEO = "Start video call"
    const val OPEN = "Open call"
}

/** The composer's shared numbers: `semaphore_design::chat` (the app's tests check they agree). */
object ComposerCaps {
    /** Lines the field grows to on a phone, then it scrolls (`cap_rows(Phone)`). */
    const val PHONE_ROWS = 4
    /** The same with the on-screen keyboard up (`cap_rows(Keyboard)`). */
    const val KEYBOARD_ROWS = 2
    /** Suggestion rows shown before the list scrolls (`SUGGESTIONS_SHOWN`). */
    const val SUGGESTIONS_SHOWN = 6
    /** Files one message may carry (`attachment_limits().max_files`). */
    const val MAX_FILES = 10
    /** The largest file a message may carry when the server names no limit: the web's 10 MB. */
    const val MAX_FILE_BYTES = 10L * 1024 * 1024

    /**
     * The largest file a message may carry on a server whose own limit is [serverBytes]
     * (`ServerInfo.maxFileBytes`), or [MAX_FILE_BYTES] when it sent none.
     */
    fun maxFileBytes(serverBytes: Long?): Long = serverBytes ?: MAX_FILE_BYTES
}

/** Why the reader can't post: which picture goes with the line. */
sealed interface BlockedKind {
    data object NoPermission : BlockedKind
    data object ReadOnly : BlockedKind
    data object TimedOut : BlockedKind

    /**
     * A one-to-one DM with [userId], whom the reader blocked (#1259): the notice offers Unblock,
     * [busy] while it is on its way. A block the other way round is never shown.
     */
    data class BlockedUser(val userId: String, val busy: Boolean = false) : BlockedKind
}

/** Whether the composer shows, or the line that stands in for it. */
sealed interface ComposerAccess {
    data object Open : ComposerAccess
    /** [text] says why ("You can't send messages in #design"); [reason] is a moderator's. */
    data class Blocked(val text: String, val kind: BlockedKind, val reason: String? = null) : ComposerAccess
}

/** What a mention suggestion names (core's `MentionKind`). */
enum class SuggestionKind { User, Special, Alias, Channel, Community, Emoji }

/** One of core's `mention_candidates`: [insertText] carries its own `@` or `#`. */
data class MentionSuggestion(
    val kind: SuggestionKind,
    val id: String,
    val label: String,
    val insertText: String,
    /** A member's avatar file id, for their row in the list. */
    val avatarFileId: String? = null,
    /** The quieter line: a handle, who @here reaches, how many a group holds (core's words). */
    val detail: String? = null,
)

/** What Send does: send a new message, send one as a reply, or save an edit. */
sealed interface ComposerMode {
    data object Normal : ComposerMode

    /** Replying to [messageId]: [author] and the first [line] of its words, as they were when the reply started. */
    data class Replying(val messageId: String, val author: String, val line: String) : ComposerMode

    /** Editing the reader's own [messageId]. [allowBlank]: it has attachments, so its words may be emptied. */
    data class Editing(val messageId: String, val allowBlank: Boolean = false) : ComposerMode
}

/** The composer beside its text: who may post, and the suggestions for the mention being typed. */
data class ComposerModel(
    val access: ComposerAccess = ComposerAccess.Open,
    val suggestions: List<MentionSuggestion> = emptyList(),
    /** Files picked for the next message. */
    val files: List<PickedFileModel> = emptyList(),
    /** The reader may attach files here (the channel's `attach` permission). */
    val canAttach: Boolean = true,
    /** Why the last pick was refused ("Maximum 10 files per message"), until the next pick or send. */
    val fileProblem: String? = null,
    val mode: ComposerMode = ComposerMode.Normal,
    /** Characters left, shown in the last tenth of the server's limit; negative over it. */
    val counter: Int? = null,
    /** The draft is over the server's limit: Send (or Save) stays off. */
    val overLimit: Boolean = false,
    /** Picked files still being copied in; Send waits for them. */
    val preparing: PreparingModel? = null,
    /** Core's slow-mode line while the next message must wait; Send stays off. */
    val slowmode: String? = null,
    /** Something shared during this edit waits in the draft put aside for it. */
    val sharedIntoDraft: Boolean = false,
    /** The first line of an edit the server refused, offered back; null when there is none. */
    val refusedEdit: String? = null,
    /** Takes what is pasted, dropped or sent by the keyboard into the field; null: text only. */
    val onContent: ((ReceivedContent) -> Unit)? = null,
    /** A thread may be started or replied in here (`thread_reply`, and no timeout running). */
    val canReplyInThread: Boolean = access == ComposerAccess.Open,
)

/**
 * The file being copied in, [number] of [total]: [copiedBytes] of [sizeBytes] (null when the
 * picker didn't say). [name] is null until the picks have said what they are.
 */
data class PreparingModel(val name: String?, val number: Int, val total: Int, val copiedBytes: Long, val sizeBytes: Long?)

object PreparingText {
    const val CANCEL = "Cancel adding files"

    fun title(model: PreparingModel): String {
        val what = model.name?.let { "Preparing $it" } ?: if (model.total == 1) "Preparing the file" else "Preparing files"
        return if (model.total == 1) what else "$what (${model.number} of ${model.total})"
    }

    fun detail(model: PreparingModel): String {
        val size = model.sizeBytes?.takeIf { it > 0 }
        return if (size == null) fileSizeText(model.copiedBytes) else "${fileSizeText(model.copiedBytes)} of ${fileSizeText(size)}"
    }
}

/** The suggestion list's heading (`MentionDropdown`): what all of them are, or "Suggestions". */
fun suggestionHeading(suggestions: List<MentionSuggestion>): String {
    val kind = suggestions.firstOrNull()?.kind ?: return "Suggestions"
    if (suggestions.any { it.kind != kind }) return "Suggestions"
    return when (kind) {
        SuggestionKind.User -> "Members"
        SuggestionKind.Alias -> "Mention Groups"
        SuggestionKind.Special -> "Special Mentions"
        SuggestionKind.Channel -> "Channels"
        SuggestionKind.Community -> "Communities"
        SuggestionKind.Emoji -> "Emoji"
    }
}
