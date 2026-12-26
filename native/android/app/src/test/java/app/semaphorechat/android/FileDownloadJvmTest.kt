// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import android.app.Application
import android.app.NotificationManager
import android.net.Uri
import android.system.ErrnoException
import android.system.OsConstants
import androidx.core.content.FileProvider
import app.semaphorechat.android.kit.chat.MediaItem
import java.io.ByteArrayOutputStream
import java.io.File
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.async
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Before
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowLooper
import uniffi.semaphore.CoreException
import uniffi.semaphore.FileRange

/** Large downloads: piece sizes, resuming, waiting, no space, cancel, progress and leftovers. */
@RunWith(NativeSharingTestRunner::class)
@Config(sdk = [34], application = Application::class)
class FileDownloadJvmTest {
    private val app = RuntimeEnvironment.getApplication()
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
    private val waited = mutableListOf<Long>()

    @Before
    @After
    fun forgetProviderRoots() {
        // Robolectric gives every test its own data dir, and FileProvider keeps the roots it built
        // for an authority in a static map: another test's would otherwise be served.
        FileProvider::class.java.declaredFields
            .firstOrNull { java.lang.reflect.Modifier.isStatic(it.modifiers) && Map::class.java.isAssignableFrom(it.type) }
            ?.apply { isAccessible = true }
            ?.get(null)
            ?.let { (it as MutableMap<*, *>).clear() }
    }

    @After
    fun tidy() {
        scope.cancel()
        File(app.cacheDir, OPEN_DIR).deleteRecursively()
    }

    private fun failure(status: Int, retryAfterMs: Long? = null, retryable: Boolean = false) =
        CoreException.Server("X", status.toUShort(), "nope", retryable, retryAfterMs?.toULong())

    private val content = ByteArray((OPEN_CHUNK * 3).toInt() + 5) { (it % 251).toByte() }

    /** [content] in ranges, failing with what [failures] has next for a start. */
    private class Flaky(private val bytes: ByteArray, private val failures: MutableMap<Long, MutableList<Throwable>>) : FileRanges {
        val starts = mutableListOf<Long>()

        override suspend fun read(fileId: String, start: Long, end: Long): FileRange {
            starts += start
            failures[start]?.removeFirstOrNull()?.let { throw it }
            val to = minOf(end + 1, bytes.size.toLong()).toInt()
            return FileRange(bytes.copyOfRange(start.toInt(), to), bytes.size.toULong())
        }
    }

    private var clock = 0L
    private val online = MutableStateFlow(true)

    private fun stream(ranges: FileRanges, out: ByteArrayOutputStream) = runBlocking {
        streamFile(
            ranges, "f", out, Long.MAX_VALUE, content.size.toLong(),
            pause = { waited += it; clock += it },
            online = online,
            now = { clock },
            limit = {},
        )
    }

    private fun busy(times: Int) = MutableList<Throwable>(times) { failure(503) }

    @Test
    fun piecesAreFourMegabytesAboveEightAndStayUnderTheServersRequestLimit() {
        assertEquals(OPEN_CHUNK, chunkFor(null))
        assertEquals(OPEN_CHUNK, chunkFor(PROGRESS_MIN))
        assertEquals(LARGE_CHUNK, chunkFor(PROGRESS_MIN + 1))
        assertEquals(4L * 1024 * 1024, LARGE_CHUNK)
        val twoGb = 2L * 1024 * 1024 * 1024
        assertTrue(twoGb / chunkFor(twoGb) <= 512)
    }

    @Test
    fun allDownloadsShareAboutEightPiecesASecond() = runBlocking {
        var now = 0L
        val waits = mutableListOf<Long>()
        val limiter = PieceLimiter(now = { now }, pause = { waits += it })
        repeat(3) { limiter.await() }
        assertEquals(listOf(125L, 250L), waits)
        now = 10_000
        limiter.await()
        assertEquals(2, waits.size)
    }

    @Test
    fun aDroppedPieceIsAskedForAgainFromTheSameByte() {
        val ranges = Flaky(content, mutableMapOf(OPEN_CHUNK to mutableListOf(failure(0, retryable = true), failure(502))))
        val out = ByteArrayOutputStream()
        assertTrue(stream(ranges, out))
        assertArrayEquals(content, out.toByteArray())
        assertEquals(listOf(0, OPEN_CHUNK, OPEN_CHUNK, OPEN_CHUNK, OPEN_CHUNK * 2, OPEN_CHUNK * 3), ranges.starts.map { it })
        assertEquals(listOf(2_000L, 4_000L), waited)
    }

    @Test
    fun aRateLimitIsWaitedOutForAsLongAsTheServerSays() {
        val out = ByteArrayOutputStream()
        assertTrue(stream(Flaky(content, mutableMapOf(0L to mutableListOf(failure(429, retryAfterMs = 42_000)))), out))
        assertEquals(listOf(42_000L), waited)
        assertArrayEquals(content, out.toByteArray())
    }

    @Test
    fun beforeTheFirstByteTwoQuickRetriesThenTheFailure() {
        online.value = false
        val ranges = Flaky(content, mutableMapOf(0L to busy(10)))
        assertThrows(CoreException.Server::class.java) { stream(ranges, ByteArrayOutputStream()) }
        assertEquals(3, ranges.starts.size)
        assertEquals(listOf(2_000L, 4_000L), waited)
    }

    @Test
    fun afterTheFirstByteItGivesUpAfterFourMinutesWithoutOne() {
        val ranges = Flaky(content, mutableMapOf(OPEN_CHUNK to busy(100)))
        assertThrows(CoreException.Server::class.java) { stream(ranges, ByteArrayOutputStream()) }
        // 2+4+8+16+30+60+60+60 = 240 s.
        assertEquals(GIVE_UP_MS, waited.sum())
    }

    @Test
    fun timeWithoutANetworkDoesNotCount() {
        var attempts = 0
        val source = Flaky(content, mutableMapOf())
        val ranges = FileRanges { id, start, end ->
            if (start == OPEN_CHUNK && attempts++ < 20) {
                // Each try fails an hour later, with the network gone; it comes back afterwards.
                clock += 3_600_000
                online.value = false
                CoroutineScope(Dispatchers.Default).launch {
                    delay(5)
                    online.value = true
                }
                throw failure(0, retryable = true)
            }
            source.read(id, start, end)
        }
        val out = ByteArrayOutputStream()
        assertTrue(stream(ranges, out))
        assertArrayEquals(content, out.toByteArray())
    }

    @Test
    fun aRefusalIsFinal() {
        // The last is "the session changed": no status, and core says not to ask again.
        for (status in listOf(401, 403, 404, 0)) {
            val ranges = Flaky(content, mutableMapOf(0L to mutableListOf(failure(status))))
            assertThrows(CoreException.Server::class.java) { stream(ranges, ByteArrayOutputStream()) }
            assertEquals(1, ranges.starts.size)
        }
    }

    private fun opener(ranges: FileRanges, wall: () -> Long = System::currentTimeMillis) =
        FileOpener(app, ranges, main = Dispatchers.Unconfined, pause = {}, wallClock = wall)

    private fun cached(name: String) = File(app.cacheDir, "$OPEN_DIR/f/$name")

    /** An opener whose first try gets [OPEN_CHUNK] bytes and then gives up. */
    private fun cutShort() = runBlocking {
        val opener = opener(Flaky(content, mutableMapOf(OPEN_CHUNK to busy(100))).also { })
        var now = 0L
        assertThrows(CoreException.Server::class.java) {
            runBlocking {
                val file = File(app.cacheDir, "$OPEN_DIR/f").apply { mkdirs() }.resolve(PARTIAL_NAME)
                file.outputStream().use { out ->
                    streamFile(
                        Flaky(content, mutableMapOf(OPEN_CHUNK to busy(100))), "f", out, Long.MAX_VALUE,
                        content.size.toLong(), pause = { now += it }, now = { now }, limit = {},
                    )
                }
            }
        }
        opener
    }

    @Test
    fun tryingAgainGoesOnFromWhatWasKept() = runBlocking {
        cutShort()
        assertEquals(OPEN_CHUNK, cached(PARTIAL_NAME).length())
        val ranges = Flaky(content, mutableMapOf())
        opener(ranges).stage("f", "a.bin", content.size.toLong())
        assertEquals(OPEN_CHUNK, ranges.starts.first())
        assertArrayEquals(content, cached("a.bin").readBytes())
        assertFalse(cached(PARTIAL_NAME).exists())
        // And a whole file of the right length isn't fetched again.
        val again = Flaky(content, mutableMapOf())
        opener(again).stage("f", "a.bin", content.size.toLong())
        assertTrue(again.starts.isEmpty())
    }

    @Test
    fun aFailureKeepsWhatAnEarlierTryLeftAndARefusalDropsIt() = runBlocking {
        cutShort()
        val size = content.size.toLong()
        val offline = opener(Flaky(content, mutableMapOf(OPEN_CHUNK to busy(10))))
        assertFalse(offline.open("f", "a.bin", "application/zip", size))
        assertEquals(OPEN_CHUNK, cached(PARTIAL_NAME).length())
        val gone = opener(Flaky(content, mutableMapOf(OPEN_CHUNK to mutableListOf<Throwable>(failure(404)))))
        assertFalse(gone.open("f", "a.bin", "application/zip", size))
        assertFalse(cached(PARTIAL_NAME).exists())
    }

    @Test
    fun anotherLengthOnTheServerStartsAgain() = runBlocking {
        cutShort()
        val longer = content + ByteArray(7) { 9 }
        val ranges = Flaky(longer, mutableMapOf())
        // The message still says the old size: the server's answer is what differs.
        val saver = MediaSaver(app.contentResolver, ranges, partials = opener(ranges))
        val target = File(app.cacheDir, "stale.bin").apply { delete() }
        assertTrue(saver.saveTo(Uri.fromFile(target), "f", content.size.toLong(), "a.bin"))
        assertEquals(listOf(OPEN_CHUNK, 0L), ranges.starts.take(2))
        assertArrayEquals(longer, target.readBytes())
    }

    @Test
    fun aSaveThatGivesUpKeepsItsBytesAndGoesOnFromThemNextTime() = runBlocking {
        val size = content.size.toLong()
        val broken = Flaky(content, mutableMapOf(OPEN_CHUNK to busy(100)))
        var now = 0L
        val partials = opener(broken)
        val target = File(app.cacheDir, "gave-up.bin").apply { delete() }
        // Real time between pieces; the waits are skipped, so this gives up on the clock.
        val saver = MediaSaver(app.contentResolver, broken, partials = partials, pause = { now += it })
        val job = scope.async { saver.saveTo(Uri.fromFile(target), "f", size, "a.bin") }
        // No clock to wind here: stop it as a sign of life once it has asked a few times.
        while (broken.starts.size < 4) delay(5)
        job.cancel()
        job.join()
        assertFalse("cancel keeps nothing", cached(PARTIAL_NAME).exists())
        assertFalse(target.exists())

        partials.keepPartial("f", { content.copyOf(OPEN_CHUNK.toInt()).inputStream() }, OPEN_CHUNK)
        val ranges = Flaky(content, mutableMapOf())
        assertTrue(MediaSaver(app.contentResolver, ranges, partials = partials).saveTo(Uri.fromFile(target), "f", size, "a.bin"))
        assertEquals(OPEN_CHUNK, ranges.starts.first())
        assertArrayEquals(content, target.readBytes())
        assertFalse(cached(PARTIAL_NAME).exists())
    }

    @Test
    fun aSaveChecksTheFreeSpaceBeforeAskingForAByte() = runBlocking {
        val ranges = Flaky(content, mutableMapOf())
        val target = File(app.cacheDir, "full.bin").apply { delete() }
        var why: String? = null
        val saver = MediaSaver(app.contentResolver, ranges, freeAt = { 10L })
        assertFalse(saver.saveTo(Uri.fromFile(target), "f", content.size.toLong(), "big.zip") { why = it })
        assertEquals("Not enough free space on this phone for \"big.zip\"", why)
        assertTrue(ranges.starts.isEmpty())
        assertFalse(target.exists())
    }

    @Test
    fun aFileTooBigForTheFreeSpaceSaysSoBeforeAByteIsFetched() = runBlocking {
        val ranges = Flaky(content, mutableMapOf())
        val opener = FileOpener(app, ranges, main = Dispatchers.Unconfined, freeSpace = { 10L })
        var why: String? = null
        assertFalse(opener.open("f1", "video.mp4", "video/mp4", content.size.toLong()) { why = it })
        assertEquals("Not enough free space on this phone for \"video.mp4\"", why)
        assertTrue(ranges.starts.isEmpty())
        assertFalse(File(app.cacheDir, OPEN_DIR).walk().any { it.isFile })
    }

    @Test
    fun aDiskThatFillsPartWayIsSaidPlainlyAndLeavesNothing() = runBlocking {
        val full = java.io.IOException("write failed", ErrnoException("write", OsConstants.ENOSPC))
        assertTrue(outOfSpace(full))
        assertTrue(outOfSpace(java.io.IOException("write failed: ENOSPC (No space left on device)")))
        assertFalse(outOfSpace(java.io.IOException("broken pipe")))

        val ranges = Flaky(content, mutableMapOf(OPEN_CHUNK to mutableListOf(full)))
        val target = File(app.cacheDir, "saved.bin").apply { delete() }
        var why: String? = null
        val saver = MediaSaver(app.contentResolver, ranges)
        assertFalse(saver.saveTo(Uri.fromFile(target), "f", content.size.toLong(), "big.zip") { why = it })
        assertEquals("Not enough free space on this phone for \"big.zip\"", why)
        assertFalse(target.exists())
    }

    @Test
    fun aStartKeepsAYoungPartialFileAndNothingElse() = runBlocking {
        val day = System.currentTimeMillis() + PARTIAL_KEPT_MS + 1_000
        opener(Flaky(content, mutableMapOf())).stage("f", "a.bin", content.size.toLong())
        val young = File(app.cacheDir, "$OPEN_DIR/cut").apply { mkdirs() }.resolve(PARTIAL_NAME).apply { writeText("half") }
        opener(Flaky(content, mutableMapOf())).clearOpened()
        assertTrue(young.exists())
        assertFalse(cached("a.bin").exists())
        opener(Flaky(content, mutableMapOf()), wall = { day }).sweep()
        assertFalse(young.exists())
    }

    @Test
    fun aFileOverTheOpenLimitOnlyFitsASave() {
        val opener = FileOpener(app, Flaky(content, mutableMapOf()))
        assertTrue(opener.fits(null))
        assertTrue(opener.fits(MAX_OPEN_BYTES))
        assertFalse(opener.fits(MAX_OPEN_BYTES + 1))
    }

    private val manager get() = app.getSystemService(NotificationManager::class.java)
    private val said = mutableListOf<String>()
    private val big = MediaItem("f", "big.zip", "application/zip", video = false, thumbnail = false, sizeBytes = PROGRESS_MIN * 2)

    private fun saves(foreground: () -> Boolean = { true }, started: () -> Unit = {}): MediaSaves {
        shadowOf(app).grantPermissions(android.Manifest.permission.POST_NOTIFICATIONS)
        shadowOf(manager).setNotificationsEnabled(true)
        return MediaSaves(scope, DownloadNotification.notices(app), foreground, started) { said += it }
    }

    private fun MediaSaves.hold(item: MediaItem) = start(item) { CompletableDeferred<Boolean>().await() }

    private fun running() = shadowOf(manager).getNotification(null, DownloadNotification.ID)

    @After
    fun receiverBack() = DownloadCancelReceiver.resetForTest()

    @Test
    fun aLargeDownloadShowsAtOnceAndItsNoticesCancelStopsTheFileItNames() {
        val saves = saves()
        val others = saves()
        DownloadCancelReceiver.downloads = { listOf(others, saves) }
        assertTrue(saves.hold(big))
        idleUntil { running() != null }
        assertEquals("Downloading big.zip", running().extras.getString(android.app.Notification.EXTRA_TITLE))
        saves.progress(big)(PROGRESS_MIN / 2, PROGRESS_MIN * 2)
        assertEquals("25%", running().extras.getString(android.app.Notification.EXTRA_TEXT))
        assertEquals("Cancel", running().actions.single().title)

        // The notice's own button, through the manifest's receiver.
        running().actions.single().actionIntent.send()
        idleUntil { saves.saving.value.isEmpty() }
        assertEquals(null, running())
        assertEquals(emptyList<String>(), said)
    }

    @Test
    fun severalDownloadsShareANoticeWhoseCancelAllStopsThemAll() {
        val saves = saves()
        DownloadCancelReceiver.downloads = { listOf(saves) }
        saves.hold(big)
        saves.hold(big.copy(fileId = "g"))
        idleUntil { running()?.actions?.single()?.title == "Cancel all" }
        assertEquals("Downloading 2 files", running().extras.getString(android.app.Notification.EXTRA_TITLE))
        running().actions.single().actionIntent.send()
        idleUntil { saves.saving.value.isEmpty() }
    }

    @Test
    fun aSecondActionOnADownloadingFileSaysSo() {
        val saves = saves()
        assertTrue(saves.hold(big))
        assertFalse(saves.hold(big))
        assertEquals(listOf("Already downloading"), said)
        saves.cancelAll()
    }

    @Test
    fun aSmallDownloadHasNoNoticeAndAnOpenSaysNothingWhenItWorks() {
        val saves = saves()
        val item = MediaItem("s", "a.txt", "text/plain", video = false, thumbnail = false, sizeBytes = 100)
        saves.start(item, null, "Couldn't open a.txt") {
            saves.progress(item)(10, 100)
            true
        }
        idleUntil { saves.saving.value.isEmpty() }
        assertEquals(0, shadowOf(manager).size())
        assertEquals(emptyList<String>(), said)
        saves.start(item, null, "Couldn't open a.txt") { false }
        idleUntil { saves.saving.value.isEmpty() }
        assertEquals(listOf("Couldn't open a.txt"), said)
    }

    @Test
    fun finishedElsewhereNothingPopsUpAndTheNoticesTapOpensTheFile() {
        var foreground = true
        val saves = saves({ foreground })
        val opener = opener(Flaky(content, mutableMapOf()))
        val item = big.copy(sizeBytes = content.size.toLong())
        val chat = saves.chatShown("chat")
        val arrived = CompletableDeferred<Unit>()
        saves.start(item, null, "Couldn't open big.zip") {
            arrived.await()
            opener.open(item.fileId, item.name, item.mimeType, item.sizeBytes, onScreen = { !saves.away(item.fileId) }, later = { saves.finished(item, it) })
        }
        chat.close()
        assertTrue("left the chat", saves.away(item.fileId))
        arrived.complete(Unit)
        idleUntil { saves.saving.value.isEmpty() }
        assertEquals(null, shadowOf(app).nextStartedActivity)
        val ready = shadowOf(manager).getNotification("f", DownloadNotification.OPENED_ID)
        assertEquals("Downloaded, tap to open", ready.extras.getString(android.app.Notification.EXTRA_TEXT))
        ready.contentIntent.send()
        val chooser = shadowOf(app).nextStartedActivity
        @Suppress("DEPRECATION")
        val view = chooser.getParcelableExtra<android.content.Intent>(android.content.Intent.EXTRA_INTENT)!!
        assertEquals(android.content.Intent.ACTION_VIEW, view.action)
        assertArrayEquals(content, app.contentResolver.openInputStream(view.data!!)!!.use { it.readBytes() })
        foreground = false
    }

    @Test
    fun aFileTooLargeToOpenIsOfferedToSaveWithoutBeingFetched() {
        val ranges = Flaky(content, mutableMapOf())
        val saves = saves()
        val offered = mutableListOf<String>()
        val huge = big.copy(sizeBytes = MAX_OPEN_BYTES + 1)
        handOut(app, opener(ranges), saves, { offered += it.fileId }, huge, share = false)
        ShadowLooper.idleMainLooper()
        assertEquals(listOf("f"), offered)
        assertEquals("Too large to open here. Choose where to save it.", org.robolectric.shadows.ShadowToast.getTextOfLatestToast())
        assertTrue(ranges.starts.isEmpty())
        assertTrue(saves.saving.value.isEmpty())
    }

    @Test
    fun aFileHandedOutWhileTheAppIsAwayIsAnnouncedNotOpened() {
        val saves = saves(foreground = { false })
        val item = big.copy(sizeBytes = content.size.toLong())
        handOut(app, opener(Flaky(content, mutableMapOf())), saves, {}, item, share = true)
        idleUntil { saves.saving.value.isEmpty() }
        assertEquals(null, shadowOf(app).nextStartedActivity)
        assertTrue(shadowOf(manager).getNotification("f", DownloadNotification.OPENED_ID) != null)
    }

    @Test
    fun leavingTheAppStartsTheServiceOnlyWithSomethingDownloading() {
        var starts = 0
        val saves = saves(started = { starts++ })
        saves.left()
        assertEquals(0, starts)
        saves.hold(big)
        saves.left()
        assertEquals(1, starts)
        saves.cancelAll()
    }

    @Test
    fun withoutNotificationsTheRowsShowTheProgress() {
        val saves = saves()
        shadowOf(manager).setNotificationsEnabled(false)
        saves.hold(big)
        saves.progress(big)(PROGRESS_MIN, PROGRESS_MIN * 2)
        assertEquals(mapOf("f" to 0.5f), saves.rows.value)
        assertEquals(0, shadowOf(manager).size())
        saves.cancel("f")
        idleUntil { saves.saving.value.isEmpty() }
        assertTrue(saves.rows.value.isEmpty())
    }

    @Test
    fun theServiceStaysForDownloadsAndEndsWithThem() {
        val saves = saves()
        saves.hold(big)
        val controller = org.robolectric.Robolectric.buildService(UploadServiceRobolectricTest.Watching::class.java).create()
        val service = controller.get()
        service.saves = listOf(saves)
        service.onStartCommand(android.content.Intent(), 0, 1)
        ShadowLooper.idleMainLooper()
        assertEquals(listOf(DownloadNotification.ID), service.entered)
        assertEquals(
            "Downloading big.zip",
            shadowOf(service).lastForegroundNotification.extras.getString(android.app.Notification.EXTRA_TITLE),
        )
        assertFalse(shadowOf(service).isStoppedBySelf)
        saves.cancelAll()
        idleUntil { shadowOf(service).isStoppedBySelf }
        controller.destroy()
    }

    private fun idleUntil(condition: () -> Boolean) {
        val deadline = System.nanoTime() + 10_000_000_000L
        while (!condition()) {
            check(System.nanoTime() < deadline) { "timed out" }
            ShadowLooper.idleMainLooper()
            Thread.sleep(5)
        }
    }
}
