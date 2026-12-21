// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.kit.layout.WidthRange
import app.semaphorechat.android.screens.CommunityChannels
import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.Route
import java.net.HttpURLConnection
import java.net.URI
import java.nio.file.Files
import java.util.UUID
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import uniffi.semaphore.ChannelDraft
import uniffi.semaphore.ChannelKind
import uniffi.semaphore.ChannelRow
import uniffi.semaphore.ConnectionState
import uniffi.semaphore.Conversation
import uniffi.semaphore.MessageLink
import uniffi.semaphore.SemaphoreCoreInterface
import uniffi.semaphore.WallClock
import uniffi.semaphore_mobile.MobileConfig
import uniffi.semaphore_mobile.MobileHost
import uniffi.semaphore_mobile.SecretStore
import uniffi.semaphore_mobile.start

/**
 * The Lounge's navigation and settle rules through the production AppModel at Phone and Wide
 * widths, against semaphore-fake-server: a #channel mention pushes at both widths, a notification
 * or deep link leaves the same stack as on main, ChannelRemoved with a delayed list refresh never
 * settles back into the removed channel, signing in at Wide settles once, and Back leaves the
 * expected stack after each. native/scripts/android.sh passes the fake server.
 */
class LoungeFlowJvmTest {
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

    /** A core whose channel-list reads can be held, to make a list refresh land late. */
    private class GatedCore(private val core: SemaphoreCoreInterface) : SemaphoreCoreInterface by core {
        @Volatile
        private var gate: Gate? = null

        inner class Gate(val communityId: String, val missingChannelId: String) : AutoCloseable {
            val entered = CountDownLatch(1)
            private val released = CountDownLatch(1)
            fun release() = released.countDown()
            fun await(timeoutMs: Long): Boolean = released.await(timeoutMs, TimeUnit.MILLISECONDS)
            override fun close() {
                release()
                if (gate === this) gate = null
            }
        }

        fun gateChannels(communityId: String, missingChannelId: String): Gate =
            Gate(communityId, missingChannelId).also { gate = it }

        override fun channels(communityId: String): List<ChannelRow> {
            val rows = core.channels(communityId)
            gate?.takeIf {
                it.communityId == communityId && rows.none { row -> row.id == it.missingChannelId }
            }?.let {
                it.entered.countDown()
                it.await(20_000)
            }
            return rows
        }
    }

    private class Run(
        val host: MobileHost,
        val core: GatedCore,
        val store: CoreStore,
        val model: AppModel,
        val pipe: EventPipe,
        val scope: CoroutineScope,
    ) {
        fun close() {
            host.flush(2_000u)
            pipe.close()
            scope.cancel()
            host.shutdown()
        }
    }

    private fun launch(): Run {
        val pipe = EventPipe()
        val host = runBlocking {
            start(
                MobileConfig(
                    Files.createTempDirectory("semaphore-lounge").toFile().path,
                    "Semaphore-Android/0.0.0 (JVM test)",
                    "JVM lounge test",
                    "0.0.0",
                ),
                MemorySecrets(),
                Clock,
                pipe,
                null,
            )
        }
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
        val core = GatedCore(host.core())
        val store = CoreStore(core, scope, pipe.events)
        val model = AppModel(core, store, scope, MemoryLastCommunity(), host.lastServer())
        return Run(host, core, store, model, pipe, scope)
    }

    private val timeoutMs: Long = if (System.getenv("CI") == "true") 60_000 else 15_000

    private fun until(what: String, timeoutMs: Long = this.timeoutMs, condition: () -> Boolean) {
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

    /** Signs in on the fake server itself, as the Lounge's account, for an HTTP call of its own. */
    private fun serverAccessToken(): String {
        val connection = URI("$server/api/auth/login").toURL().openConnection() as HttpURLConnection
        connection.requestMethod = "POST"
        connection.doOutput = true
        connection.setRequestProperty("Content-Type", "application/json")
        connection.outputStream.use { it.write("""{"username":"me","password":"pw"}""".toByteArray()) }
        assertEquals("login answered", 200, connection.responseCode)
        val body = connection.inputStream.use { it.readBytes().toString(Charsets.UTF_8) }
        connection.disconnect()
        return checkNotNull(Regex(""""accessToken":"([^"]+)"""").find(body)?.groupValues?.get(1)) {
            "no access token in $body"
        }
    }

    /**
     * Deletes the channel through the server's own route, so the server really drops it and sends
     * `channelDeleted` to everyone who could see it, not this client's local delete.
     */
    private fun deleteChannelOnServer(channelId: String) {
        val connection = URI("$server/api/channels/$channelId").toURL().openConnection() as HttpURLConnection
        connection.requestMethod = "DELETE"
        connection.setRequestProperty("Authorization", "Bearer ${serverAccessToken()}")
        assertEquals("delete answered", 204, connection.responseCode)
        connection.disconnect()
    }

    private fun signInAt(run: Run, range: WidthRange) {
        val model = run.model
        model.setWidthRange(range)
        model.onUrlChange(server!!)
        model.connect()
        until("the probe at $range") { !model.connect.value.probing }
        check(model.connect.value.failure == null) { "connect failed at $range: ${model.connect.value.failure}" }
        model.continueInsecure()
        model.onUsernameChange("me")
        model.onPasswordChange("pw")
        model.signIn()
        until("the signed-in Lounge at $range") {
            val bottom = model.navigator.stack.value.firstOrNull()
            bottom is Route.Community && bottom.id != null
        }
        until("the socket at $range") { run.core.connection() == ConnectionState.CONNECTED }
    }

    /** Opens Lumen Studio (the showcase community this account owns) and returns its channels. */
    private fun openLumen(run: Run): Pair<Route.Community, CommunityChannels> {
        until("the communities") { run.store.communities.value is Load.Ready }
        val communities = (run.store.communities.value as Load.Ready).value
        val lumen = communities.first { it.name == "Lumen Studio" }
        run.model.openCommunity(lumen.id)
        val watched = run.store.watch(lumen.id)
        until("Lumen's channels") {
            (watched.value as? Load.Ready)?.value?.text?.isNotEmpty() == true
        }
        return Route.Community(lumen.id) to (watched.value as Load.Ready).value
    }

    private val communityId: (Route.Community) -> String = { checkNotNull(it.id) }

    @Test
    fun aChannelMentionPushesAtPhoneAndWide() {
        assumeTrue("android.sh passes the fake server", server != null)
        for (range in listOf(WidthRange.Phone, WidthRange.Wide)) mentionAt(range)
    }

    private fun mentionAt(range: WidthRange) {
        val run = launch()
        try {
            signInAt(run, range)
            val (community, channels) = openLumen(run)
            val id = communityId(community)
            val model = run.model
            val a = channels.text.first { it.name == "general" }
            val b = channels.text.first { it.name == "design" }
            if (range == WidthRange.Wide) until("the wide default channel") { model.navigator.top is Route.Channel }
            model.openChannelFromList(a.id)
            until("general open") { model.navigator.top == Route.Channel(id, a.id) }
            assertEquals(listOf(Route.Community(id), Route.Channel(id, a.id)), model.navigator.stack.value)

            // A #channel mention pushes: Back returns to the chat it was tapped in.
            model.openMentionedChannel(id, b.id)
            until("design from a mention") { model.navigator.top == Route.Channel(id, b.id) }
            assertEquals(
                listOf(Route.Community(id), Route.Channel(id, a.id), Route.Channel(id, b.id)),
                model.navigator.stack.value,
            )
            assertTrue(model.back(range))
            assertEquals(listOf(Route.Community(id), Route.Channel(id, a.id)), model.navigator.stack.value)

            // From a thread too: Back returns to the thread.
            model.openThread(id, a.id, "parent-mention")
            val thread = Route.Thread("parent-mention", id, a.id)
            until("the thread") { model.navigator.top == thread }
            assertEquals(listOf(Route.Community(id), Route.Channel(id, a.id), thread), model.navigator.stack.value)
            model.openMentionedChannel(id, b.id)
            until("design from a thread mention") { model.navigator.top == Route.Channel(id, b.id) }
            assertEquals(
                listOf(Route.Community(id), Route.Channel(id, a.id), thread, Route.Channel(id, b.id)),
                model.navigator.stack.value,
            )
            assertTrue(model.back(range))
            assertEquals(listOf(Route.Community(id), Route.Channel(id, a.id), thread), model.navigator.stack.value)
            assertTrue(model.back(range))
            assertEquals(listOf(Route.Community(id), Route.Channel(id, a.id)), model.navigator.stack.value)

            if (range == WidthRange.Phone) {
                assertTrue(model.back(range))
                assertEquals(listOf(Route.Community(id)), model.navigator.stack.value)
                assertFalse("the list's root leaves Back to the platform", model.back(range))
            } else {
                assertFalse("Back leaves the app at [Community, Channel]", model.back(range))
                assertEquals(listOf(Route.Community(id), Route.Channel(id, a.id)), model.navigator.stack.value)
            }
        } finally {
            run.close()
        }
    }

    @Test
    fun aNotificationOrDeepLinkToAChannelLeavesTheSameStackAtPhoneAndWide() {
        assumeTrue("android.sh passes the fake server", server != null)
        for (range in listOf(WidthRange.Phone, WidthRange.Wide)) linksAt(range)
    }

    private fun linksAt(range: WidthRange) {
        val run = launch()
        try {
            signInAt(run, range)
            val (community, channels) = openLumen(run)
            val id = communityId(community)
            val model = run.model
            val general = channels.text.first { it.name == "general" }
            val design = channels.text.first { it.name == "design" }
            model.openChannelFromList(general.id)
            until("general open") { model.navigator.top == Route.Channel(id, general.id) }

            // A notification tap: the channel over its community's home, replacing the detail before it.
            model.openLink(MessageLink(id, Conversation.Channel(design.id), null))
            until("design from a notification") { model.navigator.top == Route.Channel(id, design.id) }
            assertEquals(listOf(Route.Community(id), Route.Channel(id, design.id)), model.navigator.stack.value)
            if (range == WidthRange.Phone) {
                assertTrue(model.back(range))
                assertEquals(listOf(Route.Community(id)), model.navigator.stack.value)
            } else {
                assertFalse(model.back(range))
                assertEquals(listOf(Route.Community(id), Route.Channel(id, design.id)), model.navigator.stack.value)
            }

            // A channel deep link: the same stack and Back behaviour.
            val link = checkNotNull(model.channelLink(id, general.id))
            assertTrue(model.openAppLink(link))
            until("general from a deep link") { model.navigator.top == Route.Channel(id, general.id) }
            assertEquals(listOf(Route.Community(id), Route.Channel(id, general.id)), model.navigator.stack.value)
            if (range == WidthRange.Phone) {
                assertTrue(model.back(range))
                assertEquals(listOf(Route.Community(id)), model.navigator.stack.value)
            } else {
                assertFalse(model.back(range))
                assertEquals(listOf(Route.Community(id), Route.Channel(id, general.id)), model.navigator.stack.value)
            }
        } finally {
            run.close()
        }
    }

    @Test
    fun signingInAtWideSettlesOnceAndPhoneStaysOnTheList() {
        assumeTrue("android.sh passes the fake server", server != null)
        for (range in listOf(WidthRange.Phone, WidthRange.Wide)) {
            val run = launch()
            try {
                signInAt(run, range)
                val model = run.model
                val id = communityId(model.navigator.stack.value.first() as Route.Community)
                if (range == WidthRange.Phone) {
                    assertEquals(listOf(Route.Community(id)), model.navigator.stack.value)
                    Thread.sleep(150)
                    assertEquals(listOf(Route.Community(id)), model.navigator.stack.value)
                } else {
                    until("the settled channel") { model.navigator.top is Route.Channel }
                    val settled = model.navigator.stack.value
                    assertEquals(2, settled.size)
                    assertEquals(Route.Community(id), settled[0])
                    val channel = settled[1] as Route.Channel
                    assertEquals(id, channel.communityId)
                    Thread.sleep(200)
                    assertEquals("settles once", settled, model.navigator.stack.value)
                    assertFalse(model.back(range))
                    assertEquals(settled, model.navigator.stack.value)
                }
            } finally {
                run.close()
            }
        }
    }

    @Test
    fun channelRemovedWithADelayedListRefreshNeverSettlesBackIntoTheRemovedChannel() {
        assumeTrue("android.sh passes the fake server", server != null)
        for (range in listOf(WidthRange.Phone, WidthRange.Wide)) removedAt(range)
    }

    private fun removedAt(range: WidthRange) {
        val run = launch()
        var gate: GatedCore.Gate? = null
        var tempId: String? = null
        try {
            signInAt(run, range)
            val (community, channels) = openLumen(run)
            val id = communityId(community)
            val model = run.model
            val name = "temp-" + UUID.randomUUID().toString().take(8)
            val created = runBlocking { run.core.createChannel(id, ChannelDraft(name, ChannelKind.TEXT, false, 0u)) }
            tempId = created
            val watched = run.store.watch(id)
            until("the new channel") { (watched.value as? Load.Ready)?.value?.text?.any { it.id == created } == true }
            model.openChannelFromList(created)
            until("the new channel open") { model.navigator.top == Route.Channel(id, created) }
            Thread.sleep(100)

            // Hold the list refresh, then remove the channel on the server event path.
            val held = run.core.gateChannels(id, created).also { gate = it }
            control("delay_route", """{"operationId":"ChannelsController_findAllForCommunity","ms":10000}""")
            deleteChannelOnServer(created)
            check(held.entered.await(timeoutMs, TimeUnit.MILLISECONDS)) { "the delayed channel list refresh never started" }

            // Before the refresh lands, settle must not open the removed channel again.
            val expectedBefore = if (range == WidthRange.Phone) {
                { stack: List<Route> -> stack == listOf(Route.Community(id)) }
            } else {
                { stack: List<Route> ->
                    val top = stack.lastOrNull() as? Route.Channel
                    stack.size == 2 && stack.first() == Route.Community(id) && top != null && top.channelId != created
                }
            }
            until("the stack to leave the removed channel before the refresh", timeoutMs = 5_000) {
                expectedBefore(model.navigator.stack.value)
            }
            val beforeRefresh = model.navigator.stack.value
            assertTrue("the removed channel left the stack: $beforeRefresh", beforeRefresh.none { it == Route.Channel(id, created) })

            held.release()
            held.close()
            gate = null
            control("delay_route", """{"operationId":"ChannelsController_findAllForCommunity","ms":0}""")
            until("the refreshed list without the removed channel") {
                (watched.value as? Load.Ready)?.value?.text?.none { it.id == created } == true
            }
            Thread.sleep(100)
            val after = model.navigator.stack.value
            assertTrue("never back in the removed channel after the refresh: $after", after.none { it == Route.Channel(id, created) })

            if (range == WidthRange.Phone) {
                assertEquals(listOf(Route.Community(id)), after)
                // Unfolding settles to a channel that still exists, not the removed one.
                model.setWidthRange(WidthRange.Wide)
                until("the surviving channel after unfolding") { model.navigator.top is Route.Channel }
                val top = model.navigator.top as Route.Channel
                assertTrue(top.channelId != created)
                assertEquals(listOf(Route.Community(id), top), model.navigator.stack.value)
            } else {
                assertTrue((after.last() as? Route.Channel)?.channelId != created)
                assertEquals(2, after.size)
            }
        } finally {
            gate?.release()
            gate?.close()
            runCatching { control("delay_route", """{"operationId":"ChannelsController_findAllForCommunity","ms":0}""") }
            tempId?.let { runCatching { runBlocking { run.core.deleteChannel(it) } } }
            run.close()
        }
    }
}
