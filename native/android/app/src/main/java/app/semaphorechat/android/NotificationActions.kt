// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.Bundle
import androidx.core.app.NotificationCompat
import androidx.core.app.RemoteInput
import kotlin.coroutines.cancellation.CancellationException
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import uniffi.semaphore.Conversation
import uniffi.semaphore.MessageDraft
import uniffi.semaphore.SendState

/**
 * What a notification's action is about: its conversation's tag (so it can update or withdraw
 * it), the tap (so a failure can still open it), the message it showed, and whose notification
 * it was ([owner]: the server and user it was posted for; null from an intent without one).
 */
data class ActionTarget(val tag: String, val tap: NotificationTap, val owner: PushOwner? = null) {
    /** Where a reply goes: the thread for a thread reply, else the conversation. */
    val replyTo: Conversation get() = tap.parentMessageId?.let { Conversation.Thread(it) } ?: tap.link.conversation

    /** What a read mark marks, with the message: a channel or a DM; a thread has no read state. */
    val readMark: Pair<Conversation, String>? get() {
        val message = tap.link.messageId ?: return null
        if (tap.parentMessageId != null) return null
        return when (val conversation = tap.link.conversation) {
            is Conversation.Channel, is Conversation.DirectMessage -> conversation to message
            is Conversation.Thread -> null
        }
    }
}

/** A notification action as [NotificationActionService] receives it. */
sealed interface NotificationAction {
    val target: ActionTarget

    data class Reply(override val target: ActionTarget, val text: String) : NotificationAction
    data class MarkRead(override val target: ActionTarget) : NotificationAction
}

/** A friend request notification's Accept or Decline. */
data class FriendAction(val friendshipId: String, val accept: Boolean, val owner: PushOwner?, val server: String? = null) {
    val tag: String get() = Servers.tag(server, friendRequestTag(friendshipId))
}

/**
 * The Reply and Mark as read actions' intents, and reading them back. The service is not
 * exported, so only this app's PendingIntents reach it; even so every id is checked as a tap's
 * ([TapExtras.tapOf]) and the tag must be the conversation's own.
 */
object NotificationActions {
    const val ACTION_REPLY = "app.semaphorechat.android.action.REPLY"
    const val ACTION_MARK_READ = "app.semaphorechat.android.action.MARK_READ"
    const val ACTION_ACCEPT_FRIEND = "app.semaphorechat.android.action.ACCEPT_FRIEND"
    const val ACTION_DECLINE_FRIEND = "app.semaphorechat.android.action.DECLINE_FRIEND"
    const val EXTRA_FRIENDSHIP = "semaphore.action.friendship"
    const val KEY_REPLY = "semaphore.reply"
    const val EXTRA_TAG = "semaphore.action.tag"
    const val EXTRA_SERVER = "semaphore.action.server"
    const val EXTRA_USER = "semaphore.action.user"

    /** The intent for [action] on the conversation [tag], with the tap's [extras] and whose it is. */
    fun intent(context: Context, action: String, tag: String, extras: Map<String, String>, owner: PushOwner): Intent =
        TapExtras.put(
            Intent(context, NotificationActionService::class.java)
                .setAction(action)
                // Distinct per conversation and action: `filterEquals` ignores extras.
                .setData(Uri.Builder().scheme("semaphore-action").authority(action.substringAfterLast('.')).path(tag).build())
                .putExtra(EXTRA_TAG, tag)
                .putExtra(EXTRA_SERVER, owner.server)
                .putExtra(EXTRA_USER, owner.userId),
            extras,
        )

    fun requestCode(action: String, tag: String): Int = "$action/$tag".hashCode()

    /** Reply: mutable, which a RemoteInput needs to carry the text back; explicit, so only this app's service gets it. */
    fun replyAction(context: Context, tag: String, extras: Map<String, String>, owner: PushOwner): NotificationCompat.Action {
        val mutable = if (Build.VERSION.SDK_INT >= 31) PendingIntent.FLAG_MUTABLE else 0
        val pending = PendingIntent.getForegroundService(
            context,
            requestCode(ACTION_REPLY, tag),
            intent(context, ACTION_REPLY, tag, extras, owner),
            mutable or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        val input = RemoteInput.Builder(KEY_REPLY).setLabel(context.getString(R.string.notify_reply_label)).build()
        return NotificationCompat.Action.Builder(R.drawable.ic_stat_semaphore, context.getString(R.string.notify_reply), pending)
            .addRemoteInput(input)
            .setSemanticAction(NotificationCompat.Action.SEMANTIC_ACTION_REPLY)
            .setShowsUserInterface(false)
            // No suggested replies: the system would read the conversation to make them.
            .setAllowGeneratedReplies(false)
            .build()
    }

    fun markReadAction(context: Context, tag: String, extras: Map<String, String>, owner: PushOwner): NotificationCompat.Action {
        val pending = PendingIntent.getForegroundService(
            context,
            requestCode(ACTION_MARK_READ, tag),
            intent(context, ACTION_MARK_READ, tag, extras, owner),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        return NotificationCompat.Action.Builder(R.drawable.ic_stat_semaphore, context.getString(R.string.notify_mark_read), pending)
            .setSemanticAction(NotificationCompat.Action.SEMANTIC_ACTION_MARK_AS_READ)
            .setShowsUserInterface(false)
            .build()
    }

    /** The intent for Accept or Decline on the request [friendshipId]. */
    fun friendIntent(context: Context, friendshipId: String, accept: Boolean, owner: PushOwner, server: String? = null): Intent {
        val action = if (accept) ACTION_ACCEPT_FRIEND else ACTION_DECLINE_FRIEND
        return Intent(context, NotificationActionService::class.java)
            .setAction(action)
            .setData(
                Uri.Builder().scheme("semaphore-action").authority(action.substringAfterLast('.'))
                    .path(Servers.tag(server, friendshipId)).build(),
            )
            .apply { server?.let { putExtra(TapExtras.SERVER, it) } }
            .putExtra(EXTRA_FRIENDSHIP, friendshipId)
            .putExtra(EXTRA_SERVER, owner.server)
            .putExtra(EXTRA_USER, owner.userId)
    }

    fun friendAction(context: Context, friendshipId: String, accept: Boolean, owner: PushOwner, server: String? = null): NotificationCompat.Action {
        val intent = friendIntent(context, friendshipId, accept, owner, server)
        val pending = PendingIntent.getForegroundService(
            context,
            requestCode(checkNotNull(intent.action), Servers.tag(server, friendRequestTag(friendshipId))),
            intent,
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        val label = context.getString(if (accept) R.string.notify_friend_accept else R.string.notify_friend_decline)
        return NotificationCompat.Action.Builder(R.drawable.ic_stat_semaphore, label, pending)
            .setShowsUserInterface(false)
            .build()
    }

    /** The friend request action an intent carries, or null when it isn't one or its id isn't sound. */
    fun parseFriend(action: String?, extras: Bundle?): FriendAction? {
        val accept = when (action) {
            ACTION_ACCEPT_FRIEND -> true
            ACTION_DECLINE_FRIEND -> false
            else -> return null
        }
        val id = extras?.getString(EXTRA_FRIENDSHIP)?.takeIf(TapExtras.UUID::matches) ?: return null
        val server = extras.getString(EXTRA_SERVER)
        val user = extras.getString(EXTRA_USER)
        val from = extras.getString(TapExtras.SERVER)
        if (from != null && !Servers.ID.matches(from)) return null
        return FriendAction(id, accept, if (server != null && user != null) PushOwner(server, user) else null, from)
    }

    /** The action an intent carries, or null when it isn't one of ours or its ids aren't sound. */
    fun parse(action: String?, extras: Bundle?, replyText: CharSequence?): NotificationAction? {
        val tag = extras?.getString(EXTRA_TAG) ?: return null
        val tap = TapExtras.tapOf(extras) ?: return null
        // The tag names the server the tap does; an older build's names none in either.
        if (tagOf(tap.link.conversation) != Servers.untagged(tag) || Servers.serverOf(tag) != tap.server) return null
        val server = extras.getString(EXTRA_SERVER)
        val user = extras.getString(EXTRA_USER)
        val target = ActionTarget(tag, tap, if (server != null && user != null) PushOwner(server, user) else null)
        return when (action) {
            ACTION_REPLY -> replyText?.toString()?.trim()?.takeIf { it.isNotEmpty() }?.let { NotificationAction.Reply(target, it) }
            ACTION_MARK_READ -> target.takeIf { it.readMark != null }?.let { NotificationAction.MarkRead(it) }
            else -> null
        }
    }

    fun parse(intent: Intent): NotificationAction? =
        parse(intent.action, intent.extras, RemoteInput.getResultsFromIntent(intent)?.getCharSequence(KEY_REPLY))

    /** Core's tag for a conversation (`commands/notify.rs::tag_for`). */
    fun tagOf(conversation: Conversation): String? = when (conversation) {
        is Conversation.Channel -> "channel:${conversation.id}"
        is Conversation.DirectMessage -> dmNotificationTag(conversation.id)
        is Conversation.Thread -> null
    }
}

/** What the action handler needs of core: a narrow seam, so the JVM test fakes it. */
interface ActionCore {
    /** Waits (bounded) for the session; false when there is none to act for. */
    suspend fun signedIn(): Boolean

    /** The signed-in user's id, or null. */
    fun userId(): String?

    /** Waits (bounded) for the socket, which a send and a read mark both go over. */
    suspend fun connected(): Boolean

    suspend fun send(conversation: Conversation, text: String): String

    fun sendState(nonce: String): SendState?

    suspend fun discardFailedSend(nonce: String)

    suspend fun markRead(conversation: Conversation, messageId: String)

    suspend fun answerFriendRequest(friendshipId: String, accept: Boolean)
}

/** What becomes of the notification after an action. */
interface ActionNotifier {
    /** The reply went: it shows in the conversation's notification, which no longer alerts. */
    fun replied(target: ActionTarget, text: String)

    /** It didn't: the notification says so and keeps the text, and a tap opens the conversation. */
    fun replyFailed(target: ActionTarget, text: String, why: ReplyFailure)

    /**
     * The conversation was read up to [messageId]: its notification goes, or, if newer messages
     * joined it meanwhile, it stays with only those.
     */
    fun readUpTo(tag: String, messageId: String)

    /** Another account's notification, or an answered request's: it goes. */
    fun withdraw(tag: String)

    /** Accept or Decline is on its way: the request's notification loses its buttons, silently. */
    fun friendRequestSending(action: FriendAction)

    /** It didn't go: the request's notification stays, says [text] and has its buttons again. */
    fun friendRequestFailed(action: FriendAction, text: String)
}

enum class ReplyFailure { NOT_SIGNED_IN, NOT_SENT }

/**
 * Carries out a notification's action through core: the reply is a normal send (its nonce, its
 * retries while the socket comes back, its failure), followed to the end with `send_state`
 * because no row is on screen to watch; Mark as read marks the notified message read.
 */
class NotificationActionHandler(
    private val core: suspend () -> ActionCore?,
    private val notifier: ActionNotifier,
    private val sendTimeoutMs: Long = SEND_TIMEOUT_MS,
    private val pollMs: Long = POLL_MS,
) {
    suspend fun handle(action: NotificationAction): Boolean = when (action) {
        is NotificationAction.Reply -> reply(action.target, action.text)
        is NotificationAction.MarkRead -> markRead(action.target)
    }

    /**
     * Accepts or declines the request. Its buttons go while that runs. Answered, or a refused
     * answer (403, 404, 409): the notification goes. Any other failure, or being cancelled, keeps
     * it with its buttons and says what happened.
     */
    suspend fun friend(action: FriendAction): Boolean = try {
        notifier.friendRequestSending(action)
        answer(action)
    } catch (cancelled: CancellationException) {
        withContext(NonCancellable) { notifier.friendRequestFailed(action, SHARE_NOT_CONNECTED) }
        throw cancelled
    }

    private suspend fun answer(action: FriendAction): Boolean {
        val core = try {
            coreFor(action.tag, action.owner)
        } catch (_: NotYours) {
            return false
        }
        if (core == null) {
            notifier.friendRequestFailed(action, SHARE_NOT_CONNECTED)
            return false
        }
        try {
            core.answerFriendRequest(action.friendshipId, action.accept)
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (failed: Exception) {
            val status = httpStatus(failed)
            if (status !in GONE) {
                // No status: no server answered.
                notifier.friendRequestFailed(action, if (status == null) SHARE_NOT_CONNECTED else SERVER_ERROR_FALLBACK)
                return false
            }
        }
        notifier.withdraw(action.tag)
        return true
    }

    /**
     * The signed-in core, if the notification is this session's: posted for the user signed in
     * now. One posted for another account (a session that never ended here, then a sign-in as
     * someone else), or with no owner, is withdrawn: acting on it would post or read as the wrong
     * person. Null also without a session.
     */
    private suspend fun coreFor(tag: String, owner: PushOwner?): ActionCore? {
        val core = core()?.takeIf { it.signedIn() } ?: return null
        if (owner == null || owner.userId != core.userId()) {
            notifier.withdraw(tag)
            throw NotYours()
        }
        return core
    }

    private class NotYours : Exception()

    /**
     * Sends [text] and reports how it ended on the notification. Cancelled before that (the
     * service timed out or was destroyed), it still says "Not sent" with the text, then rethrows.
     */
    suspend fun reply(target: ActionTarget, text: String): Boolean = try {
        sendReply(target, text)
    } catch (cancelled: CancellationException) {
        withContext(NonCancellable) { notifier.replyFailed(target, text, ReplyFailure.NOT_SENT) }
        throw cancelled
    }

    private suspend fun sendReply(target: ActionTarget, text: String): Boolean {
        val core = try {
            coreFor(target.tag, target.owner)
        } catch (_: NotYours) {
            return false
        }
        if (core == null) {
            notifier.replyFailed(target, text, ReplyFailure.NOT_SIGNED_IN)
            return false
        }
        val nonce = try {
            core.send(target.replyTo, text)
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (failed: Exception) {
            notifier.replyFailed(target, text, ReplyFailure.NOT_SENT)
            return false
        }
        // Pending while it waits for the socket or its ack; gone (null) once delivered; Failed if
        // not. Wrapped, so a delivered send's null isn't read as the timeout's.
        val end = withTimeoutOrNull(sendTimeoutMs) {
            var state = core.sendState(nonce)
            while (state is SendState.Pending) {
                delay(pollMs)
                state = core.sendState(nonce)
            }
            Settled(state)
        }
        val failed = end?.state as? SendState.Failed
        if (failed?.error?.code == SESSION_ENDED) {
            // The session ended before it settled: core cleared it, nothing to discard.
            notifier.replyFailed(target, text, ReplyFailure.NOT_SIGNED_IN)
            return false
        }
        if (end == null || failed != null) {
            // Nothing left to retry from: the notification keeps the text instead. Had the failed
            // attempt reached the server after all, its message still arrives as anyone's would.
            try {
                core.discardFailedSend(nonce)
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (_: Exception) {
            }
            notifier.replyFailed(target, text, ReplyFailure.NOT_SENT)
            return false
        }
        notifier.replied(target, text)
        return true
    }

    suspend fun markRead(target: ActionTarget): Boolean {
        val (conversation, message) = target.readMark ?: return false
        val core = try {
            coreFor(target.tag, target.owner)
        } catch (_: NotYours) {
            return false
        } ?: return false
        if (!core.connected()) return false
        return try {
            core.markRead(conversation, message)
            notifier.readUpTo(target.tag, message)
            true
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (failed: Exception) {
            false
        }
    }

    /** Where a send ended: [state] null is delivered. */
    private class Settled(val state: SendState?)

    companion object {
        /** A send that hasn't settled by now is reported as not sent. */
        const val SEND_TIMEOUT_MS = 60_000L
        const val POLL_MS = 250L

        /** The statuses of a refused answer: asking again would not change it. */
        private val GONE = setOf(403, 404, 409)

        /** Core's code for a send the session's end cleared (`send::session_ended`). */
        const val SESSION_ENDED = "SESSION_ENDED"
    }
}

/** [ActionCore] over the real core, signing in from the saved session if this process just started. */
class SemaphoreActionCore(private val core: uniffi.semaphore.SemaphoreCore) : ActionCore {
    override suspend fun signedIn(): Boolean = waitFor(SESSION_WAIT_MS) {
        when (core.session()) {
            is uniffi.semaphore.SessionState.SignedIn -> true
            // The restore that starts with the app is still running.
            uniffi.semaphore.SessionState.SignedOut, uniffi.semaphore.SessionState.SigningIn -> null
            else -> false
        }
    }

    override fun userId(): String? = (core.session() as? uniffi.semaphore.SessionState.SignedIn)?.me?.id

    override suspend fun connected(): Boolean = waitFor(SESSION_WAIT_MS) {
        if (core.connection() == uniffi.semaphore.ConnectionState.CONNECTED) true else null
    }

    override suspend fun send(conversation: Conversation, text: String): String =
        core.sendMessage(conversation, MessageDraft(text, emptyList(), null, emptyList()))

    override fun sendState(nonce: String): SendState? = core.sendState(nonce)

    override suspend fun discardFailedSend(nonce: String) = core.discardFailedSend(nonce)

    override suspend fun markRead(conversation: Conversation, messageId: String) = core.markRead(conversation, messageId)

    override suspend fun answerFriendRequest(friendshipId: String, accept: Boolean) =
        if (accept) core.acceptFriendRequest(friendshipId) else core.declineFriendRequest(friendshipId)

    /** Polls [check] until it says true or false, or [ms] pass (false). Null: not yet. */
    private suspend fun waitFor(ms: Long, check: () -> Boolean?): Boolean =
        withTimeoutOrNull(ms) {
            var answer = check()
            while (answer == null) {
                delay(NotificationActionHandler.POLL_MS)
                answer = check()
            }
            answer
        } ?: false

    companion object {
        const val SESSION_WAIT_MS = 30_000L
    }
}
