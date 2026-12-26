// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import app.semaphorechat.android.screens.InboxText
import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.MentionAction
import app.semaphorechat.android.screens.MentionOptions
import app.semaphorechat.android.screens.inboxFace
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.TestScope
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
import uniffi.semaphore.DmList
import uniffi.semaphore.DmPreview
import uniffi.semaphore.DmRow
import uniffi.semaphore.LoadState
import uniffi.semaphore.MessageLink
import uniffi.semaphore.NotificationKind
import uniffi.semaphore.NotificationList
import uniffi.semaphore.NotificationRow
import uniffi.semaphore.RailCounts
import uniffi.semaphore.UserView

/** The inbox store's paging and a mention's options (Mark as read, Dismiss) over a fake core. */
@OptIn(ExperimentalCoroutinesApi::class)
class InboxStoreTest {
    private class FakeInbox : InboxBackend {
        var rows = listOf<NotificationRow>()
        var conversations = listOf<DmRow>()
        var hasMore = false
        var loadMoreCalls = 0
        /** The next calls wait on this gate (when set), then throw [failure] (when set). */
        var gate: CompletableDeferred<Unit>? = null
        var failure: CoreException? = null
        val dismissed = mutableListOf<String>()
        val read = mutableListOf<String>()

        private suspend fun answer() {
            gate?.await()
            failure?.let { throw it }
        }

        override fun railCounts() = RailCounts(0u, 0u)
        override fun inboxMentions() = 0u
        override fun dmList() = DmList(LoadState.Ready, conversations)
        override fun notifications() = NotificationList(LoadState.Ready, rows, 0u, hasMore)
        override suspend fun loadMoreNotifications() {
            loadMoreCalls++
            answer()
        }
        override suspend fun markNotificationRead(id: String) {
            read += id
            answer()
        }
        override suspend fun markAllNotificationsRead() = Unit
        override suspend fun dismissNotification(id: String) {
            dismissed += id
            answer()
        }
        override fun retryFailed() = Unit
    }

    private fun row(id: String, read: Boolean = false) = NotificationRow(
        id, NotificationKind.MENTION, UserView("u-ava", "ava", "Ava", null),
        MessageLink("c", Conversation.Channel("ch"), "m-$id"), null, "general", "hi $id", 1_000L, read,
    )

    private fun TestScope.shown(core: FakeInbox): InboxStore {
        val store = InboxStore(core, this)
        store.watch()
        store.refresh(signedIn = true, meId = "me", counts = true, dms = true, notifications = true)
        return store
    }

    private fun InboxStore.reread() = refresh(signedIn = true, meId = "me", counts = false, dms = false, notifications = true)

    private fun ids(store: InboxStore) = (store.state.value.mentions as Load.Ready).value.map { it.id }

    @Test
    fun aThreadReplyInADmIsAMentionRowAndATapReadsItWithItsThread() = runTest {
        val reply = row("1").copy(
            kind = NotificationKind.THREAD_REPLY,
            link = MessageLink(null, Conversation.DirectMessage("d"), "m-1"),
            parentMessageId = "p-1",
            channelName = null,
        )
        val core = FakeInbox().apply { rows = listOf(reply) }
        val store = shown(core)
        val listed = (store.state.value.mentions as Load.Ready).value.single()
        assertEquals("Ava replied in a thread", listed.title)
        assertEquals("p-1", store.openMention("1")?.parentMessageId)
        advanceUntilIdle()
        assertEquals(listOf("1"), core.read)
    }

    @Test
    fun aDmOnlyRefreshKeepsTheMentionsAndMergesTheOrderOnAll() = runTest {
        val core = FakeInbox().apply { rows = listOf(row("1")) }
        val store = shown(core)
        fun dm(id: String, atMs: Long) =
            DmRow(id, null, false, listOf(UserView("u-$id", id, null, null)), DmPreview("u-$id", "yo", atMs), 0u, 0u, false, false)
        core.conversations = listOf(dm("new", 2_000L), dm("old", 500L))
        // The mentions are not read again: a change to them would not be seen.
        core.rows = emptyList()
        store.refresh(signedIn = true, meId = "me", counts = false, dms = true, notifications = false)
        assertEquals(listOf("1"), ids(store))
        val all = (inboxFace(store.state.value) as Load.Ready).value
        assertEquals(listOf("dm:new", "mention:1", "dm:old"), all.map { it.key })
    }

    @Test
    fun aDmThreadReplyThatMentionsYouIsAMentionRow() = runTest {
        val sent = row("1").copy(
            kind = NotificationKind.DIRECT_MESSAGE,
            link = MessageLink(null, Conversation.DirectMessage("d"), "m-1"),
            parentMessageId = "p-1",
            channelName = null,
        )
        val store = shown(FakeInbox().apply { rows = listOf(sent, row("2").copy(kind = NotificationKind.DIRECT_MESSAGE)) })
        assertEquals(listOf("1"), ids(store))
        assertEquals("Ava replied in a thread", (store.state.value.mentions as Load.Ready).value.single().title)
    }

    @Test
    fun loadMoreAsksCoreOnceWhileAPageIsOutAndTheNextReadShowsIt() = runTest {
        val core = FakeInbox().apply { rows = listOf(row("1")); hasMore = true; gate = CompletableDeferred() }
        val store = shown(core)
        assertTrue(store.state.value.hasMore)
        store.loadMore()
        store.loadMore()
        runCurrent()
        assertTrue(store.state.value.loadingMore)
        assertEquals(1, core.loadMoreCalls)
        // Core adds the page and says the list changed: the collector reads it.
        core.rows = listOf(row("1"), row("2"))
        core.hasMore = false
        store.reread()
        core.gate!!.complete(Unit)
        advanceUntilIdle()
        assertFalse(store.state.value.loadingMore)
        assertFalse(store.state.value.hasMore)
        assertEquals(listOf("1", "2"), ids(store))
        // None left: nothing more is asked.
        store.loadMore()
        advanceUntilIdle()
        assertEquals(1, core.loadMoreCalls)
    }

    @Test
    fun aFailedPageShowsTheServersWordsAndStopsUntilAskedAgain() = runTest {
        val core = FakeInbox().apply { rows = listOf(row("1")); hasMore = true; failure = CoreException.Failed("Service Unavailable (503)") }
        val store = shown(core)
        store.loadMore()
        advanceUntilIdle()
        assertEquals("Service Unavailable (503)", store.state.value.moreFailed)
        assertFalse(store.state.value.loadingMore)
        // Try again: the failure clears while the page is on its way, and stays clear once it lands.
        core.failure = null
        core.gate = CompletableDeferred()
        store.loadMore()
        runCurrent()
        assertNull(store.state.value.moreFailed)
        assertTrue(store.state.value.loadingMore)
        core.gate!!.complete(Unit)
        advanceUntilIdle()
        assertNull(store.state.value.moreFailed)
        assertEquals(2, core.loadMoreCalls)
    }

    @Test
    fun aFailureWithNoWordsReadsAsTheFallback() = runTest {
        val core = FakeInbox().apply { rows = listOf(row("1")); hasMore = true; failure = CoreException.Failed("") }
        val store = shown(core)
        store.loadMore()
        advanceUntilIdle()
        assertEquals(InboxText.TRY_LATER, store.state.value.moreFailed)
    }

    @Test
    fun nothingIsReadBeforeTheInboxIsShown() = runTest {
        val core = FakeInbox().apply { rows = listOf(row("1")); hasMore = true }
        val store = InboxStore(core, this)
        store.loadMore()
        advanceUntilIdle()
        assertEquals(0, core.loadMoreCalls)
    }

    @Test
    fun aPageThatAnswersAfterASignOutChangesNothing() = runTest {
        val core = FakeInbox().apply { rows = listOf(row("1")); hasMore = true; gate = CompletableDeferred(); failure = CoreException.Failed("late") }
        val store = shown(core)
        store.loadMore()
        runCurrent()
        store.refresh(signedIn = false, meId = null, counts = true, dms = true, notifications = true)
        core.gate!!.complete(Unit)
        advanceUntilIdle()
        assertNull(store.state.value.moreFailed)
        assertFalse(store.state.value.loadingMore)
    }

    @Test
    fun dismissIsBusyThenClosesTheSheetAndTheRowGoesWithCoresNextRead() = runTest {
        val core = FakeInbox().apply { rows = listOf(row("1"), row("2")); gate = CompletableDeferred() }
        val store = shown(core)
        store.openOptions("2")
        store.dismiss("2")
        runCurrent()
        assertEquals(MentionOptions("2", busy = MentionAction.Dismiss), store.state.value.options)
        // A second tap while busy is not a second call.
        store.dismiss("2")
        store.markRead("2")
        core.gate!!.complete(Unit)
        core.rows = listOf(row("1"))
        store.reread()
        advanceUntilIdle()
        assertEquals(listOf("2"), core.dismissed)
        assertEquals(emptyList<String>(), core.read)
        assertNull(store.state.value.options)
        assertEquals(listOf("1"), ids(store))
    }

    @Test
    fun aRefusedDismissKeepsTheSheetOpenWithTheServersWords() = runTest {
        val core = FakeInbox().apply { rows = listOf(row("1")); failure = CoreException.Refused("FORBIDDEN", "You can't do that") }
        val store = shown(core)
        store.openOptions("1")
        store.dismiss("1")
        advanceUntilIdle()
        assertEquals(
            MentionOptions("1", busy = null, failed = MentionAction.Dismiss, error = "You can't do that"),
            store.state.value.options,
        )
        assertEquals(listOf("1"), ids(store))
        // Trying again clears the words while it goes.
        core.failure = null
        core.gate = CompletableDeferred()
        store.dismiss("1")
        runCurrent()
        assertEquals(MentionOptions("1", busy = MentionAction.Dismiss), store.state.value.options)
        core.gate!!.complete(Unit)
        advanceUntilIdle()
        assertNull(store.state.value.options)
    }

    @Test
    fun markReadClosesTheSheetOnceCoreHasIt() = runTest {
        val core = FakeInbox().apply { rows = listOf(row("1")) }
        val store = shown(core)
        store.openOptions("1")
        store.markRead("1")
        advanceUntilIdle()
        assertEquals(listOf("1"), core.read)
        assertNull(store.state.value.options)
    }

    @Test
    fun aResultForAClosedOrOtherSheetChangesNothing() = runTest {
        val core = FakeInbox().apply { rows = listOf(row("1"), row("2")); gate = CompletableDeferred(); failure = CoreException.Failed("no") }
        val store = shown(core)
        store.openOptions("1")
        store.dismiss("1")
        runCurrent()
        // Closed, and another mention's sheet opened, before the answer.
        store.closeOptions()
        store.openOptions("2")
        core.gate!!.complete(Unit)
        advanceUntilIdle()
        assertEquals(MentionOptions("2"), store.state.value.options)
        // Only the open sheet's mention can be acted on.
        store.dismiss("1")
        advanceUntilIdle()
        assertEquals(listOf("1"), core.dismissed)
    }

    @Test
    fun anAnswerFromBeforeASignOutDoesNotTouchTheSameSheetAfterSigningBackIn() = runTest {
        val first = CompletableDeferred<Unit>()
        val core = FakeInbox().apply { rows = listOf(row("1")); gate = first; failure = CoreException.Failed("late") }
        val store = shown(core)
        store.openOptions("1")
        store.dismiss("1")
        runCurrent()
        // Signed out (the sheet closes), back in, and the same mention's Dismiss on its way again.
        store.refresh(signedIn = false, meId = null, counts = true, dms = true, notifications = true)
        assertNull(store.state.value.options)
        store.watch()
        store.refresh(signedIn = true, meId = "me", counts = true, dms = true, notifications = true)
        val second = CompletableDeferred<Unit>()
        core.gate = second
        store.openOptions("1")
        store.dismiss("1")
        runCurrent()
        // The first call's refusal answers now: it belongs to the old session, so the new sheet
        // stays busy with its own call.
        first.complete(Unit)
        advanceUntilIdle()
        assertEquals(MentionOptions("1", busy = MentionAction.Dismiss), store.state.value.options)
        core.failure = null
        second.complete(Unit)
        advanceUntilIdle()
        assertNull(store.state.value.options)
    }
}
