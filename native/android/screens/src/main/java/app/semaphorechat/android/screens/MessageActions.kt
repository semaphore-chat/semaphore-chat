// Semaphore Chat's Android screens. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens

/** The pin action a message offers, if any. */
enum class PinAction { Pin, Unpin }

/**
 * What the actions sheet offers for one message (the web's `getMessageActionModel` and
 * `useMessagePermissions`, without Reply and Edit, which come later).
 */
data class MessageActionsModel(
    val canReact: Boolean,
    val canCopy: Boolean,
    val canDelete: Boolean,
    val pin: PinAction?,
    val seeReactions: Boolean,
) {
    val any: Boolean get() = canReact || canCopy || canDelete || pin != null || seeReactions
}

/**
 * Who may do what to [message]. Nothing on a message still sending or not sent (it has no id the
 * server knows) and nothing on a removed one. Delete: the author's own, or in a channel with
 * the right to remove others'. Pin and Unpin: channels only, each behind its own right; a DM
 * has no pins. Null when there is nothing to offer, so a long press opens nothing.
 */
fun messageActions(message: ChatMessage, rights: MessageRights): MessageActionsModel? {
    if (message.removed) return null
    val sent = message.state == MessageState.Sent && message.id != null
    val model = MessageActionsModel(
        canReact = sent && rights.canReact,
        canCopy = message.state != MessageState.Pending && message.copyText.isNotEmpty(),
        canDelete = sent && (message.mine || (!rights.inDm && rights.removeAny)),
        pin = when {
            !sent || rights.inDm -> null
            message.pinned -> PinAction.Unpin.takeIf { rights.unpin }
            else -> PinAction.Pin.takeIf { rights.pin }
        },
        seeReactions = message.reactions.any { it.count > 0 },
    )
    return model.takeIf { it.any }
}

/** The actions sheet's texts, shared with the tests (the web's labels). */
object MessageActionText {
    const val TITLE = "Message"
    fun title(author: String) = "Message from $author"
    fun react(name: String) = "React with $name"
    const val MORE_REACTIONS = "More reactions"
    const val COPY = "Copy message content"
    const val COPIED = "Message copied"
    const val DELETE = "Delete message"
    const val PIN = "Pin message"
    const val UNPIN = "Unpin message"
    const val SEE_REACTIONS = "See reactions"
    const val CONFIRM_TITLE = "Delete message?"
    const val CONFIRM_LINE = "This can't be undone."
    fun confirmReplies(count: Int) =
        "This message has $count thread ${if (count == 1) "reply" else "replies"}. Deleting it will also delete all replies."
    const val CONFIRM_DELETE = "Delete"
    const val CANCEL = "Cancel"
    const val REACTIONS_TITLE = "Reactions"
    fun more(count: Int) = "and $count more"
    const val DISMISS = "Dismiss"
    const val COULDNT_REACT = "Couldn't update the reaction. Try again."
    const val COULDNT_DELETE = "Couldn't delete the message. Try again."
    const val COULDNT_PIN = "Couldn't update the pin. Try again."
    const val QUICK_SHOWN = 6

    /** What a quick reaction is called, for the button's name ("React with thumbs up"). */
    fun emojiName(emoji: String): String = when (emoji) {
        "👍" -> "thumbs up"
        "👎" -> "thumbs down"
        "❤️" -> "heart"
        "😂" -> "laughing"
        "😮" -> "surprised"
        "😢" -> "sad"
        "😡" -> "angry"
        "👏" -> "clapping"
        "🎉" -> "party"
        else -> emoji
    }
}
