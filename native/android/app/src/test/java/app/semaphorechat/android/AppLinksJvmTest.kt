// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.kit.layout.WidthRange
import app.semaphorechat.android.screens.Route
import java.nio.file.Files
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.CountDownLatch
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.asCoroutineDispatcher
import kotlinx.coroutines.cancel
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import uniffi.semaphore.AppLink
import uniffi.semaphore.Conversation
import uniffi.semaphore.MessageLink
import uniffi.semaphore.SearchScope
import uniffi.semaphore.SessionState
import uniffi.semaphore.WallClock
import uniffi.semaphore.channelLinkUrl
import uniffi.semaphore.messageLinkUrl
import uniffi.semaphore.parseAppLink
import uniffi.semaphore_mobile.MobileConfig
import uniffi.semaphore_mobile.MobileHost
import uniffi.semaphore_mobile.SecretStore
import uniffi.semaphore_mobile.start

/**
 * Links into the app (#1177), through AppModel over CoreStore, the generated bindings and a host
 * build of libsemaphore_mobile.so, against semaphore-fake-server: `semaphore://` links opened
 * signed in and signed out (after sign-in), this server's web links opening the right screen at
 * the right message, another server's left to the browser, a place this account can't see saying
 * so, the links "Copy link" makes reading back, a #channel mention from a DM (#999), and a
 * notification tap in the sign-in gap (#1052). native/scripts/android.sh passes the fake server.
 */
class AppLinksJvmTest {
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
                MobileConfig(Files.createTempDirectory("semaphore-links").toFile().path, "Semaphore-Android/0.0.0 (JVM test)", "JVM links test", "0.0.0"),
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

    /** Connect to [url] through the model: the sign-in screen, with its server known. */
    private fun toSignIn(model: AppModel, url: String) {
        model.onUrlChange(url)
        model.connect()
        until("the probe of $url") { !model.connect.value.probing }
        assertNull(model.connect.value.failure)
        model.continueInsecure()
        until("the sign-in screen") { model.navigator.top == Route.SignIn || model.navigator.top == Route.ResetPassword }
    }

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

    @Test
    fun coreReadsAndBuildsTheLinks() {
        assumeTrue("needs semaphore.hostLibDir (native/scripts/android.sh)", System.getProperty("semaphore.hostLibDir") != null)
        val site = "https://chat.example:8443"
        val url = messageLinkUrl(site, "c1", Conversation.Channel("x1"), "m1", null)
        assertEquals("https://chat.example:8443/#/community/c1/channel/x1?highlight=m1", url)
        assertEquals(
            AppLink.Message(MessageLink("c1", Conversation.Channel("x1"), "m1"), null),
            parseAppLink(site, url!!),
        )
        assertNull("another port is another server", parseAppLink(site, "https://chat.example:9443/#/community/c1/channel/x1"))
        assertNull("signed out, a web link is the browser's", parseAppLink(null, url))
        assertEquals("https://chat.example:8443/#/community/c1/channel/x1", channelLinkUrl(site, "c1", "x1"))
        assertEquals(
            "a thread's message links to the thread, at its first message",
            "https://chat.example:8443/#/direct-messages?group=g1&highlight=p1&thread=p1",
            messageLinkUrl(site, null, Conversation.DirectMessage("g1"), "r1", "p1"),
        )
        assertEquals(AppLink.DmInbox, parseAppLink(null, "semaphore://direct-messages"))
        assertNull(parseAppLink(null, "semaphore://community:80/x"))
    }

    @Test
    fun aDeepLinkOpenedSignedOutOpensItsChannelOnceSignedIn() {
        assumeTrue("android.sh passes the fake server", server != null)
        val url = server!!
        // Where #general is, from a first run; the link opens in a second, signed-out one.
        val first = launch()
        val place = try { signIn(first, url) } finally { first.close() }

        val run = launch()
        try {
            val link = "semaphore://community/${place.community}/channel/${place.general}"
            // Only UUIDs are ids in a deep link: the fake server's ids may not be, so check first.
            val parsed = parseAppLink(null, link)
            assumeTrue("the fake server's ids are UUIDs", parsed != null)
            assertTrue(run.model.openAppLink(link))
            assertEquals("nothing opens before the sign-in", Route.Connect, run.model.navigator.top)
            runBlocking { run.host.core().signIn(url, "me", "pw") }
            until("the linked channel") { run.model.navigator.top == Route.Channel(place.community, place.general) }
            assertEquals(
                listOf(Route.Community(place.community), Route.Channel(place.community, place.general)),
                run.model.navigator.stack.value,
            )
        } finally {
            run.close()
        }
    }

    @Test
    fun thisServersLinksOpenInTheAppAndOthersAreLeftToTheBrowser() {
        assumeTrue("android.sh passes the fake server", server != null)
        val url = server!!
        val run = launch()
        try {
            val place = signIn(run, url)
            val model = run.model
            val parent = runBlocking {
                run.host.core().searchMessages(SearchScope.Channel(place.general), "are we doing friday or not", 5u)
            }.firstOrNull()?.row?.id
            checkNotNull(parent) { "the showcase's thread parent is not found" }

            // A message link (as "Copy message link" makes it): its channel, scrolled to the message.
            val messageUrl = checkNotNull(model.messageLink(Conversation.Channel(place.general), place.community, parent))
            model.openCommunity(place.community)
            assertTrue(model.openAppLink(messageUrl))
            assertEquals(
                listOf(Route.Community(place.community), Route.Channel(place.community, place.general)),
                model.navigator.stack.value,
            )
            val chat = model.chat(place.general, place.community)
            until("the linked message, focused") {
                val state = chat.state.value
                state.focusKey != null && state.messages.any { it.key == state.focusKey && it.id == parent }
            }
            chat.clearFocus()

            // A link to a reply in its thread: the thread, over its channel.
            val threadUrl = checkNotNull(model.messageLink(Conversation.Channel(place.general), place.community, parent, parent))
            model.openCommunity(place.community)
            assertTrue(model.openAppLink(threadUrl))
            assertEquals(Route.Thread(parent, place.community, place.general), model.navigator.top)

            // A channel's link ("Copy link" on a channel).
            model.openCommunity(place.community)
            assertTrue(model.openAppLink(checkNotNull(model.channelLink(place.community, place.general))))
            assertEquals(Route.Channel(place.community, place.general), model.navigator.top)

            // With a search beside the chat (Wide), a link to a message of this channel jumps
            // there and the search stays; a mention of the channel does nothing.
            model.setWidthRange(WidthRange.Wide)
            model.openCommunity(place.community)
            model.openChannel(place.general)
            model.openSearch(communityId = place.community, channelId = place.general)
            val beside = model.navigator.stack.value
            assertEquals(3, beside.size)
            chat.clearFocus()
            assertTrue(model.openAppLink(messageUrl))
            assertEquals(beside, model.navigator.stack.value)
            until("the linked message, focused beside the search") { chat.state.value.focusKey != null }
            assertTrue(model.openAppLink(checkNotNull(model.channelLink(place.community, place.general))))
            model.openMentionedChannel(place.community, place.general)
            assertEquals(beside, model.navigator.stack.value)
            model.setWidthRange(WidthRange.Phone)

            // Another server's link, a lookalike, and plain web pages are the browser's.
            model.openCommunity(place.community)
            val host = url.substringAfter("://")
            for (other in listOf(
                "https://elsewhere.example/#/community/${place.community}/channel/${place.general}",
                "http://$host.evil.example/#/community/${place.community}/channel/${place.general}",
                "http://evil.example@$host/#/community/${place.community}/channel/${place.general}",
                "https://example.com/",
            )) {
                assertFalse(other, model.openAppLink(other))
            }
            assertEquals(listOf<Route>(Route.Community(place.community)), model.navigator.stack.value)

            // The DM list.
            assertTrue(model.openAppLink("semaphore://direct-messages"))
            until("the inbox") { model.navigator.top == Route.Inbox }

            // A community this account is not in: nothing opens, and it says why.
            model.openCommunity(place.community)
            assertTrue(model.openAppLink("semaphore://community/00000000-0000-4000-8000-00000000dead"))
            assertEquals(LINK_NO_ACCESS, model.linkNotice.value)
            assertEquals(listOf<Route>(Route.Community(place.community)), model.navigator.stack.value)
            model.linkNoticeShown()
            assertNull(model.linkNotice.value)
            // A channel that isn't in it: the community, saying so.
            assertTrue(model.openAppLink("$url/#/community/${place.community}/channel/no-such-channel"))
            assertEquals(LINK_NO_ACCESS, model.linkNotice.value)
            assertEquals(listOf<Route>(Route.Community(place.community)), model.navigator.stack.value)
            model.linkNoticeShown()

            // #999: a #channel mention tapped in a DM (no community shown) opens it over its home.
            model.openInbox()
            assertNull(model.navigator.community)
            model.openMentionedChannel(place.community, place.general)
            assertEquals(
                listOf(Route.Community(place.community), Route.Channel(place.community, place.general)),
                model.navigator.stack.value,
            )
            // A text channel of the community on screen opens as a channel tap does.
            model.openInbox()
            model.openCommunity(place.community)
            model.openMentionedChannel(place.community, place.general)
            assertEquals(
                listOf(Route.Community(place.community), Route.Channel(place.community, place.general)),
                model.navigator.stack.value,
            )
            // One that is gone says so, and opens its community.
            model.openInbox()
            model.openMentionedChannel(place.community, "no-such-channel")
            assertEquals(LINK_NO_ACCESS, model.linkNotice.value)
            model.linkNoticeShown()
        } finally {
            run.close()
        }
    }

    /**
     * A held link to a community this account isn't in: decided once the community list has
     * loaded. It says so, opens nothing, and the community remembered is not overwritten.
     */
    @Test
    fun aHeldLinkToAnUnknownCommunityIsRefusedOnceTheListLoads() {
        assumeTrue("android.sh passes the fake server", server != null)
        val url = server!!
        val run = launch()
        try {
            val stranger = "00000000-0000-4000-8000-00000000beef"
            assertTrue(run.model.openAppLink("semaphore://community/$stranger"))
            assertEquals(Route.Connect, run.model.navigator.top)
            signIn(run, url)
            until("the notice") { run.model.linkNotice.value == LINK_NO_ACCESS }
            val shown = (run.model.navigator.top as Route.Community).id
            assertTrue("a community of this account is shown", shown != null && shown != stranger)
            assertFalse("the stranger is not remembered", run.last.values.containsValue(stranger))
        } finally {
            run.close()
        }
    }

    /**
     * A reset link opened signed out before any server is known (on Connect): held, then Forgot
     * password and Reset open with it once sign-in has a server. A second link replaces the first
     * without stacking the screens again; signed in, one does nothing.
     */
    @Test
    fun aResetLinkBeforeAServerIsKnownOpensResetOnceItIs() {
        assumeTrue("android.sh passes the fake server", server != null)
        val url = server!!
        val run = launch()
        try {
            val model = run.model
            assertEquals(Route.Connect, model.navigator.top)
            assertTrue(model.openAppLink("semaphore://reset-password?token=first-token-123"))
            assertEquals("nothing opens on Connect", listOf<Route>(Route.Connect), model.navigator.stack.value)
            toSignIn(model, url)
            val reset = listOf(Route.Connect, Route.SignIn, Route.ForgotPassword, Route.ResetPassword)
            assertEquals(reset, model.navigator.stack.value)
            assertTrue(model.auth.reset.value != null)

            // A second link: the same screens, once.
            assertTrue(model.openAppLink("semaphore://reset-password?token=second-token-456"))
            assertEquals(reset, model.navigator.stack.value)

            // Signed in, a reset link does nothing.
            model.auth.backToSignIn()
            model.onUsernameChange("me")
            model.onPasswordChange("pw")
            model.signIn()
            until("the signed-in Lounge") { (model.navigator.top as? Route.Community)?.id != null }
            val lounge = model.navigator.stack.value
            assertTrue(model.openAppLink("semaphore://reset-password?token=third-token-789"))
            assertEquals(lounge, model.navigator.stack.value)
        } finally {
            run.close()
        }
    }

    /**
     * #1052: a notification tapped after the session signed in but before AppModel's collector
     * marked it (the Lounge on its way) is kept and opened, not lost. The model's collectors are
     * held on their one thread while the tap lands.
     */
    @Test
    fun aTapInTheSignInGapIsKept() {
        assumeTrue("android.sh passes the fake server", server != null)
        val url = server!!
        val first = launch()
        val place = try { signIn(first, url) } finally { first.close() }

        val executor = Executors.newSingleThreadExecutor()
        val modelScope = CoroutineScope(SupervisorJob() + executor.asCoroutineDispatcher())
        val run = launch(modelScope)
        try {
            until("the connect screen") { run.model.navigator.top == Route.Connect }
            val hold = CountDownLatch(1)
            val held = CountDownLatch(1)
            executor.execute {
                held.countDown()
                hold.await(timeoutMs, TimeUnit.MILLISECONDS)
            }
            assertTrue(held.await(timeoutMs, TimeUnit.MILLISECONDS))
            runBlocking { run.host.core().signIn(url, "me", "pw") }
            until("the store's signed-in session") { run.store.session.value is SessionState.SignedIn }
            // The model has not seen it yet: its collector waits behind the held task.
            run.model.openLink(MessageLink(place.community, Conversation.Channel(place.general), null))
            hold.countDown()
            until("the tapped channel") { run.model.navigator.top == Route.Channel(place.community, place.general) }
        } finally {
            run.close()
            executor.shutdownNow()
        }
    }

    /**
     * A call's Answer tapped in the same gap (session signed in, collector not run yet) is held and
     * answered once the model catches up, not dropped.
     */
    @Test
    fun aCallTapInTheSignInGapIsKept() {
        assumeTrue("android.sh passes the fake server", server != null)
        val url = server!!
        val first = launch()
        try { signIn(first, url) } finally { first.close() }

        val executor = Executors.newSingleThreadExecutor()
        val modelScope = CoroutineScope(SupervisorJob() + executor.asCoroutineDispatcher())
        val run = launch(modelScope)
        try {
            until("the connect screen") { run.model.navigator.top == Route.Connect }
            val hold = CountDownLatch(1)
            val held = CountDownLatch(1)
            executor.execute {
                held.countDown()
                hold.await(timeoutMs, TimeUnit.MILLISECONDS)
            }
            assertTrue(held.await(timeoutMs, TimeUnit.MILLISECONDS))
            runBlocking { run.host.core().signIn(url, "me", "pw") }
            until("the store's signed-in session") { run.store.session.value is SessionState.SignedIn }
            val now = System.currentTimeMillis()
            val ring = Ring("dm-gap", "Priya", "u-priya", "Priya", false, now, now + 30_000, null)
            run.model.callTapped(CallTap(ring, answer = true))
            hold.countDown()
            until("the answer request") { run.model.answerRequest.value == AnswerRequest("dm-gap", "Priya") }
        } finally {
            run.close()
            executor.shutdownNow()
        }
    }
}
