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
import app.semaphorechat.android.screens.MessageActionText
import app.semaphorechat.android.screens.MessageState
import app.semaphorechat.android.screens.PinAction
import app.semaphorechat.android.screens.QUICK_REACTIONS
import app.semaphorechat.android.screens.messageActions
import java.net.HttpURLConnection
import java.net.URI
import java.nio.file.Files
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicInteger
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import uniffi.semaphore.ConnectionState
import uniffi.semaphore.Conversation
import uniffi.semaphore.CoreException
import uniffi.semaphore.SemaphoreCoreInterface
import uniffi.semaphore.SessionState
import uniffi.semaphore.WallClock
import uniffi.semaphore_mobile.MobileConfig
import uniffi.semaphore_mobile.SecretStore
import uniffi.semaphore_mobile.start

/**
 * Message actions (ConversationStore over the generated bindings and a host build of
 * libsemaphore_mobile.so) against semaphore-fake-server: react and unreact with the busy chip and
 * who reacted, delete your own message, and pin and unpin in a channel as the rights allow.
 * native/scripts/android.sh passes the server.
 */
class MessageActionsFlowJvmTest {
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
    fun reactsDeletesAndPinsAsTheRightsAllow() {
        assumeTrue("android.sh passes the fake server", server != null && channelId != null && authorId != null)
        val pipe = EventPipe()
        val host = runBlocking {
            start(
                MobileConfig(Files.createTempDirectory("semaphore-actions").toFile().path, "Semaphore-Android/0.0.0 (JVM test)", "JVM actions test", "0.0.0"),
                MemorySecrets(),
                Clock,
                pipe,
                null,
            )
        }
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
        try {
            val core = host.core()
            var toggleGate = CompletableDeferred<Unit>()
            var gateToggles = false
            var refuseToggles = false
            val toggleCalls = AtomicInteger()
            val gated = object : SemaphoreCoreInterface by core {
                override suspend fun toggleReaction(messageId: String, emoji: String) {
                    toggleCalls.incrementAndGet()
                    if (gateToggles) toggleGate.await()
                    if (refuseToggles) throw CoreException.Failed("refused")
                    core.toggleReaction(messageId, emoji)
                }
            }
            val store = CoreStore(gated, scope, pipe.events)
            runBlocking { core.signIn(server!!, "me", "pw") }
            until("sign-in and the socket") { core.session() is SessionState.SignedIn && core.connection() == ConnectionState.CONNECTED }
            until("the channel listed") { core.communities().any { c -> core.channels(c.id).any { it.id == channelId } } }
            val communityId = core.communities().first { c -> core.channels(c.id).any { it.id == channelId } }.id
            val me = (core.session() as SessionState.SignedIn).me.id
            val chat = store.conversation(Conversation.Channel(channelId!!), communityId)
            val composer = store.composer(communityId, channelId)
            chat.open()
            until("the first page") { chat.state.value.face == ChatFace.Ready }
            assertEquals("the quick reactions are the web's six", 6, QUICK_REACTIONS.size)

            control("advance_clock", """{"ms":1}""")
            control("post_as", """{"channelId":"$channelId","authorId":"$authorId","text":"React to this","broadcast":true}""")
            fun theirs() = chat.state.value.messages.lastOrNull { words(it) == "React to this" }
            until("their message") { theirs() != null }
            val target = theirs()!!
            val thumbs = QUICK_REACTIONS.first().emoji

            // What the sheet would offer: react and copy; someone else's message is not deletable by a reader without rights.
            val before = messageActions(target, chat.state.value.rights)!!
            assertTrue(before.canReact && before.canCopy)
            assertEquals("copy puts the words as displayed", "React to this", target.copyText)

            // React: the chip appears (core shows it at once) with my highlight, then reconciles with the server.
            chat.react(target.id!!, thumbs)
            until("my reaction on the chip") { theirs()!!.reactions.singleOrNull()?.let { it.key == thumbs && it.mine && it.count == 1 } == true }
            assertEquals("the chip is named by core's emoji label", "thumbs up", theirs()!!.reactions.single().label)
            until("the toggle settled") { theirs()!!.reactions.none { it.busy } }
            assertNull("no problem said", chat.state.value.actionProblem)

            // Who reacted: me, by name, through core's reaction_users.
            chat.showPeople(target.id!!, thumbs)
            until("the people") { chat.state.value.people?.groups?.singleOrNull()?.people?.size == 1 }
            val group = chat.state.value.people!!.groups.single()
            assertEquals(thumbs, group.key)
            assertEquals(me, group.people.single().id)
            assertEquals(0, group.more)
            chat.hidePeople()
            assertNull(chat.state.value.people)

            // Unreact with the same toggle: the chip goes.
            chat.react(target.id!!, thumbs)
            until("the reaction gone") { theirs()!!.reactions.isEmpty() }
            until("the toggle settled again") { chat.state.value.messages.none { m -> m.reactions.any { it.busy } } }

            // Delete my own message: confirmed by the server, then the row is gone.
            composer.onDraftChange(TextFieldValue("delete me", TextRange(9)))
            composer.send()
            fun mine() = chat.state.value.messages.lastOrNull { words(it) == "delete me" && it.state == MessageState.Sent }
            until("my message sent") { mine() != null }
            val own = mine()!!
            assertTrue(own.mine)
            assertTrue("the author may delete", messageActions(own, chat.state.value.rights)!!.canDelete)
            chat.delete(own.id!!)
            until("my message deleted") { chat.state.value.messages.none { words(it) == "delete me" } }
            assertNull(chat.state.value.actionProblem)

            // Pin and unpin in the channel: only with the rights core reports.
            until("the moderation rights known") { chat.state.value.rights.pin || chat.state.value.rights.removeAny || chat.state.value.rights.unpin }
            val rights = chat.state.value.rights
            assertTrue("showcase's me moderates here: $rights", rights.pin && rights.unpin)
            assertEquals(PinAction.Pin, messageActions(theirs()!!, rights)!!.pin)
            chat.pin(target.id!!)
            until("the message pinned") { theirs()!!.pinned }
            assertEquals(PinAction.Unpin, messageActions(theirs()!!, chat.state.value.rights)!!.pin)
            chat.unpin(target.id!!)
            until("the message unpinned") { !theirs()!!.pinned }
            assertFalse(theirs()!!.pinned)
            assertNull(chat.state.value.actionProblem)

            // A chip to watch: the reaction is on before the gated toggles below.
            val heart = "❤️"
            chat.react(target.id!!, thumbs)
            until("the reaction back") {
                theirs()!!.reactions.any { it.key == thumbs && it.mine } &&
                    chat.state.value.messages.none { m -> m.reactions.any { it.busy } }
            }

            // Two quick taps make one toggle and leave the chip busy until it returns.
            gateToggles = true
            toggleCalls.set(0)
            chat.react(target.id!!, thumbs)
            chat.react(target.id!!, thumbs)
            until("the gated toggle started") { toggleCalls.get() == 1 }
            assertTrue("the chip is busy meanwhile", theirs()!!.reactions.any { it.key == thumbs && it.busy })
            toggleGate.complete(Unit)
            until("the gated toggle settled") { theirs()!!.reactions.none { it.key == thumbs } }
            assertEquals("two quick taps make one toggle", 1, toggleCalls.get())

            // A refused toggle clears the busy chip and says why. Another reaction, so the
            // previous toggle's token cannot stand in the way.
            gateToggles = false
            chat.react(target.id!!, heart)
            until("the heart on") {
                theirs()!!.reactions.any { it.key == heart && it.mine } &&
                    chat.state.value.messages.none { m -> m.reactions.any { it.busy } }
            }
            toggleGate = CompletableDeferred()
            gateToggles = true
            refuseToggles = true
            toggleCalls.set(0)
            chat.react(target.id!!, heart)
            until("the refused toggle started") { toggleCalls.get() == 1 }
            assertTrue("busy while the refusal is on its way", theirs()!!.reactions.any { it.key == heart && it.busy })
            toggleGate.complete(Unit)
            until("the problem said") { chat.state.value.actionProblem == MessageActionText.COULDNT_REACT }
            assertTrue("no chip stays busy", chat.state.value.messages.none { m -> m.reactions.any { it.busy } })
        } finally {
            pipe.close()
            scope.cancel()
            host.shutdown()
        }
    }
}
