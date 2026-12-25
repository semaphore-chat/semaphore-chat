// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import app.semaphorechat.android.screens.ComposerMode
import java.io.ByteArrayInputStream
import java.io.File
import java.io.InputStream
import java.nio.file.Files
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.test.TestScope
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.semaphore.AttachmentTypeCaps
import uniffi.semaphore.Conversation
import uniffi.semaphore.CoreEvent
import uniffi.semaphore.CoreListener
import uniffi.semaphore.FileBody
import uniffi.semaphore.MessageDraft
import uniffi.semaphore.RegistrationMode
import uniffi.semaphore.SemaphoreCore
import uniffi.semaphore.SemaphoreCoreInterface
import uniffi.semaphore.ServerInfo
import uniffi.semaphore.WallClock

/**
 * Picked files copied into the app's cache before they are sent (#1222): streamed to disk whatever
 * the provider says about their size, checked against the server's limits before and after, and
 * deleted when cancelled, removed or the session ends, but not by a send that is refused.
 */
class OutgoingCopyJvmTest {
    private object Clock : WallClock {
        override fun nowMs(): ULong = System.currentTimeMillis().toULong()
    }

    private object Quiet : CoreListener {
        override fun onEvent(event: CoreEvent) = Unit
    }

    private val kb = 1024L
    private val dir: File = File(Files.createTempDirectory("outgoing").toFile(), "outgoing")
    private val sent = CopyOnWriteArrayList<MessageDraft>()

    @Volatile
    private var refuse = false

    @Volatile
    private var holdJump: CompletableDeferred<Unit>? = null

    @Volatile
    private var holdSend: CountDownLatch? = null

    /** A server taking 1 MB at most, and pictures of 100 KB. */
    private val info = ServerInfo(
        url = "https://chat.example",
        name = "Example",
        maxFileBytes = (1024u * 1024u).toULong(),
        attachmentTypeCaps = AttachmentTypeCaps(
            imageBytes = (100u * 1024u).toULong(),
            videoBytes = (1024u * 1024u).toULong(),
            audioBytes = (1024u * 1024u).toULong(),
            documentBytes = (1024u * 1024u).toULong(),
        ),
        maxMessageLength = 4000u,
        passwordReset = false,
        registration = RegistrationMode.INVITE_ONLY,
        browserSignIn = false,
        appBrowserSignIn = false,
        gifSearch = false,
        needsSetup = false,
    )
    private val core = object : SemaphoreCoreInterface by SemaphoreCore(Clock, Quiet) {
        override fun serverInfo(): ServerInfo = info
        override fun atLiveEdge(conversation: Conversation): Boolean = holdJump == null
        override suspend fun jumpToPresent(conversation: Conversation) {
            holdJump?.await()
        }
        override fun editDraft(messageId: String): MessageDraft = MessageDraft("old words", emptyList(), null, emptyList())
        override suspend fun sendMessageWithRow(conversation: Conversation, draft: MessageDraft): String {
            holdSend?.await(60, TimeUnit.SECONDS)
            if (refuse) error("refused")
            sent += draft
            return "m1"
        }
    }
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
    private val release = CountDownLatch(1)

    @After
    fun cleanUp() {
        release.countDown()
        scope.cancel()
        dir.parentFile?.deleteRecursively()
    }

    private var sends: SendWatch = SendWatch.None

    private fun composer(free: Long = Long.MAX_VALUE) = ComposerStore(
        Conversation.Channel("c1"),
        null,
        null,
        core,
        scope,
        copierFor = { limit, into -> ShareCopier(into, limit, totalLimit = limit, freeBytes = { free }, pollMs = 10, logFailure = {}) },
        sends = sends,
    )

    private fun until(what: String, condition: () -> Boolean) {
        val deadline = System.nanoTime() + 15_000_000_000
        while (!condition()) {
            check(System.nanoTime() < deadline) { "timed out waiting for $what" }
            Thread.sleep(5)
        }
    }

    private fun copied(): List<File> = dir.listFiles().orEmpty().toList()

    /** A stream that can be opened once, as a pipe-backed provider's. */
    private fun once(name: String, bytes: Int, said: Long?, mime: String = "text/plain"): () -> ShareSource {
        var opened = false
        return {
            ShareSource(name, said, mime) {
                check(!opened) { "opened twice" }
                opened = true
                ByteArrayInputStream(ByteArray(bytes) { it.toByte() })
            }
        }
    }

    /** Delivers some bytes, then waits for [release]. */
    private fun held(name: String): () -> ShareSource = {
        ShareSource(name, null, "text/plain") {
            object : InputStream() {
                private var first = true
                override fun read(): Int = throw UnsupportedOperationException()
                override fun read(b: ByteArray, off: Int, len: Int): Int {
                    if (first) {
                        first = false
                        return 100
                    }
                    release.await(60, TimeUnit.SECONDS)
                    return -1
                }
            }
        }
    }

    private fun ComposerStore.settled() = until("the copying") { state.value.preparing == null }

    private fun ComposerStore.sendAndDraw() {
        send()
        fieldShows(draft)
    }

    private fun ComposerStore.names() = state.value.files.map { it.name }

    @Test
    fun aPickOfUnknownSizeIsCopiedOnceAndSentFromItsCopy() {
        val composer = composer()
        composer.prepare(listOf(once("a.txt", 300_000, null), once("b.txt", 10, 999)), dir)
        composer.settled()
        assertNull(composer.state.value.fileProblem)
        assertEquals(listOf("a.txt", "b.txt"), composer.names())
        // The sizes are the copies', not what the provider said.
        assertEquals(listOf(300_000L, 10L), composer.state.value.files.map { it.sizeBytes })

        composer.sendAndDraw()
        until("the send") { sent.isNotEmpty() }
        val bodies = sent.single().files.map { it.body as FileBody.Path }
        assertTrue(bodies.all { it.deleteWhenDone })
        assertEquals(listOf(300_000L, 10L), bodies.map { File(it.path).length() })
        assertTrue(bodies.all { File(it.path).parentFile == dir })
        // Core has them now: an accepted send's copies are not the composer's to delete.
        assertEquals(2, copied().size)
    }

    /** A send waiting on the newest messages is unfinished to the watch, so Home can't lose it. */
    @Test
    fun aSendStillJumpingToTheNewestIsUnfinishedAndItsFailureSaidAway() {
        val host = FakeUploadHost()
        val timers = TestScope()
        val watch = UploadWatch(host, timers, online = true, away = false, size = { "$it B" })
        sends = watch
        val jump = CompletableDeferred<Unit>().also { holdJump = it }
        val composer = composer()
        composer.prepare(listOf(once("a.txt", 50, 50)), dir)
        composer.settled()

        composer.sendAndDraw()
        watch.left()
        assertTrue("core stays connected", host.sending)
        assertEquals("the service starts", 1, host.starts)
        assertEquals("Sending files", watch.progress.value!!.title)

        jump.completeExceptionally(IllegalStateException("no network"))
        until("the watch told") { !host.sending }
        assertEquals("Couldn't send a.txt", host.alert!!.title)
        assertEquals(listOf("a.txt"), composer.names())
    }

    /** A GIF is a send too: core stays connected for it, and its failure is said while away. */
    @Test
    fun aGifStillJumpingToTheNewestIsUnfinishedAndItsFailureSaidAway() {
        val host = FakeUploadHost()
        val watch = UploadWatch(host, TestScope(), online = true, away = false, size = { "$it B" })
        sends = watch
        val jump = CompletableDeferred<Unit>().also { holdJump = it }
        val composer = composer()

        composer.sendGif("https://example.invalid/a.gif")
        watch.left()
        assertTrue("core stays connected", host.sending)

        jump.completeExceptionally(IllegalStateException("no network"))
        until("the watch told") { !host.sending }
        assertEquals("Couldn't send your message", host.alert!!.title)
    }

    /** A DM's thread is opened from its conversation, as a channel's is from its channel. */
    @Test
    fun aFailedSendInADmsThreadLeadsBackToThatThread() {
        val host = FakeUploadHost()
        val watch = UploadWatch(host, TestScope(), online = true, away = false, size = { "$it B" })
        val jump = CompletableDeferred<Unit>().also { holdJump = it }
        val composer = ComposerStore(Conversation.Thread("parent"), null, null, core, scope, sends = watch, dmId = "d1")
        composer.userTypes(TextFieldValue("words"))

        composer.sendAndDraw()
        watch.left()
        jump.completeExceptionally(IllegalStateException("no network"))
        until("the watch told") { host.alert != null }
        val tap = host.alert!!.tap!!
        assertEquals(Conversation.DirectMessage("d1"), tap.link.conversation)
        assertEquals("parent", tap.parentMessageId)
    }

    @Test
    fun aRefusedSendKeepsTheCopiesForTheNextOne() {
        val composer = composer()
        composer.prepare(listOf(once("a.txt", 50, 50)), dir)
        composer.settled()
        refuse = true
        composer.userTypes(androidx.compose.ui.text.input.TextFieldValue("words"))
        composer.sendAndDraw()
        until("the draft back") { composer.names() == listOf("a.txt") && composer.draft.text == "words" }
        assertEquals(50L, copied().single().length())
        refuse = false
        composer.sendAndDraw()
        until("the second send") { sent.isNotEmpty() }
        assertEquals(copied().single().absolutePath, (sent.single().files.single().body as FileBody.Path).path)
    }

    @Test
    fun cancellingDeletesThePartialAndFinishedCopiesAndSendWaits() {
        val composer = composer()
        composer.userTypes(androidx.compose.ui.text.input.TextFieldValue("words"))
        composer.prepare(listOf(once("done.txt", 10, 10), held("slow.txt")), dir)
        until("the second file") { composer.state.value.preparing?.name == "slow.txt" && copied().size == 2 }
        composer.sendAndDraw()
        assertEquals("Send waits for the copy", "words", composer.draft.text)

        composer.cancelPreparing()
        assertNull(composer.state.value.preparing)
        until("no copy left") { copied().isEmpty() }
        assertTrue(composer.names().isEmpty())
        assertNull(composer.state.value.fileProblem)
        assertEquals("words", composer.draft.text)
        assertTrue(sent.isEmpty())
    }

    @Test
    fun theLimitsHoldBeforeAndAfterCopying() {
        val composer = composer()
        composer.setShown(true)
        // Said too large: refused before it is even opened.
        composer.prepare(listOf({ ShareSource("big.bin", 2_000 * kb, "application/octet-stream") { error("opened") } }), dir)
        composer.settled()
        assertEquals("File \"big.bin\" exceeds the 1 MB size limit", composer.state.value.fileProblem)
        // Said small, and is past its type's cap: found while copying.
        composer.prepare(listOf(once("liar.png", 200 * 1024, 10, "image/png")), dir)
        composer.settled()
        assertEquals("File \"liar.png\" exceeds the 100 KB size limit", composer.state.value.fileProblem)
        assertTrue(composer.names().isEmpty())
        assertTrue(copied().isEmpty())
    }

    @Test
    fun aPickThatCantBeReadIsNamedAndTheOthersAttach() {
        val composer = composer()
        val gone: () -> ShareSource = { ShareSource("gone.txt", 3, "text/plain") { throw SecurityException("no grant") } }
        composer.prepare(listOf(gone, once("ok.txt", 3, 3)), dir)
        composer.settled()
        assertEquals("Couldn't read \"gone.txt\"", composer.state.value.fileProblem)
        assertEquals(listOf("ok.txt"), composer.names())
        assertEquals(1, copied().size)
    }

    @Test
    fun aFullPhoneIsSaid() {
        val composer = composer(free = SHARE_FREE_MARGIN_BYTES)
        composer.prepare(listOf(once("a.txt", 10, 10)), dir)
        composer.settled()
        assertEquals("Not enough free space on this phone for \"a.txt\"", composer.state.value.fileProblem)
        assertTrue(copied().isEmpty())
    }

    @Test
    fun removingAndTheSessionsEndDeleteTheCopies() {
        val composer = composer()
        composer.prepare(listOf(once("a.txt", 10, 10), once("b.txt", 10, 10)), dir)
        composer.settled()
        composer.removeFile(0)
        assertEquals(1, copied().size)
        composer.prepare(listOf(held("slow.txt")), dir)
        until("the copy under way") { copied().size == 2 }
        composer.close()
        until("no copy left") { copied().isEmpty() }
    }

    @Test
    fun aCopyTheCacheLostStopsTheSend() {
        val composer = composer()
        composer.prepare(listOf(once("a.txt", 10, 10)), dir)
        composer.settled()
        assertTrue(copied().single().delete())
        composer.sendAndDraw()
        until("the tray back") { composer.state.value.fileProblem == "Couldn't read \"a.txt\"" }
        assertTrue(sent.isEmpty())
    }

    @Test
    fun theSweepTakesAnEarlierProcesssCopiesAndTheSessionsEndTakesThisOnes() {
        val share = File(dir.parentFile, "share")
        val store = ShareStore(scope, share, resolve = { _, _ -> error("unused") }, outgoing = dir)
        share.mkdirs()
        val shared = SharedFile("a.txt", "text/plain", File(share, "uuid").apply { writeText("abc") })
        val picked = shared.picked(dir)
        // Out of the share's and the camera's sweeps' way.
        assertFalse(shared.file.exists())
        assertEquals(dir, picked.file?.parentFile)
        store.cancel()
        assertTrue(picked.file!!.exists())
        store.dropAll()
        assertTrue(copied().isEmpty())
    }

    private fun gone(name: String): () -> ShareSource = { ShareSource(name, 3, "text/plain") { throw SecurityException("no grant") } }

    /** A provider that answers about its file only once [answer] opens. */
    private fun late(answer: CountDownLatch, pick: () -> ShareSource): () -> ShareSource = {
        answer.await(20, TimeUnit.SECONDS)
        pick()
    }

    @Test
    fun aLaterPickDoesNotEraseAFailure() {
        val composer = composer()
        composer.setShown(true)
        val answer = CountDownLatch(1)
        // The second pick is made while the first is still copying, which then fails.
        composer.prepare(listOf(late(answer, gone("a.txt"))), dir)
        composer.prepare(listOf(once("b.txt", 3, 3)), dir)
        answer.countDown()
        until("both") { composer.state.value.preparing == null && composer.names() == listOf("b.txt") }
        assertEquals("Couldn't read \"a.txt\"", composer.state.value.fileProblem)
        // Seen: the next pick, or a removal, clears it.
        composer.prepare(listOf(once("c.txt", 3, 3)), dir)
        composer.settled()
        assertNull(composer.state.value.fileProblem)
    }

    @Test
    fun aFailureNotYetSeenOutlivesTheNextPick() {
        val composer = composer()
        // Off the screen (the picker is up) when it fails.
        composer.prepare(listOf(gone("a.txt")), dir)
        composer.settled()
        composer.prepare(listOf(once("b.txt", 3, 3)), dir)
        composer.settled()
        assertEquals("Couldn't read \"a.txt\"", composer.state.value.fileProblem)
        // A second failure is said too.
        composer.prepare(listOf(gone("c.txt")), dir)
        composer.settled()
        assertEquals("Couldn't read \"a.txt\"\nCouldn't read \"c.txt\"", composer.state.value.fileProblem)
        composer.removeFile(0)
        assertNull(composer.state.value.fileProblem)
    }

    @Test
    fun aRefusedShareOrCameraFileMidCopyStaysSaid() {
        val composer = composer()
        composer.setShown(true)
        val answer = CountDownLatch(1)
        composer.prepare(listOf(late(answer, once("slow.txt", 3, 3))), dir)
        composer.attach(listOf(PickedFile("VID.mp4", 2_000 * kb, "video/mp4") { ByteArray(0) }))
        composer.share(null, emptyList(), problem = "1 file can't be shared from there")
        answer.countDown()
        composer.settled()
        assertEquals(listOf("slow.txt"), composer.names())
        assertEquals(
            "File \"VID.mp4\" exceeds the 1 MB size limit\n1 file can't be shared from there",
            composer.state.value.fileProblem,
        )
    }

    @Test
    fun aReplyDuringAChangedEditLeavesTheEditOpen() {
        val composer = composer()
        composer.userTypes(TextFieldValue("the draft", TextRange(9)))
        assertTrue(composer.startEdit("m1", hasAttachments = false))
        composer.reply("m2", "Sam", "theirs")
        assertEquals("an unchanged edit ends", ComposerMode.Replying("m2", "Sam", "theirs"), composer.state.value.mode)
        assertEquals("the draft", composer.draft.text)

        assertTrue(composer.startEdit("m1", hasAttachments = false))
        composer.fieldShows(composer.draft)
        composer.userTypes(TextFieldValue("old words, better", TextRange(17)))
        composer.reply("m1", "Me", "old words")
        assertEquals(ComposerMode.Editing("m1", false), composer.state.value.mode)
        assertEquals("old words, better", composer.draft.text)
        composer.close()
    }

    @Test
    fun aShareDuringAChangedEditGoesToTheDraft() {
        val composer = composer()
        composer.userTypes(TextFieldValue("the draft", TextRange(9)))
        assertTrue(composer.startEdit("m1", hasAttachments = false))
        composer.fieldShows(composer.draft)
        composer.userTypes(TextFieldValue("old words, better", TextRange(17)))
        composer.share("a link", listOf(PickedFile("a.txt", 1, "text/plain") { ByteArray(1) }))
        assertEquals(ComposerMode.Editing("m1", false), composer.state.value.mode)
        assertEquals("old words, better", composer.draft.text)
        assertTrue(composer.names().isEmpty())
        composer.cancelMode()
        assertEquals("the draft\na link", composer.draft.text)
        assertEquals(listOf("a.txt"), composer.names())
        composer.close()
    }

    /** A composer on screen, editing "m1" with words the reader changed; "the draft" is put aside. */
    private fun changedEdit(before: ComposerStore.() -> Unit = {}): ComposerStore {
        val composer = composer()
        composer.setShown(true)
        composer.userTypes(TextFieldValue("the draft", TextRange(9)))
        composer.before()
        assertTrue(composer.startEdit("m1", hasAttachments = false))
        composer.fieldShows(composer.draft)
        composer.userTypes(TextFieldValue("old words, better", TextRange(17)))
        return composer
    }

    @Test
    fun anotherEditLeavesAChangedEditOpen() {
        val composer = changedEdit()
        assertFalse(composer.startEdit("m2", hasAttachments = false))
        assertEquals(ComposerMode.Editing("m1", false), composer.state.value.mode)
        assertEquals("old words, better", composer.draft.text)
        // The same message's Edit again changes nothing either.
        assertTrue(composer.startEdit("m1", hasAttachments = false))
        assertEquals("old words, better", composer.draft.text)
        composer.cancelMode()
        assertEquals("the draft", composer.draft.text)
        composer.close()
    }

    @Test
    fun theChatSaysWhyAReplyOrAnotherEditDidNotStart() {
        val composer = changedEdit()
        val said = mutableListOf<String>()
        composer.replyOr("m2", "Sam", "theirs", said::add)
        composer.editOr("m2", false, said::add)
        assertEquals(List(2) { "Save or cancel your edit first" }, said)
        composer.close()
    }

    @Test
    fun anEmptiedEditThatCannotBeSavedEndsForAReply() {
        val composer = changedEdit()
        composer.userTypes(TextFieldValue())
        composer.reply("m2", "Sam", "theirs")
        assertEquals(ComposerMode.Replying("m2", "Sam", "theirs"), composer.state.value.mode)
        assertEquals("the draft", composer.draft.text)
        composer.close()
    }

    @Test
    fun aShareDuringAChangedEditSaysSo() {
        val composer = changedEdit()
        composer.share("a link", listOf(PickedFile("big.txt", 2_000 * kb, "text/plain") { ByteArray(1) }))
        assertTrue(composer.state.value.sharedIntoDraft)
        assertNull("no error on the edit", composer.state.value.fileProblem)
        composer.cancelMode()
        assertFalse(composer.state.value.sharedIntoDraft)
        assertEquals("File \"big.txt\" exceeds the 1 MB size limit", composer.state.value.fileProblem)
        composer.close()
    }

    @Test
    fun aShareThatAddsNothingDoesNotSayItDid() {
        val composer = changedEdit()
        composer.share(null, emptyList(), problem = "1 file can't be shared from there")
        assertNull(composer.state.value.fileProblem)
        composer.cancelMode()
        assertEquals("1 file can't be shared from there", composer.state.value.fileProblem)
        composer.close()
    }

    @Test
    fun aShareDuringAnEditClearsOnlyAPutAsideLineTheReaderSaw() {
        val seen = changedEdit { unreadable("seen.txt") }
        seen.share(null, listOf(PickedFile("a.txt", 3, "text/plain") { ByteArray(3) }))
        seen.cancelMode()
        assertNull(seen.state.value.fileProblem)
        seen.close()

        val unseen = changedEdit()
        unseen.share(null, emptyList(), problem = "1 file can't be shared from there")
        unseen.share(null, listOf(PickedFile("b.txt", 3, "text/plain") { ByteArray(3) }))
        unseen.cancelMode()
        assertEquals("1 file can't be shared from there", unseen.state.value.fileProblem)
        unseen.close()
    }

    @Test
    fun aShareDuringAnEditKeepsThePutAsideReply() {
        val composer = changedEdit { reply("m2", "Sam", "theirs") }
        composer.share("a link", emptyList())
        composer.cancelMode()
        assertEquals(ComposerMode.Replying("m2", "Sam", "theirs"), composer.state.value.mode)
        assertEquals("the draft\na link", composer.draft.text)
        composer.close()
    }

    @Test
    fun aPickThatLandsDuringAnEditWaitsForTheDraft() {
        for ((pick, problem, names) in listOf(
            Triple(once("big.txt", 1, 2_000 * kb), "File \"big.txt\" exceeds the 1 MB size limit", emptyList<String>()),
            Triple(gone("a.txt"), "Couldn't read \"a.txt\"", emptyList<String>()),
            Triple(once("ok.txt", 3, 3), null, listOf("ok.txt")),
        )) {
            val composer = composer()
            composer.setShown(true)
            val answer = CountDownLatch(1)
            composer.prepare(listOf(late(answer, pick)), dir)
            assertTrue(composer.startEdit("m1", hasAttachments = false))
            answer.countDown()
            composer.settled()
            assertNull("not on the edit", composer.state.value.fileProblem)
            assertTrue(composer.names().isEmpty())
            composer.cancelMode()
            assertEquals(problem, composer.state.value.fileProblem)
            assertEquals(names, composer.names())
            composer.close()
        }
    }

    @Test
    fun aSendRefusedAfterTheSessionEndedDeletesItsCopy() {
        val composer = composer()
        composer.prepare(listOf(once("a.txt", 10, 10)), dir)
        composer.settled()
        val hold = CountDownLatch(1)
        holdSend = hold
        refuse = true
        composer.sendAndDraw()
        composer.close()
        assertEquals("the send still has it", 1, copied().size)
        hold.countDown()
        until("the copy gone") { copied().isEmpty() }
    }
}
