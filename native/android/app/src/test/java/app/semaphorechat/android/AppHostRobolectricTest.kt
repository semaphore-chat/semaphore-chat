// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.app.Application
import android.content.Context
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
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import uniffi.semaphore.SessionState
import uniffi.semaphore_mobile.SecretStore

/**
 * [AppHost] and its [ServerSession]s: real cores on a room that is a fake. What one session's end
 * leaves to the app and to the others.
 */
@RunWith(NativeSharingTestRunner::class)
@Config(sdk = [34], application = Application::class)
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

    private fun device(): AppHost {
        uniffi.semaphore.uniffiCallbackInterfaceCoreListener.register(uniffi.semaphore.UniffiLib)
        uniffi.semaphore.uniffiCallbackInterfaceKeepAwakeHost.register(uniffi.semaphore.UniffiLib)
        uniffi.semaphore.uniffiCallbackInterfaceMediaEngineHost.register(uniffi.semaphore.UniffiLib)
        uniffi.semaphore.uniffiCallbackInterfaceWallClock.register(uniffi.semaphore.UniffiLib)
        uniffi.semaphore_mobile.uniffiCallbackInterfaceSecretStore.register(uniffi.semaphore_mobile.UniffiLib)
        return AppHost(app, MemorySecrets(), gateway = fake, releaseDevice = { releases.incrementAndGet() })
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

        assertEquals("another server's close leaves the room alone", 0, fake.disconnects)
        assertEquals(listOf(b), device.sessions)
        assertTrue(b.scope.isActive)
        assertTrue(b.host.core().session() !is SessionState.SignedIn)
        assertEquals(1, device.networkCallbacks())
        device.engineConnects()

        device.close()

        assertEquals(1, releases.get())
        assertEquals(1, fake.disconnects)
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
}
