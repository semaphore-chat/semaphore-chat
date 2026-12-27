// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import android.Manifest
import android.app.Notification
import android.app.NotificationManager
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.ParcelFileDescriptor
import android.util.Log
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import app.semaphorechat.android.fakecontrol.fakeControl
import app.semaphorechat.android.kit.chat.MediaItem
import java.io.File
import java.io.InputStream
import java.security.MessageDigest
import java.util.concurrent.ConcurrentHashMap
import kotlinx.coroutines.runBlocking
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import uniffi.semaphore.CoreEvent
import uniffi.semaphore.CoreListener
import uniffi.semaphore.FileRange
import uniffi.semaphore.SemaphoreCore
import uniffi.semaphore.WallClock
import uniffi.semaphore_mobile.MobileConfig
import uniffi.semaphore_mobile.SecretStore
import uniffi.semaphore_mobile.start

/**
 * A large file from the fake server through the real core: each piece size timed, then saved in
 * [MediaSaver] through a 429 and a failed request part way, and staged by [FileOpener], with the
 * bytes checked and the Java heap sampled.
 */
@OptIn(ExperimentalTestApi::class)
@RunWith(AndroidJUnit4::class)
class DeviceFileDownloadTest {
    @get:Rule
    val compose = deviceComposeRule()

    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val context: Context = instrumentation.targetContext

    private class MemorySecrets : SecretStore {
        private val values = ConcurrentHashMap<String, String>()
        override fun load(key: String): String? = values[key]
        override fun save(key: String, value: String) {
            values[key] = value
        }
        override fun delete(key: String) {
            values.remove(key)
        }
    }

    @Test
    fun aLargeFileSavesThroughFailuresAndOpensWithSteadyMemory() {
        val server = InstrumentationRegistry.getArguments().getString("server")
        assumeTrue("native/scripts/android-device-test.sh passes -e server", server != null)
        NativeLib.init(context)
        val dir = File(context.noBackupFilesDir, "device-test/download").apply {
            deleteRecursively()
            mkdirs()
        }
        val host = runBlocking {
            start(
                MobileConfig(dir.path, "Semaphore-Android/0.0.0 (Android device test)", "Android device test", "0.0.0"),
                MemorySecrets(),
                object : WallClock {
                    override fun nowMs(): ULong = System.currentTimeMillis().toULong()
                },
                object : CoreListener {
                    override fun onEvent(event: CoreEvent) = Unit
                },
                null,
            )
        }
        val target = File(context.cacheDir, "device-download.bin").apply { delete() }
        try {
            val core = host.core()
            runBlocking { core.signIn(server!!, "me", "pw") }
            val size = SIZE_MB * MB
            val id = JSONObject(fakeControl(server!!, "add_file", """{"size":$size}""", readTimeoutMs = 30_000)).getString("id")
            measurePieces(core, id, size)

            val ranges = FileRanges { file, start, end -> core.fileRange(file, start.toULong(), end.toULong()) }
            val fail = { status: Int ->
                fakeControl(server, "fail_route", """{"operationId":"FileController_getFile","status":$status,"code":"X"}""")
            }
            var failures = 0
            var last = 0L
            val heap = Heap()
            val started = System.nanoTime()
            val saved = runBlocking {
                MediaSaver(context.contentResolver, ranges).saveTo(
                    Uri.fromFile(target),
                    id,
                    size,
                    "large.bin",
                    { done, _ ->
                        assertTrue("never back", done > last)
                        last = done
                        heap.sample()
                        // One failure a third of the way, another at two thirds.
                        if (failures == 0 && done > size / 3) {
                            fail(429)
                            failures++
                        } else if (failures == 1 && done > size * 2 / 3) {
                            fail(503)
                            failures++
                        }
                    },
                )
            }
            report("saved ${SIZE_MB} MB through 429 and 503", started, heap)
            assertTrue(saved)
            assertEquals(2, failures)
            assertEquals(size, target.length())
            assertEquals(expected(size), target.inputStream().use(::digest))

            val opener = FileOpener(context, core)
            val openHeap = Heap()
            val opening = System.nanoTime()
            val uri = runBlocking { opener.stage(id, "large.bin", size) { _, _ -> openHeap.sample() } }!!
            report("staged ${SIZE_MB} MB", opening, openHeap)
            assertEquals(expected(size), context.contentResolver.openInputStream(uri)!!.use(::digest))
            assertTrue("heap grew ${openHeap.grown / MB} MB", openHeap.grown < 48 * MB)
            opener.clear()
        } finally {
            target.delete()
            host.shutdown()
        }
    }

    /**
     * The app is left while a file is on its way (the server holds the answer): the service keeps
     * it, its notification names the file, and when it arrives nothing opens: a notice says it is
     * there, and its file is whole.
     */
    @Test
    fun aDownloadGoesOnAfterTheAppIsLeftAndSaysWhenItIsReady() {
        val server = InstrumentationRegistry.getArguments().getString("server")
        assumeTrue("native/scripts/android-device-test.sh passes -e server", server != null)
        NativeLib.init(context)
        runBlocking { SemaphoreHost.shutdownForTest() }
        ConnectionService.stop(context)
        listOf("core", "secrets", "e2ee-secrets", "last-community").forEach { File(context.noBackupFilesDir, it).deleteRecursively() }
        val manager = context.getSystemService(NotificationManager::class.java)
        manager.cancelAll()
        if (Build.VERSION.SDK_INT >= 33) {
            instrumentation.uiAutomation.grantRuntimePermission(context.packageName, Manifest.permission.POST_NOTIFICATIONS)
        }
        val hold = { on: Boolean -> fakeControl(server!!, "hold_route", """{"operationId":"FileController_getFile","on":$on}""") }
        val scenario = ActivityScenario.launch(MainActivity::class.java)
        try {
            DeviceSignIn.signIn(compose, server!!)
            val session = checkNotNull(SemaphoreHost.current())
            val size = 20 * MB
            val id = JSONObject(fakeControl(server, "add_file", """{"size":$size}""", readTimeoutMs = 30_000)).getString("id")
            val item = MediaItem(id, "away.bin", "application/octet-stream", video = false, thumbnail = false, sizeBytes = size)
            hold(true)
            var staged: Uri? = null
            instrumentation.runOnMainSync {
                session.saves.start(item, null, "Couldn't open away.bin") { why ->
                    session.files.open(
                        id, item.name, item.mimeType, size, session.saves.progress(item),
                        onScreen = { !session.saves.away(id) },
                        later = { intent ->
                            @Suppress("DEPRECATION")
                            staged = intent.getParcelableExtra<Intent>(Intent.EXTRA_INTENT)?.data
                            session.saves.finished(item, intent)
                        },
                        why = why,
                    )
                }
            }
            shell("input keyevent KEYCODE_HOME")
            until("the upload service") { UploadService.running }
            val services = shell("dumpsys activity services ${context.packageName}/${UploadService::class.java.name}")
            assertTrue("in the foreground: $services", services.contains("isForeground=true"))
            val shown = checkNotNull(manager.activeNotifications.firstOrNull { it.id == DownloadNotification.ID }).notification
            assertEquals("Downloading away.bin", shown.extras.getCharSequence(Notification.EXTRA_TITLE).toString())

            hold(false)
            until("the file") { session.saves.saving.value.isEmpty() }
            until("the service gone") { !UploadService.running }
            val ready = checkNotNull(manager.activeNotifications.firstOrNull { it.id == DownloadNotification.OPENED_ID })
            assertEquals("Downloaded, tap to open", ready.notification.extras.getCharSequence(Notification.EXTRA_TEXT).toString())
            assertEquals(expected(size), context.contentResolver.openInputStream(checkNotNull(staged))!!.use(::digest))
        } finally {
            hold(false)
            stopConnectionForGood(context, compose, DeviceSignIn.timeoutMs)
            runCatching { scenario.close() }
            manager.cancelAll()
            runBlocking { SemaphoreHost.shutdownForTest() }
        }
    }

    private fun until(what: String, condition: () -> Boolean) {
        val deadline = System.nanoTime() + DeviceSignIn.timeoutMs * 1_000_000
        while (!condition()) {
            if (System.nanoTime() >= deadline) throw DeviceUi.timedOut(compose, "timed out waiting for $what")
            Thread.sleep(50)
        }
    }

    private fun shell(command: String): String =
        instrumentation.uiAutomation.executeShellCommand(command).let { fd ->
            ParcelFileDescriptor.AutoCloseInputStream(fd).use { it.readBytes().toString(Charsets.UTF_8) }
        }

    /** The whole file read with each piece size, so the choice in [chunkFor] can be checked. */
    private fun measurePieces(core: SemaphoreCore, id: String, size: Long) {
        for (piece in listOf(OPEN_CHUNK, LARGE_CHUNK)) {
            var at = 0L
            val heap = Heap()
            val started = System.nanoTime()
            runBlocking {
                while (at < size) {
                    val range: FileRange = core.fileRange(id, at.toULong(), (at + piece - 1).toULong())
                    at += range.bytes.size
                    heap.sample()
                }
            }
            report("pieces of ${piece / 1024} KB", started, heap)
        }
    }

    private class Heap {
        private fun used() = Runtime.getRuntime().let { it.totalMemory() - it.freeMemory() }
        private val before: Long
        var grown = 0L
            private set

        init {
            System.gc()
            before = used()
        }

        fun sample() {
            grown = maxOf(grown, used() - before)
        }
    }

    private fun report(what: String, started: Long, heap: Heap) {
        val ms = (System.nanoTime() - started) / 1_000_000
        Log.i("SemaphoreTiming", "download: $what in $ms ms, Java heap grew ${heap.grown / MB} MB")
    }

    private fun expected(size: Long): String {
        val hash = MessageDigest.getInstance("SHA-256")
        val block = ByteArray(MB.toInt())
        var at = 0L
        while (at < size) {
            val count = minOf(block.size.toLong(), size - at).toInt()
            for (i in 0 until count) block[i] = ((at + i) % 251).toByte()
            hash.update(block, 0, count)
            at += count
        }
        return hash.digest().joinToString("") { "%02x".format(it) }
    }

    private fun digest(stream: InputStream): String {
        val hash = MessageDigest.getInstance("SHA-256")
        val block = ByteArray(MB.toInt())
        while (true) {
            val read = stream.read(block)
            if (read < 0) break
            hash.update(block, 0, read)
        }
        return hash.digest().joinToString("") { "%02x".format(it) }
    }

    private companion object {
        const val MB = 1024L * 1024
        const val SIZE_MB = 96L
    }
}
