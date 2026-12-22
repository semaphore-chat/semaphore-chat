// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.app.Application
import app.semaphorechat.android.kit.chat.GifAllow
import app.semaphorechat.android.kit.chat.GifPanel
import app.semaphorechat.android.kit.chat.RemoteKind
import app.semaphorechat.android.kit.chat.RemotePicture
import app.semaphorechat.android.screens.ChatFace
import app.semaphorechat.android.screens.PrivacyModel
import java.io.File
import java.net.HttpURLConnection
import java.net.URI
import java.nio.file.Files
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicInteger
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.annotation.Config
import uniffi.semaphore.Conversation
import uniffi.semaphore.CoreException
import uniffi.semaphore.MessageDraft
import uniffi.semaphore.SemaphoreCoreInterface
import uniffi.semaphore.SessionState
import uniffi.semaphore.WallClock
import uniffi.semaphore_mobile.MobileConfig
import uniffi.semaphore_mobile.MobileHost
import uniffi.semaphore_mobile.SecretStore
import uniffi.semaphore_mobile.start

/**
 * The composer's GIF tab (#1060) against the fake server: offered only when the server has GIF
 * search, read only while shown, and with pictures from other sites off **no GIF request and no
 * picture request at all** (the fake server's own counts of `GifsController_*` and
 * `Fixture_image`). On, the featured list, a search, the next page, and a pick sent as its medium
 * rendition's address.
 */
@RunWith(NativeSharingTestRunner::class)
@Config(sdk = [34], application = Application::class)
class GifFlowJvmTest {
    private val server: String? = System.getProperty("semaphore.fakeServer")
    private val channelId: String? = System.getProperty("semaphore.channelId")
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
        override var deviceSwitch = true
        val pending = ConcurrentHashMap.newKeySet<String>()
        override fun pendingOff(key: String) = key in pending
        override fun setPendingOff(key: String, pending: Boolean) {
            if (pending) this.pending.add(key) else this.pending.remove(key)
        }
    }

    private object Clock : WallClock {
        override fun nowMs(): ULong = System.currentTimeMillis().toULong()
    }

    /** One running app, wired as SemaphoreHost wires it: core's store, the Privacy gate, the pictures' loader. */
    private inner class App(dir: File, wrap: (SemaphoreCoreInterface) -> SemaphoreCoreInterface = { it }) {
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
        val pipe = EventPipe()
        val host: MobileHost = runBlocking {
            start(MobileConfig(dir.path, "Semaphore-Android/0.0.0 (JVM test)", "JVM GIF test", "0.0.0"), MemorySecrets(), Clock, pipe, null)
        }.also { it.allowPrivateMediaThroughJna() }
        val core = host.core()
        val pictures = RemotePictureLoader({ url, kind -> host.thirdPartyImage(url, kind.ffi()) }, scope, maxSide = { 320 })
        val remote = RemoteContent(CoreRemoteContent(core), HostThirdPartySwitch(host, core), MemoryPrefs(), scope, session = { core.session() }, onOff = pictures::clear)
        val store = CoreStore(wrap(core), scope, pipe.events, onRefreshed = remote::refresh) {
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

    /** Every request that could reach the GIF service or a picture on another site. */
    private fun remoteRequests() = requests("GifsController_featured") + requests("GifsController_search") + requests("Fixture_image")

    private fun signIn(app: App) {
        runBlocking { app.core.signIn(server!!, "me", "pw") }
        until("signed in") { app.core.session() is SessionState.SignedIn }
        // The server's public settings, as the app reads them before a sign-in and core after a restore.
        runBlocking { app.core.probeServer(server!!) }
        app.remote.serverChanged(server)
        until("the settings read") { app.remote.privacy.value.ready }
    }

    private fun results(app: App) = (app.store.gifs.state.value.panel as? GifPanel.Results)?.items.orEmpty()

    @Test
    fun aServerWithoutGifSearchOffersNoTabAndAsksNothing() {
        assumeTrue("android.sh passes the fake server", server != null)
        control("public_settings", """{"gifSearchEnabled":false}""")
        val app = App(Files.createTempDirectory("semaphore-gifs-off").toFile())
        try {
            signIn(app)
            until("the server probed") { app.core.serverInfo() != null }
            val before = requests("GifsController_featured")
            app.store.gifs.show()
            until("a read") { app.store.gifs.state.value.panel != null }
            assertFalse(app.store.gifs.state.value.enabled)
            assertEquals("core asks nothing of a server without GIF search", before, requests("GifsController_featured"))
            app.store.gifs.hide()
        } finally {
            app.close()
        }
    }

    @Test
    fun picturesOffAskNothingAndAllowLoadsThePickerWhichSendsTheMediumRendition() {
        assumeTrue("android.sh passes the fake server", server != null && channelId != null)
        control("public_settings", """{"gifSearchEnabled":true}""")
        val app = App(Files.createTempDirectory("semaphore-gifs").toFile())
        try {
            signIn(app)
            until("the server offers GIFs") { app.core.serverInfo()?.gifSearch == true }
            app.store.refresh()
            until("the tab offered") { app.store.gifs.state.value.enabled }
            val gifs = app.store.gifs

            // Pictures from other sites off (the Privacy setting, saved to the server).
            app.remote.set(false)
            until("pictures off") { !app.remote.allowed.value && app.core.privacy().let { !it.saving && !it.loadRemoteContent } }
            val before = remoteRequests()

            // The tab shown, a search typed, a refresh: the notice, and still nothing asked anywhere.
            gifs.show()
            until("the notice") { gifs.state.value.panel is GifPanel.Notice }
            gifs.setQuery("Fixture")
            until("the search read") { gifs.state.value.searched == "Fixture" }
            app.store.refresh()
            assertTrue(gifs.state.value.panel is GifPanel.Notice)
            // A preview asked for anyway is refused by the gate, with no request.
            val refused = runBlocking {
                withTimeout(timeoutMs) { app.pictures.picture("$server/__fixtures/gif-1-preview.gif", RemoteKind.Gif).first { it != RemotePicture.Loading } }
            }
            assertEquals(RemotePicture.Failed, refused)
            assertEquals("no GIF or picture request while pictures are off", before, remoteRequests())
            // The notice's Allow follows the Privacy setting.
            assertEquals(GifAllow.Ready, gifAllow(app.remote.privacy.value))
            assertEquals(GifAllow.Waiting, gifAllow(PrivacyModel(ready = false)))
            assertEquals(GifAllow.Saving, gifAllow(PrivacyModel(ready = true, saving = true)))
            assertEquals(GifAllow.ReadFailed, gifAllow(PrivacyModel(failedRead = true)))

            // Allow (the notice's) turns pictures on; the list follows while the tab is shown.
            gifs.setQuery("")
            until("the blank search read") { gifs.state.value.searched == "" }
            val featuredBefore = requests("GifsController_featured")
            app.remote.set(true)
            until("pictures on") { app.remote.allowed.value && app.core.privacy().let { it.loadRemoteContent && !it.saving } }
            app.store.refresh()
            until("the featured list") { results(app).size == 20 }
            assertEquals(featuredBefore + 1, requests("GifsController_featured"))
            assertTrue((gifs.state.value.panel as GifPanel.Results).more)

            // The grid's end: the next page, the last ten.
            gifs.loadMore()
            until("the second page") { results(app).size == 30 }
            assertFalse((gifs.state.value.panel as GifPanel.Results).more)

            // A search, after the pause: only what matches.
            gifs.setQuery("Fixture GIF 2")
            until("the search") { results(app).map { it.id }.toSet() == setOf("gif-2") + (20..29).map { "gif-$it" }.toSet() }

            // A pick is sent as its medium rendition's address, a message of its own.
            val pick = results(app).first { it.id == "gif-2" }
            val url = gifs.urlOf(pick)
            assertEquals("$server/__fixtures/gif-2-medium.gif", url)
            val communityId = app.core.communities().first { c -> app.core.channels(c.id).any { it.id == channelId } }.id
            val chat = app.store.conversation(Conversation.Channel(channelId!!), communityId)
            chat.open()
            until("the channel") { chat.state.value.face == ChatFace.Ready }
            val composer = app.store.composer(communityId, channelId)
            composer.sendGif(url!!)
            until("the GIF sent") { chat.state.value.messages.any { m -> m.mine && m.gif == url } }
            chat.leave()

            // Hidden: nothing more is read, whatever happens.
            gifs.hide()
            val hidden = requests("GifsController_featured") + requests("GifsController_search")
            gifs.setQuery("Fixture GIF 3")
            app.store.refresh()
            until("the hidden search settled") { gifs.state.value.searched == "Fixture GIF 3" }
            app.store.refresh()
            assertNull(gifs.state.value.panel)
            assertEquals("nothing read while the tab is hidden", hidden, requests("GifsController_featured") + requests("GifsController_search"))
        } finally {
            control("public_settings", """{"gifSearchEnabled":false}""")
            app.close()
        }
    }

    /**
     * Review of #1245: a failed page is said and not asked again by itself; pictures going off while
     * results show bring the notice and stop every request; closing the tab clears a search still
     * waiting; a GIF core can't send says so.
     */
    @Test
    fun aFailedPageWaitsForTryAgainPicturesGoingOffStopEverythingAndAnUnsentGifIsSaid() {
        assumeTrue("android.sh passes the fake server", server != null && channelId != null)
        control("public_settings", """{"gifSearchEnabled":true}""")
        val failMore = java.util.concurrent.atomic.AtomicBoolean(false)
        val failSend = java.util.concurrent.atomic.AtomicBoolean(false)
        val moreCalls = AtomicInteger()
        val app = App(Files.createTempDirectory("semaphore-gifs-review").toFile()) { core ->
            object : SemaphoreCoreInterface by core {
                override suspend fun loadMoreGifs(query: String) {
                    moreCalls.incrementAndGet()
                    if (failMore.get()) throw CoreException.Failed("the GIF service failed")
                    core.loadMoreGifs(query)
                }
                override suspend fun sendMessageWithRow(conversation: Conversation, draft: MessageDraft): String {
                    if (failSend.get()) throw CoreException.Failed("no row")
                    return core.sendMessageWithRow(conversation, draft)
                }
            }
        }
        try {
            signIn(app)
            until("the server offers GIFs") { app.core.serverInfo()?.gifSearch == true }
            app.remote.set(true)
            until("pictures on") { app.remote.allowed.value && app.core.privacy().let { it.loadRemoteContent && !it.saving } }
            app.store.refresh()
            val gifs = app.store.gifs
            gifs.show()
            until("the featured list") { results(app).size == 20 }
            fun panel() = gifs.state.value.panel as? GifPanel.Results

            // The next page fails: the panel says so, and nothing asks again by itself.
            failMore.set(true)
            gifs.loadMore()
            until("the failed page said") { panel()?.moreFailed == true }
            app.store.refresh()
            app.store.refresh()
            assertEquals(1, moreCalls.get())
            assertTrue(panel()!!.more)
            assertFalse(panel()!!.loadingMore)

            // Pictures go off while the results show: the notice, and no request of any kind.
            app.remote.set(false)
            until("pictures off") { !app.remote.allowed.value && app.core.privacy().let { !it.saving && !it.loadRemoteContent } }
            app.store.refresh()
            until("the notice") { gifs.state.value.panel is GifPanel.Notice }
            val before = remoteRequests()
            gifs.loadMore()
            app.store.refresh()
            assertEquals("no page asked while pictures are off", 1, moreCalls.get())
            val refused = runBlocking {
                withTimeout(timeoutMs) { app.pictures.picture("$server/__fixtures/gif-3-preview.gif", RemoteKind.Gif).first { it != RemotePicture.Loading } }
            }
            assertEquals(RemotePicture.Failed, refused)
            assertEquals("no GIF or picture request after pictures went off", before, remoteRequests())

            // Back on: Try again (the grid's button calls loadMore) loads the page.
            failMore.set(false)
            app.remote.set(true)
            until("pictures on again") { app.remote.allowed.value && app.core.privacy().let { it.loadRemoteContent && !it.saving } }
            app.store.refresh()
            until("the list again") { panel()?.items?.size == 20 }
            gifs.loadMore()
            until("the second page") { results(app).size == 30 }
            assertFalse(panel()!!.moreFailed)

            // A search still waiting when the tab closes: reopened, the field and the list agree.
            gifs.setQuery("cats")
            gifs.hide()
            gifs.show()
            until("the list") { gifs.state.value.panel is GifPanel.Results }
            assertEquals("", gifs.state.value.query)
            assertEquals("", gifs.state.value.searched)

            // A GIF core can't send (no pending row): the composer says so.
            val communityId = app.core.communities().first { c -> app.core.channels(c.id).any { it.id == channelId } }.id
            val chat = app.store.conversation(Conversation.Channel(channelId!!), communityId)
            chat.open()
            until("the channel") { chat.state.value.face == ChatFace.Ready }
            val composer = app.store.composer(communityId, channelId)
            failSend.set(true)
            composer.sendGif("$server/__fixtures/gif-1-medium.gif")
            until("the failure said") { composer.state.value.fileProblem == GIF_NOT_SENT }
            // The next GIF clears it, and is sent.
            failSend.set(false)
            composer.sendGif("$server/__fixtures/gif-4-medium.gif")
            until("the GIF sent") { chat.state.value.messages.any { m -> m.mine && m.gif == "$server/__fixtures/gif-4-medium.gif" } }
            assertNull(composer.state.value.fileProblem)
            chat.leave()
            gifs.hide()
        } finally {
            control("public_settings", """{"gifSearchEnabled":false}""")
            app.close()
        }
    }
}
