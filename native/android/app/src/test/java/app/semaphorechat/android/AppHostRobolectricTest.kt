// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.app.Application
import android.content.Context
import android.content.ContextWrapper
import android.content.SharedPreferences
import android.net.ConnectivityManager
import androidx.test.core.app.ApplicationProvider
import app.semaphorechat.android.screens.Route
import app.semaphorechat.android.voice.FakeRoomGateway
import java.io.File
import java.nio.file.Files
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicInteger
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.isActive
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotSame
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.Implementation
import org.robolectric.annotation.Implements
import org.robolectric.shadows.ShadowConnectivityManager
import uniffi.semaphore.ChannelKind
import uniffi.semaphore.VoiceJoinOptions
import uniffi.semaphore.VoiceStatus
import uniffi.semaphore.SessionState
import uniffi.semaphore_mobile.SecretStore

/**
 * [AppHost] and its [ServerSession]s: real cores on a room that is a fake. What one session's end
 * leaves to the app and to the others.
 */
@RunWith(NativeSharingTestRunner::class)
@Config(sdk = [34], application = Application::class, shadows = [RefusingConnectivity::class])
class AppHostRobolectricTest {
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

    private val app: Application = ApplicationProvider.getApplicationContext()
    private val fake = FakeRoomGateway()
    private val releases = AtomicInteger()
    private var device: AppHost? = null

    private fun device(context: Context = app): AppHost {
        uniffi.semaphore.uniffiCallbackInterfaceCoreListener.register(uniffi.semaphore.UniffiLib)
        uniffi.semaphore.uniffiCallbackInterfaceKeepAwakeHost.register(uniffi.semaphore.UniffiLib)
        uniffi.semaphore.uniffiCallbackInterfaceMediaEngineHost.register(uniffi.semaphore.UniffiLib)
        uniffi.semaphore.uniffiCallbackInterfaceWallClock.register(uniffi.semaphore.UniffiLib)
        uniffi.semaphore_mobile.uniffiCallbackInterfaceSecretStore.register(uniffi.semaphore_mobile.UniffiLib)
        return AppHost(context, MemorySecrets(), gateway = fake, releaseDevice = { releases.incrementAndGet() })
            .also { device = it }
    }

    private fun AppHost.openSession(): ServerSession {
        val dir = Files.createTempDirectory("semaphore-app-host").toFile()
        val session = runBlocking(Dispatchers.Default) {
            ServerSession.open(this@openSession, ServerFiles(File(dir, "core"), File(dir, "recent-conversations")))
        }
        add(session)
        session.published()
        return session
    }

    @After
    fun stop() {
        RefusingConnectivity.refusals.set(0)
        device?.close()
    }

    private fun AppHost.networkCallbacks() =
        shadowOf(app.getSystemService(Context.CONNECTIVITY_SERVICE) as ConnectivityManager).networkCallbacks.size

    private fun AppHost.engineConnects() {
        val before = fake.connects.size
        runBlocking { withTimeout(10_000) { engine.connect("ws://room", "token", before.toULong() + 1u) } }
        assertEquals(before + 1, fake.connects.size)
    }

    @Test(timeout = 60_000)
    fun aStartCleansUpWhatAnEarlierProcessLeftAndASecondServerDoesNot() {
        val device = device()
        val dir = File(app.cacheDir, "$OPEN_DIR/x").apply { mkdirs() }
        fun leftovers() = listOf(
            File(dir, "whole.bin").apply { writeText("whole") },
            File(app.cacheDir, "cut-off-save.bin").apply { writeText("half") }.also { SaveTargets(app).add(android.net.Uri.fromFile(it)) },
            File(app.cacheDir, "someone-elses.bin").apply { writeText("kept") },
            File(dir, PARTIAL_NAME).apply { writeText("part") },
        )

        val (opened, target, other, partial) = leftovers()
        device.openSession()
        assertFalse(opened.exists())
        assertFalse("a recorded target", target.exists())
        assertTrue("only what was recorded", other.exists())
        assertTrue("to go on from", partial.exists())

        // Another server's start: the first one's downloads are under way.
        dir.mkdirs()
        val saving = leftovers()[1]
        device.openSession()
        assertTrue("a save under way", saving.exists())
    }

    @Test(timeout = 60_000)
    fun theEntrancePreviewPlaysAtTheSoundboardVolume() {
        val device = device()
        val session = device.openSession()
        val previewer = session.model.store.assets.entrancePreviewer() as AndroidSoundPreviewer
        for (percent in listOf(30, 80)) {
            device.voiceSettings.setSoundboardVolume(percent)
            assertEquals(percent / 100f, previewer.volume())
        }
    }

    @Test(timeout = 60_000)
    fun aClosedSessionLeavesTheEngineAndASecondSessionWorks() {
        val device = device()
        val first = device.openSession()
        assertEquals(1, device.networkCallbacks())

        first.close()

        assertEquals(emptyList<ServerSession>(), device.sessions)
        assertFalse(first.scope.isActive)
        assertEquals("the network callback went with the last session", 0, device.networkCallbacks())
        assertEquals("the room is the app's", 0, releases.get())
        device.engineConnects()

        val second = device.openSession()
        assertEquals(listOf(second), device.sessions)
        assertTrue(second.scope.isActive)
        assertEquals(Route.Connect, second.model.navigator.top)
        assertEquals(1, device.networkCallbacks())
        device.engineConnects()
    }

    @Test(timeout = 60_000)
    fun twoSessionsHaveTheirOwnCoreStoresAndPictures() {
        val device = device()
        val a = device.openSession()
        val b = device.openSession()

        assertEquals(listOf(a, b), device.sessions)
        assertNotSame(a.host, b.host)
        assertNotSame(a.host.core(), b.host.core())
        assertNotSame(a.model, b.model)
        assertNotSame(a.model.store, b.model.store)
        assertNotSame(a.voice, b.voice)
        assertNotSame(a.images, b.images)
        assertNotSame(a.avatars, b.avatars)
        assertNotSame(a.viewerPictures, b.viewerPictures)
        assertNotSame(a.uploads, b.uploads)
        assertEquals("one callback for both", 1, device.networkCallbacks())

        a.close()

        assertEquals("closing without a call leaves the room alone", 0, fake.disconnects)
        assertEquals(listOf(b), device.sessions)
        assertTrue(b.scope.isActive)
        assertTrue(b.host.core().session() !is SessionState.SignedIn)
        assertEquals(1, device.networkCallbacks())
        device.engineConnects()

        device.close()

        assertEquals(1, releases.get())
        assertFalse(b.scope.isActive)
        assertEquals(0, device.networkCallbacks())
        this.device = null
    }

    @Test(timeout = 90_000)
    fun signingInOnOneSessionLeavesTheOtherSignedOut() {
        val server = System.getProperty("semaphore.fakeServer")
        assumeTrue("android.sh passes the fake server", server != null)
        val device = device()
        val a = device.openSession()
        val b = device.openSession()

        runBlocking(Dispatchers.Default) { a.host.core().signIn(server!!, "me", "pw") }

        assertTrue(a.host.core().session() is SessionState.SignedIn)
        assertFalse(b.host.core().session() is SessionState.SignedIn)
    }

    @Test(timeout = 90_000)
    fun theEntranceSoundsSwitchReachesEveryServersCoreAtStartSignInAndOnChange() {
        val device = device()
        device.voiceSettings.setEntranceSounds(false)
        val a = device.openSession()
        assertFalse("at start", a.host.core().entranceSoundsOn())

        val b = device.openSession()
        assertFalse("a second server", b.host.core().entranceSoundsOn())
        device.voiceSettings.setEntranceSounds(true)
        assertTrue(a.host.core().entranceSoundsOn() && b.host.core().entranceSoundsOn())
        device.voiceSettings.setEntranceSounds(false)
        assertFalse(a.host.core().entranceSoundsOn() || b.host.core().entranceSoundsOn())

        val server = System.getProperty("semaphore.fakeServer")
        assumeTrue("android.sh passes the fake server", server != null)
        runBlocking(Dispatchers.Default) { b.host.core().signIn(server!!, "me", "pw") }
        assertFalse("signed in", b.host.core().entranceSoundsOn())
    }

    private fun until(what: String, condition: () -> Boolean) {
        val deadline = System.nanoTime() + 15_000L * 1_000_000
        while (!condition()) {
            check(System.nanoTime() < deadline) { "timed out waiting for $what" }
            Thread.sleep(10)
        }
    }

    private fun fakeServer(): String {
        val server = System.getProperty("semaphore.fakeServer")
        assumeTrue("android.sh passes the fake server", server != null)
        return server!!
    }

    /** Signed in and in a voice channel, as this session's core sees it. */
    private fun ServerSession.join(server: String) {
        val core = host.core()
        if (core.session() !is SessionState.SignedIn) {
            runBlocking(Dispatchers.Default) { core.signIn(server, "me", "pw") }
        }
        fun room() = core.communities().flatMap { core.channels(it.id) }.firstOrNull { it.kind == ChannelKind.VOICE }
        until("a voice channel") { room() != null }
        val channel = room()!!.id
        runBlocking(Dispatchers.Default) {
            withTimeout(15_000) { core.joinVoiceWith(channel, VoiceJoinOptions(muted = true, deafened = false)) }
        }
        until("the call to be connected, as this core hears it") { core.voice().status == VoiceStatus.CONNECTED }
    }

    /** What only the engine's report can tell this core: the server ended the room. */
    private fun ServerSession.hearsTheRoomEnd() {
        fake.drop("ROOM_DELETED", rejoinable = false, serverEnded = true)
        until("the engine's report of the ending") { host.core().voice().ended != null }
    }

    private fun AppHost.engineCall() = runBlocking(Dispatchers.Default) { withTimeout(10_000) { engine.callForTest() } }

    @Test(timeout = 90_000)
    fun aStartThatIsRefusedTheNetworkLeavesNothingAndTheRetryHearsItsCall() {
        val server = fakeServer()
        val device = device()
        RefusingConnectivity.refusals.set(1)

        assertThrows(SecurityException::class.java) { device.openSession() }

        val retried = device.openSession()
        retried.join(server)
        retried.hearsTheRoomEnd()

        retried.close()
        assertEquals("no listener of the failed start keeps the callback", 0, device.networkCallbacks())
    }

    @Test(timeout = 60_000)
    fun aStartThatFailsLateTakesBackWhatItAttached() {
        var refuse = true
        val context = object : ContextWrapper(app) {
            override fun getSharedPreferences(name: String, mode: Int): SharedPreferences {
                check(!(refuse && name == PrefsRemoteContent.FILE)) { "no preferences" }
                return super.getSharedPreferences(name, mode)
            }
        }
        val device = device(context)

        assertThrows(IllegalStateException::class.java) { device.openSession() }

        assertEquals(0, device.networkCallbacks())
        assertEquals(emptyList<ServerSession>(), device.sessions)
        refuse = false
        device.openSession()
        assertEquals(1, device.networkCallbacks())
    }

    @Test(timeout = 90_000)
    fun aSessionOpenedAfterAnothersCallsHearsItsOwn() {
        val server = fakeServer()
        val device = device()
        val first = device.openSession()
        first.join(server)
        runBlocking(Dispatchers.Default) { first.host.core().leaveVoice() }
        first.join(server)
        first.close()

        val second = device.openSession()
        second.join(server)
        second.hearsTheRoomEnd()
    }

    @Test(timeout = 90_000)
    fun closingTheSessionInACallLeavesIt() {
        val server = fakeServer()
        val device = device()
        val a = device.openSession()
        val b = device.openSession()
        a.join(server)

        a.close()

        assertNull("the engine is in no call", device.engineCall())
        assertEquals(1, fake.disconnects)
        b.join(server)
    }

    @Test(timeout = 90_000)
    fun closingDuringARejoinEndsIt() {
        val server = fakeServer()
        val device = device()
        val a = device.openSession()
        device.openSession()
        a.join(server)
        fake.failConnects = 1_000
        val before = fake.connects.size
        fake.drop("UNKNOWN_REASON", rejoinable = true, serverEnded = false)
        until("a rejoin") { fake.connects.size > before }

        a.close()

        assertNull("the engine is in no call", device.engineCall())
    }

    @Test(timeout = 90_000)
    fun closingAnotherSessionLeavesTheCallAlone() {
        val server = fakeServer()
        val device = device()
        val a = device.openSession()
        val b = device.openSession()
        a.join(server)
        val call = device.engineCall()

        b.close()

        assertEquals(call, device.engineCall())
        assertEquals(0, fake.disconnects)
        assertEquals(VoiceStatus.CONNECTED, a.host.core().voice().status)
    }
}

/** Robolectric's ConnectivityManager, refusing [refusals] default-network callbacks. */
@Implements(ConnectivityManager::class)
class RefusingConnectivity : ShadowConnectivityManager() {
    @Implementation
    override fun registerDefaultNetworkCallback(callback: ConnectivityManager.NetworkCallback) {
        if (refusals.getAndUpdate { if (it > 0) it - 1 else 0 } > 0) throw SecurityException("refused")
        super.registerDefaultNetworkCallback(callback)
    }

    companion object {
        val refusals = AtomicInteger()
    }
}
