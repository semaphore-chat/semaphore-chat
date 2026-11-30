// Semaphore Chat's Android screens. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens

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
    /** Not sent: [reason] is the line to show, already through [errorText]. [retrying] while Retry runs. */
    data class Failed(val reason: String, val retrying: Boolean = false) : MessageState
}

/** The message a reply answers, shown above its words. */
data class QuoteItem(val author: String, val text: String, val deleted: Boolean = false)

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
    /**
     * One line for each thing this build does not draw yet (a GIF, link previews), so nothing in a
     * message is silently missing.
     */
    val extras: List<String> = emptyList(),
    /** A send from this device (core's `client_nonce`): what Retry and Delete of a failed one name. */
    val clientNonce: String? = null,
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
 * and go, [failed] is why it stopped, already through errorText.
 */
data class UploadModel(val id: ULong, val name: String, val sizeBytes: Long, val sentBytes: Long, val failed: String? = null)

/** A file picked in the composer, not sent yet. */
data class PickedFileModel(val name: String, val sizeBytes: Long)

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
)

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
    /** The largest file a message may carry (`attachment_limits().max_file_bytes`): 10 MB. */
    const val MAX_FILE_BYTES = 10L * 1024 * 1024
}

/** Why the reader can't post: which picture goes with the line. */
enum class BlockedKind { NoPermission, ReadOnly, TimedOut }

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
)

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
)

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
