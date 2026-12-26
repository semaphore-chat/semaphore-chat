// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.screens.ChannelIcon
import app.semaphorechat.android.screens.ConnectFailure
import app.semaphorechat.android.screens.FriendsTab
import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.CommunityAddStart
import app.semaphorechat.android.screens.CommunityAddState
import app.semaphorechat.android.screens.CommunityAddText
import app.semaphorechat.android.screens.InviteCheck
import app.semaphorechat.android.screens.JoinOutcome
import app.semaphorechat.android.screens.Route
import app.semaphorechat.android.screens.ServerScheme
import app.semaphorechat.android.screens.StartState
import java.io.File
import java.io.InputStream
import java.net.HttpURLConnection
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.ServerSocket
import java.net.Socket
import java.net.URI
import java.nio.file.Files
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import kotlin.concurrent.thread
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestCoroutineScheduler
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.atomic.AtomicInteger
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import uniffi.semaphore.ChannelKind
import uniffi.semaphore.ChannelPermissions
import uniffi.semaphore.ChannelPreset
import uniffi.semaphore.ChannelRow
import uniffi.semaphore.CommunityRow
import uniffi.semaphore.ConnectionState
import uniffi.semaphore.Conversation
import uniffi.semaphore.MessageLink
import uniffi.semaphore.RemovalCause
import uniffi.semaphore.RestoreOutcome
import uniffi.semaphore.SemaphoreCore
import uniffi.semaphore.SemaphoreCoreInterface
import uniffi.semaphore.SessionState
import uniffi.semaphore.SessionStorage
import uniffi.semaphore.UserView
import uniffi.semaphore.WallClock
import uniffi.semaphore_mobile.MobileConfig
import uniffi.semaphore_mobile.MobileHost
import uniffi.semaphore_mobile.SecretStore
import uniffi.semaphore_mobile.SecretStoreException
import uniffi.semaphore_mobile.start

/**
 * The app's flow (AppModel over CoreStore over the generated bindings and a host build of
 * libsemaphore_mobile.so) against semaphore-fake-server, as the screens drive it: connect and
 * every probe outcome, sign in, the communities and channels with their counts, a channel and
 * Back, then a restart that restores the session into the community last opened, and one whose
 * stored session the server refuses. native/scripts/android.sh passes the fake server.
 */
class AppFlowJvmTest {
    private val server: String? = System.getProperty("semaphore.fakeServer")
    private val channelId: String? = System.getProperty("semaphore.channelId")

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

    /** Core with its session restores counted: each is one start or one retry of it. */
    private class CountingCore(private val core: SemaphoreCore, private val offline: Boolean = false) : SemaphoreCoreInterface by core {
        val restores = AtomicInteger()

        /** What a read of the store says, in place of the store's own answer. */
        @Volatile
        var reread: SessionStorage? = null

        override suspend fun rereadSession(serverUrl: String): SessionStorage {
            val answer = core.rereadSession(serverUrl)
            return reread ?: answer
        }

        override suspend fun restoreSessionWith(serverUrl: String, ticket: ULong): RestoreOutcome {
            restores.incrementAndGet()
            // A start with no network: the session is kept, not ended.
            if (offline) return RestoreOutcome.Unreachable(uniffi.semaphore.ErrorView("NETWORK", "offline", true, null))
            return core.restoreSessionWith(serverUrl, ticket)
        }
    }

    /** One run of the app: the host, the store and the model, as SemaphoreHost builds them. */
    private inner class Run(
        val dir: File,
        val host: MobileHost,
        val model: AppModel,
        val scope: CoroutineScope,
        val pipe: EventPipe,
        val core: CountingCore,
    ) {
        fun close() {
            // The server is remembered by a job of its own after the sign-in, which a shutdown right
            // behind it can drop: the next launch would then have no server to restore.
            if (host.core().session() is SessionState.SignedIn) {
                until("the server to be remembered") { File(dir, "last-server").exists() }
            }
            assertTrue(host.flush(2_000u))
            pipe.close()
            scope.cancel()
            host.shutdown()
        }
    }

    /** A "network available" signal the test fires by hand; counts the registrations and closes. */
    private class FakeNetwork : NetworkWatch {
        val callbacks = CopyOnWriteArrayList<() -> Unit>()
        val registered = AtomicInteger()
        val closed = AtomicInteger()
        override fun watch(onAvailable: () -> Unit): AutoCloseable {
            callbacks += onAvailable
            registered.incrementAndGet()
            return AutoCloseable {
                callbacks -= onAvailable
                closed.incrementAndGet()
            }
        }
        fun available() = callbacks.forEach { it() }
    }

    /**
     * A loopback HTTP proxy to [upstream]: one request per connection, except a WebSocket upgrade,
     * which is piped through. [failLogin] answers a login with a web server's HTML 502 page. Closing
     * it frees the port, so a later [Proxy] on the same port brings the "server" back.
     */
    private class Proxy(private val upstream: URI, port: Int = 0) : AutoCloseable {
        private val listener = ServerSocket().apply {
            reuseAddress = true
            bind(InetSocketAddress("127.0.0.1", port))
        }
        @Volatile var failLogin = false
        val port: Int get() = listener.localPort
        val url: String get() = "http://127.0.0.1:$port"

        init {
            thread(isDaemon = true) {
                while (!listener.isClosed) {
                    val client = runCatching { listener.accept() }.getOrNull() ?: break
                    thread(isDaemon = true) { runCatching { client.use { serve(it) } } }
                }
            }
        }

        private fun readHead(input: InputStream): ByteArray? {
            val head = java.io.ByteArrayOutputStream()
            while (true) {
                val next = input.read()
                if (next < 0) return null
                head.write(next)
                val bytes = head.toByteArray()
                if (bytes.size >= 4 && String(bytes, bytes.size - 4, 4, Charsets.ISO_8859_1) == "\r\n\r\n") return bytes
            }
        }

        private fun serve(client: Socket) {
            val input = client.getInputStream().buffered()
            val out = client.getOutputStream()
            val head = readHead(input) ?: return
            val text = String(head, Charsets.ISO_8859_1)
            val lines = text.trimEnd().split("\r\n")
            val length = lines.firstNotNullOfOrNull {
                if (it.startsWith("content-length:", ignoreCase = true)) it.substringAfter(':').trim().toInt() else null
            } ?: 0
            val body = input.readNBytes(length)
            val upgrade = lines.any { it.startsWith("upgrade:", ignoreCase = true) }
            if (failLogin && !upgrade && lines.first().contains("/auth/login")) {
                val page = "<html><head><title>502 Bad Gateway</title></head><body>nginx</body></html>"
                out.write(
                    ("HTTP/1.1 502 Bad Gateway\r\ncontent-type: text/html\r\ncontent-length: ${page.length}\r\n" +
                        "connection: close\r\n\r\n$page").toByteArray(),
                )
                return
            }
            Socket(upstream.host, upstream.port).use { up ->
                if (upgrade) {
                    up.getOutputStream().write(head + body)
                    thread(isDaemon = true) { runCatching { up.getInputStream().copyTo(out) } }
                    input.copyTo(up.getOutputStream())
                } else {
                    val rewritten = lines.filterNot { it.startsWith("connection:", ignoreCase = true) } +
                        "Connection: close"
                    up.getOutputStream().write((rewritten.joinToString("\r\n") + "\r\n\r\n").toByteArray(Charsets.ISO_8859_1) + body)
                    up.getInputStream().copyTo(out)
                }
            }
        }

        override fun close() = listener.close()
    }

    /**
     * Accepts one HTTP request and holds it until [answer]: a server probe that is still in
     * flight, so a test can change the address under it before it is answered.
     */
    private class HeldProbe : AutoCloseable {
        private val listener = ServerSocket(0, 1, InetAddress.getByName("127.0.0.1"))
        private val answered = CountDownLatch(1)
        val received = CountDownLatch(1)
        val url: String get() = "http://127.0.0.1:${listener.localPort}"

        init {
            thread(isDaemon = true) {
                runCatching {
                    listener.accept().use { client ->
                        val reader = client.getInputStream().bufferedReader()
                        while (reader.readLine()?.isNotEmpty() == true) Unit
                        received.countDown()
                        answered.await()
                    }
                }
            }
        }

        /** Closes the held request unanswered: the probe fails, as an answer for that address. */
        fun answer() = answered.countDown()

        override fun close() {
            answer()
            listener.close()
        }
    }

    /** Connect and sign in as the screens do, on a plain-http server. */
    private fun signInThroughModel(model: AppModel, url: String, username: String = "me") {
        assertNull(probe(model, url))
        model.continueInsecure()
        model.onUsernameChange(username)
        model.onPasswordChange("pw")
        model.signIn()
        until("the Lounge", flowTimeoutMs) { (model.navigator.top as? Route.Community)?.id != null }
    }

    private fun launch(
        dir: File,
        secrets: SecretStore,
        last: LastCommunity,
        networks: NetworkWatch = NetworkWatch.None,
        onSignedOut: () -> Unit = {},
        /** As SemaphoreHost wires them: CoreStore's clears ignored, the session's ends clearing. */
        notifications: SessionNotifications? = null,
        offline: Boolean = false,
        dispatcher: CoroutineDispatcher = Dispatchers.Default,
        inForeground: () -> Boolean = { true },
        endPush: () -> Unit = {},
        dropCaptures: () -> Unit = {},
        actionRunning: () -> Boolean = { false },
        recents: RecentConversations? = null,
    ): Run {
        val pipe = EventPipe()
        val host = runBlocking {
            start(
                MobileConfig(dir.path, "Semaphore-Android/0.0.0 (JVM test)", "JVM flow test", "0.0.0"),
                secrets,
                Clock,
                pipe,
                null,
            )
        }
        val scope = CoroutineScope(SupervisorJob() + dispatcher)
        val store = notifications?.let { CoreStore(host.core(), scope, pipe.events, notifier = it.forStore) }
            ?: CoreStore(host.core(), scope, pipe.events)
        val core = CountingCore(host.core(), offline)
        return Run(
            dir,
            host,
            AppModel(
                core, store, scope, last, host.lastServer(), networks,
                onSignedIn = { signedOn ->
                    (host.core().session() as? SessionState.SignedIn)?.let { notifications?.signedIn(signedOn, it.me.id) }
                },
                onSignedOut = {
                    onSignedOut()
                    notifications?.sessionEnded()
                },
                onRestoredSignedOut = notifications?.let { restoredSignedOut(endPush, {}, it, dropCaptures) } ?: {},
                networkDebounceMs = 100,
                inForeground = inForeground,
                actionRunning = actionRunning,
                recents = recents ?: RecentConversations.InMemory(),
            ),
            scope,
            pipe,
            core,
        )
    }

    /** The CI JVM runs on a shared, slower machine: what fits in 15 s locally gets 60 s there. */
    private val flowTimeoutMs: Long = if (System.getenv("CI") == "true") 60_000 else 15_000

    private fun until(what: String, timeoutMs: Long = flowTimeoutMs, condition: () -> Boolean) {
        val deadline = System.nanoTime() + timeoutMs * 1_000_000
        while (!condition()) {
            check(System.nanoTime() < deadline) { "timed out waiting for $what" }
            Thread.sleep(10)
        }
    }

    /** Waits for [condition], running the virtual clock's current tasks (and the core's callbacks). */
    @OptIn(kotlinx.coroutines.ExperimentalCoroutinesApi::class)
    private fun pumpUntil(scheduler: TestCoroutineScheduler, what: String, condition: () -> Boolean) {
        val deadline = System.nanoTime() + flowTimeoutMs * 1_000_000
        while (!condition()) {
            scheduler.runCurrent()
            check(System.nanoTime() < deadline) { "timed out waiting for $what" }
            Thread.sleep(5)
        }
        scheduler.runCurrent()
    }

    private fun control(name: String, body: String) {
        val connection = URI("$server/__control/$name").toURL().openConnection() as HttpURLConnection
        connection.requestMethod = "POST"
        connection.doOutput = true
        connection.setRequestProperty("Content-Type", "application/json")
        connection.outputStream.use { it.write(body.toByteArray()) }
        assertEquals(200, connection.responseCode)
        connection.disconnect()
    }

    /** A port that answers every request with a web server's HTML page: not Semaphore. */
    private fun notSemaphore(): String {
        val socket = ServerSocket(0)
        thread(isDaemon = true) {
            while (!socket.isClosed) {
                val client = runCatching { socket.accept() }.getOrNull() ?: break
                thread(isDaemon = true) {
                    client.use {
                        val reader = it.getInputStream().bufferedReader()
                        while (reader.readLine()?.isNotEmpty() == true) Unit
                        val page = "<html><body>It works!</body></html>"
                        it.getOutputStream().write(
                            ("HTTP/1.1 200 OK\r\ncontent-type: text/html\r\ncontent-length: ${page.length}\r\n" +
                                "connection: close\r\n\r\n$page").toByteArray(),
                        )
                    }
                }
            }
        }
        return "http://127.0.0.1:${socket.localPort}"
    }

    private fun closedPort(): Int = ServerSocket(0).use { it.localPort }

    private fun probe(model: AppModel, url: String): ConnectFailure? {
        model.onUrlChange(url)
        model.connect()
        until("the probe of $url") { !model.connect.value.probing }
        return model.connect.value.failure
    }

    /** A process Android killed: the next one gets the screens the activity saved, and the same data. */
    @Test
    fun aKilledProcessComesBackToTheSameScreenForTheSameAccountOnly() {
        assumeTrue("android.sh passes the fake server", server != null)
        val url = server!!
        val dir = Files.createTempDirectory("semaphore-flow-place").toFile()
        val secrets = MemorySecrets()
        val last = MemoryLastCommunity()
        val first = launch(dir, secrets, last)
        signInThroughModel(first.model, url)
        val community = (first.model.navigator.top as Route.Community).id!!
        until("its channels") { (first.model.store.watch(community).value as? Load.Ready) != null }
        val channel = (first.model.store.watch(community).value as Load.Ready).value.text.last().id
        first.model.openChannelFromList(channel)
        first.model.openSettings()
        val stack = first.model.navigator.stack.value
        val saved = first.model.savedPlace()!!
        first.close()

        val second = launch(dir, secrets, last)
        second.model.restorePlace(saved)
        until("the saved screens") { second.model.navigator.stack.value == stack }
        // A channel that is gone by then: the normal start.
        val gone = saved.replace(channel, "0f6f0c1e-0000-4000-8000-000000000000")
        second.close()
        val third = launch(dir, secrets, last)
        third.model.restorePlace(gone)
        until("the normal start") { third.model.navigator.stack.value == listOf(Route.Community(community)) && third.model.savedPlace() != null }
        third.close()

        // So with a community that is gone under a page that isn't its own, and a direct message.
        val from = SavedPlace.decode(saved)!!
        val nobodys = "0f6f0c1e-0000-4000-8000-000000000000"
        for (routes in listOf(
            listOf(Route.Community(nobodys), Route.Channel(nobodys, channel), Route.Settings()),
            listOf(Route.Inbox, Route.Dm(nobodys)),
        )) {
            val run = launch(dir, secrets, last)
            run.model.restorePlace(SavedPlace(from.server, from.userId, routes).encode())
            until("the saved screens", 60_000) { run.model.savedPlace() != null }
            until("the normal start without $routes") { run.model.navigator.stack.value == listOf(Route.Community(community)) }
            run.close()
        }

        // Another account's place is left alone.
        val other = saved.replace((SavedPlace.decode(saved)!!).userId, "somebody-else")
        val fourth = launch(dir, secrets, last)
        fourth.model.restorePlace(other)
        until("the Lounge") { fourth.model.navigator.top is Route.Community }
        Thread.sleep(500)
        assertEquals(listOf(Route.Community(community)), fourth.model.navigator.stack.value)
        fourth.close()
    }

    @Test
    fun connectSignInCommunitiesChannelsAndRestarts() {
        assumeTrue("android.sh passes the fake server", server != null)
        val url = server!!
        val dir = Files.createTempDirectory("semaphore-flow").toFile()
        val secrets = MemorySecrets()
        val last = MemoryLastCommunity()

        val first = launch(dir, secrets, last)
        val model = first.model
        assertEquals(Route.Connect, model.navigator.top)

        // Every way a connect can fail, then a plain-http server that answers.
        assertNull(probe(model, "not a url"))
        assertEquals("A server address can't contain spaces", model.connect.value.urlError)
        assertEquals(ConnectFailure.Unreachable, probe(model, "http://127.0.0.1:${closedPort()}"))
        val words = uniffi.semaphore.serverTroubleWords()
        assertEquals(ConnectFailure.TlsRefused(words.tlsTitle, words.tlsBody), probe(model, url.replaceFirst("http://", "https://")))
        assertEquals(ConnectFailure.NotSemaphore(words.notSemaphoreTitle, words.notSemaphoreBody), probe(model, notSemaphore()))
        control("onboarding", """{"needsSetup":true}""")
        try {
            assertEquals(ConnectFailure.NeedsSetup(url), probe(model, url))
        } finally {
            control("onboarding", """{"needsSetup":false}""")
        }
        assertNull(probe(model, url))
        val insecure = model.connect.value.insecure
        assertNotNull("an http:// server shows the warning first", insecure)
        assertEquals(Route.Connect, model.navigator.top)
        model.continueInsecure()
        assertEquals(listOf(Route.Connect, Route.SignIn), model.navigator.stack.value)
        assertTrue(model.signIn.value!!.server.insecure)

        // A refused password stays on sign-in, saying why; the right one opens the Lounge.
        model.onUsernameChange("me")
        model.onPasswordChange("wrong")
        model.signIn()
        until("the refusal") { model.signIn.value?.error != null }
        assertEquals(Route.SignIn, model.navigator.top)
        model.onPasswordChange("pw")
        model.signIn()
        until("the Lounge with a community") { (model.navigator.top as? Route.Community)?.id != null }

        val store = model.store
        until("the communities") { store.communities.value is Load.Ready }
        val communities = (store.communities.value as Load.Ready).value
        assertEquals(listOf("Couch Co-op", "Lumen Studio", "Trailheads", "Synth Club"), communities.map { it.name })
        assertEquals("the first community opens", communities[0].id, model.navigator.community)
        val lumen = communities.first { it.name == "Lumen Studio" }
        until("Lumen's counts") { (store.communities.value as Load.Ready).value.first { it.id == lumen.id }.mentions == 1 }

        model.openCommunity(lumen.id)
        assertEquals(lumen.id, last.get(url))
        val channels = store.watch(lumen.id)
        until("Lumen's channels") { channels.value is Load.Ready }
        val ready = (channels.value as Load.Ready).value
        assertEquals(listOf("announcements", "general", "dev", "design", "random"), ready.text.map { it.name })
        assertEquals(listOf("Lounge", "Standup"), ready.voice.map { it.name })
        val design = ready.text.first { it.name == "design" }
        assertEquals(1, design.mentions)
        assertTrue(design.unread)
        assertEquals(ChannelIcon.Hash, design.icon)

        model.openChannel(design.id)
        assertEquals(Route.Channel(lumen.id, design.id), model.navigator.top)
        assertTrue(model.back())
        assertEquals(Route.Community(lumen.id), model.navigator.top)
        assertTrue("the root leaves Back to the platform", !model.back())
        model.openAll()
        assertTrue(model.allOpen.value)
        model.closeAll()
        first.close()

        // A restart restores the session, into the community opened last.
        val second = launch(dir, secrets, last)
        until("the restored Lounge") { second.model.navigator.top == Route.Community(lumen.id) }
        second.close()

        // Another device signs in and ends every other session, this one's included: the next start
        // finds its stored session refused, and signs in again on the same server, saying why.
        val other = launch(Files.createTempDirectory("semaphore-flow-other").toFile(), MemorySecrets(), MemoryLastCommunity())
        runBlocking { other.host.core().signIn(url, "me", "pw") }
        until("the other device's session") { other.host.core().session() is SessionState.SignedIn }
        assertTrue(runBlocking { other.host.core().revokeOtherSessions() } >= 1u)
        other.close()
        val third = launch(dir, secrets, last)
        until("sign-in after the refusal") { third.model.navigator.top == Route.SignIn }
        assertEquals("Your session ended. Sign in again.", third.model.signIn.value?.notice)
        assertEquals(url, third.model.signIn.value?.server?.url)
        third.close()
    }

    @Test
    fun anInviteLinkOpenedSignedOutOpensItsJoinSheetAfterSignInAndCreateOpensTheNewCommunity() {
        assumeTrue("android.sh passes the fake server", server != null)
        val url = server!!
        val suffix = java.util.UUID.randomUUID().toString().take(8)
        val code = "LINK$suffix"
        val account = "ACCT$suffix"
        control("public_settings", """{"registrationMode":"INVITE_ONLY"}""")
        control("seed_invite", """{"code":"$code"}""")
        control("seed_invite", """{"code":"$account"}""")
        val run = launch(Files.createTempDirectory("semaphore-flow-invite").toFile(), MemorySecrets(), MemoryLastCommunity())
        try {
            val model = run.model
            val add = model.store.communityAdd
            // A web link is #1177's (and could be another server's); only semaphore://join waits.
            model.openInviteLink("https://elsewhere.example/#/join/$code")
            assertFalse("a web link waits for nothing", model.inviteWaiting.value)
            model.openInviteLink("semaphore://join/$code")
            assertTrue("sign-in and Create an account say an invite waits", model.inviteWaiting.value)
            // A new account of its own (the shared server's "me" keeps its communities as they are),
            // made with another invite: Create an account starts with the link's code in its field.
            assertNull(probe(model, url))
            model.continueInsecure()
            model.openRegister()
            val auth = model.auth
            assertEquals(code, auth.register.value!!.inviteCode)
            auth.onUsernameChange("flow-$suffix")
            auth.onEmailChange("flow-$suffix@example.com")
            auth.onRegisterPasswordChange("first-password")
            auth.onInviteCodeChange(account)
            auth.submitRegister()
            until("the invite's check") {
                ((add.state.value as? CommunityAddState.Preview)?.check) is InviteCheck.Ready
            }
            val preview = add.state.value as CommunityAddState.Preview
            assertEquals(code, preview.code)
            assertEquals(InviteCheck.Ready("inviter", null), preview.check)
            // An invite with no communities of its own joins nothing, and says so.
            add.join()
            until("the join's answer") { (add.state.value as? CommunityAddState.Preview)?.outcome != null }
            assertEquals(
                JoinOutcome.Refused(CommunityAddText.NOTHING_TO_JOIN),
                (add.state.value as CommunityAddState.Preview).outcome,
            )

            // Create, from the dock's "+": the new community opens, and the dock lists it.
            until("the permission to create") { add.canCreate.value }
            model.addCommunity(CommunityAddStart.Choose)
            assertEquals(CommunityAddState.Choose(canCreate = true), add.state.value)
            add.chooseCreate()
            val name = "Flow Club $suffix"
            add.onName(name)
            add.create()
            until("the new community") { add.state.value == null && (model.navigator.top as? Route.Community)?.id != null }
            val id = (model.navigator.top as Route.Community).id!!
            until("the dock's new community") {
                (model.store.communities.value as? Load.Ready)?.value?.any { it.id == id && it.name == name } == true
            }
        } finally {
            run.close()
        }
    }

    @Test
    fun anAccountCreatedWithTheLinksOwnCodeOpensNoJoinSheet() {
        assumeTrue("android.sh passes the fake server", server != null)
        val url = server!!
        val suffix = java.util.UUID.randomUUID().toString().take(8)
        val code = "SAME$suffix"
        control("public_settings", """{"registrationMode":"INVITE_ONLY"}""")
        control("seed_invite", """{"code":"$code"}""")
        val run = launch(Files.createTempDirectory("semaphore-flow-same-invite").toFile(), MemorySecrets(), MemoryLastCommunity())
        try {
            val model = run.model
            model.openInviteLink("semaphore://join/$code")
            assertNull(probe(model, url))
            model.continueInsecure()
            model.openRegister()
            val auth = model.auth
            assertEquals(code, auth.register.value!!.inviteCode)
            auth.onUsernameChange("same-$suffix")
            auth.onEmailChange("same-$suffix@example.com")
            auth.onRegisterPasswordChange("first-password")
            auth.submitRegister()
            // The session's arrival opens the Lounge and decides the held link in the same step.
            until("the Lounge") { model.navigator.top is Route.Community }
            assertNull("registering redeemed the code: no join sheet for it", model.store.communityAdd.state.value)
            assertFalse(model.inviteWaiting.value)
        } finally {
            run.close()
        }
    }

    @Test
    fun aSessionRevokedWhileSignedInGoesBackToSignInSayingSo() {
        assumeTrue("android.sh passes the fake server", server != null)
        val url = server!!
        val run = launch(Files.createTempDirectory("semaphore-flow-revoked").toFile(), MemorySecrets(), MemoryLastCommunity())
        signInThroughModel(run.model, url)
        // The revoke's reason is sent once, over the socket: a socket still connecting never gets it.
        until("the live connection") { run.host.core().connection() == ConnectionState.CONNECTED }
        // Another device signs in and ends every other session, this running one's included.
        val other = launch(Files.createTempDirectory("semaphore-flow-other").toFile(), MemorySecrets(), MemoryLastCommunity())
        runBlocking { other.host.core().signIn(url, "me", "pw") }
        until("the other device's session") { other.host.core().session() is SessionState.SignedIn }
        assertTrue(runBlocking { other.host.core().revokeOtherSessions() } >= 1u)
        other.close()
        // The socket says why before the REST call ends the session: events arrive in order, so once
        // a later one shows, `sessionTerminated` is in core.
        val channel = "0f6f0c1e-2f4a-4b31-9d6e-3c1a2b4c5d12"
        val typist = "7d0c5a52-6b0e-4d53-9c35-5f1f3a1f0b77"
        control("emit", """{"event":"userTyping","payload":{"channelId":"$channel","userId":"$typist","isTyping":true}}""")
        // Or the session is over already: a request still on its way from the sign-in got the 401
        // first, and a session that ended takes its typing users with it.
        until("the event after the revoke, or the session's end") {
            run.host.core().typingUsers(Conversation.Channel(channel)).isNotEmpty() ||
                run.host.core().session() !is SessionState.SignedIn
        }
        // The running app finds out on its next authenticated call (a 401, then a refused refresh).
        until("sign-in after the revoke") {
            runCatching { runBlocking { run.host.core().file("any-file", false) } }
            run.model.navigator.top == Route.SignIn
        }
        assertEquals("This device was signed out from another device. Sign in again.", run.model.signIn.value?.notice)
        assertEquals(url, run.model.signIn.value?.server?.url)
        assertNull(run.model.server)
        run.close()
    }

    @Test
    fun anUnreachableServerAtLaunchKeepsTheSessionAndRetriesWhenItsBack() {
        assumeTrue("android.sh passes the fake server", server != null)
        val dir = Files.createTempDirectory("semaphore-flow-offline").toFile()
        val secrets = MemorySecrets()
        val last = MemoryLastCommunity()
        // Sign in through a proxy, so the "server" can go away and come back on the same address.
        val proxy = Proxy(URI(server!!))
        val port = proxy.port
        val first = launch(dir, secrets, last)
        runBlocking { first.host.core().signIn(proxy.url, "me", "pw") }
        until("the first session") { first.host.core().session() is SessionState.SignedIn }
        first.close()
        proxy.close()

        val network = FakeNetwork()
        val second = launch(dir, secrets, last, network)
        val state = { second.model.start.value }
        until("the unreachable start") { state() is StartState.Unreachable }
        val unreachable = state() as StartState.Unreachable
        assertEquals("http://127.0.0.1:$port", unreachable.server)
        assertEquals("CLIENT_UNREACHABLE", unreachable.code)
        assertEquals(Route.Start, second.model.navigator.top)

        // The network comes back (a burst of callbacks) while the server is still down: one retry,
        // which is unreachable again, and a watch is still there for the next one. Whether the
        // watch was closed and opened again for the retry is not asserted: the state's collector
        // may never see the short Restoring between two equal Unreachable states (a StateFlow
        // keeps only the latest value), and then the same watch simply stays.
        until("the network watch") { network.registered.get() == 1 }
        assertEquals("the launch's restore", 1, second.core.restores.get())
        repeat(3) { network.available() }
        until("the failed retry") { second.core.restores.get() >= 2 && state() is StartState.Unreachable }
        until("the watch for the next signal") { network.callbacks.size == 1 }
        // Past the debounce: the burst made one retry, not three.
        Thread.sleep(400)
        assertEquals("one retry for the burst", 2, second.core.restores.get())
        assertTrue(state() is StartState.Unreachable)

        // The server is back; the next signal retries once and opens the Lounge.
        val back = Proxy(URI(server), port)
        try {
            repeat(3) { network.available() }
            until("the restored Lounge") { (second.model.navigator.top as? Route.Community)?.id != null }
            until("the watch is closed after leaving the state") { network.callbacks.isEmpty() }
        } finally {
            second.close()
            back.close()
        }
    }

    @Test
    fun aServerTooOldKeepsTheSessionAndTryAgainGoesInAfterTheUpdate() {
        assumeTrue("android.sh passes the fake server", server != null)
        val dir = Files.createTempDirectory("semaphore-flow-too-old").toFile()
        val secrets = MemorySecrets()
        val last = MemoryLastCommunity()
        val first = launch(dir, secrets, last)
        runBlocking { first.host.core().signIn(server!!, "me", "pw") }
        until("the first session") { first.host.core().session() is SessionState.SignedIn }
        first.close()

        control("old_server", """{"old":true}""")
        val second = launch(dir, secrets, last)
        try {
            val state = { second.model.start.value }
            until("the too-old start") { state() is StartState.TooOld }
            assertEquals("This server needs an update", (state() as StartState.TooOld).title)
            assertEquals(Route.Start, second.model.navigator.top)
            second.model.retryRestore()
            until("the retry to say the same") { second.core.restores.get() >= 2 && state() is StartState.TooOld }
            // "Change server": the connect screen, where connecting says it inline.
            second.model.useAnotherServer()
            assertEquals(Route.Connect, second.model.navigator.top)
            second.model.connect()
            until("the inline message") { second.model.connect.value.failure is ConnectFailure.ServerTooOld }
        } finally {
            second.close()
            control("old_server", """{"old":false}""")
        }

        // The stored session outlived all of it.
        val third = launch(dir, secrets, last)
        try {
            until("the restored Lounge") { (third.model.navigator.top as? Route.Community)?.id != null }
        } finally {
            third.close()
        }
    }

    @Test
    fun tryAgainAfterTheServerWasUpdatedGoesIn() {
        assumeTrue("android.sh passes the fake server", server != null)
        val dir = Files.createTempDirectory("semaphore-flow-updated").toFile()
        val secrets = MemorySecrets()
        val last = MemoryLastCommunity()
        val first = launch(dir, secrets, last)
        runBlocking { first.host.core().signIn(server!!, "me", "pw") }
        until("the first session") { first.host.core().session() is SessionState.SignedIn }
        first.close()

        control("old_server", """{"old":true}""")
        val second = launch(dir, secrets, last)
        try {
            until("the too-old start") { second.model.start.value is StartState.TooOld }
            control("old_server", """{"old":false}""")
            second.model.retryRestore()
            until("the Lounge") { (second.model.navigator.top as? Route.Community)?.id != null }
        } finally {
            control("old_server", """{"old":false}""")
            second.close()
        }
    }

    /** A start that finds the server too old, which is then updated: [wake] must lead into the app. */
    private fun afterAnUpdate(
        whileSignedIn: (AppModel) -> Unit = {},
        whileTooOld: (AppModel) -> Unit = {},
        wake: (AppModel, FakeNetwork) -> Unit,
        then: (AppModel) -> Unit = {},
    ) {
        assumeTrue("android.sh passes the fake server", server != null)
        val dir = Files.createTempDirectory("semaphore-flow-wake").toFile()
        val secrets = MemorySecrets()
        val last = MemoryLastCommunity()
        val first = launch(dir, secrets, last)
        runBlocking { first.host.core().signIn(server!!, "me", "pw") }
        until("the first session") { first.host.core().session() is SessionState.SignedIn }
        whileSignedIn(first.model)
        first.close()

        control("old_server", """{"old":true}""")
        val network = FakeNetwork()
        val second = launch(dir, secrets, last, network)
        try {
            until("the too-old start") { second.model.start.value is StartState.TooOld }
            whileTooOld(second.model)
            control("old_server", """{"old":false}""")
            wake(second.model, network)
            until("the signed-in app") { second.core.session() is SessionState.SignedIn }
            until("past the start") { second.model.navigator.top != Route.Start }
            then(second.model)
        } finally {
            control("old_server", """{"old":false}""")
            second.close()
        }
    }

    @Test
    fun aServerTooOldIsAskedAgainWhenTheNetworkReturns() =
        afterAnUpdate(wake = { _, network ->
            until("the network watch") { network.callbacks.size == 1 }
            network.available()
        })

    @Test
    fun aServerTooOldIsAskedAgainWhenTheAppComesBack() =
        afterAnUpdate(wake = { model, _ -> model.appForegrounded() })

    @Test
    fun aServerTooOldIsAskedAgainForANotificationAction() =
        afterAnUpdate(wake = { model, _ -> model.actionBegan() })

    @Test
    fun anAppLinkOpenedWhileTheServerIsTooOldOpensAfterTheRetry() = afterAnUpdate(
        whileTooOld = { assertTrue(it.openAppLink("semaphore://direct-messages")) },
        wake = { model, _ -> model.retryRestore() },
        then = { model -> until("the linked inbox") { model.navigator.stack.value.contains(Route.Inbox) } },
    )

    @Test
    fun aNotificationTappedWhileTheServerIsTooOldOpensAfterTheRetry() {
        var tapped: MessageLink? = null
        var channel = ""
        afterAnUpdate(
            whileSignedIn = { model ->
                val store = model.store
                until("Lumen Studio") {
                    (store.communities.value as? Load.Ready)?.value?.any { it.name == "Lumen Studio" } == true
                }
                val lumen = (store.communities.value as Load.Ready).value.first { it.name == "Lumen Studio" }
                val channels = store.watch(lumen.id)
                until("design in Lumen's channels") {
                    (channels.value as? Load.Ready)?.value?.text?.any { it.name == "design" } == true
                }
                channel = (channels.value as Load.Ready).value.text.first { it.name == "design" }.id
                tapped = MessageLink(lumen.id, Conversation.Channel(channel), null)
            },
            whileTooOld = { it.openLink(tapped!!) },
            wake = { model, _ -> model.retryRestore() },
            then = { model ->
                until("the tapped channel") { (model.navigator.top as? Route.Channel)?.channelId == channel }
            },
        )
    }

    @Test
    fun retryRestoreByHandAndUseAnotherServerFromUnreachable() {
        assumeTrue("android.sh passes the fake server", server != null)
        val dir = Files.createTempDirectory("semaphore-flow-offline2").toFile()
        val secrets = MemorySecrets()
        val last = MemoryLastCommunity()
        val proxy = Proxy(URI(server!!))
        val port = proxy.port
        val first = launch(dir, secrets, last)
        runBlocking { first.host.core().signIn(proxy.url, "me", "pw") }
        until("the first session") { first.host.core().session() is SessionState.SignedIn }
        first.close()
        proxy.close()

        val network = FakeNetwork()
        val second = launch(dir, secrets, last, network)
        until("the unreachable start") { second.model.start.value is StartState.Unreachable }
        // "Try again" while it is still down stays here.
        second.model.retryRestore()
        until("the retry to fail again") { second.core.restores.get() >= 2 && second.model.start.value is StartState.Unreachable }
        assertEquals("one watch, however many retries fail", 1, network.registered.get())
        assertEquals(Route.Start, second.model.navigator.top)
        // "Use another server": the connect screen, with the address filled in and the watch gone.
        second.model.useAnotherServer()
        assertEquals(Route.Connect, second.model.navigator.top)
        assertEquals("127.0.0.1:$port", second.model.connect.value.url)
        assertEquals(ServerScheme.Http, second.model.connect.value.scheme)
        assertNull(second.model.connect.value.failure)
        until("the watch to close") { network.callbacks.isEmpty() }
        // The old server coming back no longer pulls the app away from the connect screen.
        network.available()
        Thread.sleep(400)
        assertEquals(Route.Connect, second.model.navigator.top)
        second.close()
    }

    @Test
    fun aBannedRestoreSaysWhyOnSignIn() {
        assumeTrue("android.sh passes the fake server", server != null)
        val url = server!!
        val dir = Files.createTempDirectory("semaphore-flow-banned").toFile()
        val secrets = MemorySecrets()
        val last = MemoryLastCommunity()
        val first = launch(dir, secrets, last)
        signInThroughModel(first.model, url)
        first.close()

        control("fail_route", """{"operationId":"AuthController_refresh","status":401,"code":"ACCOUNT_BANNED"}""")
        val second = launch(dir, secrets, last)
        try {
            until("sign-in after the ban") { second.model.navigator.top == Route.SignIn }
            assertEquals("You were signed out because this account was banned.", second.model.signIn.value?.notice)
            assertEquals(url, second.model.signIn.value?.server?.url)
        } finally {
            second.close()
        }
    }

    @Test
    @OptIn(kotlinx.coroutines.ExperimentalCoroutinesApi::class)
    fun aTimedRetrySignsIn() {
        assumeTrue("android.sh passes the fake server", server != null)
        val dir = Files.createTempDirectory("semaphore-flow-timed").toFile()
        val secrets = MemorySecrets()
        val last = MemoryLastCommunity()
        val proxy = Proxy(URI(server!!))
        val port = proxy.port
        val first = launch(dir, secrets, last)
        runBlocking { first.host.core().signIn(proxy.url, "me", "pw") }
        until("the first session") { first.host.core().session() is SessionState.SignedIn }
        first.close()
        proxy.close()

        val scheduler = TestCoroutineScheduler()
        val second = launch(dir, secrets, last, dispatcher = StandardTestDispatcher(scheduler))
        try {
            val state = { second.model.start.value }
            pumpUntil(scheduler, "the unreachable start") { state() is StartState.Unreachable }
            assertEquals("the launch's restore", 1, second.core.restores.get())

            // The server is back before the timer fires: the retry still waits for core's delay.
            val back = Proxy(URI(server), port)
            try {
                scheduler.advanceTimeBy(1_999)
                scheduler.runCurrent()
                assertEquals("no retry before the 2 s delay", 1, second.core.restores.get())
                assertTrue(state() is StartState.Unreachable)

                scheduler.advanceTimeBy(1)
                scheduler.runCurrent()
                pumpUntil(scheduler, "the restored Lounge") { (second.model.navigator.top as? Route.Community)?.id != null }
                assertEquals("one timed retry", 2, second.core.restores.get())

                // Signing in stops the timer.
                scheduler.advanceTimeBy(60_000)
                scheduler.runCurrent()
                assertEquals("no retry after signing in", 2, second.core.restores.get())
            } finally {
                back.close()
            }
        } finally {
            second.close()
        }
    }

    /** Runs [body] on an app whose server went away before its start, on a virtual clock. */
    private fun unreachableStart(
        inForeground: () -> Boolean = { true },
        body: (Run, TestCoroutineScheduler) -> Unit,
    ) {
        assumeTrue("android.sh passes the fake server", server != null)
        val dir = Files.createTempDirectory("semaphore-flow-unreachable").toFile()
        val secrets = MemorySecrets()
        val last = MemoryLastCommunity()
        val proxy = Proxy(URI(server!!))
        val first = launch(dir, secrets, last)
        runBlocking { first.host.core().signIn(proxy.url, "me", "pw") }
        until("the first session") { first.host.core().session() is SessionState.SignedIn }
        first.close()
        proxy.close()

        val scheduler = TestCoroutineScheduler()
        val run = launch(dir, secrets, last, dispatcher = StandardTestDispatcher(scheduler), inForeground = inForeground)
        try {
            pumpUntil(scheduler, "the unreachable start") { run.model.start.value is StartState.Unreachable }
            body(run, scheduler)
        } finally {
            run.close()
        }
    }

    @Test
    fun aSignInLinkHeldWhileTheServerCantBeReachedIsSaidAndOpensOnLeaving() = unreachableStart { run, _ ->
        run.model.openSignInLink("$SIGN_IN_LINK?server=https%3A%2F%2Fchat.example.com&v=1&s=${"a".repeat(43)}")
        assertTrue("said on the start screen", run.model.signInLinkWaiting.value)
        assertNull(run.model.codeSignIn.state.value)
        run.model.useAnotherServer()
        assertFalse(run.model.signInLinkWaiting.value)
        assertNotNull(run.model.codeSignIn.state.value)
    }

    @Test
    fun signingInAgainStopsTheRetries() = unreachableStart { run, scheduler ->
        run.model.useAnotherServer()
        scheduler.advanceTimeBy(120_000)
        scheduler.runCurrent()
        run.model.retryRestore()
        scheduler.runCurrent()
        assertEquals("only the launch's restore", 1, run.core.restores.get())
        assertEquals(Route.Connect, run.model.navigator.top)
        assertEquals(StartState.Starting, run.model.start.value)
    }

    @Test
    fun aHiddenAppRetriesOnlyOnceItIsBackOnScreen() {
        var visible = true
        unreachableStart(inForeground = { visible }) { run, scheduler ->
            visible = false
            run.model.appBackgrounded()
            scheduler.advanceTimeBy(120_000)
            scheduler.runCurrent()
            assertEquals("no retry while hidden", 1, run.core.restores.get())

            visible = true
            run.model.appForegrounded()
            scheduler.advanceTimeBy(101)
            pumpUntil(scheduler, "the retry on return") { run.core.restores.get() == 2 }
        }
    }

    @Test
    fun aServerErrorShowsFixedTextNeverTheResponseBody() {
        assumeTrue("android.sh passes the fake server", server != null)
        val proxy = Proxy(URI(server!!))
        val run = launch(Files.createTempDirectory("semaphore-flow-502").toFile(), MemorySecrets(), MemoryLastCommunity())
        try {
            // A server answering Semaphore's probe with an HTML 502: ConnectFailure.Failed, fixed text.
            val badGateway = badGatewayServer()
            val failure = probe(run.model, badGateway)
            assertEquals(ConnectFailure.Failed(SERVER_ERROR_FALLBACK), failure)
            assertTrue(!(failure as ConnectFailure.Failed).message.contains("<"))

            // A login answered with the same page.
            proxy.failLogin = true
            assertNull(probe(run.model, proxy.url))
            run.model.continueInsecure()
            run.model.onUsernameChange("me")
            run.model.onPasswordChange("pw")
            run.model.signIn()
            until("the sign-in error") { run.model.signIn.value?.error != null }
            assertEquals("The server had a problem. Try again in a moment.", run.model.signIn.value?.error)
        } finally {
            run.close()
            proxy.close()
        }
    }

    /** A port that answers every request with an HTML 502 page, as a proxy in front of a dead backend. */
    private fun badGatewayServer(): String {
        val socket = ServerSocket(0)
        thread(isDaemon = true) {
            while (!socket.isClosed) {
                val client = runCatching { socket.accept() }.getOrNull() ?: break
                thread(isDaemon = true) {
                    client.use {
                        val reader = it.getInputStream().bufferedReader()
                        while (reader.readLine()?.isNotEmpty() == true) Unit
                        val page = "<html><head><title>502 Bad Gateway</title></head></html>"
                        it.getOutputStream().write(
                            ("HTTP/1.1 502 Bad Gateway\r\ncontent-type: text/html\r\ncontent-length: ${page.length}\r\n" +
                                "connection: close\r\n\r\n$page").toByteArray(),
                        )
                    }
                }
            }
        }
        return "http://127.0.0.1:${socket.localPort}"
    }

    @Test
    fun aLinkTappedBeforeSignInIsNotOpenedAfterIt() {
        assumeTrue("android.sh passes the fake server", server != null)
        val url = server!!
        val run = launch(
            Files.createTempDirectory("semaphore-flow-link").toFile(),
            MemorySecrets(),
            MemoryLastCommunity(),
        )
        val model = run.model
        try {
            assertEquals(Route.Connect, model.navigator.top)
            // A notification of a session that has ended (signed out, the tap arrived late): its
            // channel is of another account's session, so signing in must not open it.
            model.openLink(
                MessageLink(
                    "0f6f0c1e-2f4a-4b31-9d6e-3c1a2b4c5d11",
                    Conversation.Channel("0f6f0c1e-2f4a-4b31-9d6e-3c1a2b4c5d12"),
                    null,
                ),
            )
            signInThroughModel(model, url)
            until("the signed-in Lounge") { (model.navigator.top as? Route.Community)?.id != null }
            assertTrue(
                "the link did not survive sign-in: ${model.navigator.stack.value}",
                model.navigator.stack.value.none { it is Route.Channel },
            )

            // Signed in, a tap opens its channel at once.
            val store = model.store
            until("Lumen Studio in the communities") {
                (store.communities.value as? Load.Ready)?.value?.any { it.name == "Lumen Studio" } == true
            }
            val lumen = (store.communities.value as Load.Ready).value.first { it.name == "Lumen Studio" }
            val channels = store.watch(lumen.id)
            until("design in Lumen's channels") {
                (channels.value as? Load.Ready)?.value?.text?.any { it.name == "design" } == true
            }
            val design = (channels.value as Load.Ready).value.text.first { it.name == "design" }
            model.openLink(MessageLink(lumen.id, Conversation.Channel(design.id), null))
            until("the tapped channel") { model.navigator.top == Route.Channel(lumen.id, design.id) }
        } finally {
            run.close()
        }
    }

    @Test
    fun aFriendRequestsTapOpensPendingForItsOwnAccountOnlyAndThroughARestore() {
        assumeTrue("android.sh passes the fake server", server != null)
        val url = server!!
        val dir = Files.createTempDirectory("semaphore-flow-friends").toFile()
        val secrets = MemorySecrets()
        val first = launch(dir, secrets, MemoryLastCommunity())
        val me = try {
            // On the sign-in screens there is no session for it.
            first.model.openFriendRequests(FriendsTap(null))
            signInThroughModel(first.model, url)
            until("the signed-in Lounge") { (first.model.navigator.top as? Route.Community)?.id != null }
            val me = (first.host.core().session() as SessionState.SignedIn).me.id
            first.model.openFriendRequests(FriendsTap("another-account"))
            assertTrue(first.model.navigator.top is Route.Community)
            // The tab as it was each time the stack showed Friends: never another one first.
            val tabs = java.util.concurrent.CopyOnWriteArrayList<FriendsTab>()
            val watching = CoroutineScope(Dispatchers.Unconfined).launch {
                first.model.navigator.stack.collect { stack ->
                    if (stack.lastOrNull() == Route.Friends) tabs += first.model.store.friends.model.value.tab
                }
            }
            first.model.openFriendRequests(FriendsTap(me))
            // The Lounge shows a moment before the sign-in is marked done; a tap in between is kept
            // and opened then.
            until("Friends") { tabs.isNotEmpty() }
            watching.cancel()
            assertEquals(listOf(FriendsTab.Pending), tabs.toList())
            assertEquals(Route.Friends, first.model.navigator.top)
            assertEquals(FriendsTab.Pending, first.model.store.friends.model.value.tab)
            me
        } finally {
            first.close()
        }

        // The tap that started the app waits for the restore, another account's included.
        for ((user, opens) in listOf(me to true, "another-account" to false)) {
            val run = launch(dir, secrets, MemoryLastCommunity())
            try {
                run.model.openFriendRequests(FriendsTap(user))
                until("the restored session") { run.host.core().session() is SessionState.SignedIn }
                if (opens) {
                    until("Friends") { run.model.navigator.top == Route.Friends }
                } else {
                    until("the Lounge") { run.model.navigator.top is Route.Community }
                    assertTrue(run.model.navigator.stack.value.none { it == Route.Friends })
                }
            } finally {
                run.close()
            }
        }
    }

    @Test
    fun aColdStartIsNotASessionEndButSigningOutIs() {
        assumeTrue("android.sh passes the fake server", server != null)
        val url = server!!
        val ends = AtomicInteger()
        val run = launch(
            Files.createTempDirectory("semaphore-flow-ended").toFile(),
            MemorySecrets(),
            MemoryLastCommunity(),
            onSignedOut = { ends.incrementAndGet() },
        )
        try {
            // The cold start's signed-out read is not an end; signing in does not end one either.
            signInThroughModel(run.model, url)
            assertEquals(0, ends.get())
            assertTrue(run.host.core().session() is SessionState.SignedIn)

            // The session ending (sign-out, a revoke, an expiry) is.
            runBlocking { run.host.core().signOut() }
            until("the session end") { ends.get() == 1 }
            until("the signed-out screen") { run.model.navigator.top == Route.SignIn }
        } finally {
            run.close()
        }
    }

    private class MemoryOwner : NotificationOwnerStore {
        @Volatile override var owner: PushOwner? = null
    }

    /** Counts the clears that reach the notifications (and their shortcuts). */
    private class CountingNotifier : Notifier {
        val cleared = AtomicInteger()
        override fun show(notification: uniffi.semaphore.OsNotification) = Unit
        override fun withdraw(tag: String) = Unit
        override fun withdrawRead(tag: String?, readUpToMs: Long?) = Unit
        override fun withdrawAll() = Unit
        override fun clearAll() {
            cleared.incrementAndGet()
        }
    }

    @Test
    fun notificationsAndShortcutsSurviveAColdStartsRestoreAndGoOnlyWhenTheSessionEnds() {
        assumeTrue("android.sh passes the fake server", server != null)
        val url = server!!
        val dir = Files.createTempDirectory("semaphore-flow-notifications").toFile()
        val secrets = MemorySecrets()
        val last = MemoryLastCommunity()
        val first = launch(dir, secrets, last)
        signInThroughModel(first.model, url)
        first.close()

        // A cold start (a Reply tapped with the process gone): its signed-out read, then the restore.
        val notifier = CountingNotifier()
        val owners = MemoryOwner()
        val second = launch(dir, secrets, last, notifications = SessionNotifications(notifier, owners))
        until("the restored Lounge") { (second.model.navigator.top as? Route.Community)?.id != null }
        assertEquals("nothing cleared by the cold start or its restore", 0, notifier.cleared.get())

        // Signing out does clear.
        runBlocking { second.host.core().signOut() }
        until("cleared at sign-out") { notifier.cleared.get() == 1 }
        until("the signed-out screen") { second.model.navigator.top == Route.SignIn }
        second.close()

        // A start whose restore comes back with no session clears what the last one left.
        val stale = CountingNotifier()
        val third = launch(dir, secrets, last, notifications = SessionNotifications(stale, MemoryOwner()))
        until("cleared after the empty restore") { stale.cleared.get() == 1 }
        third.close()
    }

    /** A start with an owner in the push store, whose restore comes back signed out. */
    private fun assertRestoreEndsPush(dir: File, secrets: SecretStore, last: LastCommunity) {
        val store = PushRegistrarJvmTest.MemoryPushStore().apply { owner = PushOwner(server!!, "me") }
        val distributor = PushRegistrarJvmTest.FakeDistributor(emptyList())
        val registrar = PushRegistrar(store, distributor, "test")
        val notifier = CountingNotifier()
        val run = launch(
            dir, secrets, last,
            notifications = SessionNotifications(notifier, MemoryOwner()),
            endPush = { runBlocking { registrar.sessionEnded() } },
        )
        try {
            until("the restore to clear") { notifier.cleared.get() == 1 }
            assertNull(store.owner)
            assertEquals(1, distributor.unregistered)
        } finally {
            run.close()
        }
    }

    @Test
    fun aRestoreWithNoSessionEndsPush() {
        assumeTrue("android.sh passes the fake server", server != null)
        val dir = Files.createTempDirectory("semaphore-flow-push-none").toFile()
        val secrets = MemorySecrets()
        val last = MemoryLastCommunity()
        val first = launch(dir, secrets, last)
        signInThroughModel(first.model, server!!)
        first.close()
        // The stored session can't be read any more.
        secrets.values.clear()
        assertRestoreEndsPush(dir, secrets, last)
    }

    @Test
    fun aRefusedRestoreEndsPush() {
        assumeTrue("android.sh passes the fake server", server != null)
        val dir = Files.createTempDirectory("semaphore-flow-push-refused").toFile()
        val secrets = MemorySecrets()
        val last = MemoryLastCommunity()
        val first = launch(dir, secrets, last)
        signInThroughModel(first.model, server!!)
        first.close()
        control("fail_route", """{"operationId":"AuthController_refresh","status":401,"code":"UNAUTHORIZED"}""")
        assertRestoreEndsPush(dir, secrets, last)
    }

    /** Signed in once, with the screens saved; then a start whose store can't be read until [readable]. */
    private class UnreadableStart(val secrets: MemorySecrets, val place: SavedPlace) {
        val readable = java.util.concurrent.atomic.AtomicBoolean()
        val store = object : SecretStore by secrets {
            override fun load(key: String): String? =
                if (readable.get()) secrets.load(key) else throw SecretStoreException.Failed("KeyStoreException: busy")
        }
    }

    private fun unreadableStart(dir: File, last: LastCommunity): UnreadableStart {
        val secrets = MemorySecrets()
        val first = launch(dir, secrets, last)
        signInThroughModel(first.model, server!!)
        val community = (first.model.navigator.top as Route.Community).id!!
        until("its channels") { (first.model.store.watch(community).value as? Load.Ready) != null }
        first.model.openChannelFromList((first.model.store.watch(community).value as Load.Ready).value.text.last().id)
        val place = SavedPlace.decode(first.model.savedPlace())!!
        first.close()
        return UnreadableStart(secrets, place)
    }

    private fun waitsForTheStore(run: Run) = until("the start that waits for the store") {
        (run.model.start.value as? StartState.Unreachable)?.code == StartState.STORE_UNREADABLE
    }

    @Test
    fun aStartThatCantReadTheStoreWaitsAndGoesOnSignedIn() {
        assumeTrue("android.sh passes the fake server", server != null)
        for (byHand in listOf(false, true)) {
            val dir = Files.createTempDirectory("semaphore-flow-unreadable").toFile()
            val last = MemoryLastCommunity()
            val before = unreadableStart(dir, last)
            val device = before.secrets.values["device-id:$server"]
            assertNotNull(device)
            val notifier = CountingNotifier()
            val ended = AtomicInteger()
            val recents = RecentConversations.InMemory().apply { opened("dm:kept") }
            val run = launch(
                dir, before.store, last,
                notifications = SessionNotifications(notifier, MemoryOwner()),
                endPush = { ended.incrementAndGet() },
                dropCaptures = { ended.incrementAndGet() },
                recents = recents,
                // By hand: no timer runs while the app is hidden.
                inForeground = { !byHand },
            )
            try {
                run.model.restorePlace(before.place.encode())
                waitsForTheStore(run)
                assertEquals(Route.Start, run.model.navigator.top)
                assertEquals("the place is still there to save", before.place.encode(), run.model.savedPlace())
                // Still not readable: it goes on waiting.
                run.model.retryRestore()
                until("the failed retry") { run.core.restores.get() >= 2 }
                waitsForTheStore(run)
                assertEquals("nothing ended", 0, ended.get() + notifier.cleared.get())
                assertTrue("dm:kept" in recents.keys.value)

                before.readable.set(true)
                if (byHand) run.model.retryRestore()
                until("the saved screens") { run.model.navigator.stack.value == before.place.routes }
                assertTrue(run.host.core().session() is SessionState.SignedIn)
                assertEquals(device, before.secrets.values["device-id:$server"])
            } finally {
                run.close()
            }
        }
    }

    /** The store answers after the wait for it is over: it is fine by now, this attempt had no answer. */
    @Test
    fun aStoreThatAnswersTooLateKeepsTheStartWaiting() {
        assumeTrue("android.sh passes the fake server", server != null)
        val dir = Files.createTempDirectory("semaphore-flow-late").toFile()
        val last = MemoryLastCommunity()
        val before = unreadableStart(dir, last)
        val token = before.secrets.values.entries.single { it.key.startsWith("refresh-token") }.toPair()
        val ended = AtomicInteger()
        val run = launch(
            dir, before.store, last,
            notifications = SessionNotifications(CountingNotifier(), MemoryOwner()),
            endPush = { ended.incrementAndGet() },
            // No timer: each retry is this test's.
            inForeground = { false },
        )
        try {
            waitsForTheStore(run)
            run.core.reread = SessionStorage.UNAVAILABLE
            before.secrets.values.remove(token.first)
            before.readable.set(true)
            run.model.retryRestore()
            until("the retry") { run.core.restores.get() == 2 && run.model.start.value !is StartState.Restoring }
            assertEquals(SessionStorage.STORED, run.core.sessionStorage())
            waitsForTheStore(run)
            assertEquals("nothing ended", 0, ended.get())

            run.core.reread = null
            before.secrets.values[token.first] = token.second
            run.model.retryRestore()
            until("the session") { run.host.core().session() is SessionState.SignedIn }
        } finally {
            run.close()
        }
    }

    @Test
    fun aTapWhileTheStartWaitsOpensOnceSignedInButNotForAnotherSignIn() {
        assumeTrue("android.sh passes the fake server", server != null)
        for (another in listOf(false, true)) {
            val dir = Files.createTempDirectory("semaphore-flow-unreadable-tap").toFile()
            val last = MemoryLastCommunity()
            val before = unreadableStart(dir, last)
            val channel = before.place.routes.last() as Route.Channel
            val run = launch(dir, before.store, last)
            try {
                waitsForTheStore(run)
                run.model.openLink(MessageLink(channel.communityId, Conversation.Channel(channel.channelId), null))
                if (another) {
                    run.model.useAnotherServer()
                    assertEquals(Route.Connect, run.model.navigator.top)
                }
                before.readable.set(true)
                if (another) {
                    runBlocking { run.host.core().signIn(server!!, "me", "pw") }
                    until("the Lounge") { (run.model.navigator.top as? Route.Community)?.id != null }
                    assertEquals(1, run.model.navigator.stack.value.size)
                } else {
                    until("the tapped channel") { run.model.navigator.top == channel }
                }
            } finally {
                run.close()
            }
        }
    }

    /** Signed out while the app was gone: the photo that session was taking goes too. */
    @Test
    fun aRestoreThatComesBackSignedOutDropsTheCaptures() {
        assumeTrue("android.sh passes the fake server", server != null)
        val dir = Files.createTempDirectory("semaphore-flow-captures").toFile()
        val before = unreadableStart(dir, MemoryLastCommunity())
        before.secrets.values.keys.removeAll { it.startsWith("refresh-token") }
        val dropped = AtomicInteger()
        val run = launch(
            dir, before.secrets, MemoryLastCommunity(),
            notifications = SessionNotifications(CountingNotifier(), MemoryOwner()),
            dropCaptures = { dropped.incrementAndGet() },
        )
        try {
            until("the captures dropped") { dropped.get() == 1 }
        } finally {
            run.close()
        }
    }

    private class Replies : ActionNotifier {
        override fun friendRequestSending(action: FriendAction) = Unit
        override fun friendRequestFailed(action: FriendAction, text: String) = Unit
        val sent = CopyOnWriteArrayList<String>()
        val failed = CopyOnWriteArrayList<ReplyFailure>()
        override fun replied(target: ActionTarget, text: String) {
            sent += text
        }
        override fun replyFailed(target: ActionTarget, text: String, why: ReplyFailure) {
            failed += why
        }
        override fun readUpTo(tag: String, messageId: String) = Unit
        override fun withdraw(tag: String) = Unit
    }

    /**
     * A process a notification's Reply started (no window), whose first restore can't reach the
     * server. The server comes back while the reply waits ([whileRunning]), or between an action
     * that ended and the next one.
     */
    private fun assertReplyAfterAnUnreachableRestore(whileRunning: Boolean) {
        assumeTrue("android.sh passes the fake server", server != null && channelId != null)
        val dir = Files.createTempDirectory("semaphore-flow-reply").toFile()
        val secrets = MemorySecrets()
        val last = MemoryLastCommunity()
        val proxy = Proxy(URI(server!!))
        val port = proxy.port
        val first = launch(dir, secrets, last)
        runBlocking { first.host.core().signIn(proxy.url, "me", "pw") }
        until("the first session") { first.host.core().session() is SessionState.SignedIn }
        val me = (first.host.core().session() as SessionState.SignedIn).me.id
        first.close()
        proxy.close()

        val lifecycle = HostLifecycle()
        if (whileRunning) lifecycle.notificationAction(true)
        val network = FakeNetwork()
        val second = launch(
            dir, secrets, last, network,
            inForeground = { lifecycle.foreground },
            actionRunning = { lifecycle.actionRunning },
        )
        var back: Proxy? = null
        try {
            until("the unreachable start") { second.model.start.value is StartState.Unreachable }
            until("the network watch") { network.callbacks.size == 1 }
            back = Proxy(URI(server), port)
            if (whileRunning) {
                network.available()
            } else {
                // No action runs: the returning network is not waited for.
                network.available()
                Thread.sleep(400)
                assertEquals(1, second.core.restores.get())
                lifecycle.notificationAction(true)
                second.model.actionBegan()
            }
            val replies = Replies()
            val handler = NotificationActionHandler({ SemaphoreActionCore(second.host.core()) }, replies)
            val link = MessageLink(null, Conversation.Channel(channelId!!), null)
            val target = ActionTarget("channel:$channelId", NotificationTap(link, null), PushOwner(proxy.url, me))
            val sent = runBlocking { withTimeout(flowTimeoutMs) { handler.reply(target, "from the notification") } }
            assertTrue("not sent: ${replies.failed}", sent)
            assertEquals(listOf("from the notification"), replies.sent.toList())
        } finally {
            second.close()
            back?.close()
        }
    }

    @Test
    fun aReplyInAProcessWithNoWindowGoesOutOnceTheNetworkIsBack() = assertReplyAfterAnUnreachableRestore(whileRunning = true)

    @Test
    fun aLaterActionRetriesAnUnreachableRestore() = assertReplyAfterAnUnreachableRestore(whileRunning = false)

    @Test
    fun anOfflineStartThenASignInAsAnotherAccountClearsTheFirstOnesNotifications() {
        assumeTrue("android.sh passes the fake server", server != null)
        val other = System.getProperty("semaphore.authorId")
        assumeTrue("android.sh passes another user", other != null)
        val url = server!!
        val dir = Files.createTempDirectory("semaphore-flow-switch").toFile()
        val secrets = MemorySecrets()
        val last = MemoryLastCommunity()
        val owners = MemoryOwner()
        val notifier = CountingNotifier()
        val first = launch(dir, secrets, last, notifications = SessionNotifications(notifier, owners))
        signInThroughModel(first.model, url)
        until("the first account recorded") { owners.owner != null }
        val firstOwner = owners.owner!!
        first.close()

        // The next start is offline: the restore is unreachable, which ends nothing.
        val second = launch(dir, secrets, last, notifications = SessionNotifications(notifier, owners), offline = true)
        until("the unreachable start") { second.model.start.value is StartState.Unreachable }
        assertEquals(0, notifier.cleared.get())
        assertEquals(firstOwner, owners.owner)

        // "Other server", then a sign-in as someone else: the first account's notifications go.
        control("sign_in_as", "{\"username\":\"switcher\",\"userId\":\"$other\"}")
        second.model.useAnotherServer()
        signInThroughModel(second.model, url, username = "switcher")
        until("cleared for the other account") { notifier.cleared.get() == 1 }
        assertEquals(other, owners.owner?.userId)
        second.close()
    }

    @Test
    fun anAnswerForAnAddressChangedUnderItClearsTheProbe() {
        val run = launch(
            Files.createTempDirectory("semaphore-stale-probe").toFile(),
            MemorySecrets(),
            MemoryLastCommunity(),
        )
        try {
            HeldProbe().use { held ->
                run.model.onUrlChange(held.url)
                run.model.connect()
                assertTrue("the probe started", run.model.connect.value.probing)
                assertTrue("the probe reached the server", held.received.await(15, TimeUnit.SECONDS))
                // The address changes while this one's probe is still unanswered.
                val port = closedPort()
                run.model.onUrlChange("http://127.0.0.1:$port")
                held.answer()
                until("the stale answer") { !run.model.connect.value.probing }
                assertEquals("127.0.0.1:$port", run.model.connect.value.url)
                assertEquals(ServerScheme.Http, run.model.connect.value.scheme)
                assertNull("the stale answer left no failure", run.model.connect.value.failure)
            }
        } finally {
            run.close()
        }
    }

    @Test
    fun coreRowsBecomeTheScreensModels() {
        val community = CommunityRow("c", "Lumen", null, 4u, 0u)
        assertEquals(false, CoreStore.summary(community).mentions > 0)
        assertTrue(CoreStore.summary(community).unread)
        assertNull("no icon, no picture", CoreStore.summary(community).iconFileId)
        assertEquals("the icon's file id reaches the dock", "f-icon", CoreStore.summary(community.copy(avatarFileId = "f-icon")).iconFileId)
        fun row(id: String, kind: ChannelKind, private: Boolean = false, preset: ChannelPreset = ChannelPreset.NORMAL) =
            ChannelRow(
                id = id, communityId = "c", name = id, kind = kind, isPrivate = private, position = 0,
                unreadCount = 0u, mentionCount = 2u,
                voiceUsers = listOf(UserView("u", "priya", "Priya", null), UserView("v", "sam", null, null)),
                voiceDeafened = listOf("u"), voiceServerMuted = listOf("v"),
                slowmodeSeconds = 0u, permissions = null as ChannelPermissions?, preset = preset,
            )
        val mapped = CoreStore.channelsOf(
            listOf(
                row("news", ChannelKind.TEXT, private = true, preset = ChannelPreset.ANNOUNCEMENT),
                row("leads", ChannelKind.TEXT, private = true),
                row("odd", ChannelKind.UNKNOWN),
                row("room", ChannelKind.VOICE),
            ),
            me = "v",
        )
        assertEquals(listOf(false, true), mapped.voice.single().people.map { it.you })
        assertEquals(listOf(ChannelIcon.Megaphone, ChannelIcon.Lock), mapped.text.map { it.icon })
        assertEquals(listOf("Priya", "sam"), mapped.voice.single().people.map { it.name })
        assertEquals(listOf(true, false), mapped.voice.single().people.map { it.deafened })
        assertEquals(listOf(false, true), mapped.voice.single().people.map { it.serverMuted })
        assertEquals("You were banned from Lumen.", CoreStore.removalMessage("Lumen", RemovalCause.Banned(null, null)))
        assertEquals("A community you were in was deleted.", CoreStore.removalMessage("", RemovalCause.Deleted))
        // Leaving is the user's own doing: nothing to say.
        assertEquals(null, CoreStore.removalMessage("Lumen", RemovalCause.Left))
    }

    @Test
    fun aPastedUrlFillsTheSchemeSelectorAndHost() {
        val run = launch(
            Files.createTempDirectory("semaphore-connect-parse").toFile(),
            MemorySecrets(),
            MemoryLastCommunity(),
        )
        try {
            val model = run.model
            model.onUrlChange("http://127.0.0.1:3000")
            assertEquals(ServerScheme.Http, model.connect.value.scheme)
            assertEquals("127.0.0.1:3000", model.connect.value.url)

            model.onUrlChange("  https://chat.example.com/  ")
            assertEquals(ServerScheme.Https, model.connect.value.scheme)
            assertEquals("chat.example.com", model.connect.value.url)

            model.onSchemeChange(ServerScheme.Http)
            assertEquals(ServerScheme.Http, model.connect.value.scheme)
            assertEquals("chat.example.com", model.connect.value.url)

            model.onUrlChange("example.com/chat")
            model.connect()
            assertEquals("Enter only the server address, like chat.example.com", model.connect.value.urlError)
        } finally {
            run.close()
        }
    }
}
