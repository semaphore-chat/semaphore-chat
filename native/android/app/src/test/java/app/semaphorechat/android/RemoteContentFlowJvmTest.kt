// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.app.Application
import app.semaphorechat.android.kit.chat.RemoteKind
import app.semaphorechat.android.kit.chat.RemotePicture
import app.semaphorechat.android.screens.ChatFace
import app.semaphorechat.android.screens.ChatMessage
import java.io.File
import java.net.HttpURLConnection
import java.net.URI
import java.nio.file.Files
import java.util.concurrent.ConcurrentHashMap
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.annotation.Config
import uniffi.semaphore.AppearancePatch
import uniffi.semaphore.Conversation
import uniffi.semaphore.LoadState
import uniffi.semaphore.SessionState
import uniffi.semaphore.ThemeMode
import uniffi.semaphore.WallClock
import uniffi.semaphore_mobile.MobileConfig
import uniffi.semaphore_mobile.MobileHost
import uniffi.semaphore_mobile.SecretStore
import uniffi.semaphore_mobile.ThirdPartyException
import uniffi.semaphore_mobile.ThirdPartyKind
import uniffi.semaphore_mobile.start

/**
 * Pictures from other sites on Android, against the fake server: the one gate (the mobile
 * library's `thirdPartyImage`), [RemoteContent]'s rules and the Privacy switch, with the fake
 * server's own `/__fixtures/` standing in for the other sites. Every "no request" is the fake
 * server's own count of `Fixture_image`.
 */
@RunWith(NativeSharingTestRunner::class)
@Config(sdk = [34], application = Application::class)
class RemoteContentFlowJvmTest {
    private val server: String? = System.getProperty("semaphore.fakeServer")
    private val channelId: String? = System.getProperty("semaphore.channelId")
    private val authorId: String? = System.getProperty("semaphore.authorId")
    private val timeoutMs = 15_000L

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

    private class MemoryPrefs : RemoteContentPrefs {
        override var deviceSwitch = false
        val pending = ConcurrentHashMap.newKeySet<String>()
        override fun pendingOff(key: String) = key in pending
        override fun setPendingOff(key: String, pending: Boolean) {
            if (pending) this.pending.add(key) else this.pending.remove(key)
        }
    }

    private object Clock : WallClock {
        override fun nowMs(): ULong = System.currentTimeMillis().toULong()
    }

    /** One running app: the library, core's store, the Privacy gate and the pictures' loader. */
    private inner class App(
        val dir: File,
        val secrets: MemorySecrets,
        val prefs: MemoryPrefs,
        wrap: (RemoteContentCore) -> RemoteContentCore = { it },
    ) {
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
        val pipe = EventPipe()
        val host: MobileHost = runBlocking {
            start(MobileConfig(dir.path, "Semaphore-Android/0.0.0 (JVM test)", "JVM remote test", "0.0.0"), secrets, Clock, pipe, null)
        }.also { it.allowPrivateMediaThroughJna() }
        val core = host.core()
        val pictures = RemotePictureLoader({ url, kind -> host.thirdPartyImage(url, kind.ffi()) }, scope, maxSide = 320)
        val remote = RemoteContent(
            wrap(CoreRemoteContent(core)),
            HostThirdPartySwitch(host, core),
            prefs,
            scope,
            session = { core.session() },
            onOff = pictures::clear,
        )
        val store = CoreStore(core, scope, pipe.events, onRefreshed = remote::refresh) {
            remote.sessionEnded()
            pictures.clear()
        }

        fun close() {
            pictures.clear()
            host.shutdown()
            scope.cancel()
        }
    }

    private fun until(what: String, condition: () -> Boolean) {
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

    /** How many requests of [operation] the fake server has seen so far. */
    private fun requests(operation: String): Int {
        val connection = URI("$server/__control/requests").toURL().openConnection() as HttpURLConnection
        connection.requestMethod = "POST"
        connection.doOutput = true
        connection.outputStream.use { it.write("{}".toByteArray()) }
        val body = connection.inputStream.use { it.readBytes().toString(Charsets.UTF_8) }
        connection.disconnect()
        return Regex("\"operation\":\"${Regex.escape(operation)}\"").findAll(body).count()
    }

    private fun fixtures() = requests("Fixture_image")
    private fun saves() = requests("AppearanceSettingsController_updateSettings")

    private fun settled(picture: kotlinx.coroutines.flow.StateFlow<RemotePicture>) = runBlocking {
        withTimeout(timeoutMs) { picture.first { it != RemotePicture.Loading } }
    }

    /** Signs in, and tells the gate the server as the app model does once signed in. */
    private fun signIn(app: App, knownServer: Boolean = true) {
        runBlocking { app.core.signIn(server!!, "me", "pw") }
        until("signed in") { app.core.session() is SessionState.SignedIn }
        if (knownServer) app.remote.serverChanged(server)
    }

    private fun failSaves() =
        control("fail_route", """{"operationId":"AppearanceSettingsController_updateSettings","status":500,"code":"INTERNAL"}""")

    /** Puts the server's stored setting back to on (the scenario's default) for the next test. */
    private fun serverOn(app: App) {
        app.remote.set(true)
        until("the server's setting on") { app.core.privacy().let { it.state is LoadState.Ready && it.loadRemoteContent && !it.saving } }
    }

    private fun words(message: ChatMessage) = message.pieces.joinToString("") { it.text }

    @Test
    fun linkCardsAndGifsLoadOnlyWhileThePrivacySettingAllows() {
        assumeTrue("android.sh passes the fake server", server != null && channelId != null && authorId != null)
        val app = App(Files.createTempDirectory("semaphore-remote").toFile(), MemorySecrets(), MemoryPrefs())
        try {
            val gif = "$server/__fixtures/android-remote.gif"
            val picture = "$server/__fixtures/android-remote.png"
            val before = fixtures()
            // Started, signed out: off, and the library refuses with no request.
            assertFalse(app.remote.allowed.value)
            assertFalse(app.host.thirdParty())
            val refused = runCatching { runBlocking { app.host.thirdPartyImage(gif, ThirdPartyKind.GIF) } }
            assertTrue("refused while off: $refused", refused.exceptionOrNull() is ThirdPartyException)

            // Signed in, the settings not read yet (their read is held at the server): off, and a
            // picture asked for now fails with no request.
            control("delay_route", """{"operationId":"AppearanceSettingsController_getSettings","ms":3000}""")
            signIn(app)
            assertFalse("the settings aren't read yet", app.core.appearance().state is LoadState.Ready)
            assertFalse(app.remote.allowed.value)
            assertFalse(app.host.thirdParty())
            assertEquals(RemotePicture.Failed, settled(app.pictures.picture("$server/__fixtures/android-early.png", RemoteKind.LinkImage)))
            assertEquals("nothing asked before the settings were read", before, fixtures())
            control("delay_route", """{"operationId":"AppearanceSettingsController_getSettings","ms":0}""")
            // The server says on (its default) once the settings are read: on.
            until("pictures on once the settings are read") { app.remote.allowed.value }
            assertTrue(app.remote.privacy.value.on)
            assertEquals("nothing asked before the settings were read", before, fixtures())

            // A link with a preview and a GIF message: drawn from core's rows.
            control("post_as", """{"channelId":"$channelId","authorId":"$authorId","text":"read this ","linkPreview":{"url":"https://example.invalid/android","title":"An article","description":"Its picture is elsewhere.","siteName":"Example","imageUrl":"$picture"}}""")
            control("post_as", """{"channelId":"$channelId","authorId":"$authorId","text":"$gif"}""")
            val chat = app.store.conversation(Conversation.Channel(channelId!!))
            chat.open()
            until("the channel's page") { chat.state.value.face == ChatFace.Ready }
            until("the two messages") { chat.state.value.messages.any { it.gif == gif } && chat.state.value.messages.any { it.linkCards.isNotEmpty() } }
            val card = chat.state.value.messages.last { it.linkCards.isNotEmpty() }.linkCards.single()
            assertEquals("Example", card.site)
            assertEquals("An article", card.title)
            assertEquals(picture, card.imageUrl)

            // On: both pictures are fetched, once each.
            val on = fixtures()
            assertTrue(settled(app.pictures.picture(picture, RemoteKind.LinkImage)) != RemotePicture.Loading)
            assertTrue(settled(app.pictures.picture(gif, RemoteKind.Gif)) != RemotePicture.Loading)
            until("both fetched") { fixtures() == on + 2 }

            // Off: the switch saves, the gate closes, what was decoded is dropped, and nothing more is asked.
            app.remote.set(false)
            until("pictures off") { !app.remote.allowed.value && !app.host.thirdParty() }
            until("saved off") { app.core.privacy().let { !it.saving && !it.loadRemoteContent } }
            assertEquals("nothing kept", 0, app.pictures.kept())
            val off = fixtures()
            assertEquals(RemotePicture.Failed, settled(app.pictures.picture("$server/__fixtures/android-other.png", RemoteKind.LinkImage)))
            assertEquals(RemotePicture.Failed, settled(app.pictures.picture(gif, RemoteKind.Gif)))
            assertEquals("no request while off", off, fixtures())
            // The GIF message is still its link: core's words are untouched.
            assertEquals(gif, words(chat.state.value.messages.last { it.gif == gif }))

            serverOn(app)
            until("pictures on again") { app.remote.allowed.value }
            chat.leave()
        } finally {
            control("delay_route", """{"operationId":"AppearanceSettingsController_getSettings","ms":0}""")
            app.close()
        }
    }

    @Test
    fun aRefusedOffStaysOffIsSavedAgainAndOutlivesARestart() {
        assumeTrue("android.sh passes the fake server", server != null)
        val dir = Files.createTempDirectory("semaphore-remote-off").toFile()
        val secrets = MemorySecrets()
        val prefs = MemoryPrefs()
        var app = App(dir, secrets, prefs)
        try {
            signIn(app)
            until("pictures on") { app.remote.allowed.value }
            val key = remoteContentAccount(app.core.session(), server)!!

            // The server refuses the "off": pictures stay off, the notice offers Try again, and the
            // device keeps it.
            failSaves()
            app.remote.set(false)
            until("the held-off notice") { app.remote.privacy.value.heldOff }
            assertFalse(app.remote.allowed.value)
            assertFalse(app.remote.privacy.value.on)
            assertTrue("kept on the device", prefs.pendingOff(key))

            // Try again: exactly one save, and the device's pending "off" clears.
            val before = saves()
            app.remote.retrySave()
            until("saved") { !prefs.pendingOff(key) && !app.remote.privacy.value.heldOff }
            assertEquals("one save", before + 1, saves())
            assertFalse(app.remote.allowed.value)

            // Back on (the server stores on), then a refused "off", and the app quits without Try again.
            serverOn(app)
            until("pictures on") { app.remote.allowed.value }
            failSaves()
            app.remote.set(false)
            until("held off") { app.remote.privacy.value.heldOff }
            assertTrue(prefs.pendingOff(key))
            app.close()

            // Restart, the saves still refused. Core is held from sending the "off" again at
            // first, so the server's "on" is all it knows: pictures stay off all the same, a
            // picture asked for fails, and nothing is fetched.
            val fixturesBefore = fixtures()
            val savesBefore = saves()
            failSaves()
            val resend = CompletableDeferred<Unit>()
            val asked = java.util.concurrent.atomic.AtomicInteger()
            app = App(dir, secrets, prefs, wrap = { inner ->
                object : RemoteContentCore by inner {
                    override suspend fun updateAppearance(patch: AppearancePatch) {
                        asked.incrementAndGet()
                        resend.await()
                        inner.updateAppearance(patch)
                    }
                }
            })
            val last = checkNotNull(app.host.lastServer())
            runBlocking { app.core.restoreSession(last) }
            until("restored") { app.core.session() is SessionState.SignedIn }
            app.remote.serverChanged(server)
            until("the settings read") { app.core.appearance().state is LoadState.Ready }
            until("the pending off about to be sent again") { asked.get() == 1 }
            assertTrue("the server still says on", app.core.privacy().loadRemoteContent)
            assertTrue("still kept on the device", prefs.pendingOff(key))
            assertFalse(app.remote.allowed.value)
            assertFalse(app.host.thirdParty())
            assertEquals(RemotePicture.Failed, settled(app.pictures.picture("$server/__fixtures/android-restart.png", RemoteKind.LinkImage)))
            assertEquals("nothing fetched while the server says on", fixturesBefore, fixtures())

            // Sent, and refused (the server's fault still on): held off, still kept, still nothing fetched.
            resend.complete(Unit)
            until("the pending off sent again") { saves() == savesBefore + 1 }
            until("held off") { app.remote.privacy.value.heldOff }
            assertTrue("still kept on the device", prefs.pendingOff(key))
            assertFalse(app.remote.allowed.value)
            assertEquals(RemotePicture.Failed, settled(app.pictures.picture("$server/__fixtures/android-restart-2.png", RemoteKind.LinkImage)))
            assertEquals("nothing fetched while held off", fixturesBefore, fixtures())

            // Try again, with the server answering: saved, and still off.
            app.remote.retrySave()
            until("saved") { !prefs.pendingOff(key) }
            assertEquals("sent twice in all", savesBefore + 2, saves())
            assertFalse(app.remote.allowed.value)
            assertFalse(app.core.privacy().loadRemoteContent)
            assertEquals("nothing fetched", fixturesBefore, fixtures())

            serverOn(app)
        } finally {
            app.close()
        }
    }

    /**
     * The "off" is answered after a theme change that the server handled first (its answer still
     * says on): pictures must end off. Fails if core takes `loadRemoteContent` from whichever
     * answer was sent last (the fix in #1041).
     */
    @Test
    fun aThemeAnswerThatArrivesOutOfOrderDoesNotTurnPicturesBackOn() {
        assumeTrue("android.sh passes the fake server", server != null)
        val app = App(Files.createTempDirectory("semaphore-remote-order").toFile(), MemorySecrets(), MemoryPrefs())
        try {
            signIn(app)
            until("pictures on") { app.remote.allowed.value }
            val mode = app.core.appearance().appearance.mode
            // The "off" waits at the server; the theme change, sent after it, is handled at once.
            control("delay_route", """{"operationId":"AppearanceSettingsController_updateSettings","ms":1500}""")
            app.remote.set(false)
            // Ordering slack only: the "off" must reach the server before the delay is lifted.
            Thread.sleep(300)
            control("delay_route", """{"operationId":"AppearanceSettingsController_updateSettings","ms":0}""")
            val other = if (mode == ThemeMode.DARK) ThemeMode.LIGHT else ThemeMode.DARK
            runBlocking {
                app.core.updateAppearance(AppearancePatch(mode = other, accent = null, intensity = null, base = null, matchSystem = null, loadRemoteContent = null))
            }
            until("both answered") { !app.core.privacy().saving }
            app.store.refresh()
            until("the gate settled") { !app.remote.allowed.value }
            assertFalse("pictures stay off", app.core.privacy().loadRemoteContent)
            assertFalse(app.core.appearance().appearance.loadRemoteContent)

            runBlocking {
                app.core.updateAppearance(AppearancePatch(mode = mode, accent = null, intensity = null, base = null, matchSystem = null, loadRemoteContent = null))
            }
            serverOn(app)
        } finally {
            app.close()
        }
    }

    /** "Off" closes the gate at the tap, before core has even been asked to save it. */
    @Test
    fun offClosesTheGateBeforeCoreHearsOfIt() {
        assumeTrue("android.sh passes the fake server", server != null)
        val held = CompletableDeferred<Unit>()
        val app = App(Files.createTempDirectory("semaphore-remote-tap").toFile(), MemorySecrets(), MemoryPrefs(), wrap = { inner ->
            object : RemoteContentCore by inner {
                override suspend fun updateAppearance(patch: AppearancePatch) {
                    held.await()
                    inner.updateAppearance(patch)
                }
            }
        })
        try {
            signIn(app)
            until("pictures on") { app.remote.allowed.value }
            val before = fixtures()
            app.remote.set(false)
            // Core hasn't been asked yet (its save waits above): the gate is shut all the same.
            assertFalse(app.remote.allowed.value)
            assertFalse(app.host.thirdParty())
            assertEquals(RemotePicture.Failed, settled(app.pictures.picture("$server/__fixtures/android-tap.png", RemoteKind.LinkImage)))
            assertEquals("no request between the tap and core's answer", before, fixtures())
            held.complete(Unit)
            until("saved off") { app.core.privacy().let { !it.saving && !it.loadRemoteContent } }
            serverOn(app)
        } finally {
            held.complete(Unit)
            app.close()
        }
    }

    /** The server becomes known after core's first burst: the gate follows at once, not at core's next event. */
    @Test
    fun theGateFollowsAServerLearnedAfterTheFirstBurst() {
        assumeTrue("android.sh passes the fake server", server != null)
        val app = App(Files.createTempDirectory("semaphore-remote-server").toFile(), MemorySecrets(), MemoryPrefs())
        try {
            signIn(app, knownServer = false)
            until("the settings read") { app.core.privacy().state is LoadState.Ready }
            app.store.refresh()
            val before = fixtures()
            assertFalse("no server, no account: off", app.remote.allowed.value)
            assertEquals(RemotePicture.Failed, settled(app.pictures.picture("$server/__fixtures/android-noserver.png", RemoteKind.LinkImage)))
            assertEquals(before, fixtures())
            app.remote.serverChanged(server)
            assertTrue("on at once", app.remote.allowed.value)
            assertTrue(app.host.thirdParty())
        } finally {
            app.close()
        }
    }

    @Test
    fun anOlderServerUsesTheDeviceSwitchAndIsNeverSentIt() {
        assumeTrue("android.sh passes the fake server", server != null)
        val prefs = MemoryPrefs()
        val app = App(Files.createTempDirectory("semaphore-remote-legacy").toFile(), MemorySecrets(), prefs)
        control("legacy_appearance", """{"on":true}""")
        try {
            signIn(app)
            until("the settings read") { app.remote.privacy.value.ready }
            assertTrue("kept on the device", app.remote.privacy.value.deviceOnly)
            assertFalse("the device's switch is off by default", app.remote.allowed.value)
            val before = saves()
            app.remote.set(true)
            until("on from the device's switch") { app.remote.allowed.value }
            assertTrue(prefs.deviceSwitch)
            app.remote.set(false)
            until("off again") { !app.remote.allowed.value }
            assertEquals("nothing sent", before, saves())
        } finally {
            control("legacy_appearance", """{"on":false}""")
            app.close()
        }
    }
}
