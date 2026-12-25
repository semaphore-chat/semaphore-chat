// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.PinItem
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.advanceUntilIdle
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.semaphore.AttachmentKind
import uniffi.semaphore.AttachmentView
import uniffi.semaphore.CoreException
import uniffi.semaphore.ErrorView
import uniffi.semaphore.LoadState
import uniffi.semaphore.MessageRow
import uniffi.semaphore.PinnedList
import uniffi.semaphore.PinnedRow
import uniffi.semaphore.SegKind
import uniffi.semaphore.SendState
import uniffi.semaphore.TextSeg
import uniffi.semaphore.TextStyle
import uniffi.semaphore.UserView
import uniffi.semaphore.ViewKey
import uniffi.semaphore.WebhookView

/** The pins list's store over a fake core: the order, the states, re-reads and Unpin. */
@OptIn(ExperimentalCoroutinesApi::class)
class PinsStoreTest {
    private class FakeBackend : PinsBackend {
        var list = PinnedList(LoadState.Ready, emptyList())
        var canUnpin = false
        var reads = 0
        val unpinned = mutableListOf<String>()
        var unpinFails = false
        /** Unpins that wait on a gate, and are then refused. */
        val refusedAfter = HashMap<String, CompletableDeferred<Unit>>()

        override fun pinned(channelId: String): PinnedList {
            reads++
            return list
        }
        override fun canUnpin(channelId: String) = canUnpin
        override suspend fun unpin(messageId: String) {
            unpinned += messageId
            refusedAfter[messageId]?.let { gate ->
                gate.await()
                throw CoreException.Server("FORBIDDEN", 403u, "no", false, null)
            }
            if (unpinFails) throw CoreException.Server("FORBIDDEN", 403u, "no", false, null)
        }
    }

    private fun row(
        id: String?,
        display: String = "message $id",
        segs: List<TextSeg> = emptyList(),
        author: UserView = UserView("u-$id", "user$id", null, null),
        attachments: List<AttachmentView> = emptyList(),
        removed: Boolean = false,
        webhook: WebhookView? = null,
        authorName: String = webhook?.name ?: author.username,
    ) = MessageRow(
        seq = 1, id = id, clientNonce = null, author = author, sentAtMs = 1_000,
        edited = false, mine = false, editPending = false, removed = removed, removedBy = null, removedReason = null,
        display = display, segs = segs, attachments = attachments, reactions = emptyList(), replyCount = 0u,
        lastReplyAtMs = null, replyTo = null, linkPreviews = emptyList(), gif = null, pinned = true,
        pinnedBy = null, pinnedAtMs = null, webhook = webhook, sendState = SendState.Sent, pendingAttachments = 0u,
        uploads = emptyList(), revision = 0u, authorName = authorName, mentionsMe = false,
    )

    private fun pin(id: String?, parent: String? = null) = PinnedRow(row(id), parent)

    private fun ids(store: PinsStore) = ((store.model.value.pins as Load.Ready).value).map(PinItem::messageId)

    @Test
    fun listsTheNewestPinFirstAndLeavesOutPinsWithNoId() = runTest {
        val core = FakeBackend().apply { list = PinnedList(LoadState.Ready, listOf(pin("old"), pin(null), pin("new", parent = "p"))) }
        val store = PinsStore("ch-1", core, this, fakePlainText)
        store.read()
        assertEquals(listOf("new", "old"), ids(store))
        assertEquals(2, store.model.value.count)
        assertEquals("p", (store.model.value.pins as Load.Ready).value.first().parentMessageId)
    }

    @Test
    fun loadingAndFailedHaveNoCount() = runTest {
        val core = FakeBackend().apply { list = PinnedList(LoadState.Loading, emptyList()) }
        val store = PinsStore("ch-1", core, this, fakePlainText)
        store.read()
        assertEquals(Load.Loading, store.model.value.pins)
        assertNull(store.model.value.count)
        core.list = PinnedList(LoadState.Failed(ErrorView("UNAVAILABLE", "Service Unavailable (503)", true, null)), emptyList())
        store.read()
        assertTrue(store.model.value.pins is Load.Failed)
        assertNull(store.model.value.count)
    }

    @Test
    fun reReadsOnlyForItsChannelsPinsOrRights() = runTest {
        val core = FakeBackend()
        val store = PinsStore("ch-1", core, this, fakePlainText)
        store.read()
        store.refresh(setOf(ViewKey.Pins("ch-2"), ViewKey.ChannelModeration("ch-2")), requested = false)
        assertEquals(1, core.reads)
        // A pin added while the list is open.
        core.list = PinnedList(LoadState.Ready, listOf(pin("a")))
        store.refresh(setOf(ViewKey.Pins("ch-1")), requested = false)
        assertEquals(listOf("a"), ids(store))
        // The reader's rights changed.
        core.canUnpin = true
        store.refresh(setOf(ViewKey.ChannelModeration("ch-1")), requested = false)
        assertTrue(store.model.value.canUnpin)
        // A pin taken away (by anyone).
        core.list = PinnedList(LoadState.Ready, emptyList())
        store.refresh(emptySet(), requested = true)
        assertEquals(emptyList<String>(), ids(store))
    }

    @Test
    fun aRefusedUnpinIsSaidAndDismissed() = runTest {
        val core = FakeBackend().apply { unpinFails = true }
        val store = PinsStore("ch-1", core, this, fakePlainText)
        store.unpin("m1")
        advanceUntilIdle()
        assertEquals(listOf("m1"), core.unpinned)
        assertTrue(store.model.value.unpinFailed)
        store.dismissError()
        assertFalse(store.model.value.unpinFailed)
        core.unpinFails = false
        store.unpin("m1")
        advanceUntilIdle()
        assertFalse(store.model.value.unpinFailed)
    }

    @Test
    fun onlyTheNewestUnpinsRefusalIsReported() = runTest {
        val core = FakeBackend()
        val gate = CompletableDeferred<Unit>()
        core.refusedAfter["slow"] = gate
        val store = PinsStore("ch-1", core, this, fakePlainText)
        store.unpin("slow")
        advanceUntilIdle()
        store.unpin("fast")
        advanceUntilIdle()
        gate.complete(Unit)
        advanceUntilIdle()
        assertFalse(store.model.value.unpinFailed)
    }

    @Test
    fun aPinsRowSaysWhoWroteItAndWhatItHolds() {
        val files = listOf(
            AttachmentView("f", "plan.pdf", "application/pdf", 10u, AttachmentKind.DOCUMENT, false, null, null),
            AttachmentView("i", "cat.png", "image/png", 10u, AttachmentKind.IMAGE, true, 100u, 50u),
        )
        val named = pinItem(PinnedRow(row("m", display = "  two\n\nlines‮ here ", author = UserView("u", "ann", "Ann", "av"), attachments = files, authorName = "Ann"), null), fakePlainText)!!
        assertEquals("Ann", named.author)
        assertEquals("av", named.authorAvatarFileId)
        assertEquals("two lines here", named.text)
        assertEquals(2, named.files)
        assertEquals("the first picture or video, not the document", "i", named.preview?.fileId)
        assertEquals(true, named.preview?.thumbnail)
        val deleted = pinItem(PinnedRow(row("m", author = UserView("", "", null, null), authorName = "[Deleted User]"), null), fakePlainText)!!
        assertEquals("the name is core's", "[Deleted User]", deleted.author)
        val hook = pinItem(PinnedRow(row("m", webhook = WebhookView("w", "Deploy bot", null)), null), fakePlainText)!!
        assertEquals("Deploy bot", hook.author)
        assertEquals("w", hook.authorId)
        assertNull(hook.authorAvatarFileId)
        val removed = pinItem(PinnedRow(row("m", attachments = files, removed = true), null), fakePlainText)!!
        assertEquals("", removed.text)
        assertEquals(0, removed.files)
        assertNull(removed.preview)
        assertNull(pinItem(pin(null), fakePlainText))
    }

    @Test
    fun aPinsPreviewNamesACustomEmojiAndAChannelMention() {
        val plain = TextStyle(bold = false, italic = false, strikethrough = false, code = false)
        val display = "go \u2003 to #dev"
        val segs = listOf(
            TextSeg(3u, SegKind.Text, plain),
            TextSeg(4u, SegKind.Emoji("e1", "party"), plain),
            TextSeg(display.length.toUInt(), SegKind.Text, plain),
        )
        assertEquals("go :party: to #dev", pinItem(PinnedRow(row("m", display = display, segs = segs), null), fakePlainText)!!.text)
    }
}

/** `message_plain_text` for ASCII test text: each segment's words, a custom emoji as `:name:`. */
internal val fakePlainText: PlainText = { display, segs ->
    var from = 0
    segs.joinToString("") { seg ->
        val end = seg.end.toInt()
        val text = display.substring(from, end).also { from = end }
        (seg.kind as? SegKind.Emoji)?.let { ":${it.name}:" } ?: text
    } + display.substring(from)
}
