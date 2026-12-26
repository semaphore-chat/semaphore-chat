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
import kotlinx.coroutines.cancel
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

    private fun stream(ranges: FileRanges, out: ByteArrayOutputStream) = runBlocking {
        streamFile(ranges, "f", out, Long.MAX_VALUE, content.size.toLong(), pause = { waited += it })
    }

    @Test
    fun piecesGrowWithTheFileAndStayUnderTheServersRequestLimit() {
        assertEquals(OPEN_CHUNK, chunkFor(null))
        assertEquals(OPEN_CHUNK, chunkFor(PROGRESS_MIN))
        assertEquals(MEDIUM_CHUNK, chunkFor(PROGRESS_MIN + 1))
        assertEquals(MEDIUM_CHUNK, chunkFor(MAX_OPEN_BYTES))
        assertEquals(LARGE_CHUNK, chunkFor(MAX_OPEN_BYTES + 1))
        val twoGb = 2L * 1024 * 1024 * 1024
        assertTrue(twoGb / chunkFor(twoGb) <= 512)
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
    fun progressStartsTheCountAgainAndEightFailuresInARowEndIt() {
        val some = { MutableList<Throwable>(MAX_STALLED_READS) { failure(503) } }
        assertTrue(stream(Flaky(content, mutableMapOf(0L to some(), OPEN_CHUNK to some())), ByteArrayOutputStream()))
        val always = MutableList<Throwable>(MAX_STALLED_READS + 1) { failure(503) }
        val ranges = Flaky(content, mutableMapOf(0L to always))
        assertThrows(CoreException.Server::class.java) { stream(ranges, ByteArrayOutputStream()) }
        assertEquals(MAX_STALLED_READS + 1, ranges.starts.size)
    }

    @Test
    fun aRefusalIsFinal() {
        for (status in listOf(401, 403, 404)) {
            val ranges = Flaky(content, mutableMapOf(0L to mutableListOf(failure(status))))
            assertThrows(CoreException.Server::class.java) { stream(ranges, ByteArrayOutputStream()) }
            assertEquals(1, ranges.starts.size)
        }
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
    fun aDownloadCutOffByTheProcessIsSweptAndAFinishedOneKept() = runBlocking {
        val opener = FileOpener(app, Flaky(content, mutableMapOf()), main = Dispatchers.Unconfined)
        opener.stage("done", "a.bin")
        val cut = File(app.cacheDir, "$OPEN_DIR/cut").apply { mkdirs() }.resolve(PARTIAL_NAME).apply { writeText("half") }
        opener.sweepPartial()
        assertFalse(cut.exists())
        assertEquals(content.size.toLong(), File(app.cacheDir, "$OPEN_DIR/done/a.bin").length())
        assertFalse(File(app.cacheDir, "$OPEN_DIR/done/$PARTIAL_NAME").exists())
    }

    @Test
    fun aFileOverTheOpenLimitOnlyFitsASave() {
        val opener = FileOpener(app, Flaky(content, mutableMapOf()))
        assertTrue(opener.fits(null))
        assertTrue(opener.fits(MAX_OPEN_BYTES))
        assertFalse(opener.fits(MAX_OPEN_BYTES + 1))
    }

    @Test
    fun aLargeDownloadShowsItsPercentAndCancelEndsIt() {
        val said = mutableListOf<String>()
        val saves = MediaSaves(scope, DownloadNotification.notices(app)) { said += it }
        val item = MediaItem("f", "big.zip", "application/zip", video = false, thumbnail = false)
        val total = PROGRESS_MIN * 2
        val reported = CompletableDeferred<Unit>()
        shadowOf(app).grantPermissions(android.Manifest.permission.POST_NOTIFICATIONS)
        assertTrue(
            saves.start(item) {
                saves.progress(item)(total / 4, total)
                reported.complete(Unit)
                CompletableDeferred<Boolean>().await()
            },
        )
        idleUntil { reported.isCompleted }
        val manager = app.getSystemService(NotificationManager::class.java)
        val shown = shadowOf(manager).getNotification(DownloadNotification.tag("f"), DownloadNotification.ID)
        assertEquals("Downloading big.zip", shown.extras.getString(android.app.Notification.EXTRA_TITLE))
        assertEquals("25%", shown.extras.getString(android.app.Notification.EXTRA_TEXT))
        assertEquals("Cancel", shown.actions.single().title)

        saves.cancel("f")
        idleUntil { saves.saving.value.isEmpty() }
        assertEquals(0, shadowOf(manager).size())
        assertEquals(emptyList<String>(), said)
    }

    @Test
    fun aSmallDownloadHasNoNoticeAndAnOpenSaysNothingWhenItWorks() {
        val said = mutableListOf<String>()
        val saves = MediaSaves(scope, DownloadNotification.notices(app)) { said += it }
        val item = MediaItem("s", "a.txt", "text/plain", video = false, thumbnail = false)
        saves.start(item, null, "Couldn't open a.txt") {
            saves.progress(item)(10, 100)
            true
        }
        idleUntil { saves.saving.value.isEmpty() }
        assertEquals(0, shadowOf(app.getSystemService(NotificationManager::class.java)).size())
        assertEquals(emptyList<String>(), said)
        saves.start(item, null, "Couldn't open a.txt") { false }
        idleUntil { saves.saving.value.isEmpty() }
        assertEquals(listOf("Couldn't open a.txt"), said)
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
