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
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import uniffi.semaphore.ConnectionState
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

    private fun postAs(text: String) {
        post("advance_clock", """{"ms":1}""")
        post("post_as", """{"channelId":"$channelId","authorId":"$authorId","text":"$text","broadcast":false}""")
    }

    private fun setUnread(count: Int) = post("set_unread", """{"contextId":"$channelId","unreadCount":$count}""")

    /** How many `markAsRead`s the fake server has seen for the channel. */
    private fun readMarks(): Int =
        Regex("\"event\":\"markAsRead\"[^{}]*\"payload\":\\{[^{}]*\"$channelId\"").findAll(post("requests", "{}")).count()

    private fun signedIn(test: (SemaphoreCoreInterface, CoreStore) -> Unit) {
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
            val store = CoreStore(core, scope, pipe.events)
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
            until("the rows around the first unread") {
                chat.state.value.face == ChatFace.Ready && chat.state.value.unread?.afterKey != null
            }
            val state = chat.state.value
            assertFalse("opened into history, short of the newest", state.atLiveEdge)
            assertEquals(40, state.unread!!.count)
            val afterIndex = state.messages.indexOfFirst { it.key == state.unread!!.afterKey }
            assertEquals("unread 5", state.messages[afterIndex + 1].pieces.joinToString("") { it.text })

            // In front, the newest loaded row seen: a list short of the newest marks nothing. Then
            // "Mark as read": the divider goes at once, and the server hears that one mark only.
            val marksBefore = readMarks()
            chat.setShown(true)
            chat.markSeen()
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
            until("the newest page with its divider") {
                chat.state.value.face == ChatFace.Ready && chat.state.value.unread?.afterKey != null
            }
            val state = chat.state.value
            assertTrue(state.atLiveEdge)
            val afterIndex = state.messages.indexOfFirst { it.key == state.unread!!.afterKey }
            assertEquals(state.messages.size - 4, afterIndex)

            // Reading to the newest marks it read, and the divider stays while the channel is open.
            val marksBefore = readMarks()
            chat.setShown(true)
            chat.markSeen()
            until("the read mark") { readMarks() > marksBefore }
            assertNotNull("the divider stays while the channel is open", chat.state.value.unread)

            runBlocking { core.sendMessage(Conversation.Channel(channelId), MessageDraft("hello", emptyList(), null, emptyList())) }
            until("the divider gone after a send") { chat.state.value.unread == null }
            assertNull(core.unreadMarker(Conversation.Channel(channelId)))
            chat.leave()
        }
    }
}
