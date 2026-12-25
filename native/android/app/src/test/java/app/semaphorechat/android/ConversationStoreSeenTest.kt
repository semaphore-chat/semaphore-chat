// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import app.semaphorechat.android.screens.JumpLabel
import java.lang.reflect.Proxy
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Test
import uniffi.semaphore.RowStamp
import uniffi.semaphore.ChannelModeration
import uniffi.semaphore.ChannelModerationView
import uniffi.semaphore.ConnectionState
import uniffi.semaphore.Conversation
import uniffi.semaphore.ListOp
import uniffi.semaphore.LoadState
import uniffi.semaphore.MessagePiece
import uniffi.semaphore.MessageRow
import uniffi.semaphore.ReactionView
import uniffi.semaphore.SegKind
import uniffi.semaphore.SeenByView
import uniffi.semaphore.SemaphoreCoreInterface
import uniffi.semaphore.SendState
import uniffi.semaphore.TextSeg
import uniffi.semaphore.TextStyle
import uniffi.semaphore.UserView
import uniffi.semaphore.ViewKey

/**
 * "Seen by" in [ConversationStore] (#1173) over a fake core that counts `seenBy` calls: which row
 * it is read for, when it is read again, and when core isn't asked at all.
 */
class ConversationStoreSeenTest {
    private val plain = TextStyle(bold = false, italic = false, strikethrough = false, code = false)
    private val dmId = "dm-1"
    private val dm = Conversation.DirectMessage(dmId)
    private val gracie = UserView("u-grace", "gracie", null, null)

    private object FakeRules : ChatRules {
        override fun removedLine(by: String?, reason: String?) = listOfNotNull(by, reason).joinToString("|").ifEmpty { null }
        override fun pieces(display: String, segs: List<TextSeg>) = listOf(MessagePiece(display, SegKind.Text, TextStyle(false, false, false, false)))
        override fun plainText(display: String, segs: List<TextSeg>) = display
        override fun typing(names: List<String>) = names.joinToString()
        override fun jump(newCount: Int) = JumpLabel("$newCount", "$newCount", newCount > 0)
        override fun imageBox(width: UInt?, height: UInt?) = 240f to 160f
        override fun continuations(rows: List<RowStamp>) = List(rows.size) { false }
    }

    /** Core as far as a conversation's publish reads it; `seenBy` answers [answer] and is counted. */
    private class FakeCore {
        val seenCalls = mutableListOf<String>()
        var liveEdge = true
        var answer: (String) -> SeenByView = { id -> SeenByView(id, LoadState.Ready, emptyList(), 0u, 0u) }

        val core: SemaphoreCoreInterface = Proxy.newProxyInstance(
            SemaphoreCoreInterface::class.java.classLoader,
            arrayOf(SemaphoreCoreInterface::class.java),
        ) { _, method, args ->
            when (method.name) {
                "seenBy" -> (args!![1] as String).let { id -> seenCalls += id; answer(id) }
                "atLiveEdge" -> liveEdge
                "channelModeration" -> ChannelModerationView(LoadState.Ready, ChannelModeration(pin = false, unpin = false, removeAny = false))
                "hashCode" -> 0
                "equals" -> false
                "toString" -> "FakeCore"
                else -> when (method.returnType) {
                    java.lang.Boolean.TYPE -> false
                    List::class.java -> emptyList<Any>()
                    else -> null
                }
            }
        } as SemaphoreCoreInterface
    }

    private fun row(seq: Long, mine: Boolean = false, sendState: SendState = SendState.Sent, removed: Boolean = false, reactions: List<ReactionView> = emptyList()) = MessageRow(
        seq = seq, id = if (sendState == SendState.Pending) null else "id$seq", clientNonce = "n$seq",
        author = UserView(if (mine) "u-me" else "u-grace", "x", null, null), sentAtMs = seq * 1000,
        edited = false, mine = mine, editPending = false, removed = removed, removedBy = null, removedReason = null,
        display = "m$seq", segs = listOf(TextSeg(2u, SegKind.Text, plain)), attachments = emptyList(), reactions = reactions,
        replyCount = 0u, lastReplyAtMs = null, replyTo = null, linkPreviews = emptyList(), gif = null, pinned = false,
        pinnedBy = null, pinnedAtMs = null, webhook = null, sendState = sendState, pendingAttachments = 0u,
        uploads = emptyList(), revision = 0u, authorName = "x", mentionsMe = false,
    )

    private fun store(fake: FakeCore, conversation: Conversation = dm) =
        ConversationStore(conversation, fake.core, CoroutineScope(Dispatchers.Unconfined), FakeRules)

    private fun readBy(vararg users: UserView): (String) -> SeenByView =
        { id -> SeenByView(id, LoadState.Ready, users.toList(), users.size.toUInt(), 0u) }

    @Test
    fun readForMyNewestSentMessageAndNamesTheReaders() {
        val fake = FakeCore().apply { answer = readBy(gracie) }
        val store = store(fake)
        store.apply(listOf(ListOp.Reset(listOf(row(1), row(2, mine = true), row(3)))))
        assertEquals(listOf("id2"), fake.seenCalls)
        assertNotNull(store.state.value.seen)
        val seen = store.state.value.seen!!
        assertEquals(2L, seen.messageKey)
        assertEquals("id2", seen.messageId)
        assertEquals(listOf("gracie"), seen.readers.map { it.name })
        assertEquals(1, seen.count)
    }

    @Test
    fun pendingAndDeletedMessagesAreSkipped() {
        val fake = FakeCore().apply { answer = readBy(gracie) }
        val store = store(fake)
        store.apply(listOf(ListOp.Reset(listOf(row(1, mine = true), row(2, mine = true, removed = true), row(3, mine = true, sendState = SendState.Pending)))))
        // The newest sent and not deleted: row 1.
        assertEquals(listOf("id1"), fake.seenCalls)
        assertEquals(1L, store.state.value.seen?.messageKey)
        // The pending one is sent: the line moves to it, read once for it.
        store.apply(listOf(ListOp.Replace(2u, listOf(row(3, mine = true)))))
        assertEquals(listOf("id1", "id3"), fake.seenCalls)
        assertEquals(3L, store.state.value.seen?.messageKey)
        // Deleted: back to row 1, read again (who read it may have changed meanwhile).
        store.apply(listOf(ListOp.Replace(2u, listOf(row(3, mine = true, removed = true)))))
        assertEquals(listOf("id1", "id3", "id1"), fake.seenCalls)
        assertEquals(1L, store.state.value.seen?.messageKey)
    }

    @Test
    fun nothingAwayFromTheLiveEdge() {
        val fake = FakeCore().apply { answer = readBy(gracie); liveEdge = false }
        val store = store(fake)
        store.apply(listOf(ListOp.Reset(listOf(row(1, mine = true)))))
        assertEquals(emptyList<String>(), fake.seenCalls)
        assertNull(store.state.value.seen)
        // Back at the newest, with the rows that reach it: read.
        fake.liveEdge = true
        store.apply(listOf(ListOp.Reset(listOf(row(1, mine = true)))))
        assertEquals(listOf("id1"), fake.seenCalls)
    }

    @Test
    fun aChannelNeverAsksCore() {
        val fake = FakeCore().apply { answer = readBy(gracie) }
        val store = store(fake, Conversation.Channel("ch-1"))
        store.apply(listOf(ListOp.Reset(listOf(row(1), row(2, mine = true)))))
        store.refresh(ConnectionState.CONNECTED, setOf(ViewKey.SeenBy(Conversation.Channel("ch-1"), "id2")), requested = true)
        assertEquals(emptyList<String>(), fake.seenCalls)
        assertNull(store.state.value.seen)
    }

    @Test
    fun onlyItsOwnViewsAndARequestReadItAgain() {
        val fake = FakeCore().apply { answer = readBy(gracie) }
        val store = store(fake)
        store.apply(listOf(ListOp.Reset(listOf(row(1), row(2, mine = true)))))
        assertEquals(1, fake.seenCalls.size)

        // Another DM's marks, another conversation's readers, a stranger's profile: no read.
        store.refresh(
            ConnectionState.CONNECTED,
            setOf(ViewKey.DmPeerReads("dm-2"), ViewKey.SeenBy(Conversation.DirectMessage("dm-2"), "id2"), ViewKey.Profile("u-other")),
        )
        assertEquals(1, fake.seenCalls.size)
        // A reaction on my message, and a new message from them: rows change, who read mine doesn't.
        val thumbs = ReactionView("👍", 1u, false, listOf("u-grace"), null)
        store.apply(listOf(ListOp.Replace(1u, listOf(row(2, mine = true, reactions = listOf(thumbs))))))
        store.apply(listOf(ListOp.Insert(2u, listOf(row(3)))))
        assertEquals(1, fake.seenCalls.size)
        assertNotNull(store.state.value.seen)

        // This DM's marks, its readers, a named reader's profile, a requested refresh: each reads.
        store.refresh(ConnectionState.CONNECTED, setOf(ViewKey.DmPeerReads(dmId)))
        store.refresh(ConnectionState.CONNECTED, setOf(ViewKey.SeenBy(dm, "id2")))
        store.refresh(ConnectionState.CONNECTED, setOf(ViewKey.Profile("u-grace")))
        store.refresh(ConnectionState.CONNECTED, requested = true)
        assertEquals(5, fake.seenCalls.size)
    }

    @Test
    fun loadingNobodyOrAnotherMessagesAnswerIsNoLine() {
        val fake = FakeCore()
        val store = store(fake)
        val rows = listOf(row(1, mine = true))
        for (answer in listOf<(String) -> SeenByView>(
            { id -> SeenByView(id, LoadState.Loading, listOf(gracie), 1u, 0u) },
            { id -> SeenByView(id, LoadState.Ready, emptyList(), 0u, 0u) },
            { _ -> SeenByView("id-other", LoadState.Ready, listOf(gracie), 1u, 0u) },
        )) {
            fake.answer = answer
            store.apply(listOf(ListOp.Reset(rows)))
            store.refresh(ConnectionState.CONNECTED, requested = true)
            assertNull(store.state.value.seen)
        }
    }
}
