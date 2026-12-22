// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.screens.ChatFace
import java.net.HttpURLConnection
import java.net.URI
import java.nio.file.Files
import java.util.concurrent.ConcurrentHashMap
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import app.semaphorechat.android.screens.ChatModel
import app.semaphorechat.android.screens.ChatText
import app.semaphorechat.android.screens.LandingAt
import uniffi.semaphore.ConnectionState
import uniffi.semaphore.CoreException
import uniffi.semaphore.Conversation
import uniffi.semaphore.MessageDraft
import uniffi.semaphore.SemaphoreCoreInterface
import uniffi.semaphore.SessionState
import uniffi.semaphore.WallClock
import uniffi.semaphore_mobile.MobileConfig
import uniffi.semaphore_mobile.SecretStore
import uniffi.semaphore_mobile.start

/**
 * The unread divider against the fake server (#1173): a channel with many unread opens around the
 * first of them and marks nothing read until the list has been seen; a few open at the newest; a
 * send or "Mark as read" takes the divider away.
 */
class UnreadFlowJvmTest {
    private val server: String? = System.getProperty("semaphore.fakeServer")
    private val channelId: String? = System.getProperty("semaphore.channelId")
    private val authorId: String? = System.getProperty("semaphore.authorId")

    private class MemorySecrets : SecretStore {
        val values = ConcurrentHashMap<String, String>()
        override fun load(key: String): String? = values[key]
        override fun save(key: String, value: String) {
            values[key] = value
        }
        override fun delete(key: String) {
            values.remove(key)
        }
    }

    private object Clock : WallClock {
        override fun nowMs(): ULong = System.currentTimeMillis().toULong()
    }

    private fun until(what: String, timeoutMs: Long = 15_000, condition: () -> Boolean) {
        val deadline = System.nanoTime() + timeoutMs * 1_000_000
        while (!condition()) {
            check(System.nanoTime() < deadline) { "timed out waiting for $what" }
            Thread.sleep(10)
        }
    }

    /**
     * Waits for a state of the chat that passes, and returns that one: reading `state` again could
     * return a later one.
     */
    private fun ConversationStore.await(what: String, condition: (ChatModel) -> Boolean): ChatModel {
        var last = state.value
        try {
            until(what) { state.value.also { last = it }.let(condition) }
        } catch (error: IllegalStateException) {
            throw IllegalStateException(
                "${error.message}; the chat was ${last.face}, landing ${last.landing}, ${last.unread}, ${last.messages.size} rows, " +
                    "at the newest: ${last.atLiveEdge}",
                error,
            )
        }
        return last
    }

    /** What the screen says once it has placed the list with the newest row in view. */
    private fun ConversationStore.seenNewest() = atNewest(state.value.landing, true)

    private fun ConversationStore.texts() = state.value.messages.map { m -> m.pieces.joinToString("") { it.text } }

    /** How many unread core counts in the channel. */
    private fun unread(core: SemaphoreCoreInterface): UInt =
        core.communities().flatMap { core.channels(it.id) }.firstOrNull { it.id == channelId }?.unreadCount ?: 0u

    /**
     * Waits for the server's receipt of a read mark. The divider goes when the mark is sent; until
     * the receipt, core still counts what was unread before, and the mark may yet reach the server
     * and zero what a test sets next.
     */
    private fun awaitReceipt(core: SemaphoreCoreInterface) = until("the read mark's receipt") { unread(core) == 0u }

    private fun post(name: String, body: String): String {
        val connection = URI("$server/__control/$name").toURL().openConnection() as HttpURLConnection
        connection.requestMethod = "POST"
        connection.doOutput = true
        connection.setRequestProperty("Content-Type", "application/json")
        connection.outputStream.use { it.write(body.toByteArray()) }
        assertEquals("$name answered", 200, connection.responseCode)
        val answer = connection.inputStream.use { it.readBytes().toString(Charsets.UTF_8) }
        connection.disconnect()
        return answer
    }

    private fun postAs(text: String, broadcast: Boolean = false) {
        post("advance_clock", """{"ms":1}""")
        post("post_as", """{"channelId":"$channelId","authorId":"$authorId","text":"$text","broadcast":$broadcast}""")
    }

    private fun setUnread(count: Int) = post("set_unread", """{"contextId":"$channelId","unreadCount":$count}""")

    /** How many `markAsRead`s the fake server has seen for the channel. */
    private fun readMarks(): Int =
        Regex("\"event\":\"markAsRead\"[^{}]*\"payload\":\\{[^{}]*\"$channelId\"").findAll(post("requests", "{}")).count()

    private fun signedIn(wrap: (SemaphoreCoreInterface) -> SemaphoreCoreInterface = { it }, test: (SemaphoreCoreInterface, CoreStore) -> Unit) {
        val pipe = EventPipe()
        val host = runBlocking {
            start(
                MobileConfig(
                    dataDir = Files.createTempDirectory("semaphore-unread").toFile().path,
                    userAgent = "Semaphore-Android/0.0.0 (JVM test)",
                    deviceName = "JVM unread test",
                    appVersion = "0.0.0",
                ),
                MemorySecrets(),
                Clock,
                pipe,
                null,
            )
        }
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
        try {
            val core = host.core()
            val store = CoreStore(wrap(core), scope, pipe.events)
            runBlocking { core.signIn(server!!, "me", "pw") }
            until("sign-in and the socket") {
                core.session() is SessionState.SignedIn && core.connection() == ConnectionState.CONNECTED
            }
            test(core, store)
        } finally {
            setUnread(0)
            pipe.close()
            scope.cancel()
            host.shutdown()
        }
    }

    @Test
    fun manyUnreadOpenAtTheFirstMarkNothingUntilSeenAndMarkAsReadClears() {
        assumeTrue("android.sh passes the fake server", server != null && channelId != null && authorId != null)
        // More than a page after the message last read.
        repeat(45) { postAs("unread $it") }
        setUnread(40)
        signedIn { core, store ->
            val chat = store.conversation(Conversation.Channel(channelId!!))
            chat.open()
            val state = chat.await("the rows around the first unread") { it.face == ChatFace.Ready && it.unread?.afterKey != null }
            assertFalse("opened into history, short of the newest", state.atLiveEdge)
            assertEquals(40, state.unread!!.count)
            val afterIndex = state.messages.indexOfFirst { it.key == state.unread!!.afterKey }
            assertEquals("unread 5", state.messages[afterIndex + 1].pieces.joinToString("") { it.text })

            // In front, the newest loaded row seen: a list short of the newest marks nothing. Then
            // "Mark as read": the divider goes at once, and the server hears that one mark only.
            val marksBefore = readMarks()
            chat.setShown(true)
            chat.seenNewest()
            chat.markAllRead()
            until("the divider gone") { chat.state.value.unread == null }
            until("the read mark") { readMarks() > marksBefore }
            assertEquals("only Mark as read's mark", marksBefore + 1, readMarks())
            chat.leave()
        }
    }

    @Test
    fun aFewUnreadOpenAtTheNewestAndSendingTakesTheDividerAway() {
        assumeTrue("android.sh passes the fake server", server != null && channelId != null && authorId != null)
        postAs("an older one")
        repeat(3) { postAs("fresh $it") }
        setUnread(3)
        signedIn { core, store ->
            val chat = store.conversation(Conversation.Channel(channelId!!))
            chat.open()
            val state = chat.await("the newest page with its divider") { it.face == ChatFace.Ready && it.unread?.afterKey != null }
            assertTrue(state.atLiveEdge)
            val afterIndex = state.messages.indexOfFirst { it.key == state.unread!!.afterKey }
            assertEquals(state.messages.size - 4, afterIndex)

            // Reading to the newest marks it read, and the divider stays while the channel is open.
            val marksBefore = readMarks()
            chat.setShown(true)
            chat.seenNewest()
            until("the read mark") { readMarks() > marksBefore }
            assertNotNull("the divider stays while the channel is open", chat.state.value.unread)

            runBlocking { core.sendMessage(Conversation.Channel(channelId), MessageDraft("hello", emptyList(), null, emptyList())) }
            until("the divider gone after a send") { chat.state.value.unread == null }
            assertNull(core.unreadMarker(Conversation.Channel(channelId)))
            chat.leave()
        }
    }

    /** Every state [chat] publishes from now on, to check none of them shows a stale divider. */
    private fun record(chat: ConversationStore, scope: CoroutineScope): MutableList<ChatModel> {
        val seen = java.util.Collections.synchronizedList(mutableListOf<ChatModel>())
        scope.launch { chat.state.collect { seen += it } }
        return seen
    }

    @Test
    fun openedAgainItLandsAtTheNewFirstUnreadOrStaysAtTheNewestWhenAllIsRead() {
        assumeTrue("android.sh passes the fake server", server != null && channelId != null && authorId != null)
        repeat(45) { postAs("first visit $it") }
        setUnread(40)
        signedIn { core, store ->
            val channel = Conversation.Channel(channelId!!)
            val chat = store.conversation(channel)
            chat.open()
            chat.await("the first visit's divider") { it.landing != 0L && it.unread?.afterKey != null }
            chat.markAllRead()
            chat.await("read") { it.unread == null }
            awaitReceipt(core)
            chat.leave()

            // Away, 30 more arrive: the next open lands at the first of them.
            repeat(30) { postAs("second visit $it", broadcast = true) }
            until("the 30 counted") { unread(core) == 30u }
            val states = record(chat, CoroutineScope(Dispatchers.Default + SupervisorJob()))
            chat.open()
            val second = chat.await("the second visit's landing") { it.landing != 0L && it.unread?.afterKey != null }
            val after = second.messages.indexOfFirst { it.key == second.unread!!.afterKey }
            assertEquals("second visit 0", second.messages[after + 1].pieces.joinToString("") { it.text })
            assertTrue("no divider shown before the open landed", states.toList().none { it.landing == 0L && it.unread != null })

            // Read down to the newest, away and back with nothing new: no divider, the newest rows.
            chat.markAllRead()
            until("read again") { chat.state.value.unread == null }
            chat.jump()
            until("at the newest") { chat.state.value.atLiveEdge }
            chat.leave()
            awaitReceipt(core)
            chat.open()
            val third = chat.await("the third visit's landing") { it.landing != 0L && it.landing != second.landing }
            assertNull(third.unread)
            assertTrue(third.atLiveEdge)
            assertEquals("second visit 29", third.messages.last().pieces.joinToString("") { it.text })
            chat.leave()
        }
    }

    @Test
    fun coveredAndBackKeepsThePlaceLeftAndBackLandsAtTheDividerAndNothingIsReadAboveTheNewest() {
        assumeTrue("android.sh passes the fake server", server != null && channelId != null && authorId != null)
        repeat(60) { postAs("history $it") }
        signedIn { core, store ->
            val channel = Conversation.Channel(channelId!!)
            val chat = store.conversation(channel)
            chat.open()
            chat.setShown(true)
            chat.await("the newest page") { it.landing != 0L && it.messages.isNotEmpty() }
            // Read to here, so a later visit has a message to draw the divider after.
            val unmarked = readMarks()
            chat.seenNewest()
            until("the first read mark") { readMarks() > unmarked }
            // Older rows, and the reader up among them.
            val page = chat.state.value.messages.size
            chat.loadOlder()
            chat.await("older rows") { it.messages.size > page && !it.loadingOlder }
            chat.atNewest(chat.state.value.landing, false)
            val before = chat.texts()
            val first = chat.state.value.landing

            // A thread, search or settings over it, and Back: the same rows, nothing moves.
            chat.cover()
            chat.setShown(true)
            chat.open()
            val back = chat.await("the return") { it.landing != first }
            assertEquals(LandingAt.Kept, back.landingAt)
            assertEquals(before, chat.texts())

            // Messages arrive while the reader is up there: nothing marks them read.
            chat.atNewest(back.landing, false)
            val marks = readMarks()
            postAs("arrived above", broadcast = true)
            chat.await("the message") { chat.texts().last() == "arrived above" }
            assertEquals("nothing marked before the bottom", marks, readMarks())

            // Another channel and back: a new visit, at the divider.
            chat.leave()
            assertTrue(chat.state.value.messages.isEmpty())
            until("counted as unread") { unread(core) > 0u }
            chat.open()
            chat.setShown(true)
            val again = chat.await("the new visit") { it.landing != 0L && it.unread?.afterKey != null }
            assertEquals(LandingAt.Unread, again.landingAt)
            val after = again.messages.indexOfFirst { it.key == again.unread!!.afterKey }
            assertEquals("arrived above", again.messages[after + 1].pieces.joinToString("") { it.text })
            assertEquals("nothing marked before the screen's word", marks, readMarks())
            chat.seenNewest()
            until("read at the bottom") { readMarks() > marks }
            chat.leave()
        }
    }

    @Test
    fun markAsReadThatFailsKeepsTheDividerAndSaysSo() {
        assumeTrue("android.sh passes the fake server", server != null && channelId != null && authorId != null)
        repeat(5) { postAs("refused $it") }
        setUnread(3)
        val refuse = java.util.concurrent.atomic.AtomicBoolean(true)
        signedIn(wrap = { core ->
            object : SemaphoreCoreInterface by core {
                override suspend fun markConversationRead(conversation: Conversation): Boolean {
                    if (refuse.get()) throw CoreException.Failed("offline")
                    return core.markConversationRead(conversation)
                }
            }
        }) { core, store ->
            val chat = store.conversation(Conversation.Channel(channelId!!))
            chat.open()
            chat.await("the divider") { it.landing != 0L && it.unread != null }
            chat.markAllRead()
            until("the problem said") { chat.state.value.actionProblem == ChatText.COULDNT_MARK_READ }
            assertNotNull("the divider stays", chat.state.value.unread)

            refuse.set(false)
            chat.dismissProblem()
            chat.markAllRead()
            until("the divider gone") { chat.state.value.unread == null }
            awaitReceipt(core)
            chat.leave()
        }
    }
}
