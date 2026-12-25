// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.app.Application
import android.graphics.Bitmap
import android.graphics.Color
import android.net.Uri
import android.view.Surface
import androidx.activity.ComponentActivity
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.swipeLeft
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleOwner
import androidx.lifecycle.LifecycleRegistry
import app.semaphorechat.android.kit.KitPalette
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.kit.chat.MediaItem
import app.semaphorechat.android.kit.chat.MediaViewerText
import app.semaphorechat.android.kit.chat.RemotePicture
import java.io.ByteArrayOutputStream
import java.io.File
import java.util.concurrent.atomic.AtomicInteger
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import uniffi.semaphore.CoreException
import uniffi.semaphore.FileRange

/**
 * The viewer's app side: the video's ranged source, the player released on every way out (close,
 * another page, the background, the session ending), Save's copy, and the full-size picture loader.
 */
@RunWith(NativeSharingTestRunner::class)
@Config(sdk = [34], application = Application::class, qualifiers = "w360dp-h800dp-xhdpi")
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class MediaViewerJvmTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private val palette = KitPalette.fromPacked(List(16) { 0x808080FFL }, dark = true)

    /** The bytes, in the inclusive ranges asked for, and the whole size; counts the reads. */
    private class Bytes(private val bytes: ByteArray, private val sized: Boolean = true) : FileRanges {
        val reads = AtomicInteger()

        override suspend fun read(fileId: String, start: Long, end: Long): FileRange {
            reads.incrementAndGet()
            val from = start.toInt().coerceIn(0, bytes.size)
            val to = (minOf(end, (bytes.size - 1).toLong()) + 1).toInt().coerceIn(from, bytes.size)
            return FileRange(bytes.copyOfRange(from, to), if (sized) bytes.size.toULong() else null)
        }
    }

    private val failing = FileRanges { _, _, _ -> throw IllegalStateException("offline") }

    // --- RangeDataSource -------------------------------------------------------------------

    @Test
    fun theSourceReadsAcrossPiecesAndKnowsTheSize() {
        val data = ByteArray(1000) { it.toByte() }
        val ranges = Bytes(data)
        val source = RangeDataSource(ranges, "v", chunk = 64)
        assertEquals(1000L, source.size)
        val out = ByteArray(100)
        // A read that starts near a piece's end gets what that piece has; the next read the rest.
        val first = source.readAt(60, out, 0, 100)
        assertEquals(4, first)
        assertArrayEquals(data.copyOfRange(60, 64), out.copyOf(4))
        val second = source.readAt(64, out, 0, 100)
        assertEquals(64, second)
        assertArrayEquals(data.copyOfRange(64, 128), out.copyOf(64))
    }

    @Test
    fun theSourceKeepsPiecesSoSeekingBackCostsNoFetch() {
        val ranges = Bytes(ByteArray(1000) { 7 })
        val source = RangeDataSource(ranges, "v", chunk = 100, keep = 3)
        val out = ByteArray(10)
        source.readAt(0, out, 0, 10)
        source.readAt(950, out, 0, 10)
        source.readAt(5, out, 0, 10)
        assertEquals(2, source.fetches)
        // Past the kept three, the oldest piece goes and is fetched again.
        source.readAt(300, out, 0, 10)
        source.readAt(500, out, 0, 10)
        source.readAt(950, out, 0, 10)
        assertEquals(5, source.fetches)
    }

    @Test
    fun theSourceEndsAtTheEndOfTheFile() {
        val source = RangeDataSource(Bytes(ByteArray(10)), "v", chunk = 64)
        val out = ByteArray(32)
        assertEquals(10, source.readAt(0, out, 0, 32))
        assertEquals(-1, source.readAt(10, out, 0, 32))
        assertEquals(-1, source.readAt(500, out, 0, 32))
        assertEquals(0, source.readAt(0, out, 0, 0))
    }

    @Test
    fun aSourceWithoutASizeEndsWhereTheBytesDo() {
        val source = RangeDataSource(Bytes(ByteArray(10), sized = false), "v", chunk = 64)
        assertEquals(-1L, source.size)
        val out = ByteArray(32)
        assertEquals(10, source.readAt(0, out, 0, 32))
        assertEquals(-1, source.readAt(64, out, 0, 32))
    }

    @Test
    fun aServerThatIgnoresRangeIsNamedAndOtherFailuresAreNot() {
        val text = "This server doesn't support partial downloads"
        val refusing = FileRanges { _, _, _ -> throw CoreException.Refused(NO_RANGE_CODE, text) }
        val source = RangeDataSource(refusing, "v")
        assertEquals(-1, source.readAt(0, ByteArray(8), 0, 8))
        assertEquals(text, source.refusal)
        // Refused once: the player's next asks don't reach the server.
        assertEquals(-1L, source.size)
        assertEquals(-1, source.readAt(0, ByteArray(8), 0, 8))
        assertEquals(1, source.fetches)
        val offline = RangeDataSource(failing, "v")
        assertEquals(-1L, offline.size)
        assertNull(offline.refusal)
        assertNull(noRangeText(CoreException.Refused("FORBIDDEN", "No.")))
    }

    @Test
    fun aFailedFetchOrAClosedSourceReadsAsTheEnd() {
        val out = ByteArray(8)
        assertEquals(-1, RangeDataSource(failing, "v").readAt(0, out, 0, 8))
        assertEquals(-1L, RangeDataSource(failing, "v").size)
        val ranges = Bytes(ByteArray(100))
        val source = RangeDataSource(ranges, "v", chunk = 64)
        assertEquals(8, source.readAt(0, out, 0, 8))
        source.close()
        assertEquals(-1, source.readAt(0, out, 0, 8))
        assertEquals(-1L, source.size)
    }

    // --- The player's life -----------------------------------------------------------------

    /** A player that counts what was asked of it, and prepares at once. */
    private class FakeEngine(val fileId: String) : VideoEngine {
        var opened = 0
        var released = 0
        var playing = false
        var muted: Boolean? = null
        var rate = 1f

        override fun setSpeed(speed: Float) {
            rate = speed
        }

        override fun open(listener: PlayerListener) {
            opened++
            listener.prepared(10_000)
            listener.videoSize(1280, 720)
        }

        override fun setSurface(surface: Surface?) = Unit

        override fun play() {
            playing = true
        }

        override fun pause() {
            playing = false
        }

        override fun seekTo(ms: Long) = Unit

        override fun setMuted(muted: Boolean) {
            this.muted = muted
        }

        override val positionMs: Long get() = 1_500

        override fun release() {
            released++
            playing = false
        }
    }

    private class Engines : VideoEngines {
        val made = mutableListOf<FakeEngine>()

        override fun create(fileId: String): VideoEngine = FakeEngine(fileId).also { made += it }
    }

    private val clip = MediaItem("v1", "clip.mp4", "video/mp4", video = true, thumbnail = false, sizeBytes = 1000)
    private val clip2 = MediaItem("v2", "other.mp4", "video/mp4", video = true, thumbnail = false, sizeBytes = 1000)

    private class Owner : LifecycleOwner {
        val registry = LifecycleRegistry.createUnsafe(this).apply { currentState = Lifecycle.State.RESUMED }
        override val lifecycle: Lifecycle get() = registry
    }

    /** Audio focus as the tests drive it: granted unless [grant] is false, a call when [call]. */
    private class FakeAudio(var call: Boolean = false, var grant: Boolean = true) : PlaybackAudio {
        var acquired = 0
        var abandoned = 0
        var interrupt: (() -> Unit)? = null

        override fun acquire(onInterrupt: () -> Unit): Boolean {
            acquired++
            interrupt = onInterrupt
            return grant
        }

        override fun abandon() {
            abandoned++
            interrupt = null
        }

        override fun inCall(): Boolean = call
    }

    private fun show(
        engines: Engines,
        items: List<MediaItem> = listOf(clip, clip2),
        owner: Owner = Owner(),
        audio: FakeAudio = FakeAudio(),
        open: () -> Boolean = { true },
        speeds: PlaybackSpeeds? = null,
    ) {
        rule.setContent {
            CompositionLocalProvider(androidx.lifecycle.compose.LocalLifecycleOwner provides owner) {
                SemaphoreTheme(palette) {
                    KitRoot {
                        if (open()) {
                            MediaViewerHost(items, 0, onClose = {}, engines = engines, onShare = {}, onSave = {}, audio = audio, speeds = speeds)
                        }
                    }
                }
            }
        }
        rule.waitForIdle()
    }

    @Test
    fun aVideoPlaysOnItsPageAndIsReleasedWhenTheViewerCloses() {
        val engines = Engines()
        var open by mutableStateOf(true)
        show(engines, open = { open })
        assertEquals(1, engines.made.size)
        val player = engines.made.single()
        assertEquals("v1", player.fileId)
        assertEquals(1, player.opened)
        assertTrue("it plays by itself", player.playing)
        assertEquals(false, player.muted)
        open = false
        rule.waitForIdle()
        assertEquals(1, player.released)
    }

    @Test
    fun theSpeedButtonSetsThePlayersSpeedAndTheNextVideoKeepsIt() {
        val engines = Engines()
        show(engines, speeds = PlaybackSpeeds(listOf(1f, 2f)) { "${it}x" })
        rule.onNodeWithContentDescription("Playback speed 1.0x").performClick()
        rule.waitForIdle()
        assertEquals(2f, engines.made.single().rate)
        rule.onNodeWithTag("media-viewer").performTouchInput { swipeLeft() }
        rule.waitForIdle()
        assertEquals(2f, engines.made.last().rate)
    }

    @Test
    fun anotherPageReleasesThePlayerAndStartsItsOwn() {
        val engines = Engines()
        show(engines)
        rule.onNodeWithTag("media-viewer").performTouchInput { swipeLeft() }
        rule.waitForIdle()
        assertEquals(listOf("v1", "v2"), engines.made.map { it.fileId })
        assertEquals(1, engines.made[0].released)
        assertEquals(0, engines.made[1].released)
    }

    @Test
    fun theBackgroundReleasesThePlayerAndComingBackStartsAPausedOne() {
        val engines = Engines()
        val owner = Owner()
        show(engines, owner = owner)
        rule.runOnIdle { owner.registry.currentState = Lifecycle.State.CREATED }
        rule.waitForIdle()
        assertEquals(1, engines.made[0].released)
        rule.runOnIdle { owner.registry.currentState = Lifecycle.State.RESUMED }
        rule.waitForIdle()
        assertEquals(2, engines.made.size)
        assertFalse("back from the background it waits to be played", engines.made[1].playing)
        assertEquals(0, engines.made[1].released)
    }

    @Test
    fun theScreenGoingWithTheViewerOpenReleasesThePlayer() {
        // The conversation leaving the composition with the viewer open (sign-out does this; the
        // real sign-out path is DeviceChatTest's aSentVideoPlaysInTheViewerAndSignOutReleasesIt).
        val engines = Engines()
        var session by mutableStateOf(true)
        show(engines, open = { session })
        rule.runOnIdle { session = false }
        rule.waitForIdle()
        assertEquals(1, engines.made.single().released)
    }

    @Test
    fun aVideoOpenedDuringACallStartsMutedAndMuteTurnsItBackOn() {
        val engines = Engines()
        val audio = FakeAudio(call = true)
        show(engines, audio = audio)
        val player = engines.made.single()
        assertEquals(true, player.muted)
        assertEquals("muted, it leaves the call its audio", 0, audio.acquired)
        rule.onNodeWithContentDescription(MediaViewerText.UNMUTE).performClick()
        rule.waitForIdle()
        assertEquals(false, player.muted)
        rule.onNodeWithContentDescription(MediaViewerText.PAUSE).performClick()
        rule.waitForIdle()
        assertFalse(player.playing)
    }

    @Test
    fun playingAloudHoldsFocusAndPauseOrCloseGivesItBack() {
        val engines = Engines()
        val audio = FakeAudio()
        var open by mutableStateOf(true)
        show(engines, audio = audio, open = { open })
        assertEquals(1, audio.acquired)
        rule.onNodeWithContentDescription(MediaViewerText.PAUSE).performClick()
        rule.waitForIdle()
        assertTrue(audio.abandoned >= 1)
        assertEquals(null, audio.interrupt)
        rule.onNodeWithContentDescription(MediaViewerText.PLAY).performClick()
        rule.waitForIdle()
        assertEquals(2, audio.acquired)
        val before = audio.abandoned
        open = false
        rule.waitForIdle()
        assertTrue("closing gives focus back", audio.abandoned > before)
    }

    @Test
    fun losingFocusOrHeadphonesComingOutPausesIt() {
        val engines = Engines()
        val audio = FakeAudio()
        show(engines, audio = audio)
        val player = engines.made.single()
        assertTrue(player.playing)
        rule.runOnIdle { audio.interrupt!!.invoke() }
        rule.waitForIdle()
        assertFalse(player.playing)
        rule.onNodeWithContentDescription(MediaViewerText.PLAY).assertExists()
    }

    @Test
    fun focusRefusedPausesIt() {
        val engines = Engines()
        show(engines, audio = FakeAudio(grant = false))
        rule.waitForIdle()
        assertFalse(engines.made.single().playing)
    }

    @Test
    fun aCallStartingMidVideoPausesIt() {
        val engines = Engines()
        val audio = FakeAudio()
        show(engines, audio = audio)
        val player = engines.made.single()
        assertTrue(player.playing)
        audio.call = true
        rule.mainClock.advanceTimeBy(1_000)
        rule.waitForIdle()
        assertFalse("a call that starts while it plays aloud pauses it", player.playing)
    }

    @Test
    fun closingTheSourceEndsAStalledReadAtOnce() {
        val started = java.util.concurrent.CountDownLatch(1)
        val cancelled = java.util.concurrent.atomic.AtomicBoolean()
        val stalled = FileRanges { _, _, _ ->
            started.countDown()
            try {
                kotlinx.coroutines.awaitCancellation()
            } finally {
                cancelled.set(true)
            }
        }
        val source = RangeDataSource(stalled, "v")
        val result = java.util.concurrent.atomic.AtomicInteger(Int.MIN_VALUE)
        val reader = Thread { result.set(source.readAt(0, ByteArray(16), 0, 16)) }.apply { start() }
        assertTrue("the read started", started.await(5, java.util.concurrent.TimeUnit.SECONDS))
        val closedAt = System.nanoTime()
        source.close()
        reader.join(2_000)
        val tookMs = (System.nanoTime() - closedAt) / 1_000_000
        assertFalse("the reader is not left waiting", reader.isAlive)
        assertEquals(-1, result.get())
        assertTrue("the fetch was cancelled", cancelled.get())
        assertTrue("returned promptly: ${tookMs} ms", tookMs < 1_000)
    }

    @Test
    fun theSystemsFocusIsTransientMediaAndTheNoisyBroadcastInterrupts() {
        val app = RuntimeEnvironment.getApplication()
        val audio = AndroidPlaybackAudio(app)
        var interrupted = 0
        assertTrue(audio.acquire { interrupted++ })
        val shadow = org.robolectric.Shadows.shadowOf(app.getSystemService(android.media.AudioManager::class.java))
        val request = shadow.lastAudioFocusRequest.audioFocusRequest!!
        assertEquals(android.media.AudioManager.AUDIOFOCUS_GAIN_TRANSIENT, request.focusGain)
        assertEquals(android.media.AudioAttributes.USAGE_MEDIA, request.audioAttributes.usage)
        app.sendBroadcast(android.content.Intent(android.media.AudioManager.ACTION_AUDIO_BECOMING_NOISY).setPackage(app.packageName))
        org.robolectric.shadows.ShadowLooper.idleMainLooper()
        assertEquals(1, interrupted)
        audio.abandon()
        assertEquals(request, shadow.lastAbandonedAudioFocusRequest)
        app.sendBroadcast(android.content.Intent(android.media.AudioManager.ACTION_AUDIO_BECOMING_NOISY).setPackage(app.packageName))
        org.robolectric.shadows.ShadowLooper.idleMainLooper()
        assertEquals("unregistered once abandoned", 1, interrupted)
    }

    @Test
    fun aCancelledSaveLeavesNoPartialDocument() = runBlocking {
        val app = RuntimeEnvironment.getApplication()
        val target = File(app.cacheDir, "partial.png").apply { delete() }
        val first = java.util.concurrent.CountDownLatch(1)
        val stallAfterFirst = FileRanges { _, start, _ ->
            if (start == 0L) {
                first.countDown()
                FileRange(ByteArray(OPEN_CHUNK.toInt()) { 1 }, (OPEN_CHUNK * 4).toULong())
            } else {
                kotlinx.coroutines.awaitCancellation()
            }
        }
        val saver = MediaSaver(app.contentResolver, stallAfterFirst)
        val job = kotlinx.coroutines.CoroutineScope(Dispatchers.Default).launch { saver.saveTo(Uri.fromFile(target), "f") }
        assertTrue(first.await(5, java.util.concurrent.TimeUnit.SECONDS))
        withTimeout(5_000) { while (!target.exists() || target.length() == 0L) kotlinx.coroutines.delay(10) }
        job.cancel()
        job.join()
        assertFalse("the partial file is gone", target.exists())
    }

    // --- Save -------------------------------------------------------------------------------

    @Test
    fun saveCopiesTheFileIntoThePickedDocument() = runBlocking {
        val app = RuntimeEnvironment.getApplication()
        val data = ByteArray(300_000) { (it % 251).toByte() }
        val target = File(app.cacheDir, "saved.png").apply { delete() }
        val saver = MediaSaver(app.contentResolver, Bytes(data))
        assertTrue(saver.saveTo(Uri.fromFile(target), "f"))
        assertArrayEquals(data, target.readBytes())
    }

    @Test
    fun aSaveThatCannotReadTheFileSaysSo() = runBlocking {
        val app = RuntimeEnvironment.getApplication()
        val target = File(app.cacheDir, "broken.png").apply { delete() }
        assertFalse(MediaSaver(app.contentResolver, failing).saveTo(Uri.fromFile(target), "f"))
        val tooBig = MediaSaver(app.contentResolver, Bytes(ByteArray(2_000)), maxBytes = 1_000)
        assertFalse(tooBig.saveTo(Uri.fromFile(target), "f"))
    }

    /** Saving streams to the picked place, so it has no size limit of its own. */
    @Test
    fun aFileTooBigToOpenIsStillSaved() = runBlocking {
        val app = RuntimeEnvironment.getApplication()
        val target = File(app.cacheDir, "huge.bin")
        val size = MAX_OPEN_BYTES + 1
        val piece = ByteArray(OPEN_CHUNK.toInt())
        val huge = FileRanges { _, start, _ ->
            FileRange(if (size - start >= OPEN_CHUNK) piece else ByteArray((size - start).toInt()), size.toULong())
        }
        try {
            assertTrue(MediaSaver(app.contentResolver, huge).saveTo(Uri.fromFile(target), "f"))
            assertEquals(size, target.length())
        } finally {
            target.delete()
        }
    }

    /** A server that stops before the size it gave: not a saved file, and nothing is left. */
    @Test
    fun aFileCutOffIsNotSaved() = runBlocking {
        val app = RuntimeEnvironment.getApplication()
        val target = File(app.cacheDir, "cut.bin")
        val cut = FileRanges { _, start, _ -> FileRange(ByteArray(if (start == 0L) 16 else 0), 32uL) }
        assertFalse(MediaSaver(app.contentResolver, cut).saveTo(Uri.fromFile(target), "f"))
        assertFalse(target.exists())
    }

    @Test
    fun picturesAndVideosGoToTheirOwnGalleryFolders() {
        assertEquals("Pictures/Semaphore Chat", galleryFolder(video = false))
        assertEquals("Movies/Semaphore Chat", galleryFolder(video = true))
    }

    // --- ViewerPictureLoader ---------------------------------------------------------------

    private fun encoded(width: Int, height: Int, format: Bitmap.CompressFormat = Bitmap.CompressFormat.PNG): ByteArray {
        val bitmap = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888)
        bitmap.eraseColor(Color.MAGENTA)
        return ByteArrayOutputStream().also { bitmap.compress(format, 100, it) }.toByteArray()
    }

    private fun settled(flow: StateFlow<RemotePicture>): RemotePicture =
        runBlocking { withTimeout(5_000) { flow.first { it != RemotePicture.Loading } } }

    @Test
    fun theViewerDecodesAPictureAtScreenSize() {
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
        try {
            val fetched = AtomicInteger()
            val loader = ViewerPictureLoader({ fetched.incrementAndGet(); encoded(2000, 1000) }, scope, maxSide = { 800 })
            val picture = settled(loader.picture("p", "image/png", null))
            assertTrue(picture is RemotePicture.Still)
            assertEquals(500, (picture as RemotePicture.Still).image.width)
            // Kept: opening it again costs no fetch.
            assertTrue(settled(loader.picture("p", "image/png", null)) is RemotePicture.Still)
            assertEquals(1, fetched.get())
        } finally {
            scope.cancel()
        }
    }

    @Test
    fun theViewerAsksTheScreenSideAtEachDecodeSoAFoldToAnotherDensityIsMet() {
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
        try {
            var side = 800
            val loader = ViewerPictureLoader({ encoded(2000, 1000) }, scope, maxSide = { side })
            assertEquals(500, (settled(loader.picture("a", "image/png", null)) as RemotePicture.Still).image.width)
            side = 3000
            assertEquals(2000, (settled(loader.picture("b", "image/png", null)) as RemotePicture.Still).image.width)
        } finally {
            scope.cancel()
        }
    }

    @Test
    fun aWebpKeepsItsFileSoItCanPlay() {
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
        try {
            @Suppress("DEPRECATION")
            val bytes = encoded(40, 20, Bitmap.CompressFormat.WEBP)
            val loader = ViewerPictureLoader({ bytes }, scope, maxSide = { 800 })
            val picture = settled(loader.picture("w", "image/webp", null))
            assertTrue(picture is RemotePicture.Animated)
            assertArrayEquals(bytes, (picture as RemotePicture.Animated).bytes)
        } finally {
            scope.cancel()
        }
    }

    @Test
    fun aFailedOrOversizedPictureFailsAndIsTriedAgainNextTime() {
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
        try {
            val fetched = AtomicInteger()
            var fail = true
            val loader = ViewerPictureLoader({
                fetched.incrementAndGet()
                if (fail) throw IllegalStateException("offline") else encoded(10, 10)
            }, scope, maxSide = { 800 })
            assertEquals(RemotePicture.Failed, settled(loader.picture("p", "image/png", null)))
            fail = false
            assertTrue(settled(loader.picture("p", "image/png", null)) is RemotePicture.Still)
            assertEquals(2, fetched.get())
            // What the message says is too big is never fetched.
            assertEquals(RemotePicture.Failed, loader.picture("big", "image/png", MAX_IMAGE_BYTES + 1L).value)
            assertEquals(2, fetched.get())
            // Not a picture at all.
            val junk = ViewerPictureLoader({ ByteArray(16) { 1 } }, scope, maxSide = { 800 })
            assertEquals(RemotePicture.Failed, settled(junk.picture("j", "image/png", null)))
        } finally {
            scope.cancel()
        }
    }

    @Test
    fun signingOutDropsThePicturesAndALoadOnItsWayNeverLands() {
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
        try {
            val gate = kotlinx.coroutines.CompletableDeferred<Unit>()
            val fetched = AtomicInteger()
            val loader = ViewerPictureLoader({
                fetched.incrementAndGet()
                gate.await()
                encoded(10, 10)
            }, scope, maxSide = { 800 })
            val before = loader.picture("p", "image/png", null)
            loader.clear()
            gate.complete(Unit)
            runBlocking { withTimeout(5_000) { while (fetched.get() == 0) kotlinx.coroutines.yield() } }
            // The old load finishes into nothing: its flow stays Loading, and a new ask fetches again.
            val after = settled(loader.picture("p", "image/png", null))
            assertTrue(after is RemotePicture.Still)
            assertEquals(RemotePicture.Loading, before.value)
            assertEquals(2, fetched.get())
        } finally {
            scope.cancel()
        }
    }
}
