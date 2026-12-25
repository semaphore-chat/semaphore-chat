// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.screens.ChatFace
import app.semaphorechat.android.screens.ChatModel
import java.util.Collections
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.channels.ChannelResult
import kotlinx.coroutines.channels.ReceiveChannel
import kotlinx.coroutines.job
import kotlinx.coroutines.launch
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.semaphore.ConnectionState
import uniffi.semaphore.Conversation
import uniffi.semaphore.CoreEvent
import uniffi.semaphore.CoreListener
import uniffi.semaphore.Landing
import uniffi.semaphore.ListOp
import uniffi.semaphore.MessageRow
import uniffi.semaphore.SegKind
import uniffi.semaphore.SemaphoreCore
import uniffi.semaphore.SemaphoreCoreInterface
import uniffi.semaphore.SendState
import uniffi.semaphore.SessionState
import uniffi.semaphore.TextSeg
import uniffi.semaphore.TextStyle
import uniffi.semaphore.UnreadMarker
import uniffi.semaphore.UserView
import uniffi.semaphore.ViewKey
import uniffi.semaphore.WallClock

/**
 * A command's result is applied after the rows core sent before the command returned, wherever in
 * the collector's drain the two arrive (#1319). They used to swap when both came between its look
 * at the events and its look at the requests: an opened channel was then "ready" with no rows (its
 * empty state, on screen), or placed from the last visit's. [EventsThenResult] makes exactly that
 * happen.
 */
class CoreStoreCommandOrderJvmTest {
    private object Clock : WallClock {
        override fun nowMs(): ULong = System.currentTimeMillis().toULong()
    }

    /** Nothing reaches this core's own listener: the test pushes the events it means to. */
    private object Quiet : CoreListener {
        override fun onEvent(event: CoreEvent) = Unit
    }

    private fun until(what: String, condition: () -> Boolean) {
        val deadline = System.nanoTime() + 15_000_000_000
        while (!condition()) {
            check(System.nanoTime() < deadline) { "timed out waiting for $what" }
            Thread.sleep(2)
        }
    }

    /** Core's events; [onEmpty] runs once, right after the collector was told that none wait. */
    private class EventsThenResult(private val events: ReceiveChannel<CoreEvent>) : ReceiveChannel<CoreEvent> by events {
        @Volatile
        var onEmpty: (() -> Unit)? = null

        override fun tryReceive(): ChannelResult<CoreEvent> {
            val result = events.tryReceive()
            if (result.isFailure) onEmpty?.let { onEmpty = null; it() }
            return result
        }
    }

    private fun row(seq: Long, visit: String): MessageRow {
        val text = "$visit $seq"
        return MessageRow(
            seq = seq, id = "$visit-$seq", clientNonce = null, author = UserView("u-a", "a", "A", null), sentAtMs = seq * 1000,
            edited = false, mine = false, editPending = false, removed = false, removedBy = null, removedReason = null,
            display = text,
            segs = listOf(
                TextSeg(text.length.toUInt(), SegKind.Text, TextStyle(bold = false, italic = false, strikethrough = false, code = false)),
            ),
            attachments = emptyList(), reactions = emptyList(), replyCount = 0u, lastReplyAtMs = null, replyTo = null,
            linkPreviews = emptyList(), gif = null, pinned = false, pinnedBy = null, pinnedAtMs = null, webhook = null,
            sendState = SendState.Sent, pendingAttachments = 0u, uploads = emptyList(), revision = 0u, authorName = "A", mentionsMe = false,
        )
    }

    @Test
    fun anOpenThatReturnsWhileTheCollectorDrainsLandsWithItsRows() {
        val channel = Conversation.Channel("t-order")
        val pipe = EventPipe()
        val events = EventsThenResult(pipe.events)
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
        val watching = CoroutineScope(SupervisorJob() + Dispatchers.Unconfined)
        var opened = CompletableDeferred<Unit>()
        var marker: UnreadMarker? = null
        var landings = 0uL

        val core = object : SemaphoreCoreInterface by SemaphoreCore(Clock, Quiet) {
            override fun session(): SessionState = SessionState.SignedIn(me = UserView("u-me", "me", "Me", null))
            override fun connection(): ConnectionState = ConnectionState.CONNECTED
            override fun unreadMarker(conversation: Conversation): UnreadMarker? = marker
            override suspend fun openConversationUnread(conversation: Conversation) = opened.await()
        }

        val store = CoreStore(core, scope, events)
        try {
            val chat = store.conversation(channel)
            val seen = Collections.synchronizedList(mutableListOf<ChatModel>())
            watching.launch { chat.state.collect { seen += it } }

            fun visit(name: String) {
                val idle = scope.coroutineContext.job.children.count { it.isActive }
                opened = CompletableDeferred()
                chat.open()
                until("the open on its way") { scope.coroutineContext.job.children.count { it.isActive } == idle + 1 }
                events.onEmpty = {
                    // Core's order: the rows (and the divider with them), the landing, then the return.
                    marker = UnreadMarker("$name-2", 2L, 1u, 0u)
                    pipe.onEvent(CoreEvent.MessagesChanged(channel, listOf(ListOp.Reset((1L..3L).map { row(it, name) }))))
                    pipe.onEvent(CoreEvent.Landed(channel, ++landings, Landing.Unread(2L)))
                    opened.complete(Unit)
                    // Its result is queued for the collector once its coroutine has ended.
                    until("the open's result queued") { scope.coroutineContext.job.children.count { it.isActive } == idle }
                }
                // Any event: the collector takes it, then looks for more.
                pipe.onEvent(CoreEvent.ViewChanged(ViewKey.Rail))
                until("$name landed") { chat.state.value.landing == landings.toLong() && chat.state.value.messages.firstOrNull()?.id == "$name-1" }
            }

            visit("first")
            visit("second")

            // From the first open on (before it, the state is the store's empty one).
            val states = seen.toList().dropWhile { it.landing != 0L }
            assertTrue("a ready chat with no rows was shown", states.none { it.face == ChatFace.Ready && it.messages.isEmpty() })
            // The list places itself once per landing: the first state of each must hold its rows.
            val landed = states.filter { it.landing != 0L }.distinctBy { it.landing }.map { it.messages.firstOrNull()?.id }
            assertEquals(listOf("first-1", "second-1"), landed)
        } finally {
            pipe.close()
            scope.cancel()
            watching.cancel()
        }
    }
}
