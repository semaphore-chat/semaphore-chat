// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import app.semaphorechat.android.screens.ChatFace
import app.semaphorechat.android.screens.JumpLabel
import app.semaphorechat.android.screens.LandingAt
import app.semaphorechat.android.screens.MessageActionText
import java.util.concurrent.atomic.AtomicInteger
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.semaphore.RowStamp
import uniffi.semaphore.Conversation
import uniffi.semaphore.CoreEvent
import uniffi.semaphore.CoreException
import uniffi.semaphore.CoreListener
import uniffi.semaphore.Landing
import uniffi.semaphore.ListOp
import uniffi.semaphore.MessagePiece
import uniffi.semaphore.MessageRow
import uniffi.semaphore.SegKind
import uniffi.semaphore.SemaphoreCore
import uniffi.semaphore.SemaphoreCoreInterface
import uniffi.semaphore.SendState
import uniffi.semaphore.SessionState
import uniffi.semaphore.TextSeg
import uniffi.semaphore.TextStyle
import uniffi.semaphore.UnreadMarker
import uniffi.semaphore.UserView
import uniffi.semaphore.WallClock

/** A text message of someone else's, numbered [seq]. */
internal fun testRow(seq: Long) = MessageRow(
    seq = seq, id = "id$seq", clientNonce = null, author = UserView("u-a", "a", null, null), sentAtMs = seq * 1000,
    edited = false, mine = false, editPending = false, removed = false, removedBy = null, removedReason = null,
    display = "m$seq", segs = listOf(TextSeg(2u, SegKind.Text, TextStyle(false, false, false, false))), attachments = emptyList(),
    reactions = emptyList(), replyCount = 0u, lastReplyAtMs = null, replyTo = null, linkPreviews = emptyList(), gif = null,
    pinned = false, pinnedBy = null, pinnedAtMs = null, webhook = null, sendState = SendState.Sent, pendingAttachments = 0u,
    uploads = emptyList(), revision = 0u, authorName = "x", mentionsMe = false,
)

/**
 * A visit to a conversation as the app tracks it (#1415): what an open asks core for, what a
 * failure shows, what is forgotten when it leaves the stack, and what core is told.
 */
class ConversationVisitTest {
    private val channel = Conversation.Channel("ch-1")

    private object Clock : WallClock {
        override fun nowMs(): ULong = System.currentTimeMillis().toULong()
    }

    private object Quiet : CoreListener {
        override fun onEvent(event: CoreEvent) = Unit
    }

    private object FakeRules : ChatRules {
        override fun removedLine(by: String?, reason: String?) = listOfNotNull(by, reason).joinToString("|").ifEmpty { null }
        override fun pieces(display: String, segs: List<TextSeg>) = listOf(MessagePiece(display, SegKind.Text, TextStyle(false, false, false, false)))
        override fun plainText(display: String, segs: List<TextSeg>) = display
        override fun typing(names: List<String>) = names.joinToString()
        override fun jump(newCount: Int) = JumpLabel("$newCount", "$newCount", newCount > 0)
        override fun imageBox(width: UInt?, height: UInt?) = 240f to 160f
        override fun continuations(rows: List<RowStamp>) = List(rows.size) { false }
    }

    /** Records what the store asks of core; each open waits for [answers] in turn. */
    private inner class Core(val calls: MutableList<String> = mutableListOf()) {
        val answers = mutableListOf<CompletableDeferred<Unit>>()
        private val next = AtomicInteger()
        var marker: UnreadMarker? = null
        var liveEdge = true
        var signedIn = true
        var onClose: () -> Unit = {}

        private suspend fun answer() {
            val at = next.getAndIncrement()
            synchronized(answers) { answers.getOrNull(at) }?.await()
        }

        val core: SemaphoreCoreInterface = object : SemaphoreCoreInterface by SemaphoreCore(Clock, Quiet) {
            override fun session(): SessionState =
                if (signedIn) SessionState.SignedIn(UserView("u-me", "me", null, null)) else SessionState.SignedOut
            override fun unreadMarker(conversation: Conversation): UnreadMarker? = marker
            override fun atLiveEdge(conversation: Conversation): Boolean = liveEdge
            override suspend fun openConversationUnread(conversation: Conversation) {
                calls += "unread"
                answer()
            }
            override suspend fun openConversationAt(conversation: Conversation, messageId: String) {
                calls += "at $messageId"
                answer()
            }
            override fun closeConversation(conversation: Conversation) {
                calls += "close"
                onClose()
            }
            override fun coverConversation(conversation: Conversation) {
                calls += "cover"
            }
            override fun setAtNewest(conversation: Conversation, landing: ULong, at: Boolean) {
                calls += "atNewest $landing $at"
            }
            override fun setFocused(focused: Boolean) {
                calls += "focused $focused"
            }
        }
    }

    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Unconfined)

    private fun store(core: Core) = ConversationStore(channel, core.core, scope, FakeRules)

    private fun refused() = CompletableDeferred<Unit>().apply { completeExceptionally(CoreException.Failed("offline")) }

    private fun ConversationStore.rows(vararg seqs: Long) = apply(listOf(ListOp.Reset(seqs.map(::testRow))))

    @Test
    fun everyOpenAsksCoreAndALandingSaysWhereToGo() {
        val core = Core()
        core.answers += CompletableDeferred<Unit>()
        val chat = store(core)
        chat.open()
        // A second one while the first is on its way is not ignored: core joins them.
        chat.open()
        assertEquals(listOf("unread", "unread"), core.calls)
        assertEquals(0L, chat.state.value.landing)
        chat.rows(1, 2)
        chat.landed(7, Landing.Unread(1))
        assertEquals(7L, chat.state.value.landing)
        assertEquals(LandingAt.Unread, chat.state.value.landingAt)
        assertEquals(ChatFace.Ready, chat.state.value.face)
    }

    @Test
    fun aWantedMessageOpensAroundItHeldOrNot() {
        val core = Core()
        val chat = store(core)
        chat.rows(1, 2)
        chat.focus("id1")
        assertTrue("held: nothing read", core.calls.isEmpty())
        chat.open()
        chat.focus("id9")
        assertEquals(listOf("at id1", "at id9"), core.calls)
    }

    @Test
    fun aFailureShowsTheFailureOnlyWithNoRowsAndOnlyForTheOpenAskedForLast() {
        val core = Core()
        core.answers += refused()
        val empty = store(core)
        empty.open()
        assertTrue(empty.state.value.face is ChatFace.Failed)

        val kept = Core()
        kept.answers += refused()
        val chat = store(kept)
        chat.rows(1)
        chat.open()
        assertEquals("a failed load with rows keeps them", ChatFace.Ready, chat.state.value.face)

        val two = Core()
        val first = CompletableDeferred<Unit>()
        two.answers += first
        two.answers += CompletableDeferred<Unit>()
        val superseded = store(two)
        superseded.open()
        superseded.open()
        first.completeExceptionally(CoreException.Failed("late"))
        assertEquals("the older open says nothing", ChatFace.Loading, superseded.state.value.face)
    }

    @Test
    fun leavingForgetsTheVisit() {
        val core = Core()
        val late = CompletableDeferred<Unit>()
        core.answers += late
        val chat = store(core)
        core.marker = UnreadMarker("id1", 1L, 1u, 0u)
        chat.open()
        chat.rows(1, 2)
        chat.landed(3, Landing.Newest)
        chat.setAway(true)
        val visit = chat.state.value.visit
        chat.leave()
        val state = chat.state.value
        assertTrue("close: ${core.calls}", "close" in core.calls)
        assertTrue(state.messages.isEmpty())
        assertEquals(0L, state.landing)
        assertEquals(ChatFace.Loading, state.face)
        assertEquals(null, state.unread)
        assertEquals(visit + 1, state.visit)
        // The open of the visit that ended fails late: nothing is said.
        late.completeExceptionally(CoreException.Failed("late"))
        assertEquals(ChatFace.Loading, chat.state.value.face)
    }

    @Test
    fun coveringKeepsTheRowsAndPlacesNothingUntilCoreLandsAgain() {
        val core = Core()
        val chat = store(core)
        chat.rows(1, 2)
        chat.landed(3, Landing.Unread(1))
        chat.cover()
        assertEquals(listOf("focused false", "cover"), core.calls)
        assertEquals(2, chat.state.value.messages.size)
        assertEquals(LandingAt.Kept, chat.state.value.landingAt)
        assertEquals(3L, chat.state.value.landing)
        chat.atNewest(3, true)
        assertEquals("atNewest 3 true", core.calls.last())
    }

    @Test
    fun theBarWithItsRowHeldAsksForNothing() {
        val core = Core()
        val chat = store(core)
        chat.open()
        core.calls.clear()
        chat.rows(1, 2)
        core.marker = UnreadMarker("id1", 1L, 1u, 0u)
        chat.jumpToUnread()
        assertTrue(core.calls.isEmpty())
        core.marker = UnreadMarker("id0", 0L, 9u, 0u)
        chat.jumpToUnread()
        assertEquals(listOf("at id0"), core.calls)
    }

    @Test
    fun anOpenThatEndsWithNoRowsAndNoLandingSaysNothingYet() {
        // Cancelled or superseded in core: it returns, and the chat keeps loading, not "no messages".
        val chat = store(Core())
        chat.open()
        assertEquals(ChatFace.Loading, chat.state.value.face)
        chat.apply(emptyList())
        assertEquals(ChatFace.Loading, chat.state.value.face)
    }

    @Test
    fun aJumpWithNoScreenShowingItLeavesCoreWithNothingOnScreen() {
        // Opened around a thread's parent, or failed after the reader moved on.
        for (answer in listOf(CompletableDeferred(Unit), refused())) {
            val core = Core()
            core.answers += answer
            store(core).focus("id9")
            assertEquals(listOf("at id9", "cover"), core.calls)
        }
        // With a screen showing it, it stays on screen.
        val core = Core()
        val shown = store(core)
        shown.open()
        shown.focus("id9")
        assertEquals(listOf("unread", "at id9"), core.calls)

        // Covered while the open was on its way: covered again once core has opened it.
        val late = Core()
        val answer = CompletableDeferred<Unit>()
        late.answers += answer
        val chat = store(late)
        chat.open()
        chat.cover()
        late.calls.clear()
        answer.complete(Unit)
        assertEquals(listOf("cover"), late.calls)
    }

    @Test
    fun anOpenThatReachesCoreAfterTheReaderLeftEndsAsLeft() {
        val core = Core()
        val answer = CompletableDeferred<Unit>()
        core.answers += answer
        val chat = store(core)
        chat.open()
        chat.leave()
        core.calls.clear()
        answer.complete(Unit)
        assertEquals(listOf("close"), core.calls)

        // Chosen again before the old open ends: that one says nothing.
        val again = Core()
        val old = CompletableDeferred<Unit>()
        again.answers += old
        val back = store(again)
        back.open()
        back.leave()
        back.open()
        again.calls.clear()
        old.complete(Unit)
        assertTrue(again.calls.toString(), again.calls.isEmpty())
    }

    @Test
    fun aJumpTintsItsMessageForAMomentFromWhenItIsShown() {
        val time = kotlinx.coroutines.test.TestCoroutineScheduler()
        val chat = ConversationStore(
            channel, Core().core, CoroutineScope(kotlinx.coroutines.test.UnconfinedTestDispatcher(time)), FakeRules,
        )
        chat.rows(1, 2)
        chat.focus("id1")
        // Loading takes as long as it takes: the tint starts when the list shows the message.
        time.advanceTimeBy(HIGHLIGHT_MS * 2)
        assertEquals(null, chat.state.value.highlightedId)
        chat.clearFocus()
        assertEquals("id1", chat.state.value.highlightedId)
        time.advanceTimeBy(HIGHLIGHT_MS)
        assertEquals("id1", chat.state.value.highlightedId)
        time.advanceTimeBy(1)
        assertEquals(null, chat.state.value.highlightedId)
    }

    private fun timed(core: Core, time: kotlinx.coroutines.test.TestCoroutineScheduler) = ConversationStore(
        channel, core.core, CoroutineScope(kotlinx.coroutines.test.UnconfinedTestDispatcher(time)), FakeRules,
    )

    @Test
    fun aQuoteWhoseOriginalIsNotLoadedLoadsItAndTintsIt() {
        val core = Core()
        val chat = timed(core, kotlinx.coroutines.test.TestCoroutineScheduler())
        chat.open()
        chat.rows(20, 21)
        core.calls.clear()
        chat.focus("id9")
        assertEquals(listOf("at id9"), core.calls)
        assertEquals(null, chat.state.value.focusKey)
        chat.rows(8, 9, 10)
        assertEquals(9L, chat.state.value.focusKey)
        chat.clearFocus()
        assertEquals("id9", chat.state.value.highlightedId)
        assertEquals(null, chat.state.value.actionProblem)
    }

    @Test
    fun aJumpThatFailsWithRowsOnScreenSaysSoAndTheNextOneStartsClean() {
        val core = Core()
        core.answers += CompletableDeferred(Unit)
        core.answers += refused()
        val chat = store(core)
        chat.open()
        chat.rows(1, 2)
        chat.focus("id9")
        assertEquals(MessageActionText.COULDNT_JUMP, chat.state.value.actionProblem)
        assertEquals(ChatFace.Ready, chat.state.value.face)
        chat.focus("id1")
        assertEquals(null, chat.state.value.actionProblem)

        // An open that is no jump keeps quiet over the rows it has.
        val plain = Core()
        plain.answers += refused()
        val other = store(plain)
        other.rows(1)
        other.open()
        assertEquals(null, other.state.value.actionProblem)
    }

    @Test
    fun aSecondJumpStartsTheTintAgain() {
        val time = kotlinx.coroutines.test.TestCoroutineScheduler()
        val chat = timed(Core(), time)
        chat.rows(1, 2)
        chat.focus("id1")
        chat.clearFocus()
        time.advanceTimeBy(HIGHLIGHT_MS - 500)
        chat.focus("id2")
        chat.clearFocus()
        // Past the first jump's end: the second's tint is still on.
        time.advanceTimeBy(HIGHLIGHT_MS - 500)
        assertEquals("id2", chat.state.value.highlightedId)
        time.advanceTimeBy(501)
        assertEquals(null, chat.state.value.highlightedId)
    }

    /** `atLiveEdge` is core's at once, the rows come by event: the screen must see them together. */
    @Test
    fun theLiveEdgeIsNotSaidBeforeTheRowsThatReachIt() {
        val core = Core()
        val chat = store(core)
        core.liveEdge = false
        chat.rows(1, 2)
        assertEquals(false, chat.state.value.atLiveEdge)
        // The last newer page is in core; its rows are still in the collector's queue.
        core.liveEdge = true
        chat.setAway(false)
        assertEquals("the rows shown are not the newest", false, chat.state.value.atLiveEdge)
        chat.apply(listOf(ListOp.Insert(2u, listOf(testRow(3)))))
        assertEquals(true, chat.state.value.atLiveEdge)
    }

    /** A chat kept by CoreStore, as in the app; what [send] sends is applied before it returns. */
    private inner class Listed(val core: Core = Core()) {
        private val events = kotlinx.coroutines.channels.Channel<CoreEvent>(kotlinx.coroutines.channels.Channel.UNLIMITED)
        val lists = CoreStore(core.core, scope, events)
        val chat = lists.conversation(channel)
        val state get() = chat.state.value

        private fun send(event: CoreEvent) {
            events.trySend(event).getOrThrow()
        }

        fun ops(vararg ops: ListOp) = send(CoreEvent.MessagesChanged(channel, ops.toList()))
        fun reset(vararg seqs: Long) = ops(ListOp.Reset(seqs.map(::testRow)))
        fun landed(id: Int, at: Landing = Landing.Newest) = send(CoreEvent.Landed(channel, id.toULong(), at))
    }

    /**
     * "Jump to latest", then Back at once: the rows of the jump are applied, the reader leaves, and
     * the jump's landing is still in the pipe (#1522). It must not make the emptied list "ready",
     * which says "No messages yet" when the conversation is chosen again.
     */
    @Test
    fun aLandingStillOnItsWayWhenTheReaderLeavesSaysNothing() {
        for (reopenedFirst in listOf(false, true)) {
            val it = Listed()
            it.chat.open()
            it.reset(1, 2)
            it.landed(1, Landing.Unread(1))
            it.reset(1, 2, 3)
            it.chat.leave()
            if (reopenedFirst) it.chat.open()
            it.landed(2)
            if (!reopenedFirst) it.chat.open()
            assertEquals("reopened first: $reopenedFirst", ChatFace.Loading, it.state.face)
            assertEquals(0L, it.state.landing)

            // The new visit's own rows and landing show as ever.
            it.reset(4, 5)
            it.landed(3)
            assertEquals(ChatFace.Ready, it.state.face)
            assertEquals(3L, it.state.landing)
            assertEquals(listOf("id4", "id5"), it.state.messages.map { row -> row.id })
        }
    }

    /** A change to rows the store has forgotten has no list to go in. */
    @Test
    fun aRowStillOnItsWayWhenTheReaderLeavesIsNotTheNextVisitsList() {
        val it = Listed()
        it.chat.open()
        it.reset(1, 2)
        it.landed(1)
        it.chat.leave()
        it.chat.open()
        it.ops(ListOp.Insert(2u, listOf(testRow(3))))
        assertEquals(ChatFace.Loading, it.state.face)
        assertTrue(it.state.messages.isEmpty())
        // With the reset in the same event, what follows it counts.
        it.ops(ListOp.Remove(0u, 1u), ListOp.Reset(listOf(testRow(4))), ListOp.Insert(1u, listOf(testRow(5))))
        assertEquals(listOf("id4", "id5"), it.state.messages.map { row -> row.id })
    }

    /** Both the rows and the landing arrive after the reader left: the next open still loads. */
    @Test
    fun aWholeOpenThatArrivesAfterTheReaderLeftIsNotShownAsLanded() {
        val it = Listed()
        it.chat.open()
        it.lists.leave(channel)
        it.reset(1, 2)
        it.landed(1)
        assertEquals(ChatFace.Loading, it.state.face)
        assertEquals(0L, it.state.landing)
        it.chat.open()
        assertEquals(ChatFace.Loading, it.state.face)
        // Core may still have it on screen from that open: it lands with no reset, on those rows.
        it.landed(2, Landing.Kept)
        assertEquals(ChatFace.Ready, it.state.face)
        assertEquals(2, it.state.messages.size)
    }

    /** An empty conversation chosen again still says it is empty. */
    @Test
    fun anEmptyConversationChosenAgainIsReadyWithNoRows() {
        val it = Listed()
        it.chat.open()
        it.reset()
        it.landed(1)
        it.chat.leave()
        it.chat.open()
        it.reset()
        it.landed(2)
        assertEquals(ChatFace.Ready, it.state.face)
        assertTrue(it.state.messages.isEmpty())
    }

    /** A list still in the stack keeps its rows and place; one dropped is closed in core too. */
    @Test
    fun aCoveredListIsNotEvictedAndAnEvictedOneIsClosedInCore() {
        val core = Core()
        val events = kotlinx.coroutines.channels.Channel<CoreEvent>(kotlinx.coroutines.channels.Channel.UNLIMITED)
        val lists = CoreStore(core.core, scope, events)
        val under = lists.conversation(channel)
        under.open()
        under.cover()
        val dropped = lists.conversation(Conversation.Channel("other"))
        core.calls.clear()
        repeat(KEPT_CONVERSATIONS) { lists.conversation(Conversation.Thread("p$it")) }
        assertTrue("the covered list is kept", lists.conversation(channel) === under)
        assertTrue("the other is not", lists.conversation(Conversation.Channel("other")) !== dropped)
        assertTrue("and core closed it: ${core.calls}", "close" in core.calls)
    }

    /**
     * Left while its open is on its way, then many others opened: the list is kept until that open
     * ends, so choosing the conversation again gets the same list, and the old open's end doesn't
     * close the chat on screen.
     */
    @Test
    fun anOldOpenThatEndsLateDoesNotCloseTheConversationOpenedAgain() {
        val core = Core()
        val old = CompletableDeferred<Unit>()
        core.answers += old
        val it = Listed(core)
        it.chat.open()
        it.lists.leave(channel)
        repeat(KEPT_CONVERSATIONS) { n -> it.lists.conversation(Conversation.Thread("p$n")) }
        val again = it.lists.conversation(channel)
        again.open()
        core.calls.clear()
        old.complete(Unit)
        assertEquals("nothing closes or covers it", emptyList<String>(), core.calls)

        // With nothing on its way it is dropped as any other.
        it.lists.leave(channel)
        repeat(KEPT_CONVERSATIONS) { n -> it.lists.conversation(Conversation.Thread("q$n")) }
        assertTrue(it.lists.conversation(channel) !== again)
    }

    /** The list is dropped only once the late open's close is done, not while it is on its way. */
    @Test
    fun aListIsKeptWhileItsLateOpenClosesTheConversation() {
        val core = Core()
        val old = CompletableDeferred<Unit>()
        core.answers += old
        val chat = store(core)
        chat.open()
        chat.leave()
        var keptAtClose: Boolean? = null
        core.onClose = { keptAtClose = chat.kept }
        old.complete(Unit)
        assertEquals(true, keptAtClose)
        assertEquals(false, chat.kept)
    }

    /** Signed out and in again with an open on its way: it must not close the new session's chat. */
    @Test
    fun anOpenFromBeforeASignOutNeitherClosesNorCovers() {
        for (leftFirst in listOf(true, false)) {
            val core = Core()
            val old = CompletableDeferred<Unit>()
            core.answers += old
            val it = Listed(core)
            it.chat.open()
            if (leftFirst) it.chat.leave()
            core.signedIn = false
            it.ops()
            core.signedIn = true
            val again = it.lists.conversation(channel)
            assertTrue(again !== it.chat)
            again.open()
            core.calls.clear()
            old.complete(Unit)
            assertEquals("left first: $leftFirst", emptyList<String>(), core.calls)
        }
    }

    /** A late open refilled the rows of a chat that was left, and core is closed: they are not "held". */
    @Test
    fun aWantedMessageInRowsALateOpenLeftBehindIsReadAgain() {
        val core = Core()
        val old = CompletableDeferred<Unit>()
        core.answers += old
        val chat = store(core)
        chat.open()
        chat.leave()
        chat.rows(1, 2)
        old.complete(Unit)
        core.calls.clear()
        chat.focus("id1")
        assertEquals(listOf("at id1", "cover"), core.calls)
    }

    /** The one visit with no screen: a thread's channel, read around its parent after it was left. */
    @Test
    fun aWantedMessageAfterLeavingStartsAVisit() {
        val it = Listed()
        it.chat.open()
        it.reset(1, 2)
        it.landed(1)
        it.chat.leave()
        it.core.calls.clear()
        it.chat.focus("id1")
        assertEquals(listOf("at id1", "cover"), it.core.calls)
        it.reset(1, 2)
        it.landed(2, Landing.Message("id1"))
        assertEquals(ChatFace.Ready, it.state.face)
        assertEquals(2L, it.state.landing)
        assertEquals(2, it.state.messages.size)
    }

    /** No reset and no landing come with a failure: it must still show, and Retry recover. */
    @Test
    fun anOpenThatFailsAfterLeavingAndComingBackShowsTheFailure() {
        val core = Core()
        core.answers += CompletableDeferred(Unit)
        core.answers += refused()
        val it = Listed(core)
        it.chat.open()
        it.reset(1)
        it.landed(1)
        it.chat.leave()
        it.chat.open()
        assertTrue(it.state.face is ChatFace.Failed)
        it.chat.open()
        assertEquals(ChatFace.Loading, it.state.face)
        it.reset(1, 2)
        it.landed(2)
        assertEquals(ChatFace.Ready, it.state.face)
        assertEquals(2, it.state.messages.size)
    }

    @org.junit.After
    fun stop() = scope.cancel()
}
