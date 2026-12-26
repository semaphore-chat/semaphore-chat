// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import app.semaphorechat.android.kit.Presence
import app.semaphorechat.android.screens.Relation
import app.semaphorechat.android.screens.FriendConfirm
import app.semaphorechat.android.screens.FriendsTab
import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.SearchStatus
import app.semaphorechat.android.screens.presenceOf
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
import uniffi.semaphore.BlockedRow
import uniffi.semaphore.ErrorView
import uniffi.semaphore.CoreException
import uniffi.semaphore.FriendRequestRow
import uniffi.semaphore.FriendRow
import uniffi.semaphore.FriendsView
import uniffi.semaphore.LoadState
import uniffi.semaphore.UserView

/** The friends store over a fake core: what it reads, when, and what each action calls. */
@OptIn(ExperimentalCoroutinesApi::class)
class FriendsStoreTest {
    private class FakeFriends : FriendsBackend {
        var view = FriendsView(LoadState.Ready, emptyList(), emptyList(), emptyList(), emptyList())
        var reads = 0
        val calls = mutableListOf<String>()
        val searches = mutableListOf<String>()
        var fails = false
        var gate: CompletableDeferred<Unit>? = null
        var users = listOf(user("u-ava", "ava", "Ava"), user("u-sam", "sam"))

        override fun friends(): FriendsView {
            reads++
            return view
        }

        override suspend fun search(query: String, limit: UInt): List<UserView> {
            searches += query
            if (fails) throw CoreException.Server("CLIENT_UNREACHABLE", 0u, "offline", false, null)
            return users.filter { it.username.contains(query) }
        }

        private suspend fun call(name: String) {
            calls += name
            gate?.await()
            if (fails) throw CoreException.Server("FORBIDDEN", 403u, "no", false, null)
        }

        override suspend fun send(userId: String) = call("send $userId")
        override suspend fun accept(friendshipId: String) = call("accept $friendshipId")
        override suspend fun decline(friendshipId: String) = call("decline $friendshipId")
        override suspend fun cancel(friendshipId: String) = call("cancel $friendshipId")
        override suspend fun remove(friendshipId: String) = call("remove $friendshipId")
        override suspend fun block(userId: String) = call("block $userId")
        override suspend fun unblock(userId: String) = call("unblock $userId")
    }

    private companion object {
        fun user(id: String, username: String, displayName: String? = null) = UserView(id, username, displayName, null)
        val AVA = user("u-ava", "ava", "Ava")
        val SAM = user("u-sam", "sam")
        val NOOR = user("u-noor", "noor")
        val VIEW = FriendsView(
            LoadState.Ready,
            listOf(FriendRow("f-ava", AVA, true, true, "here", null, false)),
            listOf(FriendRequestRow("r-sam", SAM, 0, false)),
            emptyList(),
            listOf(BlockedRow(NOOR, false)),
        )
    }

    private fun TestScope.store(backend: FakeFriends) = FriendsStore(backend, this)

    @Test
    fun nothingIsReadUntilSomethingShowsFriends() = runTest {
        val backend = FakeFriends().apply { view = VIEW }
        val store = store(backend)
        store.refresh(signedIn = true, changed = true)
        assertEquals(0, backend.reads)
        assertNull(store.summary)
        assertTrue(store.watch())
        assertFalse("only the first watch asks for a read", store.watch())
        store.refresh(signedIn = true, changed = true)
        assertEquals(1, backend.reads)
        // A burst that changed something else reads nothing.
        store.refresh(signedIn = true, changed = false)
        assertEquals(1, backend.reads)
        val data = (store.model.value.data as Load.Ready).value
        assertEquals("Ava", data.friends.single().person.name)
        assertTrue("idle is still online", data.friends.single().online)
        assertTrue(data.friends.single().idle)
        assertEquals(Presence.Away, presenceOf(data.friends.single().online, data.friends.single().idle))
        assertEquals("sam", data.incoming.single().person.name)
        assertEquals("u-noor", data.blocked.single().person.id)
        assertEquals(1, store.summary?.online)
        assertEquals(1, store.summary?.incoming)
    }

    @Test
    fun theListAndTheRelationsAreCores() = runTest {
        val backend = FakeFriends().apply { view = VIEW }
        val store = store(backend)
        store.watch()
        store.refresh(signedIn = true, changed = true)
        val data = (store.model.value.data as Load.Ready).value
        assertEquals(Relation.Friends("f-ava"), data.relations["u-ava"])
        assertEquals(Relation.Received("r-sam"), data.relations["u-sam"])
        assertEquals(Relation.Blocked, data.relations["u-noor"])
        store.setTab(FriendsTab.Pending)
        store.setQuery("zz")
        assertTrue(store.model.value.shown.incoming.isEmpty())
        store.setQuery("SA")
        assertEquals("r-sam", store.model.value.shown.incoming.single().friendshipId)
    }

    @Test
    fun onlineWithNoFriendsAtAllShowsAllsEmptyState() = runTest {
        val backend = FakeFriends().apply { view = VIEW.copy(friends = emptyList()) }
        val store = store(backend)
        store.watch()
        store.refresh(signedIn = true, changed = true)
        assertEquals(FriendsTab.All, store.model.value.emptyFace)
        store.setTab(FriendsTab.Blocked)
        assertEquals(FriendsTab.Blocked, store.model.value.emptyFace)
        backend.view = VIEW
        store.setTab(FriendsTab.Online)
        store.refresh(signedIn = true, changed = true)
        assertEquals(FriendsTab.Online, store.model.value.emptyFace)
    }

    @Test
    fun aFailedFirstReadIsAFailureButRowsWinOverALaterOne() = runTest {
        val failed = LoadState.Failed(ErrorView("SERVER_ERROR", "Service Unavailable (503)", true, null))
        val backend = FakeFriends().apply { view = FriendsView(failed, emptyList(), emptyList(), emptyList(), emptyList()) }
        val store = store(backend)
        store.watch()
        store.refresh(signedIn = true, changed = true)
        assertTrue(store.model.value.data is Load.Failed)
        backend.view = VIEW.copy(state = failed)
        store.refresh(signedIn = true, changed = true)
        assertTrue(store.model.value.data is Load.Ready)
        backend.view = VIEW.copy(state = LoadState.Loading, friends = emptyList(), incoming = emptyList(), blocked = emptyList())
        store.refresh(signedIn = true, changed = true)
        assertEquals(Load.Loading, store.model.value.data)
    }

    @Test
    fun signingOutClearsEverythingAndStopsReading() = runTest {
        val backend = FakeFriends().apply { view = VIEW }
        val store = store(backend)
        store.watch()
        store.refresh(signedIn = true, changed = true)
        store.setTab(FriendsTab.Blocked)
        store.refresh(signedIn = false, changed = true)
        assertEquals(Load.Loading, store.model.value.data)
        assertEquals(FriendsTab.Online, store.model.value.tab)
        store.refresh(signedIn = true, changed = true)
        assertEquals("not watched any more", 1, backend.reads)
    }

    @Test
    fun eachActionCallsCoreAndARefusalSaysSo() = runTest {
        val backend = FakeFriends()
        val store = store(backend)
        store.accept("r1")
        store.decline("r2")
        store.cancel("r3")
        store.unblock("u-noor")
        store.send("u-sam")
        advanceUntilIdle()
        assertEquals(listOf("accept r1", "decline r2", "cancel r3", "unblock u-noor", "send u-sam"), backend.calls)
        assertNull(store.model.value.error)
        backend.fails = true
        store.accept("r1")
        advanceUntilIdle()
        assertTrue(store.model.value.error!!.isNotBlank())
        store.dismissError()
        assertNull(store.model.value.error)
    }

    @Test
    fun aRefusedUnblockFromTheDmNoticeSaysSoInItsOwnWords() = runTest {
        val backend = FakeFriends().apply { fails = true }
        val store = store(backend)
        var line: String? = null
        store.unblock("u-sam", onRefused = { line = it })
        advanceUntilIdle()
        assertEquals(listOf("unblock u-sam"), backend.calls)
        // The chat's problem line, in words about the unblock: the generic server fallback is not.
        assertEquals("Couldn't unblock. Try again.", line)
        assertNull("not the Friends screen's", store.model.value.error)
        assertNull("not a profile's", store.profileError.value)
    }

    @Test
    fun aRefusalOnAProfileShowsOnThatProfileOnly() = runTest {
        val backend = FakeFriends().apply { fails = true }
        val store = store(backend)
        store.send("u-sam", fromProfile = true)
        advanceUntilIdle()
        assertEquals("u-sam", store.profileError.value?.userId)
        assertNull("not the Friends screen's", store.model.value.error)
        assertNull("not the add search's", store.add.value.error)
        store.clearProfileError("u-ava")
        assertEquals("another profile opening leaves it", "u-sam", store.profileError.value?.userId)
        store.clearProfileError("u-sam")
        assertNull(store.profileError.value)

        store.accept("r-sam", profile = "u-sam")
        advanceUntilIdle()
        assertEquals("u-sam", store.profileError.value?.userId)
        store.accept("r-ava")
        advanceUntilIdle()
        assertTrue("the screen's refusal is the screen's", store.model.value.error!!.isNotBlank())
        assertEquals("and leaves the profile's", "u-sam", store.profileError.value?.userId)
        store.unblock("u-noor", fromProfile = true)
        advanceUntilIdle()
        assertEquals("u-noor", store.profileError.value?.userId)
    }

    @Test
    fun signingOutDropsWhatActionsOnTheirWayAnswer() = runTest {
        val backend = FakeFriends().apply { gate = CompletableDeferred(); fails = true }
        val store = store(backend)
        store.ask(FriendConfirm.Block("u-sam", "sam"))
        store.confirm()
        store.accept("r1")
        store.send("u-ava", fromProfile = true)
        store.send("u-noor")
        runCurrent()
        assertTrue(store.confirm.value.working)
        store.refresh(signedIn = false, changed = true)
        backend.gate!!.complete(Unit)
        advanceUntilIdle()
        assertNull("no dialog in the next session", store.confirm.value.confirm)
        assertNull(store.model.value.error)
        assertNull(store.profileError.value)
        assertNull(store.add.value.error)
        assertTrue(store.add.value.sending.isEmpty())
    }

    @Test
    fun anActionAnsweringAfterSignOutWritesNothingEvenIfItRan() = runTest {
        // A call that ignores cancellation still lands in the old session: its answer is dropped.
        val gate = CompletableDeferred<Unit>()
        val backend = object : FriendsBackend by FakeFriends() {
            override suspend fun block(userId: String) {
                kotlinx.coroutines.withContext(kotlinx.coroutines.NonCancellable) { gate.await() }
                throw CoreException.Server("FORBIDDEN", 403u, "no", false, null)
            }
        }
        val store = FriendsStore(backend, this)
        store.ask(FriendConfirm.Block("u-sam", "sam"))
        store.confirm()
        runCurrent()
        store.refresh(signedIn = false, changed = true)
        gate.complete(Unit)
        advanceUntilIdle()
        assertNull(store.confirm.value.confirm)
    }

    @Test
    fun addingSpinsItsRowUntilTheServerAnswers() = runTest {
        val backend = FakeFriends().apply { gate = CompletableDeferred() }
        val store = store(backend)
        store.send("u-sam")
        store.send("u-sam")
        runCurrent()
        assertEquals(setOf("u-sam"), store.add.value.sending)
        assertEquals("a second press asks nothing more", listOf("send u-sam"), backend.calls)
        backend.gate!!.complete(Unit)
        advanceUntilIdle()
        assertTrue(store.add.value.sending.isEmpty())
    }

    @Test
    fun removeAndBlockAskFirstAndCloseOnceDone() = runTest {
        val backend = FakeFriends()
        val store = store(backend)
        store.ask(FriendConfirm.Remove("f-ava", "Ava"))
        assertEquals(FriendConfirm.Remove("f-ava", "Ava"), store.confirm.value.confirm)
        store.cancelConfirm()
        assertNull(store.confirm.value.confirm)
        assertTrue("cancelled: nothing asked of core", backend.calls.isEmpty())

        store.ask(FriendConfirm.Block("u-sam", "sam"))
        store.confirm()
        advanceUntilIdle()
        assertEquals(listOf("block u-sam"), backend.calls)
        assertNull(store.confirm.value.confirm)

        backend.fails = true
        store.ask(FriendConfirm.Remove("f-ava", "Ava"))
        store.confirm()
        advanceUntilIdle()
        assertEquals("a refusal keeps the dialog", FriendConfirm.Remove("f-ava", "Ava"), store.confirm.value.confirm)
        assertFalse(store.confirm.value.working)
        assertTrue(store.confirm.value.error!!.isNotBlank())
    }

    @Test
    fun theAddSearchWaitsForQuietAndDropsAnOlderAnswer() = runTest {
        val backend = FakeFriends()
        val store = store(backend)
        store.setAddQuery("a")
        assertEquals(SearchStatus.Loading, store.add.value.status)
        advanceTimeBy(200)
        store.setAddQuery("av")
        advanceTimeBy(SEARCH_DEBOUNCE_MS)
        runCurrent()
        assertEquals(listOf("av"), backend.searches)
        assertEquals(SearchStatus.Ready, store.add.value.status)
        assertEquals(listOf("u-ava"), store.add.value.people.map { it.id })
        store.setAddQuery("  ")
        assertEquals(SearchStatus.Idle, store.add.value.status)
        backend.fails = true
        store.setAddQuery("sam")
        advanceUntilIdle()
        assertEquals(SearchStatus.Error, store.add.value.status)
        backend.fails = false
        store.retryAdd()
        advanceUntilIdle()
        assertEquals(listOf("u-sam"), store.add.value.people.map { it.id })
        store.closeAdd()
        assertEquals("", store.add.value.query)
    }
}
