// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import app.semaphorechat.android.screens.ChatFace
import app.semaphorechat.android.screens.ChatMessage
import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.MessageState
import app.semaphorechat.android.screens.Route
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
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import uniffi.semaphore.Conversation
import uniffi.semaphore.WallClock
import uniffi.semaphore_mobile.MobileConfig
import uniffi.semaphore_mobile.SecretStore
import uniffi.semaphore_mobile.start

/**
 * DM "Seen by" (#1173) through ConversationStore and the real core against semaphore-fake-server's
 * showcase: a message of mine nobody has read has no line; the peer reading it (their
 * `readReceiptUpdated`, live) names them under it; my next message takes the line until they read
 * that one too; a channel never has one. Uses gracie's DM, which no other JVM test touches.
 */
class DmSeenByJvmTest {
    private val server: String? = System.getProperty("semaphore.fakeServer")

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

    private class MemoryLastCommunity : LastCommunity {
        val values = ConcurrentHashMap<String, String>()
        override fun get(server: String): String? = values[server]
        override fun set(server: String, communityId: String) {
            values[server] = communityId
        }
    }

    private object Clock : WallClock {
        override fun nowMs(): ULong = System.currentTimeMillis().toULong()
    }

    private val timeoutMs: Long = if (System.getenv("CI") == "true") 60_000 else 15_000

    private fun until(what: String, detail: () -> String = { "" }, condition: () -> Boolean) {
        val deadline = System.nanoTime() + timeoutMs * 1_000_000
        while (!condition()) {
            check(System.nanoTime() < deadline) { "timed out waiting for $what ${detail()}" }
            Thread.sleep(10)
        }
    }

    private fun control(name: String, body: String) {
        val connection = URI("$server/__control/$name").toURL().openConnection() as HttpURLConnection
        connection.requestMethod = "POST"
        connection.doOutput = true
        connection.setRequestProperty("Content-Type", "application/json")
        connection.outputStream.use { it.write(body.toByteArray()) }
        assertEquals("$name answered", 200, connection.responseCode)
        connection.disconnect()
    }

    private fun words(message: ChatMessage) = message.pieces.joinToString("") { it.text }

    @Test
    fun aPeersReadNamesThemUnderMyNewestMessageLive() {
        assumeTrue("android.sh passes the fake server", server != null)
        val url = server!!
        val pipe = EventPipe()
        val host = runBlocking {
            start(
                MobileConfig(Files.createTempDirectory("semaphore-seen").toFile().path, "Semaphore-Android/0.0.0 (JVM test)", "JVM seen-by test", "0.0.0"),
                MemorySecrets(),
                Clock,
                pipe,
                null,
            )
        }
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
        val core = host.core()
        val store = CoreStore(core, scope, pipe.events)
        val model = AppModel(core, store, scope, MemoryLastCommunity(), host.lastServer())
        try {
            runBlocking { core.signIn(url, "me", "pw") }
            until("the signed-in Lounge") { (model.navigator.top as? Route.Community)?.id != null }

            model.openInbox()
            until("the inbox's DMs") { store.inbox.state.value.dms is Load.Ready }
            val grace = (store.inbox.state.value.dms as Load.Ready).value.first { !it.isGroup && it.people.single().name == "gracie" }
            val graceId = grace.people.single().id

            model.openDm(grace.id)
            val chat = model.dmChat(grace.id)
            chat.open()
            until("the conversation's first page") { chat.state.value.face == ChatFace.Ready }

            // A sent message keeps this machine's time until the server's echo brings its own, which
            // the fake server's clock puts before this test. The read marks below need the latter.
            val started = System.currentTimeMillis()

            // A message of mine nobody has read yet: no line.
            val composer = model.dmComposer(grace.id)
            composer.onDraftChange(TextFieldValue("Seen-by check one", TextRange(17)))
            composer.send()
            until("my message sent") {
                chat.state.value.messages.lastOrNull()
                    ?.let { words(it) == "Seen-by check one" && it.state == MessageState.Sent && it.sentAtMs < started } == true
            }
            val first = chat.state.value.messages.last()
            val detail = {
                val state = chat.state.value
                "(newest: ${state.messages.takeLast(2).map { "${it.key} ${it.id} ${it.sentAtMs} ${it.state} ${words(it)}" }}, seen: ${state.seen}, " +
                    "reads: ${core.dmPeerReads(grace.id).peers.map { it.user.username to it.lastReadAtMs }})"
            }
            until("the read marks loaded") { core.dmPeerReads(grace.id).state is uniffi.semaphore.LoadState.Ready }
            assertNull("nobody has read it: ${chat.state.value.seen}", chat.state.value.seen)

            // gracie reads it: her name under it, live. Her read is stamped with the message's sent
            // time, so the check doesn't hang on which clock stamped the send.
            control("advance_clock", """{"ms":1000}""")
            control("read_receipt", """{"userId":"$graceId","dmGroupId":"${grace.id}","messageId":"${first.id}","at":"${java.time.Instant.ofEpochMilli(first.sentAtMs)}"}""")
            until("gracie under my message", detail) {
                val seen = chat.state.value.seen
                seen != null && seen.messageKey == first.key && seen.messageId == first.id && seen.readers.map { it.name } == listOf("gracie")
            }
            assertEquals(1, chat.state.value.seen!!.count)

            // My next message: the line goes until she reads that one too.
            control("advance_clock", """{"ms":1000}""")
            // The field has drawn the emptied draft, as ChatScreen tells it; only then is typing taken.
            composer.fieldShows(TextFieldValue())
            composer.onDraftChange(TextFieldValue("Seen-by check two", TextRange(17)))
            composer.send()
            until("the second message sent and no line", detail) {
                val state = chat.state.value
                state.messages.lastOrNull()
                    ?.let { words(it) == "Seen-by check two" && it.state == MessageState.Sent && it.sentAtMs < started } == true && state.seen == null
            }
            val second = chat.state.value.messages.last()
            control("advance_clock", """{"ms":1000}""")
            control("read_receipt", """{"userId":"$graceId","dmGroupId":"${grace.id}","messageId":"${second.id}","at":"${java.time.Instant.ofEpochMilli(second.sentAtMs)}"}""")
            until("gracie under the second message", detail) { chat.state.value.seen?.messageKey == second.key }
            chat.leave()

            // A channel has no line, even with my message newest: "Seen by" is for DMs.
            val channelId = System.getProperty("semaphore.channelId")
            if (channelId != null) {
                val channel = store.conversation(Conversation.Channel(channelId))
                channel.open()
                until("the channel's first page") { channel.state.value.face == ChatFace.Ready }
                assertNull("no Seen by in a channel", channel.state.value.seen)
                channel.leave()
            }
        } finally {
            assertTrue(host.flush(2_000u))
            pipe.close()
            scope.cancel()
            host.shutdown()
        }
    }
}
