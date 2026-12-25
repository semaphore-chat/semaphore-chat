// Semaphore Chat's Android screens. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens

import app.semaphorechat.android.kit.chat.EmojiCell
import app.semaphorechat.android.kit.chat.displayName

/** The pin action a message offers, if any. */
enum class PinAction { Pin, Unpin }

/**
 * What the actions sheet offers for one message (the web's `getMessageActionModel` and
 * `useMessagePermissions`).
 */
data class MessageActionsModel(
    val canReact: Boolean,
    val canReply: Boolean = false,
    val canReplyInThread: Boolean = false,
    val canEdit: Boolean = false,
    val canCopy: Boolean,
    /** A sent message has a link to copy ("Copy message link"). */
    val canCopyLink: Boolean = false,
    val canDelete: Boolean,
    /** Delete is a moderator's removal of someone else's message: it asks for a reason (#1190). */
    val removal: Boolean = false,
    val pin: PinAction?,
    val seeReactions: Boolean,
) {
    val any: Boolean
        get() = canReact || canReply || canReplyInThread || canEdit || canCopy || canCopyLink || canDelete || pin != null || seeReactions
}

/**
 * Who may do what to [message]. Nothing on a message still sending or not sent (it has no id the
 * server knows) and nothing on a removed one. Delete: the author's own, or in a channel with
 * the right to remove others'. Pin and Unpin: channels only, each behind its own right; a DM
 * has no pins. Reply and Edit: a sent message, while the reader may post here ([canPost]); Edit
 * only the reader's own (the web's `canEdit && !optimistic`). Reply in thread: its own right
 * ([canReplyInThread]), and not inside a thread ([inThread]: a thread's replies have no thread of their own). Null when
 * there is nothing to offer, so a long press opens nothing.
 */
fun messageActions(
    message: ChatMessage,
    rights: MessageRights,
    canPost: Boolean = true,
    inThread: Boolean = false,
    canReplyInThread: Boolean = canPost,
): MessageActionsModel? {
    if (message.removed) return null
    val sent = message.state == MessageState.Sent && message.id != null
    val model = MessageActionsModel(
        canReact = sent && rights.canReact,
        canReply = sent && canPost,
        canReplyInThread = sent && canReplyInThread && !inThread,
        canEdit = sent && canPost && message.mine,
        canCopy = message.state != MessageState.Pending && message.copyText.isNotEmpty(),
        canCopyLink = sent,
        canDelete = sent && (message.mine || (!rights.inDm && rights.removeAny)),
        removal = sent && !message.mine && !rights.inDm && rights.removeAny,
        pin = when {
            !sent || rights.inDm -> null
            message.pinned -> PinAction.Unpin.takeIf { rights.unpin }
            else -> PinAction.Pin.takeIf { rights.pin }
        },
        seeReactions = message.reactions.any { it.count > 0 },
    )
    return model.takeIf { it.any }
}

/** One of the actions sheet's quick reactions: the character shown and its spoken name. */
data class QuickReaction(val emoji: String, val name: String)

/**
 * The quick reactions the phone actions sheet offers, as the web Lounge's phone sheet does
 * (`frontend/src/shell/lounge/screens/chat/MessageActionsSheet.tsx` `QUICK_REACTIONS`): the web's
 * six, not core's catalogue. Core is unchanged.
 */
val QUICK_REACTIONS: List<QuickReaction> = listOf(
    QuickReaction("👍", "thumbs up"),
    QuickReaction("❤️", "heart"),
    QuickReaction("😂", "laughing"),
    QuickReaction("😮", "surprised"),
    QuickReaction("😢", "sad"),
    QuickReaction("🎉", "party"),
)

/**
 * The quick reactions for a reader whose recent picks are [recent] (newest first): their built-in
 * emoji lead, then the defaults fill the row, [QUICK_REACTIONS]'s six in all with no repeats, as
 * Discord's row follows what the reader uses. A custom emoji stays in the picker's "Recently used":
 * the row's buttons draw characters.
 */
fun quickReactions(recent: List<EmojiCell>): List<QuickReaction> =
    (recent.filterIsInstance<EmojiCell.Unicode>().map { QuickReaction(it.emoji, it.label) } + QUICK_REACTIONS)
        .distinctBy { it.emoji }
        .take(QUICK_REACTIONS.size)

/**
 * The quick reactions straight from the recent list's [tokens] (newest first), before the
 * catalogue's names are read: built-in emoji only, each labelled with itself. A `custom:<id>`
 * entry is left out, so the row never shows that raw key.
 */
fun quickReactionsFromTokens(tokens: List<String>): List<QuickReaction> =
    quickReactions(tokens.filterNot { it.startsWith("custom:") }.map { EmojiCell.Unicode(it, it) })

/** The actions sheet's texts, shared with the tests (the web's labels). */
object MessageActionText {
    const val TITLE = "Message"
    fun title(author: String) = "Message from $author"
    fun react(name: String) = "React with $name"
    const val MORE_REACTIONS = "More reactions"
    const val REPLY = "Reply"
    const val REPLY_IN_THREAD = "Reply in thread"
    const val EDIT = "Edit message"
    /** A quote or a link whose message didn't load. */
    const val COULDNT_JUMP = "Couldn't load that message. Try again."
    const val COULDNT_EDIT = "Couldn't edit the message. Try again."
    const val EDIT_GONE = "The message you were editing is no longer here."
    /** A reply or another edit, refused so the open edit's changed words aren't lost. */
    const val SAVE_OR_CANCEL_EDIT = "Save or cancel your edit first"
    /** A share that arrived during such an edit. */
    const val ADDED_TO_DRAFT = "What you shared is in your draft"
    const val COPY = "Copy message content"
    const val COPIED = "Message copied"
    const val SELECT = "Select text"
    const val SAVE_FILE = "Save file"
    fun save(name: String) = "Save ${displayName(name)}"
    const val COPY_LINK = "Copy message link"
    const val LINK_COPIED = "Link copied"
    const val DELETE = "Delete message"
    const val PIN = "Pin message"
    const val UNPIN = "Unpin message"
    const val SEE_REACTIONS = "See reactions"
    const val CONFIRM_TITLE = "Delete message?"
    const val CONFIRM_LINE = "This can't be undone."
    fun confirmReplies(count: Int) =
        "This message has $count thread ${if (count == 1) "reply" else "replies"}. Deleting it will also delete all replies."
    const val CONFIRM_DELETE = "Delete"
    const val REMOVAL_LINE = "Moderators can still see it, with the reason."
    const val CANCEL = "Cancel"
    const val REACTIONS_TITLE = "Reactions"
    const val NO_REACTIONS = "No reactions."
    fun more(count: Int) = "and $count more"
    const val DISMISS = "Dismiss"
    const val COULDNT_REACT = "Couldn't update the reaction. Try again."
    const val CANNOT_REACT = "You can't react in this channel"
    const val COULDNT_DELETE = "Couldn't delete the message. Try again."
    const val COULDNT_PIN = "Couldn't update the pin. Try again."
    const val COULDNT_FOLLOW = "Couldn't update the thread. Try again."
}
