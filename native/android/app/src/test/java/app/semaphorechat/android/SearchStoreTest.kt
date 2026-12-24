// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import app.semaphorechat.android.screens.Route
import app.semaphorechat.android.screens.SearchFace
import app.semaphorechat.android.screens.SearchItem
import app.semaphorechat.android.screens.SearchWhere
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.advanceUntilIdle
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.semaphore.Conversation
import uniffi.semaphore.CoreException
import uniffi.semaphore.ErrorView
import uniffi.semaphore.LoadState
import uniffi.semaphore.MessageRow
import uniffi.semaphore.SearchHit
import uniffi.semaphore.SearchResultsView
import uniffi.semaphore.SearchScope
import uniffi.semaphore.SegKind
import uniffi.semaphore.SendState
import uniffi.semaphore.TextSeg
import uniffi.semaphore.TextStyle
import uniffi.semaphore.UserView
import uniffi.semaphore.ViewKey

/** A search's store over a fake core: the debounce, where it looks, core's pages and paging. */
@OptIn(ExperimentalCoroutinesApi::class)
class SearchStoreTest {
    private class FakeBackend : MessageSearchBackend {
        /** Each search's answer; a search not here is still loading. */
        val answers = HashMap<Pair<SearchScope, String>, SearchResultsView>()
        val asked = mutableListOf<Pair<SearchScope, String>>()
        val more = mutableListOf<Pair<SearchScope, String>>()
        var moreFails = false
        var moreGate: CompletableDeferred<Unit>? = null

        /** Runs inside the next read, before it answers: another read overtaking it. */
        var during: (() -> Unit)? = null

        override fun results(scope: SearchScope, query: String): SearchResultsView {
            asked += scope to query
            val answer = answers[scope to query] ?: SearchResultsView(LoadState.Loading, scope, query, emptyList(), false, false)
            during?.let { overtake ->
                during = null
                overtake()
            }
            return answer
        }
        override suspend fun loadMore(scope: SearchScope, query: String) {
            more += scope to query
            moreGate?.await()
            if (moreFails) throw CoreException.Failed("Service Unavailable (503)")
        }
    }

    private val channel = Route.Search(communityId = "c1", channelId = "ch-1")
    private val here = SearchScope.Channel("ch-1")
    private val all = SearchScope.Community("c1")

    private fun row(id: String?, display: String = "about $id", segs: List<TextSeg> = emptyList()) = MessageRow(
        seq = 1, id = id, clientNonce = null, author = UserView("u-$id", "user$id", null, null), sentAtMs = 1_000,
        edited = false, mine = false, editPending = false, removed = false, removedBy = null, removedReason = null,
        display = display, segs = segs, attachments = emptyList(), reactions = emptyList(), replyCount = 0u,
        lastReplyAtMs = null, replyTo = null, linkPreviews = emptyList(), gif = null, pinned = false,
        pinnedBy = null, pinnedAtMs = null, webhook = null, sendState = SendState.Sent, pendingAttachments = 0u,
        uploads = emptyList(), revision = 0u, authorName = "user$id", mentionsMe = false,
    )

    private fun hit(id: String?, channelName: String? = "general", parent: String? = null) =
        SearchHit(row(id), Conversation.Channel("ch-1"), parent, channelName)

    private fun ready(scope: SearchScope, query: String, vararg hits: SearchHit, more: Boolean = false, loadingMore: Boolean = false) =
        SearchResultsView(LoadState.Ready, scope, query, hits.toList(), more, loadingMore)

    private fun items(store: SearchStore): List<SearchItem> = (store.model.value.face as SearchFace.Results).items

    private fun TestScope.store(core: FakeBackend, route: Route.Search = channel) = SearchStore(route, core, this, debounceMs = 300, plainText = fakePlainText)

    @Test
    fun typingWaitsForThePauseThenShowsCoresPage() = runTest {
        val core = FakeBackend().apply { answers[here to "friday"] = ready(here, "friday", hit("m1"), hit(null), hit("m2", parent = "p")) }
        val store = store(core)
        assertEquals(SearchFace.Idle, store.model.value.face)
        store.onQueryChange("fri")
        advanceTimeBy(100)
        store.onQueryChange(" friday ")
        assertEquals(SearchFace.Searching, store.model.value.face)
        advanceTimeBy(299)
        assertTrue("nothing asked inside the pause", core.asked.isEmpty())
        advanceTimeBy(2)
        assertEquals(listOf(here to "friday"), core.asked)
        assertEquals(listOf("m1", "m2"), items(store).map { it.messageId })
        assertNull("a channel's own results don't name it", items(store).first().channelName)
        assertEquals("p", store.hit("m2")?.parentMessageId)
        assertEquals(" friday ", store.model.value.query)
    }

    @Test
    fun anEmptyFieldShowsTheHintAtOnceAndAsksNothing() = runTest {
        val core = FakeBackend()
        val store = store(core)
        store.onQueryChange("friday")
        store.onQueryChange("   ")
        advanceUntilIdle()
        assertEquals(SearchFace.Idle, store.model.value.face)
        assertTrue(core.asked.isEmpty())
    }

    @Test
    fun allChannelsAsksAtOnceAndNamesTheChannel() = runTest {
        val core = FakeBackend().apply {
            answers[here to "friday"] = ready(here, "friday")
            answers[all to "friday"] = ready(all, "friday", hit("m1", channelName = "design"))
        }
        val store = store(core)
        store.onQueryChange("friday")
        advanceUntilIdle()
        assertEquals(emptyList<SearchItem>(), items(store))
        store.onWhere(SearchWhere.AllChannels)
        assertEquals(all to "friday", core.asked.last())
        assertEquals("design", items(store).single().channelName)
        assertEquals(SearchWhere.AllChannels, store.model.value.where)
    }

    @Test
    fun aDmSearchesItsConversation() = runTest {
        val dm = SearchScope.DirectMessage("g1")
        val core = FakeBackend().apply { answers[dm to "hi"] = ready(dm, "hi", hit("m1")) }
        val store = store(core, Route.Search(dmId = "g1"))
        assertFalse(store.model.value.inChannel)
        store.onQueryChange("hi")
        advanceUntilIdle()
        assertEquals(listOf("m1"), items(store).map { it.messageId })
    }

    @Test
    fun loadingThenFailedThenReadyFollowsCoresBursts() = runTest {
        val core = FakeBackend()
        val store = store(core)
        store.onQueryChange("friday")
        advanceUntilIdle()
        assertEquals(SearchFace.Searching, store.model.value.face)
        core.answers[here to "friday"] = SearchResultsView(LoadState.Failed(ErrorView("UNAVAILABLE", "Service Unavailable (503)", true, null)), here, "friday", emptyList(), false, false)
        // Another search's burst reads nothing.
        store.refresh(setOf(ViewKey.Search(here, "other")), requested = false)
        assertEquals(SearchFace.Searching, store.model.value.face)
        store.refresh(setOf(ViewKey.Search(here, "friday")), requested = false)
        assertTrue(store.model.value.face is SearchFace.Failed)
        core.answers[here to "friday"] = ready(here, "friday", hit("m1"))
        store.refresh(emptySet(), requested = true)
        assertEquals(listOf("m1"), items(store).map { it.messageId })
    }

    @Test
    fun aSearchMovedOnFromWritesNothing() = runTest {
        val core = FakeBackend().apply { answers[here to "new"] = ready(here, "new", hit("n1")) }
        val store = store(core)
        store.onQueryChange("new")
        advanceUntilIdle()
        core.answers[here to "old"] = ready(here, "old", hit("o1"))
        store.refresh(setOf(ViewKey.Search(here, "old")), requested = false)
        assertEquals(listOf("n1"), items(store).map { it.messageId })
    }

    @Test
    fun moreReadsTheNextPageOnceAndSaysWhenItFails() = runTest {
        val core = FakeBackend().apply { answers[here to "friday"] = ready(here, "friday", hit("m1"), more = true) }
        val store = store(core)
        store.onQueryChange("friday")
        advanceUntilIdle()
        assertTrue(store.model.value.more)
        val gate = CompletableDeferred<Unit>()
        core.moreGate = gate
        core.moreFails = true
        store.loadMore()
        runCurrent()
        // Core says a page is on its way: a second ask waits for it.
        core.answers[here to "friday"] = ready(here, "friday", hit("m1"), more = true, loadingMore = true)
        store.refresh(setOf(ViewKey.Search(here, "friday")), requested = false)
        store.loadMore()
        runCurrent()
        assertEquals(1, core.more.size)
        gate.complete(Unit)
        advanceUntilIdle()
        assertTrue(store.model.value.moreFailed)
        // Try again: the page lands.
        core.moreFails = false
        core.moreGate = null
        core.answers[here to "friday"] = ready(here, "friday", hit("m1"), more = true)
        store.refresh(emptySet(), requested = true)
        store.loadMore()
        advanceUntilIdle()
        assertFalse(store.model.value.moreFailed)
        core.answers[here to "friday"] = ready(here, "friday", hit("m1"), hit("m2"))
        store.refresh(setOf(ViewKey.Search(here, "friday")), requested = false)
        assertEquals(listOf("m1", "m2"), items(store).map { it.messageId })
        assertFalse(store.model.value.more)
        store.loadMore()
        advanceUntilIdle()
        assertEquals("no more to read", 2, core.more.size)
    }

    @Test
    fun theSameSearchTypedAgainKeepsItsResults() = runTest {
        val core = FakeBackend().apply { answers[here to "friday"] = ready(here, "friday", hit("m1")) }
        val store = store(core)
        store.onQueryChange("friday")
        advanceUntilIdle()
        store.onQueryChange("friday ")
        assertEquals(listOf("m1"), items(store).map { it.messageId })
    }

    @Test
    fun undoingATypoInsideThePauseShowsTheSearchAgain() = runTest {
        val core = FakeBackend().apply { answers[here to "friday"] = ready(here, "friday", hit("m1")) }
        val store = store(core)
        store.onQueryChange("friday")
        advanceUntilIdle()
        store.onQueryChange("fridayy")
        assertEquals(SearchFace.Searching, store.model.value.face)
        advanceTimeBy(100)
        store.onQueryChange("friday")
        assertEquals("not stuck loading", listOf("m1"), items(store).map { it.messageId })
        advanceUntilIdle()
        assertTrue("the typo was never asked", core.asked.none { it.second == "fridayy" })
        assertEquals(listOf("m1"), items(store).map { it.messageId })
    }

    @Test
    fun aReadOvertakenByANewerOneNeverPutsTheSearchBackToLoading() = runTest {
        val core = FakeBackend()
        val store = store(core)
        store.onQueryChange("friday")
        // The first read sees core still loading; before it writes, the page lands and the
        // collector's read writes it.
        core.during = {
            core.answers[here to "friday"] = ready(here, "friday", hit("m1"))
            store.refresh(setOf(ViewKey.Search(here, "friday")), requested = false)
        }
        advanceUntilIdle()
        assertEquals(listOf("m1"), items(store).map { it.messageId })
    }

    @Test
    fun aResultsPreviewNamesACustomEmojiNotItsBlankPlaceholder() = runTest {
        val plain = TextStyle(bold = false, italic = false, strikethrough = false, code = false)
        val display = "ship \u2003 in #dev"
        val segs = listOf(
            TextSeg(5u, SegKind.Text, plain),
            TextSeg(6u, SegKind.Emoji("e1", "ship_it"), plain),
            TextSeg(display.length.toUInt(), SegKind.Text, plain),
        )
        val core = FakeBackend().apply {
            answers[here to "ship"] = ready(here, "ship", SearchHit(row("m1", display, segs), Conversation.Channel("ch-1"), null, "general"))
        }
        val store = store(core)
        store.onQueryChange("ship")
        advanceUntilIdle()
        assertEquals(listOf("ship :ship_it: in #dev"), items(store).map { it.text })
    }
}
