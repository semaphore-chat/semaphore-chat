// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.kit.chat.GifAllow
import app.semaphorechat.android.kit.chat.GifItem
import app.semaphorechat.android.kit.chat.GifPanel
import app.semaphorechat.android.kit.chat.gifBox
import app.semaphorechat.android.screens.PrivacyModel
import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.fail
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.semaphore.ErrorView
import uniffi.semaphore.GifView
import uniffi.semaphore.GifResultsView
import uniffi.semaphore.LinkPreviewView
import uniffi.semaphore.LoadState
import uniffi.semaphore.PrivacyView

class RemoteContentRulesTest {
    private fun view(
        state: LoadState = LoadState.Ready,
        on: Boolean = true,
        synced: Boolean = true,
        saving: Boolean = false,
        saveFailed: Boolean = false,
        heldOff: Boolean = false,
    ) = PrivacyView(state, on, synced, saving, saveFailed, heldOff)

    @Test
    fun theSectionFollowsCoreTheDeviceAndARefusedOff() {
        assertEquals(PrivacyModel(), privacyModel(view(state = LoadState.Loading), deviceSwitch = true, pendingOff = false))
        val failed = LoadState.Failed(ErrorView("UNAVAILABLE", "down", true, null))
        assertEquals(PrivacyModel(failedRead = true), privacyModel(view(state = failed), deviceSwitch = true, pendingOff = false))
        assertEquals(PrivacyModel(ready = true, on = true), privacyModel(view(), deviceSwitch = false, pendingOff = false))
        // An older server: the device's switch, said to be kept here.
        assertEquals(
            PrivacyModel(ready = true, on = false, deviceOnly = true),
            privacyModel(view(synced = false), deviceSwitch = false, pendingOff = false),
        )
        // A refused "off" kept on the device: off and offered again, though the server says on.
        assertEquals(PrivacyModel(ready = true, on = false, heldOff = true), privacyModel(view(), deviceSwitch = true, pendingOff = true))
        // ...but not while its save is on its way.
        assertEquals(PrivacyModel(ready = true, on = false, saving = true), privacyModel(view(saving = true), deviceSwitch = true, pendingOff = true))
        // This session's refused "off", and a refused "on".
        assertEquals(
            PrivacyModel(ready = true, on = false, heldOff = true),
            privacyModel(view(on = false, saveFailed = true, heldOff = true), deviceSwitch = false, pendingOff = false),
        )
        assertEquals(
            PrivacyModel(ready = true, on = false, saveFailed = true),
            privacyModel(view(on = false, saveFailed = true), deviceSwitch = false, pendingOff = false),
        )
    }

    @Test
    fun aServerThatSaysOffWinsOverTheDeviceSwitch() {
        assertEquals(
            PrivacyModel(ready = true, on = false),
            privacyModel(view(on = false), deviceSwitch = true, pendingOff = false),
        )
    }

    private fun preview(url: String, site: String? = null, image: String? = null) =
        LinkPreviewView(url, "Title", null, image, null, site, null, null)

    @Test
    fun aCardNamesItsSiteAndOnlyAnHttpPicture() {
        assertEquals("Example", linkCardModel(preview("https://example.com/a", site = "Example")).site)
        assertEquals("example.com", linkCardModel(preview("https://example.com/a?b#c")).site)
        assertEquals("example.com:8080", linkCardModel(preview("http://user@example.com:8080/x")).site)
        assertEquals("https://i.example/p.png", linkCardModel(preview("https://e", image = "https://i.example/p.png")).imageUrl)
        assertEquals(null, linkCardModel(preview("https://e", image = "file:///etc/passwd")).imageUrl)
        assertEquals(null, linkCardModel(preview("https://e", image = "data:image/png;base64,AA")).imageUrl)
    }

    @Test
    fun aGifKeepsItsShapeWithinItsBoxAndIsNeverEnlarged() {
        assertEquals(200f to 150f, gifBox(200f, 150f))
        assertEquals(300f to 225f, gifBox(600f, 450f))
        assertEquals(300f to 30f, gifBox(3000f, 300f))
        assertEquals(300f to 225f, gifBox(0f, 10f))
        assertEquals(300f to 225f, gifBox(Float.NaN, 10f))
        assertEquals(1f, gifBox(1f, 100_000f).first)
    }

    /**
     * The one gate: nothing in the app's own code may fetch from the network itself, so every
     * picture from another site goes through the mobile library's `thirdPartyImage` (which refuses
     * while the Privacy setting is off), and the tests' private-address allowance never ships.
     *
     * `UpdateDownloader.kt` is the one deliberate exception: it downloads only the release APK a
     * feed signed, after semaphore-update verified the feed's Ed25519 signature, and the
     * controller checks its exact size and SHA-256 before Android installs it. It never carries a
     * session, a picture or a private-address allowance.
     *
     * `VideoPlayback.kt` may call `setDataSource`, but only with its own [RangeDataSource]: the
     * player reads the bytes core fetched (`file_range`, the session's server), never a URL.
     * `AudioPlayer.kt` likewise, for a chat audio attachment's inline player.
     * `SoundboardDecoder.kt` likewise: its extractor reads only the clip bytes core handed it.
     */
    @Test
    fun noMainSourceFetchesOnItsOwnOrLetsTheFetcherReachPrivateAddresses() {
        val updater = setOf("UpdateDownloader.kt")
        val forbidden = listOf(
            "HttpURLConnection", "openConnection", "OkHttpClient", "okhttp3", "coil", "AsyncImage",
            "java.net.URL", "URL(", "allowPrivateMediaForTests", "allow_private_media_for_tests", "Glide",
            "DownloadManager", "setDataSource", "HttpEngine", "Cronet", "cronet", "ktor", "Ktor",
            "Picasso", "picasso", "Fresco", "fresco", "loadUrl",
        )
        val roots = listOf("src/main", "../kit/src/main", "../screens/src/main").map(::File)
        roots.forEach { assertTrue("a scanned source folder is missing: ${it.absolutePath}", it.isDirectory) }
        val sources = roots.flatMap { root -> root.walkTopDown().filter { it.extension == "kt" || it.extension == "java" }.toList() }
        assertTrue("found the sources: ${roots.map { it.absolutePath }}", sources.size > 20)
        val found = sources.filter { it.name !in updater }.flatMap { file ->
            var text = file.readText()
            if (file.name == "VideoPlayback.kt") {
                // The one player, fed from memory: `setDataSource(source)` where source is a MediaDataSource.
                assertTrue(text.contains("class MediaPlayerEngine(private val source: MediaDataSource)"))
                assertEquals(1, Regex("setDataSource").findAll(text).count())
                text = text.replace("player.setDataSource(source)", "")
                // Nothing in it may hand the player a location: no create from a URI, no timed
                // text from a path or URL, no URI or file descriptor at all.
                listOf("MediaPlayer.create", "addTimedTextSource", "Uri", "FileDescriptor", "http", "AssetFileDescriptor")
                    .filter { it in text }
                    .forEach { found -> fail("VideoPlayback.kt must not use $found") }
            }
            if (file.name == "AudioPlayer.kt") {
                // The chat's audio player, fed from memory: `setDataSource(source)` with a
                // MediaDataSource over core's ranged reads.
                assertTrue(text.contains("class MediaPlayerAudio(private val source: MediaDataSource)"))
                assertEquals(1, Regex("setDataSource").findAll(text).count())
                text = text.replace("player.setDataSource(source)", "")
                listOf("MediaPlayer.create", "addTimedTextSource", "Uri", "FileDescriptor", "http", "AssetFileDescriptor")
                    .filter { it in text }
                    .forEach { found -> fail("AudioPlayer.kt must not use $found") }
            }
            if (file.name == "SoundboardDecoder.kt") {
                // The extractor, fed from memory: the clip bytes core fetched for a sound.
                assertTrue(text.contains("class ClipSource(private val bytes: ByteArray) : MediaDataSource()"))
                assertEquals(1, Regex("setDataSource").findAll(text).count())
                text = text.replace("extractor.setDataSource(ClipSource(bytes))", "")
                listOf("Uri", "FileDescriptor", "http", "AssetFileDescriptor", "String)")
                    .filter { it in text }
                    .forEach { found -> fail("SoundboardDecoder.kt must not use $found") }
            }
            if (file.name == "SoundPreview.kt") {
                // The soundboard preview and its length reader, fed from memory only: the bytes core
                // fetched (or the picked clip's), through its own BytesDataSource.
                assertEquals(2, Regex("setDataSource").findAll(text).count())
                text = text.replace("made.setDataSource(BytesDataSource(bytes))", "").replace("retriever.setDataSource(BytesDataSource(bytes))", "")
                listOf("MediaPlayer.create", "Uri", "FileDescriptor", "http", "AssetFileDescriptor")
                    .filter { it in text }
                    .forEach { found -> fail("SoundPreview.kt must not use $found") }
            }
            forbidden.filter { it in text }.map { "${file.path}: $it" }
        }
        assertEquals(emptyList<String>(), found)
    }

    /**
     * The GIF tab's privacy rules (#1060): core's `needs_permission` is the notice, whatever results
     * it holds; the notice's Allow follows the Privacy setting; a failed page shows only while more
     * wait and none is on its way.
     */
    @Test
    fun theGifTabFollowsThePrivacySetting() {
        val gif = GifView("g1", "Fixture GIF 1", "https://media.example/g1.gif", null, "https://media.example/g1-preview.gif", 200u, 150u)
        fun gifs(needsPermission: Boolean = false, more: Boolean = true, loadingMore: Boolean = false) =
            GifResultsView(LoadState.Ready, "", listOf(gif), more, loadingMore, true, needsPermission)
        assertEquals(GifPanel.Notice(GifAllow.Ready), panelOf(gifs(needsPermission = true), moreFailed = true))
        assertEquals(GifPanel.Results(listOf(GifItem("g1", "Fixture GIF 1", "https://media.example/g1-preview.gif")), more = true, moreFailed = true), panelOf(gifs(), moreFailed = true))
        assertEquals(false, (panelOf(gifs(loadingMore = true), moreFailed = true) as GifPanel.Results).moreFailed)
        assertEquals(false, (panelOf(gifs(more = false), moreFailed = true) as GifPanel.Results).moreFailed)
        assertEquals(GifAllow.Ready, gifAllow(PrivacyModel(ready = true)))
        assertEquals(GifAllow.Waiting, gifAllow(PrivacyModel(ready = false)))
        assertEquals(GifAllow.Saving, gifAllow(PrivacyModel(ready = true, saving = true)))
        assertEquals(GifAllow.ReadFailed, gifAllow(PrivacyModel(failedRead = true)))
    }
}
