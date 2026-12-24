// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.async
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import kotlinx.coroutines.yield
import app.semaphorechat.android.screens.SERVER_ERROR_FALLBACK
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.semaphore.CoreException
import uniffi.semaphore.Conversation
import uniffi.semaphore.ErrorView
import uniffi.semaphore.MessageLink
import uniffi.semaphore.SendState

/**
 * [NotificationActionHandler] over a fake core: a reply is a core send followed to its end, a
 * failure keeps the text in the notification, Mark as read marks the notified message.
 */
class NotificationActionHandlerTest {
    private val channel = "0f6f0c1e-2f4a-4b31-9d6e-3c1a2b4c5d01"
    private val dm = "0f6f0c1e-2f4a-4b31-9d6e-3c1a2b4c5d02"
    private val message = "0f6f0c1e-2f4a-4b31-9d6e-3c1a2b4c5d03"
    private val parent = "0f6f0c1e-2f4a-4b31-9d6e-3c1a2b4c5d04"

    private val me = PushOwner("https://chat.example", "0f6f0c1e-2f4a-4b31-9d6e-3c1a2b4c5d05")

    private fun target(conversation: Conversation, parentMessageId: String? = null, owner: PushOwner? = me) = ActionTarget(
        NotificationActions.tagOf(conversation)!!,
        NotificationTap(MessageLink(null, conversation, message), parentMessageId),
        owner,
    )

    private class FakeCore(
        var signedIn: Boolean = true,
        var connected: Boolean = true,
        /** What `send_state` says, one answer per poll; the last repeats. */
        val states: MutableList<SendState?> = mutableListOf(null),
        val sendFails: Boolean = false,
        val answerFails: Exception? = null,
    ) : ActionCore {
        val answered = mutableListOf<Pair<String, Boolean>>()
        val sent = mutableListOf<Pair<Conversation, String>>()
        val discarded = mutableListOf<String>()
        val read = mutableListOf<Pair<Conversation, String>>()

        override suspend fun signedIn() = signedIn
        override fun userId(): String? = "0f6f0c1e-2f4a-4b31-9d6e-3c1a2b4c5d05".takeIf { signedIn }
        override suspend fun connected() = connected
        override suspend fun send(conversation: Conversation, text: String): String {
            if (sendFails) throw IllegalStateException("refused")
            sent += conversation to text
            return "nonce-1"
        }
        override fun sendState(nonce: String): SendState? =
            if (states.size > 1) states.removeAt(0) else states.first()
        override suspend fun discardFailedSend(nonce: String) {
            discarded += nonce
        }
        override suspend fun markRead(conversation: Conversation, messageId: String) {
            read += conversation to messageId
        }
        override suspend fun answerFriendRequest(friendshipId: String, accept: Boolean) {
            answerFails?.let { throw it }
            answered += friendshipId to accept
        }
    }

    private class Recorder : ActionNotifier {
        val log = mutableListOf<String>()
        override fun replied(target: ActionTarget, text: String) {
            log += "replied ${target.tag} $text"
        }
        override fun replyFailed(target: ActionTarget, text: String, why: ReplyFailure) {
            log += "failed ${target.tag} $text $why"
        }
        override fun readUpTo(tag: String, messageId: String) {
            log += "read $tag up to $messageId"
        }
        override fun withdraw(tag: String) {
            log += "withdrew $tag"
        }
        override fun friendRequestSending(action: FriendAction) {
            log += "friend sending ${action.tag}"
        }
        override fun friendRequestFailed(action: FriendAction, text: String) {
            log += "friend failed ${action.tag} $text"
        }
    }

    private fun handler(core: ActionCore?, notifier: ActionNotifier, timeout: Long = 5_000) =
        NotificationActionHandler({ core }, notifier, sendTimeoutMs = timeout, pollMs = 1)

    @Test
    fun aReplyIsSentFollowedToDeliveryAndShownInTheNotification() = runBlocking {
        val core = FakeCore(states = mutableListOf(SendState.Pending, SendState.Pending, null))
        val notifier = Recorder()
        val target = target(Conversation.Channel(channel))
        assertTrue(handler(core, notifier).handle(NotificationAction.Reply(target, "on my way")))
        assertEquals(listOf(Conversation.Channel(channel) to "on my way"), core.sent)
        assertEquals(listOf("replied channel:$channel on my way"), notifier.log)
        assertTrue(core.discarded.isEmpty())
    }

    @Test
    fun aThreadRepliesReplyGoesToTheThread() = runBlocking {
        val core = FakeCore()
        handler(core, Recorder()).reply(target(Conversation.Channel(channel), parent), "agreed")
        assertEquals(Conversation.Thread(parent), core.sent.single().first)
    }

    @Test
    fun aFailedSendIsDiscardedAndTheTextKeptInTheNotification() = runBlocking {
        val failed = SendState.Failed(ErrorView("FORBIDDEN", "You can't send messages here", false, null))
        val core = FakeCore(states = mutableListOf(SendState.Pending, failed))
        val notifier = Recorder()
        assertFalse(handler(core, notifier).reply(target(Conversation.DirectMessage(dm)), "hello?"))
        assertEquals(listOf("nonce-1"), core.discarded)
        assertEquals(listOf("failed dm:$dm hello? NOT_SENT"), notifier.log)
    }

    @Test
    fun aSendThatNeverSettlesIsReportedNotSent() = runBlocking {
        val core = FakeCore(states = mutableListOf(SendState.Pending))
        val notifier = Recorder()
        assertFalse(handler(core, notifier, timeout = 50).reply(target(Conversation.DirectMessage(dm)), "anyone?"))
        assertEquals(listOf("nonce-1"), core.discarded)
        assertEquals(listOf("failed dm:$dm anyone? NOT_SENT"), notifier.log)
    }

    @Test
    fun aRefusedSendAndNoSessionAreFailuresToo() = runBlocking {
        val refused = Recorder()
        assertFalse(handler(FakeCore(sendFails = true), refused).reply(target(Conversation.DirectMessage(dm)), "x"))
        assertEquals(listOf("failed dm:$dm x NOT_SENT"), refused.log)

        val signedOut = Recorder()
        val core = FakeCore(signedIn = false)
        assertFalse(handler(core, signedOut).reply(target(Conversation.DirectMessage(dm)), "x"))
        assertEquals(listOf("failed dm:$dm x NOT_SIGNED_IN"), signedOut.log)
        assertTrue("nothing sent without a session", core.sent.isEmpty())

        val noCore = Recorder()
        assertFalse(handler(null, noCore).reply(target(Conversation.DirectMessage(dm)), "x"))
        assertEquals(listOf("failed dm:$dm x NOT_SIGNED_IN"), noCore.log)
    }

    @Test
    fun markAsReadMarksTheNotifiedMessageAndWithdrawsTheNotification() = runBlocking {
        val core = FakeCore()
        val notifier = Recorder()
        assertTrue(handler(core, notifier).handle(NotificationAction.MarkRead(target(Conversation.DirectMessage(dm)))))
        assertEquals(listOf(Conversation.DirectMessage(dm) to message), core.read)
        assertEquals(listOf("read dm:$dm up to $message"), notifier.log)
    }

    @Test
    fun aReplyTheSessionsEndClearedIsNotShownAsDelivered() = runBlocking {
        val ended = SendState.Failed(ErrorView(NotificationActionHandler.SESSION_ENDED, "Not sent: the session ended", false, null))
        val core = FakeCore(states = mutableListOf(SendState.Pending, ended))
        val notifier = Recorder()
        assertFalse(handler(core, notifier).reply(target(Conversation.DirectMessage(dm)), "still there?"))
        assertEquals(listOf("failed dm:$dm still there? NOT_SIGNED_IN"), notifier.log)
        assertTrue("core already dropped it", core.discarded.isEmpty())
    }

    @Test
    fun aCancelledReplyStillSaysNotSentWithItsTextAndStaysCancelled() = runBlocking {
        val polled = CompletableDeferred<Unit>()
        val core = object : ActionCore by FakeCore() {
            override fun sendState(nonce: String): SendState? {
                polled.complete(Unit)
                return SendState.Pending
            }
        }
        val notifier = Recorder()
        val reply = async { handler(core, notifier, timeout = 60_000).reply(target(Conversation.DirectMessage(dm)), "brb") }
        polled.await()
        reply.cancel()
        val outcome = runCatching { reply.await() }
        assertTrue("the cancellation is rethrown, not swallowed", outcome.exceptionOrNull() is CancellationException)
        assertEquals(listOf("failed dm:$dm brb NOT_SENT"), notifier.log)
    }

    @Test
    fun aCancelledMarkAsReadIsRethrown() = runBlocking {
        val started = CompletableDeferred<Unit>()
        val core = object : ActionCore by FakeCore() {
            override suspend fun markRead(conversation: Conversation, messageId: String) {
                started.complete(Unit)
                CompletableDeferred<Unit>().await()
            }
        }
        val notifier = Recorder()
        val mark = async { handler(core, notifier).markRead(target(Conversation.DirectMessage(dm))) }
        started.await()
        mark.cancel()
        assertTrue(runCatching { mark.await() }.exceptionOrNull() is CancellationException)
        assertTrue(notifier.log.isEmpty())
    }

    @Test
    fun anotherAccountsReplyOrReadMarkDoesNothingAndItsNotificationGoes() = runBlocking {
        val core = FakeCore()
        val notifier = Recorder()
        val theirs = PushOwner("https://chat.example", "0f6f0c1e-2f4a-4b31-9d6e-3c1a2b4c5d06")
        assertFalse(handler(core, notifier).reply(target(Conversation.Channel(channel), owner = theirs), "as whom?"))
        assertFalse(handler(core, notifier).markRead(target(Conversation.Channel(channel), owner = theirs)))
        // An intent saying nobody's: refused too.
        assertFalse(handler(core, notifier).reply(target(Conversation.Channel(channel), owner = null), "x"))
        assertTrue("nothing sent", core.sent.isEmpty())
        assertTrue("nothing marked", core.read.isEmpty())
        assertEquals(List(3) { "withdrew channel:$channel" }, notifier.log)
    }

    @Test
    fun markAsReadNeedsTheSocketAndLeavesTheNotificationOtherwise() = runBlocking {
        val core = FakeCore(connected = false)
        val notifier = Recorder()
        assertFalse(handler(core, notifier).markRead(target(Conversation.Channel(channel))))
        assertTrue(core.read.isEmpty())
        assertTrue(notifier.log.isEmpty())
    }

    @Test
    fun aThreadReplyHasNoReadMarkToSet() = runBlocking {
        val core = FakeCore()
        assertFalse(handler(core, Recorder()).markRead(target(Conversation.Channel(channel), parent)))
        assertTrue(core.read.isEmpty())
    }

    private val friendship = "0f6f0c1e-2f4a-4b31-9d6e-3c1a2b4c5d06"
    private val friendTag = "friend-request:$friendship"
    private val sending = "friend sending $friendTag"

    private fun answer(core: ActionCore?, accept: Boolean = true, owner: PushOwner? = me): Pair<Boolean, List<String>> {
        val notifier = Recorder()
        val done = runBlocking { handler(core, notifier).friend(FriendAction(friendship, accept, owner)) }
        return done to notifier.log
    }

    @Test
    fun acceptAndDeclineAnswerTheRequestAndRemoveItsNotification() {
        listOf(true, false).forEach { accept ->
            val core = FakeCore()
            assertEquals(true to listOf(sending, "withdrew $friendTag"), answer(core, accept))
            assertEquals(listOf(friendship to accept), core.answered)
        }
    }

    @Test
    fun aRequestNoLongerPendingIsRemoved() {
        listOf(
            CoreException.Server("NOT_FOUND", 404u, "Friend request not found", false, null),
            CoreException.Server("CONFLICT", 409u, "Friend request is not pending", false, null),
            CoreException.Server("FORBIDDEN", 403u, "Not yours", false, null),
        ).forEach {
            val core = FakeCore(answerFails = it)
            assertEquals(true to listOf(sending, "withdrew $friendTag"), answer(core))
        }
    }

    @Test
    fun anotherFailureKeepsItWithTheSharedText() {
        val core = FakeCore(answerFails = CoreException.Server("INTERNAL", 500u, "boom", true, null))
        assertEquals(false to listOf(sending, "friend failed $friendTag $SERVER_ERROR_FALLBACK"), answer(core))
    }

    @Test
    fun withNoAnswerFromAServerItSaysItCouldNotBeSent() {
        val couldNotSend = false to listOf(sending, "friend failed $friendTag $SHARE_NOT_CONNECTED")
        assertEquals(couldNotSend, answer(FakeCore(answerFails = IllegalStateException("offline"))))
        assertEquals(couldNotSend, answer(FakeCore(signedIn = false)))
        assertEquals(couldNotSend, answer(null))
    }

    @Test
    fun theButtonsGoBeforeTheAnswerIsSentAndComeBackWhenCancelled() = runBlocking {
        val notifier = Recorder()
        val waiting = CompletableDeferred<Unit>()
        val action = FriendAction(friendship, true, me)
        val running = async { NotificationActionHandler({ waiting.await(); null }, notifier).friend(action) }
        withTimeout(5_000) { while (notifier.log.isEmpty() && running.isActive) yield() }
        assertEquals("before core is there", listOf(sending), notifier.log.toList())
        running.cancel()
        running.join()
        assertEquals(listOf(sending, "friend failed $friendTag $SHARE_NOT_CONNECTED"), notifier.log)
    }

    @Test
    fun anotherAccountsRequestIsWithdrawnAndNotAnswered() {
        listOf(null, me.copy(userId = "0f6f0c1e-2f4a-4b31-9d6e-3c1a2b4c5d99")).forEach { owner ->
            val core = FakeCore()
            assertEquals(false to listOf(sending, "withdrew $friendTag"), answer(core, owner = owner))
            assertTrue(core.answered.isEmpty())
        }
    }
}
