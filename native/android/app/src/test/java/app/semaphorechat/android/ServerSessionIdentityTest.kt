// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.app.Application
import android.app.NotificationManager
import android.content.Context
import androidx.core.content.pm.ShortcutManagerCompat
import androidx.test.core.app.ApplicationProvider
import app.semaphorechat.android.screens.Route
import app.semaphorechat.android.voice.FakeRoomGateway
import java.io.File
import java.util.concurrent.ConcurrentHashMap
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.unifiedpush.android.connector.INSTANCE_DEFAULT
import uniffi.semaphore.ConnectionState
import uniffi.semaphore.Conversation
import uniffi.semaphore.FriendRequestAlert
import uniffi.semaphore.MessageLink
import uniffi.semaphore.NotificationKind
import uniffi.semaphore.NotifySound
import uniffi.semaphore.OsNotification
import uniffi.semaphore.UserView
import uniffi.semaphore_mobile.SecretStore

/**
 * Which server a real session is on, signed in to the fake server: through a sign-out, a change of
 * server and a second server beside the first. And what is kept per server.
 */
@RunWith(NativeSharingTestRunner::class)
@Config(sdk = [34], application = Application::class)
class ServerSessionIdentityTest {
    private class MemorySecrets : SecretStore {
        val values = ConcurrentHashMap<String, String>()
        override fun load(key: String): String? = values[key]
        override fun save(key: String, value: String) { values[key] = value }
        override fun delete(key: String) { values.remove(key) }
    }

    private val app: Application = ApplicationProvider.getApplicationContext()
    private val manager = app.getSystemService(NotificationManager::class.java)
    private val dm = "0f6f0c1e-2f4a-4b31-9d6e-3c1a2b4c5d12"
    private val a = "000000000000000a"
    private val b = "000000000000000b"
    private val urlA = "https://a.example.test"
    private val url get() = System.getProperty("semaphore.fakeServer")!!
    private val secrets = MemorySecrets()
    private var device: AppHost? = null

    @Before
    fun fresh() {
        shadowOf(manager).setNotificationsEnabled(true)
        for (prefs in listOf(PrefsPushStore.PREFS, "notification-owner", "friend-request-alerts")) {
            app.getSharedPreferences(prefs, Context.MODE_PRIVATE).edit().clear().commit()
        }
        manager.cancelAll()
        ShortcutManagerCompat.removeAllDynamicShortcuts(app)
        AndroidNotifier.createChannels(app)
        RingTokens.clear()
        LastPushedRing.clear()
        CancelledRings.clear()
        Servers.dataDir(app).mkdirs()
    }

    @After
    fun stop() {
        device?.close()
    }

    private fun device(): AppHost {
        uniffi.semaphore.uniffiCallbackInterfaceCoreListener.register(uniffi.semaphore.UniffiLib)
        uniffi.semaphore.uniffiCallbackInterfaceKeepAwakeHost.register(uniffi.semaphore.UniffiLib)
        uniffi.semaphore.uniffiCallbackInterfaceMediaEngineHost.register(uniffi.semaphore.UniffiLib)
        uniffi.semaphore.uniffiCallbackInterfaceWallClock.register(uniffi.semaphore.UniffiLib)
        uniffi.semaphore_mobile.uniffiCallbackInterfaceSecretStore.register(uniffi.semaphore_mobile.UniffiLib)
        return AppHost(app, secrets, gateway = FakeRoomGateway(), releaseDevice = {}).also { device = it }
    }

    private fun AppHost.open(dir: File = Servers.dataDir(app)): ServerSession {
        val session = runBlocking(Dispatchers.Default) {
            ServerSession.open(this@open, ServerFiles(dir, File(app.filesDir, "recent")))
        }
        add(session)
        session.published()
        return session
    }

    private fun until(what: String, condition: () -> Boolean) {
        val end = System.nanoTime() + 20_000L * 1_000_000
        while (!condition()) {
            check(System.nanoTime() < end) { "timed out: $what" }
            Thread.sleep(10)
        }
    }

    private fun ServerSession.signIn() {
        until("connect screen") { model.navigator.top == Route.Connect }
        Thread.sleep(300)
        model.onUrlChange(url)
        model.connect()
        until("probe") { !model.connect.value.probing }
        model.continueInsecure()
        until("sign in screen") { model.signIn.value != null }
        model.onUsernameChange("me")
        model.onPasswordChange("pw")
        model.signIn()
        until("signed in") { model.server != null }
    }

    private fun ServerSession.signOutAndSettle() {
        runBlocking(Dispatchers.Default) { runCatching { host.core().signOut() } }
        until("signed out") { model.server == null }
        // The sign-in screen comes after the sign-out's own work.
        until("sign in again") { model.signIn.value != null }
        Thread.sleep(500)
    }

    private fun direct(message: String = "0f6f0c1e-2f4a-4b31-9d6e-3c1a2b4c5d15") = OsNotification(
        id = "0f6f0c1e-2f4a-4b31-9d6e-3c1a2b4c5d13",
        tag = "dm:$dm",
        kind = NotificationKind.DIRECT_MESSAGE,
        title = "Priya",
        body = "hello",
        link = MessageLink(null, Conversation.DirectMessage(dm), message),
        parentMessageId = null,
        sound = NotifySound.DM,
    )

    private fun friend() = FriendRequestAlert(
        friendshipId = dm,
        tag = "friend-request:$dm",
        title = "Ada",
        body = "Sent you a friend request",
        sender = UserView(dm, "ada", "Ada", null),
        sentAtMs = 5,
    )

    private fun tags() = manager.activeNotifications.mapNotNull { it.tag }.toSet()
    private fun shortcuts() = ShortcutManagerCompat.getDynamicShortcuts(app).map { it.id }.toSet()

    private fun postAll(id: String?) {
        val notifier = AndroidNotifier(app, server = { id })
        notifier.show(direct())
        notifier.friendRequest(friend())
        IncomingCallNotification.showMissed(app, dm, "Priya", id)
    }

    private fun postsAndSignsOut(session: ServerSession) {
        postAll(checkNotNull(session.serverId))
        assertFalse(tags().isEmpty())
        assertFalse(shortcuts().isEmpty())
        session.signOutAndSettle()
        assertEquals("notifications left", emptySet<String>(), tags())
        assertEquals("shortcuts left", emptySet<String>(), shortcuts())
    }

    @Test(timeout = 90_000)
    fun signingOutInTheProcessThatSignedInClearsEverything() {
        val session = device().open()
        session.signIn()
        postsAndSignsOut(session)
    }

    @Test(timeout = 90_000)
    fun signingOutInALaterProcessClearsEverything() {
        Servers.dataDir(app).resolve("last-server").writeText("$url\n")
        val session = device().open()
        session.signIn()
        postsAndSignsOut(session)
    }

    @Test(timeout = 90_000)
    fun aChangeOfServerStaysTheFirstServerAndSignsOutClean() {
        Servers.dataDir(app).resolve("last-server").writeText("$urlA\n")
        val session = device().open()
        session.signIn()
        until("listed") { Servers.all(app).singleOrNull()?.url?.trimEnd('/') == url.trimEnd('/') }
        assertTrue(Servers.all(app).single().legacy)
        assertEquals(INSTANCE_DEFAULT, session.pushInstance)
        postsAndSignsOut(session)
    }

    private fun list(last: String) = Servers.dataDir(app).resolve("servers.json").writeText(
        """{"version":1,"last":"$last","servers":[
           {"id":"$a","url":"$urlA","legacy":true},{"id":"$b","url":"$url","legacy":false}]}""",
    )

    @Test(timeout = 90_000)
    fun signingOutOfTheSecondServerLeavesTheFirstsPush() {
        list(a)
        PrefsPushStore(app).owner = PushOwner(urlA, "me")
        PrefsPushStore(app).endpoint = "https://ntfy.example/a"
        val second = device().open(File(app.filesDir, "second-core"))
        val unknown = second.pushInstance
        second.signIn()
        assertEquals(b, second.serverId)
        assertEquals(b, second.pushInstance)
        // A bare shortcut id is the first server's conversation, not this one's.
        second.model.store.watchInbox()
        until("DMs") { second.model.store.inbox.dms.value.isNotEmpty() }
        val theirs = second.model.store.inbox.dms.value.keys.first()
        assertNull(second.model.shareTargetOf("dm:$theirs"))
        assertNotNull(second.model.shareTargetOf("$b/dm:$theirs"))
        PrefsPushStore(app, b).owner = PushOwner(url, "me")
        second.signOutAndSettle()
        assertNull("the second's owner goes", PrefsPushStore(app, b).owner)
        assertEquals("the first's stays", PushOwner(urlA, "me"), PrefsPushStore(app).owner)
        assertEquals("https://ntfy.example/a", PrefsPushStore(app).endpoint)
        assertNull("no server known before the sign-in: no registration to touch", unknown)
    }

    @Test(timeout = 90_000)
    fun theFirstServerKeepsTheDefaultRegistrationWhenTheSecondIsUsed() {
        list(a)
        Servers.dataDir(app).resolve("last-server").writeText("$urlA\n")
        assertEquals(a, Servers.byInstance(app, INSTANCE_DEFAULT)?.id)
        val session = device().open()
        session.signIn()
        until("last-server") { Servers.dataDir(app).resolve("last-server").readText().trim() == url }
        assertEquals(a, Servers.byInstance(app, INSTANCE_DEFAULT)?.id)
    }

    @Test(timeout = 90_000)
    fun onlyTheSessionsOwnAddressIsEverListed() {
        val session = device().open()
        session.signIn()
        until("listed") { Servers.all(app).isNotEmpty() }
        val before = Servers.all(app)
        // As while a sign-in is landing: the address remembered from the start is another's.
        val identity = ServerIdentity(app, session.host.core()) { urlA }
        assertEquals(before.single().id, identity.ref()?.id)
        assertEquals(before, Servers.all(app))
    }

    private fun started() = generateSequence { shadowOf(app).nextStartedService }.toList()

    @Test(timeout = 90_000)
    fun aReconnectLooksAtPushAgainAndStartsNoService() {
        ConnectionDemand.resetForTest()
        ConnectionService.resetForTest()
        val session = device().open()
        session.signIn()
        val instance = checkNotNull(session.pushInstance)
        until("connected") { session.model.store.connection.value == ConnectionState.CONNECTED }
        // As when the app was opened with no push to rely on.
        ConnectionDemand.need(app, instance, url)
        assertEquals(1, started().size)

        runBlocking(Dispatchers.Default) { PushController.reconnected(app, session) }
        assertEquals("no start from the background", emptyList<Any>(), started())
        assertTrue("still needed", ConnectionDemand.needed(instance))

        // What the next reconnect finds, without a push app to register with: nothing to deliver.
        PrefsPushStore(app, instance).phoneOff = true
        session.host.core().suspend()
        until("down") { session.model.store.connection.value != ConnectionState.CONNECTED }
        assertTrue(ConnectionDemand.needed(instance))
        session.host.core().resume()
        until("looked again") { !ConnectionDemand.needed(instance) }
    }

    @Test
    fun aConversationsShortcutIdSurvivesTheUpdate() {
        Servers.dataDir(app).resolve("last-server").writeText("$urlA\n")
        AndroidNotifier(app, server = { null }).show(direct())
        val before = shortcuts()
        AndroidNotifier(app, server = { Servers.byId(app, null)?.id }).show(direct("0f6f0c1e-2f4a-4b31-9d6e-3c1a2b4c5d16"))
        assertEquals(before, shortcuts())
        assertEquals("dm:$dm", manager.activeNotifications.first { it.tag?.endsWith("dm:$dm") == true }.notification.shortcutId)
    }

    @Test
    fun theIdIsStableWhenTheListCantBeSaved() {
        val dir = Servers.dataDir(app)
        dir.resolve("last-server").writeText("$urlA\n")
        assertTrue(dir.setWritable(false))
        try {
            val one = Servers.byId(app, null)?.id
            assertNotNull(one)
            assertEquals(one, Servers.byId(app, null)?.id)
        } finally {
            dir.setWritable(true)
        }
    }

    @Test
    fun noHeldRingOutlivesTheSession() {
        list(a)
        val now = System.currentTimeMillis()
        val ring = Ring(dm, "Priya", "c", "Priya", false, now, now + 40_000, server = a)
        LastPushedRing.put(ring)
        LastPushedRing.put(ring.copy(dmGroupId = "0f6f0c1e-2f4a-4b31-9d6e-3c1a2b4c5d99"))
        val notifier = AndroidNotifier(app, server = { a })
        restoredSignedOut({}, {}, SessionNotifications(notifier, PrefsNotificationOwner(app) { a }), server = { a })()
        assertNull(LastPushedRing.held)
    }

    @Test
    fun aDmIdThatLooksScopedCantReachAnotherServersRing() {
        RingTokens.put(dm, "theirs", server = b)
        RingTokens.put("$b/$dm", "forged", server = a)
        assertEquals("theirs", RingTokens.get(dm, server = b))
    }

    @Test
    fun anotherServersTestPushDoesntPassTheCheck() = runBlocking {
        val since = System.currentTimeMillis()
        PushTestProbe.arrived(since, server = b)
        assertFalse(PushTestProbe.await(since, 200, server = a))
        assertTrue(PushTestProbe.await(since, 200, server = b))
    }

    @Test
    fun aBusyServerDoesntPushOutAnothersFriendRequests() {
        list(a)
        FriendRequestLedger.add(app, "$b/friend-request:kept")
        repeat(FriendRequestLedger.KEPT + 10) {
            FriendRequestLedger.add(app, "$a/friend-request:$it")
            // Withdrawn: the first server's are there under both names.
            FriendRequestLedger.add(app, "friend-request:$it")
        }
        val all = FriendRequestLedger.all(app)
        assertTrue("$b/friend-request:kept" in all)
        assertEquals(FriendRequestLedger.KEPT, all.filter { !it.startsWith("$b/") }.map(Servers::untagged).distinct().size)
    }
}
