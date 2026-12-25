// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.app.Application
import android.net.Uri
import app.semaphorechat.android.kit.chat.ReceivedContent
import app.semaphorechat.android.screens.ComposerCaps
import app.semaphorechat.android.screens.ComposerMode
import java.io.ByteArrayInputStream
import java.io.File
import java.nio.file.Files
import java.util.concurrent.CountDownLatch
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.annotation.Config
import uniffi.semaphore.Conversation
import uniffi.semaphore.CoreEvent
import uniffi.semaphore.CoreListener
import uniffi.semaphore.MessageDraft
import uniffi.semaphore.SemaphoreCore
import uniffi.semaphore.SemaphoreCoreInterface
import uniffi.semaphore.WallClock

/**
 * What is pasted or sent by the keyboard into a composer: pictures join the tray as picked files
 * do, the rest is refused in words, and an edit takes none.
 */
@RunWith(NativeSharingTestRunner::class)
@Config(sdk = [34], application = Application::class)
class ComposerPasteJvmTest {
    private object Clock : WallClock {
        override fun nowMs(): ULong = System.currentTimeMillis().toULong()
    }

    private object Quiet : CoreListener {
        override fun onEvent(event: CoreEvent) = Unit
    }

    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
    private val dir: File = Files.createTempDirectory("pasted").toFile()

    /** What the paste holds, as the app's intake would read it, and how often it was asked for. */
    private var sources: List<() -> ShareSource> = emptyList()
    private var asked = 0

    private val core: SemaphoreCoreInterface = object : SemaphoreCoreInterface by SemaphoreCore(Clock, Quiet) {
        override fun editDraft(messageId: String): MessageDraft = MessageDraft("sent words", emptyList(), null, emptyList())
    }

    private val composer = ComposerStore(
        Conversation.Channel("c1"), null, null, core, scope,
        intake = ContentIntake(dir) { _, _ ->
            asked++
            sources
        },
    )

    @After
    fun tearDown() {
        composer.close()
        scope.cancel()
        dir.deleteRecursively()
    }

    private fun source(name: String, type: String, size: Long? = 3, open: () -> ByteArray = { ByteArray(3) }) =
        { ShareSource(name, size, type) { ByteArrayInputStream(open()) } }

    private fun paste(vararg pasted: () -> ShareSource) {
        sources = pasted.toList()
        checkNotNull(composer.state.value.onContent)(ReceivedContent(emptyList(), Any()))
        val deadline = System.nanoTime() + 15_000_000_000
        while (composer.state.value.preparing != null) {
            check(System.nanoTime() < deadline) { "still copying" }
            Thread.sleep(10)
        }
    }

    private fun files() = composer.state.value.files.map { it.name }

    @Test
    fun severalPicturesJoinTheTrayAsCopiesOfTheirOwn() {
        paste(source("a.png", "image/png"), source("b.gif", "image/gif"))
        assertEquals(listOf("a.png", "b.gif"), files())
        assertNull(composer.state.value.fileProblem)
        composer.state.value.files.forEach { assertEquals(dir, File(checkNotNull(it.picture)).parentFile) }
    }

    @Test
    fun whatIsNotAPictureIsRefusedAndThePicturesStillCome() {
        paste(source("clip.mp4", "video/mp4"), source("a.png", "image/png"))
        assertEquals(listOf("a.png"), files())
        assertEquals(ONLY_PICTURES, composer.state.value.fileProblem)
    }

    @Test
    fun aPasteOfNoPicturesSaysSoAndCopiesNothing() {
        paste(source("notes.pdf", "application/pdf"))
        assertTrue(files().isEmpty())
        assertEquals(ONLY_PICTURES, composer.state.value.fileProblem)
        assertTrue(dir.list().orEmpty().isEmpty())
    }

    @Test
    fun anAddressTheIntakeRefusesIsSaidSo() {
        paste({ REFUSED_SOURCE })
        assertEquals(refusedText(1), composer.state.value.fileProblem)
    }

    @Test
    fun thePickedFilesLimitsHold() {
        // On screen: a line the reader has seen is replaced by the next paste's.
        composer.setShown(true)
        paste(source("huge.png", "image/png", size = SHARE_TOTAL_BYTES + 1))
        assertTrue(files().isEmpty())
        assertNotNull(composer.state.value.fileProblem)
        paste(*Array(ComposerCaps.MAX_FILES + 1) { source("$it.png", "image/png") })
        assertTrue(files().isEmpty())
        assertEquals("Maximum ${ComposerCaps.MAX_FILES} files per message", composer.state.value.fileProblem)
    }

    @Test
    fun aLapsedGrantIsSaidToBeUnreadableNotTheWrongKind() {
        // On screen: a line the reader has seen is replaced by the next paste's.
        composer.setShown(true)
        // What the content resolver gives then: no name, size or type, and an open that is refused.
        paste(source("shared-file", "application/octet-stream", size = null) { throw SecurityException("Permission Denial") })
        assertTrue(files().isEmpty())
        assertEquals("Couldn't read \"shared-file\"", composer.state.value.fileProblem)
        paste(source("notes", "application/octet-stream", size = null))
        assertEquals(ONLY_PICTURES, composer.state.value.fileProblem)
    }

    @Test
    fun tooManyAreRefusedBeforeAnyIsAskedAbout() {
        checkNotNull(composer.state.value.onContent)(ReceivedContent(List(ComposerCaps.MAX_FILES + 1) { Uri.parse("content://gallery/$it") }, Any()))
        assertEquals("Maximum ${ComposerCaps.MAX_FILES} files per message", composer.state.value.fileProblem)
        assertEquals(0, asked)
        assertNull(composer.state.value.preparing)
    }

    @Test
    fun thePastesPermissionIsHeldUntilTheCopyIsOver() {
        val release = CountDownLatch(1)
        sources = listOf(source("a.png", "image/png") {
            release.await()
            ByteArray(3)
        })
        checkNotNull(composer.state.value.onContent)(ReceivedContent(emptyList(), Any()))
        assertTrue(composer.holdingPaste)
        release.countDown()
        val deadline = System.nanoTime() + 15_000_000_000
        while (composer.holdingPaste) {
            check(System.nanoTime() < deadline) { "still held" }
            Thread.sleep(10)
        }
        assertEquals(listOf("a.png"), files())
    }

    @Test
    fun aPictureThatCannotBeReadIsSaidSo() {
        paste(source("gone.png", "image/png") { throw java.io.IOException("revoked") })
        assertTrue(files().isEmpty())
        assertEquals("Couldn't read \"gone.png\"", composer.state.value.fileProblem)
    }

    @Test
    fun anEditTakesNoPicturesAndSaysSoUntilItEnds() {
        paste(source("kept.png", "image/png"))
        assertTrue(composer.startEdit("m1", hasAttachments = false))
        paste(source("a.png", "image/png"))
        assertEquals(NO_PICTURES_IN_EDIT, composer.state.value.fileProblem)
        assertTrue(composer.state.value.mode is ComposerMode.Editing)
        assertTrue(files().isEmpty())
        composer.cancelMode()
        assertEquals(listOf("kept.png"), files())
        assertNull(composer.state.value.fileProblem)
    }

    @Test
    fun withNothingToReadThemTheFieldTakesNoPictures() {
        val plain = ComposerStore(Conversation.Channel("c2"), null, null, core, scope)
        assertNull(plain.state.value.onContent)
        plain.close()
    }
}
