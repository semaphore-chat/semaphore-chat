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
import app.semaphorechat.android.screens.SearchFace
import app.semaphorechat.android.screens.SearchWhere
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
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import uniffi.semaphore.Conversation
import uniffi.semaphore.WallClock
import uniffi.semaphore_mobile.MobileConfig
import uniffi.semaphore_mobile.MobileHost
import uniffi.semaphore_mobile.SecretStore
import uniffi.semaphore_mobile.start

/**
 * Message search (#1171), through AppModel over CoreStore, the generated bindings (core's paged
 * search_results / load_more_search) and a host build of libsemaphore_mobile.so, against
 * semaphore-fake-server: a channel's search paged to its end, "All channels", a DM's search, and a
 * result's jump, which takes the search off the stack. native/scripts/android.sh passes the fake
 * server.
 */
class SearchFlowJvmTest {
    private val server: String? = System.getProperty("semaphore.fakeServer")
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
                MobileConfig(Files.createTempDirectory("semaphore-search").toFile().path, "Semaphore-Android/0.0.0 (JVM test)", "JVM search test", "0.0.0"),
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

    private fun items(store: SearchStore) = (store.model.value.face as? SearchFace.Results)?.items

    @Test
    fun aChannelSearchPagesToItsEndAndAResultJumpsToItsMessage() {
        assumeTrue("android.sh passes the fake server", server != null && authorId != null)
        val run = launch()
        try {
            val place = signIn(run, server!!)
            val model = run.model
            // More than one page (core reads 50 at a time) of one word.
            repeat(55) { index ->
                control("advance_clock", """{"ms":1}""")
                control("post_as", """{"channelId":"${place.general}","authorId":"$authorId","text":"zebracrossing $index","broadcast":false}""")
            }
            model.openCommunity(place.community)
            model.openChannel(place.general)
            model.openSearch(communityId = place.community, channelId = place.general)
            val route = Route.Search(place.community, place.general)
            assertEquals(route, model.navigator.top)
            val search = run.store.search(route)
            search.onQueryChange("zebracrossing")
            until("the first page") { items(search)?.size == 50 }
            assertTrue(search.model.value.more)
            assertEquals("newest first", "zebracrossing 54", search.hit(items(search)!!.first().messageId)?.row?.display)
            search.loadMore()
            until("the second page") { items(search)?.size == 55 && !search.model.value.loadingMore }
            assertFalse(search.model.value.more)
            assertEquals(55, items(search)!!.map { it.messageId }.toSet().size)

            // All channels: the same hits, each naming its channel.
            search.onWhere(SearchWhere.AllChannels)
            until("all channels' first page") { items(search)?.size == 50 }
            assertEquals("general", items(search)!!.first().channelName)

            // A result chosen beside the chat (the Wide side panel): the search stays.
            val target = items(search)!!.last()
            val hit = checkNotNull(search.hit(target.messageId))
            val searching = model.navigator.stack.value
            model.openMessage(route.communityId, hit.conversation, target.messageId, hit.parentMessageId, besideChat = true)
            assertEquals(searching, model.navigator.stack.value)

            // A result: the search goes, the channel under it scrolls to the message.
            model.openMessage(route.communityId, hit.conversation, target.messageId, hit.parentMessageId)
            assertEquals(
                listOf(Route.Community(place.community), Route.Channel(place.community, place.general)),
                model.navigator.stack.value,
            )
            val chat = model.chat(place.general, place.community)
            until("the result, focused") {
                val state = chat.state.value
                state.focusKey != null && state.messages.any { it.key == state.focusKey && it.id == target.messageId }
            }

            // Opened again: what was typed, and where.
            assertEquals("zebracrossing", run.store.search(route).model.value.query)
            assertEquals(SearchWhere.AllChannels, run.store.search(route).model.value.where)
        } finally {
            run.close()
        }
    }

    @Test
    fun aDmSearchFindsItsMessageAndJumpsToIt() {
        assumeTrue("android.sh passes the fake server", server != null)
        val run = launch()
        try {
            signIn(run, server!!)
            val model = run.model
            run.store.watchInbox()
            until("the DMs") { (run.store.inbox.state.value.dms as? Load.Ready)?.value?.isNotEmpty() == true }
            // The first DM with a message in it, and a word from that message.
            val (dm, word) = (run.store.inbox.state.value.dms as Load.Ready).value.asSequence().mapNotNull { row ->
                val chat = model.dmChat(row.id)
                chat.open()
                until("${row.id}'s first page") { chat.state.value.face == ChatFace.Ready }
                val words = chat.state.value.messages.firstNotNullOfOrNull { message ->
                    message.copyText.split(Regex("\\W+")).firstOrNull { it.length >= 4 }
                }
                chat.leave()
                words?.let { row to it }
            }.first()
            model.openDm(dm.id)
            model.openSearch(dmId = dm.id)
            val route = Route.Search(dmId = dm.id)
            val search = run.store.search(route)
            assertFalse(search.model.value.inChannel)
            search.onQueryChange(word)
            until("the DM's results") { items(search)?.isNotEmpty() == true }
            val target = items(search)!!.first()
            val hit = checkNotNull(search.hit(target.messageId))
            assertEquals(dm.id, (hit.conversation as Conversation.DirectMessage).id)
            model.openMessage(null, hit.conversation, target.messageId, hit.parentMessageId)
            if (hit.parentMessageId == null) {
                assertEquals(listOf(Route.Inbox, Route.Dm(dm.id)), model.navigator.stack.value)
            } else {
                assertEquals(Route.Thread(hit.parentMessageId!!, dmId = dm.id), model.navigator.top)
            }
        } finally {
            run.close()
        }
    }
}
