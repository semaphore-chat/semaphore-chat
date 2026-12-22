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
                readCapped(ByteArrayInputStream(video), attachmentReadLimit(core), "video.mov", video.size.toLong())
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
            val bytes = readCapped(ByteArrayInputStream(video), attachmentReadLimit(core), "video.mov", video.size.toLong())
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
}
