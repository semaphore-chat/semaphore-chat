// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.content.ContentValues
import android.content.Intent
import android.net.Uri
import android.os.Debug
import android.provider.MediaStore
import android.util.Log
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createEmptyComposeRule
import androidx.compose.ui.test.onLast
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextInput
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import app.semaphorechat.android.kit.chat.ComposerText
import app.semaphorechat.android.screens.Route
import app.semaphorechat.android.screens.ShareText
import java.io.File
import java.net.InetSocketAddress
import java.net.Socket
import java.net.URI
import java.security.MessageDigest
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicLong
import kotlinx.coroutines.runBlocking
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/**
 * A 300 MB video from another app's provider, shared in and then attached, and sent both times
 * (#1222): every byte reaches the server, and neither the Java nor the native heap grows by more
 * than a small part of the file.
 */
@OptIn(ExperimentalTestApi::class)
@RunWith(AndroidJUnit4::class)
class DeviceLargeUploadTest {
    @get:Rule
    val compose = createEmptyComposeRule()

    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val context = instrumentation.targetContext
    private val arguments = InstrumentationRegistry.getArguments()

    private fun argument(name: String): String {
        val value = arguments.getString(name)
        assumeTrue("native/scripts/android-device-test.sh passes -e $name", value != null)
        return value!!
    }

    private fun control(server: String, name: String, json: String): String {
        val url = URI(server)
        val body = json.toByteArray()
        return Socket().use { socket ->
            socket.connect(InetSocketAddress(url.host, url.port), 10_000)
            socket.soTimeout = 30_000
            val head = "POST /__control/$name HTTP/1.1\r\nHost: ${url.host}\r\nContent-Type: application/json\r\n" +
                "Content-Length: ${body.size}\r\nConnection: close\r\n\r\n"
            socket.getOutputStream().apply {
                write(head.toByteArray())
                write(body)
                flush()
            }
            val answer = socket.getInputStream().readBytes().toString(Charsets.UTF_8)
            check(answer.startsWith("HTTP/1.1 200")) { "$name: ${answer.lineSequence().first()}" }
            answer.substringAfter("\r\n\r\n")
        }
    }

    /** A sparse-looking MP4 in Downloads (MediaStore's provider, another package's), and its hash. */
    private fun video(name: String): Pair<Uri, String> {
        val values = ContentValues().apply {
            put(MediaStore.Downloads.DISPLAY_NAME, name)
            put(MediaStore.Downloads.MIME_TYPE, "video/mp4")
        }
        val resolver = context.contentResolver
        val uri = checkNotNull(resolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, values)) { "MediaStore refused the file" }
        val hash = MessageDigest.getInstance("SHA-256")
        val block = ByteArray(1024 * 1024)
        val header = byteArrayOf(0, 0, 0, 24) + "ftypisom".toByteArray()
        resolver.openOutputStream(uri)!!.use { out ->
            repeat(SIZE_MB) { index ->
                block.fill(0)
                if (index == 0) header.copyInto(block)
                // A marker per block: a lost, repeated or reordered one changes the hash.
                block[512] = index.toByte()
                block[513] = (index shr 8).toByte()
                out.write(block)
                hash.update(block)
            }
        }
        return uri to hash.digest().joinToString("") { "%02x".format(it) }
    }

    /** The most the heaps grew while [work] ran, sampled. */
    private fun measured(what: String, work: () -> Unit) {
        val runtime = Runtime.getRuntime()
        fun java() = runtime.totalMemory() - runtime.freeMemory()
        System.gc()
        val javaBefore = java()
        val nativeBefore = Debug.getNativeHeapAllocatedSize()
        val javaPeak = AtomicLong(javaBefore)
        val nativePeak = AtomicLong(nativeBefore)
        val running = AtomicBoolean(true)
        val sampler = Thread {
            while (running.get()) {
                javaPeak.accumulateAndGet(java(), ::maxOf)
                nativePeak.accumulateAndGet(Debug.getNativeHeapAllocatedSize(), ::maxOf)
                Thread.sleep(50)
            }
        }.apply { start() }
        try {
            work()
        } finally {
            running.set(false)
            sampler.join()
        }
        val javaGrew = (javaPeak.get() - javaBefore) / MB
        val nativeGrew = (nativePeak.get() - nativeBefore) / MB
        Log.i(TAG, "$what: java heap grew ${javaGrew} MB of ${runtime.maxMemory() / MB} MB, native $nativeGrew MB")
        assertTrue("$what: java heap grew $javaGrew MB", javaGrew < HEAP_BOUND_MB)
        assertTrue("$what: native heap grew $nativeGrew MB", nativeGrew < HEAP_BOUND_MB)
    }

    private fun arrived(server: String, count: Int): JSONObject {
        DeviceUi.waitUntil(compose, UPLOAD_MS) {
            JSONObject(control(server, "upload_digests", "{}")).getJSONArray("uploads").length() >= count
        }
        return JSONObject(control(server, "upload_digests", "{}")).getJSONArray("uploads").getJSONObject(count - 1)
    }

    @Test
    fun aVideoOf300MbIsSharedOrAttachedAndSentWithASmallHeap() {
        val server = argument("server")
        val community = argument("community")
        val channel = argument("channel")
        context.getSharedPreferences(NotificationPermission.PREFS, android.content.Context.MODE_PRIVATE)
            .edit().putBoolean(NotificationPermission.ASKED, true).commit()
        runBlocking { SemaphoreHost.shutdownForTest() }
        listOf("core", "secrets", "last-community").forEach { File(context.noBackupFilesDir, it).deleteRecursively() }
        control(server, "public_settings", """{"maxFileSizeBytes":${500 * MB}}""")
        control(server, "count_uploads", "{}")
        val name = "large-${System.currentTimeMillis()}.mp4"
        var made: Uri? = null
        try {
            val scenario = ActivityScenario.launch(MainActivity::class.java)
            DeviceSignIn.signIn(compose, server)
            val (uri, sha256) = video(name)
            made = uri
            val before = JSONObject(control(server, "upload_digests", "{}")).getJSONArray("uploads").length()

            // Shared from another app: copied in, the channel picked, then sent.
            measured("share") {
                context.startActivity(
                    Intent(Intent.ACTION_SEND)
                        .setClass(context, ShareActivity::class.java)
                        .setType("video/mp4")
                        .putExtra(Intent.EXTRA_STREAM, uri)
                        .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_GRANT_READ_URI_PERMISSION),
                )
                DeviceUi.waitUntilAtLeastOneExists(compose, hasText(ShareText.TITLE), DeviceSignIn.timeoutMs)
                DeviceUi.waitUntil(compose, UPLOAD_MS) { ShareStore.get(context).pending.value?.copying == false }
                compose.onAllNodes(hasSetTextAction()).onLast().performTextInput("general")
                val inResults = hasText("general") and hasAnyAncestor(hasTestTag(ShareText.RESULTS_TAG))
                DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) {
                    compose.onAllNodes(inResults, useUnmergedTree = true).fetchSemanticsNodes().isNotEmpty()
                }
                compose.onAllNodes(inResults, useUnmergedTree = true)[0].whenStill(compose).performClick()
                DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) {
                    SemaphoreHost.current()?.model?.navigator?.top == Route.Channel(community, channel)
                }
                val send = hasContentDescription(ComposerText.SEND) and hasClickAction() and androidx.compose.ui.test.isEnabled()
                DeviceUi.waitUntilAtLeastOneExists(compose, send, DeviceSignIn.timeoutMs)
                compose.onNode(send).whenStill(compose).performClick()
                val got = arrived(server, before + 1)
                assertEquals(name, got.getString("filename"))
                assertEquals(SIZE_MB * MB, got.getLong("size"))
                assertEquals(sha256, got.getString("sha256"))
            }
            DeviceUi.waitUntil(compose, UPLOAD_MS) { outgoingDir(context).listFiles().orEmpty().isEmpty() }

            // Attached with the picker's own path.
            val composer = SemaphoreHost.current()!!.model.composer(community, channel)
            measured("attach") {
                val resolve = contentSource(context.contentResolver)
                composer.prepare(listOf { resolve(uri, null) }, outgoingDir(context))
                DeviceUi.waitUntil(compose, UPLOAD_MS) { composer.state.value.preparing == null }
                assertEquals(null, composer.state.value.fileProblem)
                assertEquals(listOf(name), composer.state.value.files.map { it.name })
                compose.runOnUiThread { composer.send() }
                val got = arrived(server, before + 2)
                assertEquals(SIZE_MB * MB, got.getLong("size"))
                assertEquals(sha256, got.getString("sha256"))
            }
            DeviceUi.waitUntil(compose, UPLOAD_MS) { outgoingDir(context).listFiles().orEmpty().isEmpty() }
            scenario.close()
        } finally {
            made?.let { context.contentResolver.delete(it, null, null) }
            control(server, "count_uploads", """{"count":false}""")
            control(server, "public_settings", """{"maxFileSizeBytes":${10 * MB}}""")
            runBlocking { SemaphoreHost.shutdownForTest() }
        }
    }

    private companion object {
        const val TAG = "DeviceLargeUploadTest"
        const val MB = 1024L * 1024
        const val SIZE_MB = 300
        const val HEAP_BOUND_MB = 100L
        const val UPLOAD_MS = 300_000L
    }
}
