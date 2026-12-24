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
import app.semaphorechat.android.screens.SuggestionKind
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
import uniffi.semaphore.ChannelDraft
import uniffi.semaphore.ChannelKind
import uniffi.semaphore.ConnectionState
import uniffi.semaphore.Conversation
import uniffi.semaphore.MentionKind
import uniffi.semaphore.SessionState
import uniffi.semaphore.WallClock
import uniffi.semaphore_mobile.MobileConfig
import uniffi.semaphore_mobile.SecretStore
import uniffi.semaphore_mobile.start

/**
 * The composer takes who may be mentioned and the slow-mode wait from core (ComposerStore over the
 * generated bindings and a host build of libsemaphore_mobile.so, against semaphore-fake-server):
 * a group suggests its own people, a private channel only those who see it, and a slow-mode channel
 * holds Send and keeps the words. native/scripts/android.sh passes the server.
 */
class ComposerCoreFlowJvmTest {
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

    private fun ComposerStore.type(text: String) {
        fieldShows(draft)
        onDraftChange(TextFieldValue(text, TextRange(text.length)))
    }

    @Test
    fun whoMayBeMentionedAndTheSlowModeWait() {
        assumeTrue("android.sh passes the fake server", server != null)
        val pipe = EventPipe()
        val host = runBlocking {
            start(
                MobileConfig(Files.createTempDirectory("semaphore-composer").toFile().path, "Semaphore-Android/0.0.0 (JVM test)", "JVM composer test", "0.0.0"),
                MemorySecrets(),
                Clock,
                pipe,
                null,
            )
        }
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
        var created: String? = null
        try {
            val core = host.core()
            val store = CoreStore(core, scope, pipe.events)
            runBlocking {
                core.probeServer(server!!)
                core.signIn(server!!, "me", "pw")
            }
            until("sign-in and the socket") { core.session() is SessionState.SignedIn && core.connection() == ConnectionState.CONNECTED }
            until("a community") { core.communities().isNotEmpty() }
            val communityId = core.communities().first().id
            fun everyone() = core.mentionCandidates(communityId, "").filter { it.kind == MentionKind.USER }
            until("the community's people") { everyone().size > 2 }

            // A group: its own people, not the community's. One of the scenario's own, so that
            // nothing is left behind for the other tests on this server.
            fun biggest() = core.dmList().rows.maxByOrNull { it.members.size }
            until("the DMs listed") { (biggest()?.members?.size ?: 0) > 2 }
            val dmId = biggest()!!.id
            val group = store.dmComposer(dmId)
            group.setShown(true)
            group.type("@")
            until("the group's people suggested") { group.state.value.suggestions.isNotEmpty() }
            val suggested = group.state.value.suggestions
            assertTrue("people only", suggested.all { it.kind == SuggestionKind.User })
            assertEquals(core.dmMentionCandidates(dmId, "").map { it.id }, suggested.map { it.id })
            assertTrue("name over handle", suggested.all { it.detail == it.insertText })
            group.type("")

            // A private slow-mode channel: only those who see it are offered.
            val channelId = runBlocking {
                core.createChannel(communityId, ChannelDraft("composer-test", ChannelKind.TEXT, true, 30u))
            }
            created = channelId
            until("the channel listed") { core.channels(communityId).any { it.id == channelId } }
            val chat = store.conversation(Conversation.Channel(channelId), communityId)
            chat.open()
            until("the channel open") { chat.state.value.face == ChatFace.Ready }
            val composer = store.composer(communityId, channelId)
            composer.setShown(true)
            composer.type("@")
            until("its people suggested") {
                val people = composer.state.value.suggestions.filter { it.kind == SuggestionKind.User }
                people.isNotEmpty() && people.size < everyone().size
            }
            val here = composer.state.value.suggestions.first { it.kind == SuggestionKind.Special && it.insertText == "@here" }
            assertEquals("@here" to "Notify online members in this channel", here.label to here.detail)

            // Slow mode: the send goes, the next words stay put until the wait is over.
            assertNull(composer.state.value.slowmode)
            composer.type("first")
            composer.send()
            runCatching { until("the wait shown") { composer.state.value.slowmode?.startsWith("Slow mode: you can send again in ") == true } }
                .onFailure {
                    val gap = core.channels(communityId).firstOrNull { it.id == channelId }?.slowmodeSeconds
                    val rows = chat.state.value.messages.map { it.state }
                    error("no wait: gap=$gap core=${core.slowmodeWait(communityId, channelId)} draft=${composer.draft.text} rows=$rows state=${composer.state.value}")
                }
            composer.type("second")
            composer.send()
            assertEquals("held, not sent", "second", composer.draft.text)
            group.close()
            composer.close()
        } finally {
            created?.let { id -> runCatching { runBlocking { host.core().deleteChannel(id) } } }
            pipe.close()
            scope.cancel()
            host.shutdown()
        }
    }
}
