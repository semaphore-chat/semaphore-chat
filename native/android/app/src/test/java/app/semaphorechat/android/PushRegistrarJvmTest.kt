// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.screens.SetupStage
import app.semaphorechat.android.screens.DistributorOption
import app.semaphorechat.android.screens.DeliveryStatus
import java.math.BigInteger
import java.net.HttpURLConnection
import java.net.URI
import java.nio.file.Files
import java.security.KeyPairGenerator
import java.security.SecureRandom
import java.security.interfaces.ECPublicKey
import java.security.spec.ECGenParameterSpec
import java.util.Base64
import java.util.UUID
import java.util.concurrent.ConcurrentHashMap
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import org.unifiedpush.android.connector.FailedReason
import uniffi.semaphore.CoreException
import uniffi.semaphore.SessionState
import uniffi.semaphore.WallClock
import uniffi.semaphore_mobile.MobileConfig
import uniffi.semaphore_mobile.SecretStore
import uniffi.semaphore_mobile.start

/**
 * [PushRegistrar] over the fake server's real push routes: a new endpoint is subscribed, a changed
 * endpoint replaces it (the old one is unsubscribed), an endpoint that arrives in a cold process
 * is subscribed at the next start, and signing out unsubscribes before the session ends.
 */
class PushRegistrarJvmTest {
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

    private object Clock : WallClock {
        override fun nowMs(): ULong = System.currentTimeMillis().toULong()
    }

    internal class MemoryPushStore : PushStore {
        override var endpoint: String? = null
        override var endpointServer: String? = null
        override var endpointPubKey: String? = null
        override var endpointAuth: String? = null
        override var owner: PushOwner? = null
        override var pending: PushEndpointKeys? = null
        override var pendingServer: String? = null
        override var registeredFor: String? = null
        override var playSound: Boolean = true
        override var phoneOff: Boolean = false
        override var stale: List<PushStale> = emptyList()

        override fun clear() {
            endpoint = null
            endpointServer = null
            endpointPubKey = null
            endpointAuth = null
            owner = null
            pending = null
            pendingServer = null
            registeredFor = null
        }
    }

    internal class FakeDistributor(private val installedPackages: List<String>) : PushDistributor {
        var saved: String? = null
        val registrations = mutableListOf<Pair<String, String>>()
        var unregistered = 0
        var removed = 0
        private var generation = 0

        /** What this registration hands over: the same until it is unregistered, a new one after. */
        fun endpoint() = PushEndpointKeys(
            "https://push.example.test/topic-$generation", "key-$generation", "auth-$generation",
        )

        override fun installed(): List<String> = installedPackages
        override fun saved(): String? = saved
        override fun save(distributor: String) {
            saved = distributor
        }
        override fun register(vapid: String, message: String) {
            registrations += vapid to message
        }
        override fun unregister() {
            unregistered++
            generation++
        }
        override fun removeSaved() {
            removed++
            saved = null
        }
    }

    private fun until(what: String, timeoutMs: Long = 15_000, condition: () -> Boolean) {
        val deadline = System.nanoTime() + timeoutMs * 1_000_000
        while (!condition()) {
            check(System.nanoTime() < deadline) { "timed out waiting for $what" }
            Thread.sleep(10)
        }
    }

    /** A fake server control; its status and body (an error's body too). */
    private fun control(name: String, json: String): Pair<Int, String> {
        val connection = URI("$server/__control/$name").toURL().openConnection() as HttpURLConnection
        connection.requestMethod = "POST"
        connection.doOutput = true
        connection.setRequestProperty("Content-Type", "application/json")
        connection.outputStream.use { it.write(json.toByteArray()) }
        val status = connection.responseCode
        val body = (if (status in 200..299) connection.inputStream else connection.errorStream)
            ?.use { it.readBytes().toString(Charsets.UTF_8) }.orEmpty()
        connection.disconnect()
        return status to body
    }

    /** Whether the fake server still has a subscription at [endpoint] (it can build a message). */
    private fun subscribed(endpoint: String): Boolean = control(
        "push_message",
        """{"notificationId":"${UUID.randomUUID()}","channelId":"$channelId","endpoint":"$endpoint","title":"Push","body":"test"}""",
    ).first == 200

    private fun b64(bytes: ByteArray): String = Base64.getUrlEncoder().withoutPadding().encodeToString(bytes)

    /** An uncompressed P-256 point and a 16-byte auth secret, as a distributor hands them over. */
    private fun keys(): PushEndpointKeys {
        val generator = KeyPairGenerator.getInstance("EC").apply { initialize(ECGenParameterSpec("secp256r1")) }
        val public = generator.generateKeyPair().public as ECPublicKey
        fun fixed(value: BigInteger): ByteArray {
            val bytes = value.toByteArray()
            return when {
                bytes.size == 32 -> bytes
                bytes.size == 33 && bytes[0] == 0.toByte() -> bytes.copyOfRange(1, bytes.size)
                else -> ByteArray(32 - bytes.size) + bytes
            }
        }
        val point = byteArrayOf(4) + fixed(public.w.affineX) + fixed(public.w.affineY)
        val auth = ByteArray(16).also { SecureRandom().nextBytes(it) }
        return PushEndpointKeys("https://push.example.test/topic-${UUID.randomUUID()}", b64(point), b64(auth))
    }

    @Test
    fun subscribeAChangeAColdEndpointAndSignOut() {
        assumeTrue("android.sh passes the fake server", server != null && channelId != null)
        val pipe = EventPipe()
        val host = runBlocking {
            start(
                MobileConfig(
                    dataDir = Files.createTempDirectory("semaphore-push").toFile().path,
                    userAgent = "Semaphore-Android/0.0.0 (JVM push test)",
                    deviceName = "JVM push test",
                    appVersion = "0.0.0",
                ),
                MemorySecrets(),
                Clock,
                pipe,
                null,
            )
        }
        try {
            val core = host.core()
            runBlocking { core.signIn(server!!, "me", "pw") }
            until("sign-in") { core.session() is SessionState.SignedIn }
            val push = SemaphorePushCore(core)

            val logs = mutableListOf<String>()
            val store = MemoryPushStore()
            val distributor = FakeDistributor(listOf("org.example.distributor"))
            val registrar = PushRegistrar(
                store = store,
                distributors = distributor,
                userAgent = "Semaphore-Android/0.0.0 (JVM push test)",
                log = { synchronized(logs) { logs += it } },
            )

            // Registering picks the only distributor and passes the server's VAPID key.
            runBlocking { registrar.register(push, server!!) }
            assertEquals("org.example.distributor", distributor.saved)
            assertEquals(1, distributor.registrations.size)
            val (vapid, message) = distributor.registrations.single()
            assertEquals(PushRegistrar.MESSAGE_FOR_DISTRIBUTOR, message)
            assertEquals("the fake's key, as core fetched it", runBlocking { core.pushVapidKey() }, vapid)
            assertNull("nothing to subscribe yet", store.endpoint)

            // A distributor endpoint: subscribed with its keys and remembered with its server.
            val first = keys()
            runBlocking { registrar.onEndpoint(first, push, server!!) }
            assertEquals(first.url, store.endpoint)
            assertEquals(server, store.endpointServer)
            assertNull(store.pending)
            assertTrue("the first endpoint is on the server", subscribed(first.url))

            // A changed endpoint: the new one replaces the old, which is unsubscribed.
            val second = keys()
            runBlocking { registrar.onEndpoint(second, push, server!!) }
            assertEquals(second.url, store.endpoint)
            assertEquals(server, store.endpointServer)
            assertTrue("the changed endpoint is on the server", subscribed(second.url))
            assertFalse("the previous endpoint was unsubscribed", subscribed(first.url))

            // A cold process: no core, so the endpoint waits; the next start subscribes it and
            // unsubscribes the one it replaces.
            val third = keys()
            runBlocking { registrar.onEndpoint(third, core = null, server = null) }
            assertEquals(third, store.pending)
            assertEquals("a cold endpoint does not touch the accepted one", second.url, store.endpoint)
            runBlocking { registrar.register(push, server!!) }
            assertEquals(third.url, store.endpoint)
            assertNull("the pending endpoint was subscribed", store.pending)
            assertTrue(subscribed(third.url))
            assertFalse("the endpoint it replaced was unsubscribed", subscribed(second.url))

            // The server forgets a subscription (cleanup, revocation, another account): register
            // posts the accepted endpoint again, and a re-delivered same endpoint is posted too.
            control("push_clear", "{}")
            assertFalse("the server forgot the endpoint", subscribed(third.url))
            assertTrue("the server took it again", runBlocking { registrar.register(push, server!!) })
            assertTrue("register re-posted the accepted endpoint", subscribed(third.url))
            // One the server couldn't be told about is not confirmed, and not forgotten either.
            val offline = object : PushCore by push {
                override suspend fun subscribe(endpoint: PushEndpointKeys, userAgent: String) =
                    throw CoreException.Server("CLIENT_UNREACHABLE", 0u, "offline", false, null)
            }
            assertFalse("not confirmed", runBlocking { registrar.register(offline, server!!) })
            assertEquals(third.url, store.endpoint)
            control("push_clear", "{}")
            assertFalse("the server forgot it again", subscribed(third.url))
            runBlocking { registrar.onEndpoint(third, push, server!!) }
            assertTrue("an endpoint delivered again is posted again", subscribed(third.url))
            assertEquals(third.url, store.endpoint)
            assertEquals(third.pubKey, store.endpointPubKey)
            assertEquals(third.auth, store.endpointAuth)

            // No log line carries the topic: only the endpoint's host.
            assertTrue("the host is logged", logs.any { it.contains("push.example.test") })
            assertFalse("the topic is never logged", logs.any { it.contains("/topic-") })

        } finally {
            pipe.close()
            host.shutdown()
        }
    }

    /** A signed-in core over the fake server, for [block]; shut down after. */
    private fun withCore(block: (SemaphorePushCore) -> Unit) {
        assumeTrue("android.sh passes the fake server", server != null && channelId != null)
        val pipe = EventPipe()
        val host = runBlocking {
            start(
                MobileConfig(
                    dataDir = Files.createTempDirectory("semaphore-push").toFile().path,
                    userAgent = "Semaphore-Android/0.0.0 (JVM push test)",
                    deviceName = "JVM push test",
                    appVersion = "0.0.0",
                ),
                MemorySecrets(),
                Clock,
                pipe,
                null,
            )
        }
        try {
            val core = host.core()
            runBlocking { core.signIn(server!!, "me", "pw") }
            until("sign-in") { core.session() is SessionState.SignedIn }
            block(SemaphorePushCore(core))
        } finally {
            pipe.close()
            host.shutdown()
        }
    }

    /** [PushCore] whose unsubscribe fails while [failing] is set, as a dropped connection would. */
    private class FlakyUnsubscribe(private val real: PushCore) : PushCore by real {
        var failing = false
        override suspend fun unsubscribe(endpoint: String) {
            if (failing) throw CoreException.Server("CLIENT_UNREACHABLE", 0u, "offline", false, null)
            real.unsubscribe(endpoint)
        }
    }

    @Test
    fun switchingDistributorUnsubscribesTheOldEndpoint() = withCore { push ->
        val store = MemoryPushStore().apply { registeredFor = server }
        val registrar = PushRegistrar(store, FakeDistributor(listOf("org.example.a", "org.example.b")), "test")
        val first = keys()
        runBlocking { registrar.onEndpoint(first, push, server!!) }
        assertTrue(subscribed(first.url))

        // The switch: the old endpoint is retired and the server told at once.
        runBlocking { registrar.retire(push, server!!) }
        assertNull(store.endpoint)
        assertFalse("the old distributor's endpoint left the server", subscribed(first.url))
        assertTrue(store.stale.isEmpty())

        // The new distributor's endpoint.
        val second = keys()
        runBlocking { registrar.onEndpoint(second, push, server!!) }
        assertTrue(subscribed(second.url))
        assertFalse(subscribed(first.url))
        assertTrue(store.stale.isEmpty())
    }

    @Test
    fun aRetiredEndpointWhoseUnsubscribeFailedIsTriedAgain() = withCore { real ->
        val push = FlakyUnsubscribe(real)
        val store = MemoryPushStore().apply { registeredFor = server }
        val registrar = PushRegistrar(store, FakeDistributor(listOf("org.example.a")), "test")
        val first = keys()
        runBlocking { registrar.onEndpoint(first, push, server!!) }

        // The unsubscribe fails: the endpoint is kept as stale, not forgotten.
        push.failing = true
        runBlocking { registrar.retire(push, server!!) }
        assertEquals(listOf(PushStale(server!!, first.url)), store.stale)
        assertTrue("still on the server", subscribed(first.url))

        // The next subscribe (the new distributor's endpoint) tries it again and succeeds.
        push.failing = false
        val second = keys()
        runBlocking { registrar.onEndpoint(second, push, server!!) }
        assertFalse("the retired endpoint left the server", subscribed(first.url))
        assertTrue(store.stale.isEmpty())

        // Failing again, then a register: it retries the retired one too.
        push.failing = true
        runBlocking { registrar.retire(push, server!!) }
        assertEquals(listOf(PushStale(server!!, second.url)), store.stale)
        push.failing = false
        runBlocking { registrar.register(push, server!!) }
        assertFalse(subscribed(second.url))
        assertTrue(store.stale.isEmpty())
    }

    @Test
    fun registerAgainWithTheSameEndpointKeepsItSubscribed() = withCore { push ->
        val store = MemoryPushStore().apply { registeredFor = server }
        val registrar = PushRegistrar(store, FakeDistributor(listOf("org.example.a")), "test")
        val endpoint = keys()
        runBlocking { registrar.onEndpoint(endpoint, push, server!!) }
        runBlocking { registrar.retire(push, server!!) }
        // The distributor hands the same endpoint over again: accepted again, not stale.
        runBlocking { registrar.onEndpoint(endpoint, push, server!!) }
        assertEquals(endpoint.url, store.endpoint)
        assertTrue(subscribed(endpoint.url))
        assertTrue(store.stale.isEmpty())
    }

    @Test
    fun aRegistrationFailureLeavesNoEndpointThatWouldClaimPushWorks() {
        val store = MemoryPushStore()
        store.endpoint = "https://push.example.test/topic-old"
        store.endpointServer = "https://chat.example.test"
        store.endpointPubKey = "pub"
        store.endpointAuth = "auth"
        store.owner = PushOwner("https://chat.example.test", "me")
        store.pending = PushEndpointKeys("https://push.example.test/topic-new", "key", "auth")
        val distributor = FakeDistributor(emptyList()).apply { saved = "org.example.distributor" }
        val registrar = PushRegistrar(store, distributor, "test")
        runBlocking { registrar.registrationFailed(FailedReason.VAPID_REQUIRED) }
        assertNull(store.endpoint)
        assertNull(store.endpointServer)
        assertNull(store.endpointPubKey)
        assertNull(store.endpointAuth)
        assertNull(store.pending)
        assertNull("nothing may post for a refused registration", store.owner)
        assertEquals("another distributor may be chosen next time", 1, distributor.removed)
    }

    @Test
    fun aTemporaryFailureKeepsTheChosenAppAndTheNextTryRegistersWithIt() {
        val server = MemoryPushCore()
        val distributor = FakeDistributor(listOf("org.example.a", "org.example.b")).apply { saved = "org.example.b" }
        val registrar = PushRegistrar(MemoryPushStore(), distributor, "test")
        runBlocking { registrar.registrationFailed(FailedReason.NETWORK) }
        assertEquals("org.example.b", distributor.saved)
        runBlocking { registrar.register(server, chat) }
        assertEquals("org.example.b", distributor.saved)
        assertEquals(1, distributor.registrations.size)
    }

    @Test
    fun onlyAnAppThatCannotTakeOurRequestIsForgotten() {
        for (reason in FailedReason.values()) {
            val distributor = FakeDistributor(listOf("org.example.a")).apply { saved = "org.example.a" }
            val store = storeAcceptedBy(chat)
            runBlocking { PushRegistrar(store, distributor, "test").registrationFailed(reason) }
            assertNull("$reason: nothing claims push works", store.endpoint)
            assertEquals("$reason", if (reason == FailedReason.VAPID_REQUIRED) 1 else 0, distributor.removed)
        }
    }

    @Test
    fun aKeptPushAppThatIsUninstalledGivesWayToTheOneLeft() {
        var installed = listOf("org.example.a", "org.example.b")
        val fake = FakeDistributor(installed).apply { saved = "org.example.b" }
        // The connector's contract: an uninstalled choice reads as none.
        val phone = object : PushDistributor by fake {
            override fun installed() = installed
            override fun saved() = fake.saved?.takeIf { it in installed }
        }
        val registrar = PushRegistrar(MemoryPushStore(), phone, "test")
        runBlocking { registrar.registrationFailed(FailedReason.NETWORK) }
        installed = listOf("org.example.a")
        runBlocking { registrar.register(MemoryPushCore(), chat) }
        assertEquals("org.example.a", fake.saved)
    }

    @Test
    fun aSessionEndClearsTheOwnerAndUnregisters() {
        val store = MemoryPushStore()
        store.endpoint = "https://push.example.test/topic-old"
        store.endpointServer = "https://chat.example.test"
        store.endpointPubKey = "pub"
        store.endpointAuth = "auth"
        store.owner = PushOwner("https://chat.example.test", "me")
        val distributor = FakeDistributor(emptyList())
        val registrar = PushRegistrar(store, distributor, "test")
        runBlocking { registrar.sessionEnded() }
        assertNull(store.owner)
        assertNull(store.endpoint)
        assertNull(store.endpointServer)
        assertEquals(1, distributor.unregistered)
    }

    @Test
    fun onlyOneInstalledDistributorIsSavedAutomatically() {
        assertEquals("org.example.one", distributorToSave(listOf("org.example.one")))
        assertNull("nothing to choose", distributorToSave(emptyList()))
        assertNull("the user chooses", distributorToSave(listOf("org.example.one", "org.example.two")))
    }

    @Test
    fun unregisteringDuringASubscribeLeavesNothingAccepted() {
        val store = MemoryPushStore().apply { registeredFor = "https://chat.example.test" }
        val endpoint = PushEndpointKeys("https://push.example.test/topic-race", "pub", "auth")
        store.pending = endpoint
        val entered = java.util.concurrent.CountDownLatch(1)
        val release = java.util.concurrent.CountDownLatch(1)
        val core = object : PushCore {
            override suspend fun vapidKey(): String = "vapid"
            override suspend fun subscribe(endpoint: PushEndpointKeys, userAgent: String) {
                entered.countDown()
                release.await(5, java.util.concurrent.TimeUnit.SECONDS)
            }
            override suspend fun unsubscribe(endpoint: String) = Unit
        }
        val registrar = PushRegistrar(store, FakeDistributor(emptyList()), "test")
        val subscribing = Thread { runBlocking { registrar.onEndpoint(endpoint, core, "https://chat.example.test") } }
        subscribing.start()
        check(entered.await(5, java.util.concurrent.TimeUnit.SECONDS)) { "the subscribe never started" }
        val unregistering = Thread { runBlocking { registrar.unregistered() } }
        unregistering.start()
        release.countDown()
        subscribing.join(5_000)
        unregistering.join(5_000)
        assertNull("the unregister ran after the subscribe and cleared it", store.endpoint)
        assertNull(store.pending)
    }

    /** A server that only remembers its subscriptions; [offline] fails every unsubscribe. */
    private class MemoryPushCore : PushCore {
        val subscriptions = mutableSetOf<String>()
        /** Every endpoint this server was sent, to subscribe or to forget. */
        val received = mutableListOf<String>()
        /** Every subscription posted here, with its keys. */
        val posted = mutableListOf<PushEndpointKeys>()
        var offline = false
        override suspend fun vapidKey(): String = "vapid"
        override suspend fun subscribe(endpoint: PushEndpointKeys, userAgent: String) {
            received += endpoint.url
            posted += endpoint
            subscriptions += endpoint.url
        }
        override suspend fun unsubscribe(endpoint: String) {
            received += endpoint
            if (offline) throw CoreException.Failed("CLIENT_UNREACHABLE (0): offline")
            subscriptions -= endpoint
        }
    }

    private val chat = "https://chat.example.test"
    private val phone = PushEndpointKeys("https://push.example.test/topic-switch", "pub", "auth")

    @Test
    fun switchedOffThePhoneLeavesTheServerAndSwitchedOnReturnsWithoutChoosingAgain() {
        val server = MemoryPushCore()
        val store = MemoryPushStore().apply { registeredFor = "https://chat.example.test" }
        val distributor = FakeDistributor(listOf("org.example.a")).apply { saved = "org.example.a" }
        val registrar = PushRegistrar(store, distributor, "test")
        runBlocking { registrar.onEndpoint(phone, server, chat) }
        assertEquals(setOf(phone.url), server.subscriptions)

        store.phoneOff = true
        runBlocking { registrar.mute(server, chat) }
        assertEquals("the server forgot this phone", emptySet<String>(), server.subscriptions)
        assertNull(store.endpoint)
        assertEquals("the distributor stays chosen", "org.example.a", distributor.saved)
        assertEquals(0, distributor.unregistered)
        // A register (or an endpoint handed over again) subscribes nothing while it is off.
        runBlocking { registrar.register(server, chat) }
        runBlocking { registrar.onEndpoint(phone, server, chat) }
        assertEquals(emptySet<String>(), server.subscriptions)

        store.phoneOff = false
        runBlocking { registrar.register(server, chat) }
        assertEquals(setOf(phone.url), server.subscriptions)
        assertEquals(phone.url, store.endpoint)
        assertTrue(store.stale.isEmpty())
    }

    @Test
    fun aFailedUnsubscribeKeepsTheSwitchAndIsTriedAgain() {
        val server = MemoryPushCore()
        val store = MemoryPushStore().apply { registeredFor = "https://chat.example.test" }
        val registrar = PushRegistrar(store, FakeDistributor(listOf("org.example.a")), "test")
        runBlocking { registrar.onEndpoint(phone, server, chat) }

        store.phoneOff = true
        server.offline = true
        runBlocking { registrar.mute(server, chat) }
        assertTrue("the switch is not lost", store.phoneOff)
        assertEquals(listOf(PushStale(chat, phone.url)), store.stale)
        assertNull("nothing claims push still works", store.endpoint)

        server.offline = false
        runBlocking { registrar.mute(server, chat) }
        assertEquals(emptySet<String>(), server.subscriptions)
        assertTrue(store.stale.isEmpty())
    }

    @Test
    fun aMuteOvertakenByTheSwitchComingBackDoesNothing() {
        val server = MemoryPushCore()
        val store = MemoryPushStore().apply { registeredFor = "https://chat.example.test" }
        val registrar = PushRegistrar(store, FakeDistributor(emptyList()), "test")
        runBlocking { registrar.onEndpoint(phone, server, chat) }
        runBlocking { registrar.mute(server, chat) }
        assertEquals(setOf(phone.url), server.subscriptions)
        assertEquals(phone.url, store.endpoint)
    }

    @Test
    fun theSwitchGoesWithTheAccountThatLeaves() {
        val store = MemoryPushStore()
        val registrar = PushRegistrar(store, FakeDistributor(emptyList()), "test")
        store.phoneOff = true
        runBlocking { registrar.sessionEnded() }
        assertFalse(store.phoneOff)
    }

    @Test
    fun switchedOffNothingDeliversAndEachRunRetriesTheUnsubscribe() {
        val facts = PushFacts(
            notificationsAllowed = true,
            installed = listOf(DistributorOption("org.example.a", "A")),
            saved = "org.example.a",
            pushEnabled = true,
            accepted = true,
            phoneOff = true,
        )
        assertEquals(PushMode.Off, facts.mode)
        assertEquals(DeliveryStatus.PhoneOff, deliveryStatus(facts))
        assertEquals(DeliveryStatus.Off, deliveryStatus(facts.copy(notificationsAllowed = false)))
        assertEquals(SetupStage.PhoneOff, setupStage(facts))
        val calls = mutableListOf<String>()
        runBlocking {
            applyDelivery({ facts }, { true }, { calls += "start" }, { calls += "stop" }, { calls += "register"; true }, { calls += "mute" })
        }
        assertEquals(listOf("stop", "mute"), calls)
    }

    private val other = "https://other.example.test"
    private val retired = "https://push.example.test/topic-retired"
    private val otherRetired = "https://push.example.test/topic-other-retired"

    /** A store holding [phone] as accepted by [at], and one retired endpoint on each server. */
    private fun storeAcceptedBy(at: String?) = MemoryPushStore().apply {
        endpoint = phone.url
        endpointServer = at
        endpointPubKey = phone.pubKey
        endpointAuth = phone.auth
        stale = listOf(PushStale(chat, retired), PushStale(other, otherRetired))
    }

    @Test
    fun anotherServersEndpointAndKeysAreNotPostedHere() {
        val there = MemoryPushCore()
        val store = storeAcceptedBy(chat)
        val distributor = FakeDistributor(listOf("org.example.a")).apply { saved = "org.example.a" }
        val registrar = PushRegistrar(store, distributor, "test")
        runBlocking { registrar.register(there, other) }
        assertEquals(listOf(otherRetired), there.received)
        assertNull(store.endpoint)
        assertNull(store.pending)
        assertEquals("a new endpoint is asked for", 1, distributor.unregistered)
        assertEquals(1, distributor.registrations.size)
        // Its own server is told when a session is there again.
        val home = MemoryPushCore()
        runBlocking { registrar.register(home, chat) }
        assertEquals(setOf(retired, phone.url), home.received.toSet())
        assertTrue(store.stale.isEmpty())
    }

    @Test
    fun switchedOffAnotherServersEndpointIsNeitherSentNorKeptForHere() {
        val there = MemoryPushCore()
        val store = storeAcceptedBy(chat).apply { phoneOff = true }
        val registrar = PushRegistrar(store, FakeDistributor(emptyList()), "test")
        runBlocking { registrar.mute(there, other) }
        assertEquals(listOf(otherRetired), there.received)
        assertNull(store.pending)
        assertNull(store.endpoint)
    }

    @Test
    fun anEndpointWithNoServerRecordedIsForgottenHere() {
        val there = MemoryPushCore()
        val store = storeAcceptedBy(null).apply { phoneOff = true; stale = emptyList() }
        val registrar = PushRegistrar(store, FakeDistributor(emptyList()), "test")
        runBlocking { registrar.mute(there, other) }
        store.phoneOff = false
        runBlocking { registrar.register(there, other) }
        assertEquals(emptyList<String>(), there.received)
        assertTrue(store.stale.isEmpty())
        assertNull(store.endpoint)
    }

    /** A signed-in phone at [chat], then [there] in use at [other]; neither saw the other's. */
    private inner class Moved {
        val home = MemoryPushCore()
        val there = MemoryPushCore()
        val store = MemoryPushStore()
        val distributor = FakeDistributor(listOf("org.example.a"))
        val registrar = PushRegistrar(store, distributor, "test")
        val atHome = distributor.endpoint()

        fun register(core: MemoryPushCore, server: String) = runBlocking { registrar.register(core, server) }

        /** The distributor hands the registration's endpoint over. */
        fun handOver(core: MemoryPushCore?, server: String?) =
            runBlocking { registrar.onEndpoint(distributor.endpoint(), core, server) }

        fun assertNothingOfHomeReachedThere() {
            assertFalse(atHome.url in there.received)
            assertTrue(there.posted.none { it.pubKey == atHome.pubKey || it.auth == atHome.auth })
        }

        /** The other server ends up with an endpoint of its own. */
        fun assertThereHasItsOwn() {
            assertNothingOfHomeReachedThere()
            assertEquals(setOf(distributor.endpoint().url), there.subscriptions)
        }
    }

    @Test
    fun switchedOffAtOneServerAndOnAtAnotherPostsItNothingOfTheFirst() = with(Moved()) {
        register(home, chat)
        handOver(home, chat)
        store.phoneOff = true
        runBlocking { registrar.mute(home, chat) }
        store.phoneOff = false
        register(there, other)
        handOver(there, other)
        assertThereHasItsOwn()
    }

    @Test
    fun switchedOffAndOnAtAnotherServerPostsItNothingOfTheFirst() = with(Moved()) {
        register(home, chat)
        handOver(home, chat)
        store.phoneOff = true
        runBlocking { registrar.mute(there, other) }
        store.phoneOff = false
        register(there, other)
        handOver(there, other)
        assertThereHasItsOwn()
    }

    @Test
    fun anEndpointStillWaitingForOneServerIsNotPostedToAnother() = with(Moved()) {
        register(home, chat)
        handOver(null, null)
        assertEquals(atHome, store.pending)
        register(there, other)
        handOver(there, other)
        assertThereHasItsOwn()
    }

    @Test
    fun anEndpointThatArrivedBeforeTheRenewalIsNotPostedAfterIt() = with(Moved()) {
        register(home, chat)
        val madeFor = store.registrationServer()
        register(there, other)
        runBlocking { registrar.onEndpoint(atHome, there, other, madeFor) }
        assertNothingOfHomeReachedThere()
    }

    @Test
    fun aRetiredEndpointDeliveredAgainIsNotPostedToAnotherServer() = with(Moved()) {
        register(home, chat)
        handOver(home, chat)
        register(there, other)
        runBlocking { registrar.onEndpoint(atHome, there, other) }
        assertNothingOfHomeReachedThere()
    }

    @Test
    fun aSignedInPhoneKeepsItsRegistrationThroughTheUpdate() {
        val core = MemoryPushCore()
        // As stored before the registration's server was.
        val store = storeAcceptedBy(chat).apply { stale = emptyList() }
        val distributor = FakeDistributor(listOf("org.example.a")).apply { saved = "org.example.a" }
        val registrar = PushRegistrar(store, distributor, "test")
        runBlocking { registrar.register(core, chat) }
        runBlocking { registrar.onEndpoint(phone, core, chat) }
        assertEquals(0, distributor.unregistered)
        assertEquals(phone.url, store.endpoint)
        assertEquals(setOf(phone.url), core.subscriptions)
    }

    @Test
    fun aServerFailureCarriesItsStatus() {
        assertEquals(410, httpStatus(CoreException.Server("CLIENT_GONE", 410u, "gone", false, null)))
        assertEquals(404, httpStatus(CoreException.Server("NOT_FOUND", 404u, "not found", false, null)))
        assertNull("no response: a network error", httpStatus(CoreException.Server("CLIENT_UNREACHABLE", 0u, "offline", false, null)))
        assertNull(httpStatus(RuntimeException("no status")))
    }
}
