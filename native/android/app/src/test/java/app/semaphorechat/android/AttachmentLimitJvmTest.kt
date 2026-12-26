// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.screens.ComposerCaps
import java.io.ByteArrayInputStream
import java.util.concurrent.CopyOnWriteArrayList
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Test
import uniffi.semaphore.Conversation
import uniffi.semaphore.CoreEvent
import uniffi.semaphore.AttachmentTypeCaps
import uniffi.semaphore.CoreListener
import uniffi.semaphore.FileBody
import uniffi.semaphore.MessageDraft
import uniffi.semaphore.RegistrationMode
import uniffi.semaphore.SemaphoreCore
import uniffi.semaphore.SemaphoreCoreInterface
import uniffi.semaphore.ServerInfo
import uniffi.semaphore.WallClock

/**
 * The upload limit as picked, not as the screen opened: a cold start from a notification opens a
 * conversation before the server probe answers, so the picker used to remember the 10 MB fallback
 * while the composer checked the server's real limit. The cap is read on every pick, so a limit
 * that arrives late is the one both use.
 */
class AttachmentLimitJvmTest {
    private object Clock : WallClock {
        override fun nowMs(): ULong = System.currentTimeMillis().toULong()
    }

    /** Nothing reaches this core's own listener: the test pushes nothing. */
    private object Quiet : CoreListener {
        override fun onEvent(event: CoreEvent) = Unit
    }

    private fun until(what: String, timeoutMs: Long = 15_000, condition: () -> Boolean) {
        val deadline = System.nanoTime() + timeoutMs * 1_000_000
        while (!condition()) {
            check(System.nanoTime() < deadline) { "timed out waiting for $what" }
            Thread.sleep(10)
        }
    }

    @Test
    fun aLimitThatArrivesAfterTheScreenOpensIsUsedWhenPicking() {
        val mb = 1024L * 1024
        val video = ByteArray((20 * mb).toInt()) { (it % 251).toByte() }
        val sent = CopyOnWriteArrayList<MessageDraft>()
        // What the probe has answered so far: nothing when the screen opens, then the server's
        // 25 MB once it lands.
        var probed: ServerInfo? = null
        val core = object : SemaphoreCoreInterface by SemaphoreCore(Clock, Quiet) {
            override fun serverInfo(): ServerInfo? = probed
            override fun atLiveEdge(conversation: Conversation): Boolean = true
            override suspend fun sendMessageWithRow(conversation: Conversation, draft: MessageDraft): String {
                sent += draft
                return "m1"
            }
        }
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
        try {
            val composer = ComposerStore(Conversation.Channel("c1"), null, null, core, scope)

            // The screen opened while the probe was still out: the 10 MB fallback, which would
            // refuse the 20 MB video.
            assertEquals(ComposerCaps.MAX_FILE_BYTES, uploadLimitNow(core))
            assertThrows(UnreadableFile::class.java) {
                readCapped(ByteArrayInputStream(video), uploadLimitNow(core), "video.mov", video.size.toLong())
            }

            // The probe lands with 25 MB. A pick now reads the limit at pick time and sends the
            // file the screen's remembered cap would have refused.
            probed = ServerInfo(
                url = "https://chat.example",
                name = "Example",
                maxFileBytes = 25u * 1024u * 1024u,
                attachmentTypeCaps = null,
                maxMessageLength = 4000u,
                passwordReset = false,
                registration = RegistrationMode.INVITE_ONLY,
                browserSignIn = false,
                appBrowserSignIn = false,
                gifSearch = false,
                needsSetup = false,
            )
            val serverLimit = uploadLimitNow(core)
            assertEquals(25 * mb, serverLimit)
            val bytes = readCapped(ByteArrayInputStream(video), uploadLimitNow(core), "video.mov", video.size.toLong())
            composer.attach(
                listOf(PickedFile("video.mov", bytes.size.toLong(), "video/mp4") { bytes }),
                serverLimit,
            )
            assertNull(composer.state.value.fileProblem)
            assertEquals(listOf("video.mov"), composer.state.value.files.map { it.name })

            composer.send()
            composer.fieldShows(composer.draft)
            until("the 20 MB video sent") { sent.isNotEmpty() }
            val draft = sent.single()
            assertEquals(listOf("video.mov"), draft.files.map { it.name })
            assertEquals(20 * mb, (draft.files.single().body as FileBody.Bytes).v1.size.toLong())
        } finally {
            scope.cancel()
        }
    }

    /** The server's per-type cap is checked against the file's own type: 40 MB of video passes, of picture doesn't. */
    @Test
    fun aPickIsCheckedAgainstItsTypesCap() {
        val mb = 1024L * 1024
        val info = ServerInfo(
            url = "https://chat.example",
            name = "Example",
            maxFileBytes = 500u * 1024u * 1024u,
            attachmentTypeCaps = AttachmentTypeCaps(
                imageBytes = 25u * 1024u * 1024u,
                videoBytes = 500u * 1024u * 1024u,
                audioBytes = 50u * 1024u * 1024u,
                documentBytes = 100u * 1024u * 1024u,
            ),
            maxMessageLength = 4000u,
            passwordReset = false,
            registration = RegistrationMode.INVITE_ONLY,
            browserSignIn = false,
            appBrowserSignIn = false,
            gifSearch = false,
            needsSetup = false,
        )
        val core = object : SemaphoreCoreInterface by SemaphoreCore(Clock, Quiet) {
            override fun serverInfo(): ServerInfo = info
        }
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
        try {
            val composer = ComposerStore(Conversation.Channel("c1"), null, null, core, scope)
            composer.attach(listOf(PickedFile("clip.mp4", 40 * mb, "video/mp4") { ByteArray(0) }))
            assertNull(composer.state.value.fileProblem)
            composer.attach(listOf(PickedFile("photo.png", 40 * mb, "IMAGE/PNG") { ByteArray(0) }))
            assertEquals("File \"photo.png\" exceeds the 25 MB size limit", composer.state.value.fileProblem)
        } finally {
            scope.cancel()
        }
    }

    /** A current server sends its one limit for every type: a picture goes up to it too. */
    @Test
    fun oneLimitHoldsForEveryType() {
        val gb = 1024uL * 1024u * 1024u
        val info = serverInfo(gb.toLong(), AttachmentTypeCaps(imageBytes = gb, videoBytes = gb, audioBytes = gb, documentBytes = gb))
        val core = coreWith { info }
        for (mime in listOf("image/png", "video/mp4", "audio/ogg", "application/zip")) {
            assertEquals(gb.toLong(), typeLimitNow(core, mime, gb.toLong()))
        }
    }

    /** After a cold start the conversation is open before the server has said its limit: it decides when the file is sent. */
    @Test
    fun aFileIsNotRefusedWhileTheServersLimitIsUnknown() {
        val mb = 1024L * 1024
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
        try {
            val composer = ComposerStore(Conversation.Channel("c1"), null, null, coreWith { null }, scope)
            var discarded = false
            composer.attach(listOf(PickedFile("VID_1.mp4", 400 * mb, "video/mp4", discard = { discarded = true }) { ByteArray(0) }))
            assertNull(composer.state.value.fileProblem)
            assertEquals(false, discarded)

            val dir = java.nio.file.Files.createTempDirectory("picked").toFile()
            composer.prepare(listOf({ ShareSource("big.zip", 40 * mb, "application/zip") { ByteArrayInputStream(ByteArray(9)) } }), dir)
            until("the pick to be copied") { composer.state.value.files.size == 2 || composer.state.value.fileProblem != null }
            assertNull(composer.state.value.fileProblem)
        } finally {
            scope.cancel()
        }
    }

    private fun serverInfo(max: Long, caps: AttachmentTypeCaps? = null) = ServerInfo(
        url = "https://chat.example",
        name = "Example",
        maxFileBytes = max.toULong(),
        attachmentTypeCaps = caps,
        maxMessageLength = 4000u,
        passwordReset = false,
        registration = RegistrationMode.INVITE_ONLY,
        browserSignIn = false,
        appBrowserSignIn = false,
        gifSearch = false,
        needsSetup = false,
    )

    private fun coreWith(info: () -> ServerInfo?): SemaphoreCoreInterface =
        object : SemaphoreCoreInterface by SemaphoreCore(Clock, Quiet) {
            override fun serverInfo(): ServerInfo? = info()
        }

    /** A share arriving before the server has answered is copied up to what any server could take. */
    @Test
    fun aShareIsCopiedUnderTheLargestLimitUntilTheServerSays() {
        assertEquals(SHARE_TOTAL_BYTES, shareReceiveLimit(null))
        assertEquals(SHARE_TOTAL_BYTES, shareReceiveLimit(coreWith { null }))
        assertEquals(50L shl 20, shareReceiveLimit(coreWith { serverInfo(50L shl 20) }))
    }

    /** A recording stops at the video cap, not the instance's limit. */
    @Test
    fun aRecordingIsCappedAtTheVideoLimit() {
        val mb = 1024uL * 1024u
        val caps = AttachmentTypeCaps(imageBytes = 25u * mb, videoBytes = 200u * mb, audioBytes = 50u * mb, documentBytes = 100u * mb)
        assertEquals(200L shl 20, captureLimit(coreWith { serverInfo(500L shl 20, caps) }))
        assertEquals(100L shl 20, captureLimit(coreWith { serverInfo(100L shl 20, caps) }))
    }

    private fun sharedOf(bytes: Long): List<SharedFile> {
        val file = java.io.File.createTempFile("shared", null).apply { deleteOnExit() }
        java.io.RandomAccessFile(file, "rw").use { it.setLength(bytes) }
        return listOf(SharedFile("a.bin", "application/octet-stream", file))
    }

    /** On a cold start the server's limit isn't known: a large share waits for it, not refused at 10 MB. */
    @Test
    fun aLargeShareWaitsForTheServersLimit() = kotlinx.coroutines.runBlocking {
        val large = sharedOf(50L shl 20)
        var asked = 0
        assertEquals(100L shl 20, shareLimit(large, { if (++asked > 3) 100L shl 20 else null }, waitMs = 10_000, pollMs = 1))
        assertNull(shareLimit(large, { null }, waitMs = 20, pollMs = 1))
        // What the fallback takes needs no wait, nor does a share with no files.
        assertEquals(ComposerCaps.MAX_FILE_BYTES, shareLimit(sharedOf(5), { null }, waitMs = 0, pollMs = 1))
        assertEquals(ComposerCaps.MAX_FILE_BYTES, shareLimit(emptyList(), { null }, waitMs = 0, pollMs = 1))
    }
}
