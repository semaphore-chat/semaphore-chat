// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.screens.ChatFace
import app.semaphorechat.android.screens.Load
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
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assume.assumeTrue
import org.junit.Test
import uniffi.semaphore.Conversation
import uniffi.semaphore.SearchScope
import uniffi.semaphore.WallClock
import uniffi.semaphore_mobile.MobileConfig
import uniffi.semaphore_mobile.MobileHost
import uniffi.semaphore_mobile.SecretStore
import uniffi.semaphore_mobile.start

/**
 * A channel's pinned messages (#1161), through AppModel over CoreStore, the generated bindings
 * and a host build of libsemaphore_mobile.so, against semaphore-fake-server: the list newest pin
 * first, a pin added and one taken away while it is open, and a pin's jump into the channel and
 * into a thread. native/scripts/android.sh passes the fake server.
 */
class PinsFlowJvmTest {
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

    private fun until(what: String, condition: () -> Boolean) {
        val deadline = System.nanoTime() + timeoutMs * 1_000_000
        while (!condition()) {
            check(System.nanoTime() < deadline) { "timed out waiting for $what" }
            Thread.sleep(10)
        }
    }

    /** One run: a fresh, signed-out app. [modelScope] runs AppModel's collectors (a test may hold them). */
    private class Run(
        val host: MobileHost,
        val store: CoreStore,
        val model: AppModel,
        private val scopes: List<CoroutineScope>,
        val last: MemoryLastCommunity,
    ) {
        fun close() {
            host.flush(2_000u)
            scopes.forEach { it.cancel() }
            host.shutdown()
        }
    }

    private fun launch(modelScope: CoroutineScope? = null): Run {
        val pipe = EventPipe()
        val host = runBlocking {
            start(
                MobileConfig(Files.createTempDirectory("semaphore-pins").toFile().path, "Semaphore-Android/0.0.0 (JVM test)", "JVM pins test", "0.0.0"),
                MemorySecrets(),
                Clock,
                pipe,
                null,
            )
        }
        val storeScope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
        val scope = modelScope ?: storeScope
        val store = CoreStore(host.core(), storeScope, pipe.events)
        val last = MemoryLastCommunity()
        val model = AppModel(host.core(), store, scope, last, host.lastServer())
        return Run(host, store, model, listOfNotNull(storeScope, modelScope), last)
    }

    private data class Place(val community: String, val general: String)

    /**
     * Signed in through the model, as the screens do (so the model knows the server its links are
     * under): the first community and its #general, their channels loaded.
     */
    private fun signIn(run: Run, url: String): Place {
        val model = run.model
        model.onUrlChange(url)
        model.connect()
        until("the probe of $url") { !model.connect.value.probing }
        assertNull(model.connect.value.failure)
        model.continueInsecure()
        model.onUsernameChange("me")
        model.onPasswordChange("pw")
        model.signIn()
        until("the signed-in Lounge") { (run.model.navigator.top as? Route.Community)?.id != null }
        assertEquals(url, model.server)
        val community = (run.store.communities.value as Load.Ready).value.first { it.id.isNotEmpty() }.id
        val channels = run.store.watch(community)
        until("the community's channels") { channels.value is Load.Ready }
        val general = (channels.value as Load.Ready).value.text.first { it.name == "general" }.id
        return Place(community, general)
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

    @Test
    fun theListFollowsPinsAndAPinJumpsToItsMessage() {
        assumeTrue("android.sh passes the fake server", server != null)
        val run = launch()
        try {
            val place = signIn(run, server!!)
            val model = run.model
            val core = run.host.core()
            val parent = runBlocking {
                core.searchMessages(SearchScope.Channel(place.general), "are we doing friday or not", 5u)
            }.firstOrNull()?.row?.id
            checkNotNull(parent) { "the showcase's thread parent is not found" }
            // Core pins only a message it has loaded: #general, opened around the parent.
            model.openCommunity(place.community)
            model.openChannel(place.general)
            val chat = model.chat(place.general, place.community)
            chat.focus(parent)
            until("the parent, loaded") { chat.state.value.messages.any { it.id == parent } }
            chat.clearFocus()
            val other = chat.state.value.messages.mapNotNull { it.id }.first { it != parent }

            val pins = run.store.pins(place.general)
            until("the pins, loaded") { pins.model.value.pins is Load.Ready }
            val before = (pins.model.value.pins as Load.Ready).value.size

            // Pinned while the list is open: each shows, the newest pin first.
            control("advance_clock", """{"ms":1}""")
            runBlocking { core.pinMessage(parent, null) }
            until("the first pin, listed") { (pins.model.value.pins as Load.Ready).value.any { it.messageId == parent } }
            // The fake server's clock stands still: on a millisecond, so the second pin is the newer.
            control("advance_clock", """{"ms":1}""")
            runBlocking { core.pinMessage(other, null) }
            until("the second pin, listed") { (pins.model.value.pins as Load.Ready).value.any { it.messageId == other } }
            val listed = (pins.model.value.pins as Load.Ready).value
            assertEquals(before + 2, listed.size)
            assertEquals("the newest pin first", other, listed.first().messageId)
            assertEquals(before + 2, pins.model.value.count)

            // A jump from the channel on screen scrolls it, and leaves the stack as it was.
            val stack = model.navigator.stack.value
            model.openMessage(place.community, Conversation.Channel(place.general), parent)
            assertEquals(stack, model.navigator.stack.value)
            until("the pinned message, focused") {
                val state = chat.state.value
                state.focusKey != null && state.messages.any { it.key == state.focusKey && it.id == parent }
            }
            chat.clearFocus()

            // A pin in a thread opens the thread, over its channel.
            model.openMessage(place.community, Conversation.Channel(place.general), parent, parentMessageId = parent)
            assertEquals(Route.Thread(parent, place.community, place.general), model.navigator.top)

            // Unpinned from the list: it goes.
            pins.unpin(other)
            until("the unpinned row, gone") { (pins.model.value.pins as Load.Ready).value.none { it.messageId == other } }
            assertFalse(pins.model.value.unpinFailed)
            runBlocking { core.unpinMessage(parent, null) }
            until("the other unpinned row, gone") { (pins.model.value.pins as Load.Ready).value.none { it.messageId == parent } }
            run.store.closePins(pins)
        } finally {
            run.close()
        }
    }

    @Test
    fun aJumpOpensAnotherChannelOverItsHomeAndADmOverTheInbox() {
        assumeTrue("android.sh passes the fake server", server != null)
        val run = launch()
        try {
            val place = signIn(run, server!!)
            val model = run.model

            // Another channel's message, from the community home: that channel, over the home.
            val channels = (run.store.watch(place.community).value as Load.Ready).value.text
            val other = channels.first { it.id != place.general }
            val otherChat = model.chat(other.id, place.community)
            otherChat.open()
            until("#${other.name}'s first page") { otherChat.state.value.messages.any { it.id != null } }
            val target = otherChat.state.value.messages.first { it.id != null }.id!!
            otherChat.leave()
            model.openCommunity(place.community)
            assertEquals(listOf(Route.Community(place.community)), model.navigator.stack.value)
            model.openMessage(place.community, Conversation.Channel(other.id), target)
            assertEquals(
                listOf(Route.Community(place.community), Route.Channel(place.community, other.id)),
                model.navigator.stack.value,
            )
            until("the message in #${other.name}, focused") {
                val state = otherChat.state.value
                state.focusKey != null && state.messages.any { it.key == state.focusKey && it.id == target }
            }
            otherChat.clearFocus()

            // A DM's message, from the community: its conversation over the inbox.
            run.store.watchInbox()
            until("the DMs") { (run.store.inbox.state.value.dms as? Load.Ready)?.value?.isNotEmpty() == true }
            // The first DM with a message in it (the showcase has empty ones too).
            val (dm, dmChat) = (run.store.inbox.state.value.dms as Load.Ready).value.asSequence().map { row ->
                val chat = model.dmChat(row.id)
                chat.open()
                until("${row.id}'s first page") { chat.state.value.face == ChatFace.Ready }
                row to chat
            }.first { (_, chat) -> chat.state.value.messages.any { it.id != null } }
            val dmTarget = dmChat.state.value.messages.first { it.id != null }.id!!
            dmChat.leave()
            model.openCommunity(place.community)
            model.openMessage(null, Conversation.DirectMessage(dm.id), dmTarget)
            until("the DM, over the inbox") { model.navigator.stack.value == listOf(Route.Inbox, Route.Dm(dm.id)) }
            until("the DM's message, focused") {
                val state = dmChat.state.value
                state.focusKey != null && state.messages.any { it.key == state.focusKey && it.id == dmTarget }
            }
        } finally {
            run.close()
        }
    }
}
