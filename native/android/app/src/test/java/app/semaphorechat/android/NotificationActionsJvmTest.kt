// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import java.net.HttpURLConnection
import java.net.URI
import java.nio.file.Files
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.CopyOnWriteArrayList
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import uniffi.semaphore.ConnectionState
import uniffi.semaphore.Conversation
import uniffi.semaphore.CoreEvent
import uniffi.semaphore.CoreListener
import uniffi.semaphore.ListOp
import uniffi.semaphore.MessageLink
import uniffi.semaphore.MessageRow
import uniffi.semaphore.SemaphoreCore
import uniffi.semaphore.SessionState
import uniffi.semaphore.WallClock
import uniffi.semaphore_mobile.MobileConfig
import uniffi.semaphore_mobile.MobileHost
import uniffi.semaphore_mobile.SecretStore
import uniffi.semaphore_mobile.start

/**
 * A notification's Reply and Mark as read through the real core (the host build of
 * libsemaphore_mobile.so) against semaphore-fake-server, from a suspended core as the app's is
 * in the background: the reply is a core send with its nonce, followed to delivery with
 * `send_state`; the read mark goes over the socket. native/scripts/android.sh passes the server.
 */
class NotificationActionsJvmTest {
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

    private class Recorder : CoreListener {
        val events = CopyOnWriteArrayList<CoreEvent>()
        override fun onEvent(event: CoreEvent) {
            events.add(event)
        }

        fun rows(conversation: Conversation): List<MessageRow> = events.flatMap { event ->
            if (event !is CoreEvent.MessagesChanged || event.conversation != conversation) return@flatMap emptyList()
            event.ops.flatMap { op ->
                when (op) {
                    is ListOp.Reset -> op.rows
                    is ListOp.Insert -> op.rows
                    is ListOp.Replace -> op.rows
                    else -> emptyList()
                }
            }
        }
    }

    private class Notified : ActionNotifier {
        override fun friendRequestSending(action: FriendAction) = Unit
        override fun friendRequestFailed(action: FriendAction, text: String) = Unit
        val log = CopyOnWriteArrayList<String>()
        override fun replied(target: ActionTarget, text: String) {
            log += "replied $text"
        }
        override fun replyFailed(target: ActionTarget, text: String, why: ReplyFailure) {
            log += "failed $text $why"
        }
        override fun withdraw(tag: String) {
            log += "refused $tag"
        }
        override fun readUpTo(tag: String, messageId: String) {
            log += "withdrew $tag"
        }
    }

    private object Clock : WallClock {
        override fun nowMs(): ULong = System.currentTimeMillis().toULong()
    }

    private fun until(what: String, condition: () -> Boolean) {
        val deadline = System.nanoTime() + 10_000_000_000L
        while (!condition()) {
            check(System.nanoTime() < deadline) { "timed out waiting for $what" }
            Thread.sleep(10)
        }
    }

    private fun launch(events: Recorder): MobileHost = runBlocking {
        start(
            MobileConfig(
                dataDir = Files.createTempDirectory("semaphore-actions").toFile().path,
                userAgent = "Semaphore-Android/0.0.0 (JVM test)",
                deviceName = "JVM test",
                appVersion = "0.0.0",
            ),
            MemorySecrets(),
            Clock,
            events,
            null,
        )
    }

    private fun postAs(channel: String, author: String, text: String) {
        val connection = URI("$server/__control/post_as").toURL().openConnection() as HttpURLConnection
        connection.requestMethod = "POST"
        connection.doOutput = true
        connection.setRequestProperty("Content-Type", "application/json")
        connection.outputStream.use { it.write("""{"channelId":"$channel","authorId":"$author","text":"$text"}""".toByteArray()) }
        assertEquals(200, connection.responseCode)
        connection.disconnect()
    }

    /** The core as the service gets it: suspended in the background, resumed for the action. */
    private fun handlerOver(core: SemaphoreCore, notified: Notified) = NotificationActionHandler(
        core = {
            core.resume()
            SemaphoreActionCore(core)
        },
        notifier = notified,
    )

    @Test
    fun aReplyFromASuspendedCoreIsDeliveredAndMarkAsReadMarksTheMessage() {
        assumeTrue("android.sh passes the fake server", server != null)
        val events = Recorder()
        val host = launch(events)
        val core = host.core()
        runBlocking { core.signIn(server!!, "me", "pw") }
        until("sign-in") { core.session() is SessionState.SignedIn }
        until("the socket") { core.connection() == ConnectionState.CONNECTED }

        val channel = Conversation.Channel(channelId!!)
        runBlocking { core.openConversation(channel) }
        postAs(channelId, authorId!!, "lunch at noon?")
        until("the message") { events.rows(channel).any { it.display == "lunch at noon?" && it.id != null } }
        val messageId = events.rows(channel).first { it.display == "lunch at noon?" && it.id != null }.id!!

        // The app went to the background.
        core.suspend()
        assertEquals(ConnectionState.SUSPENDED, core.connection())

        val me = (core.session() as SessionState.SignedIn).me.id
        val target = ActionTarget("channel:$channelId", NotificationTap(MessageLink(null, channel, messageId), null), PushOwner(server!!, me))
        val notified = Notified()
        val handler = handlerOver(core, notified)
        assertTrue(runBlocking { handler.reply(target, "on my way") })
        assertEquals(listOf("replied on my way"), notified.log)
        // The server has it: the conversation shows the settled message (an id, not a pending row).
        until("the delivered reply") { events.rows(channel).any { it.display == "on my way" && it.id != null } }

        core.suspend()
        assertTrue(runBlocking { handler.markRead(target) })
        assertEquals(listOf("replied on my way", "withdrew channel:$channelId"), notified.log)

        // A Reply left over from another account's session sends nothing as this one.
        val stale = target.copy(owner = PushOwner(server!!, "0f6f0c1e-2f4a-4b31-9d6e-3c1a2b4c5d77"))
        assertFalse(runBlocking { handler.reply(stale, "posted as whom?") })
        assertEquals("refused channel:$channelId", notified.log.last())
        // A send would have put its pending row in at once.
        assertTrue("nothing sent", events.rows(channel).none { it.display == "posted as whom?" })
        host.shutdown()
    }
}
