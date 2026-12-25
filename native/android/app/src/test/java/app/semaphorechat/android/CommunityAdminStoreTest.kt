// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import app.semaphorechat.android.screens.CommunityRights
import app.semaphorechat.android.screens.InviteItem
import app.semaphorechat.android.screens.InviteLinkState
import app.semaphorechat.android.screens.InviteMaxUses
import app.semaphorechat.android.screens.InviteOptions
import app.semaphorechat.android.screens.Load
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger
import java.util.concurrent.atomic.AtomicReference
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
import uniffi.semaphore.CommunityPatch
import uniffi.semaphore.CoreException
import uniffi.semaphore.InviteDraft
import uniffi.semaphore.ViewKey

/** A community's menu-and-settings store over a fake core: rights, the list, Invite people and delete. */
@OptIn(ExperimentalCoroutinesApi::class)
class CommunityAdminStoreTest {
    private val day = 24 * 60 * 60 * 1000L
    private val now = 1_800_000_000_000L

    private inner class FakeBackend : CommunityAdminBackend {
        var rights: CommunityRights? = CommunityRights(createInvite = true)
        var invites: Load<List<InviteItem>> = Load.Ready(emptyList())
        var invitesRead = 0
        val created = mutableListOf<InviteDraft>()
        var createFails = false
        var createGate: CompletableDeferred<Unit>? = null
        /** While set, each create waits for its own answer here: true fails it. */
        var answers: MutableList<CompletableDeferred<Boolean>>? = null
        val deleted = mutableListOf<String>()
        var deleteFails = false
        var held = false
        private val heldCalls = AtomicInteger(0)
        val firstHeld = CountDownLatch(1)
        val releaseHeld = CountDownLatch(1)
        val secondHeld = CountDownLatch(1)

        override fun rights(communityId: String) = rights
        override fun invites(communityId: String): Load<List<InviteItem>> {
            invitesRead++
            if (!held) return invites
            return when (heldCalls.incrementAndGet()) {
                1 -> {
                    firstHeld.countDown()
                    if (!releaseHeld.await(HOLD_RELEASE_SECONDS, TimeUnit.SECONDS)) {
                        throw AssertionError("the held read was never released")
                    }
                    Load.Loading
                }
                2 -> {
                    secondHeld.countDown()
                    invites
                }
                else -> invites
            }
        }
        override suspend fun createInvite(communityId: String, draft: InviteDraft): String {
            createGate?.await()
            val fails = answers?.let { CompletableDeferred<Boolean>().also(it::add).await() } ?: false
            if (createFails || fails) throw CoreException.Server("FORBIDDEN", 403u, "Missing permissions", false, null)
            created += draft
            return "new${created.size}"
        }
        override suspend fun deleteInvite(communityId: String, code: String) {
            if (deleteFails) throw CoreException.Failed("Service Unavailable (503)")
            deleted += code
        }
        override fun inviteLink(code: String) = "https://chat.example/#/join/$code"
        override fun now() = now
        override fun overview(communityId: String): Load<SavedOverview> = Load.Loading
        override fun overviewUpload(communityId: String): OverviewUpload? = null
        override suspend fun updateCommunity(communityId: String, patch: CommunityPatch) = Unit
        override suspend fun deleteCommunity(communityId: String) = Unit
    }

    private fun mine(code: String, createdAt: Long = now - day) =
        InviteItem(code, 1, 10, createdAt + 7 * day, false, createdAt, "Me", mine = true, deletable = true)

    @Test
    fun theListIsReadOnlyWithCreateInvite() = runTest {
        val core = FakeBackend().apply { rights = CommunityRights() }
        val store = CommunityAdminStore("c1", core, this)
        store.read()
        assertEquals(0, core.invitesRead)
        assertEquals(Load.Loading, store.model.value.invites)
        core.rights = null
        store.read()
        assertEquals(0, core.invitesRead)
        assertNull(store.model.value.rights)
        core.rights = CommunityRights(createInvite = true)
        store.refresh(setOf(ViewKey.CommunityPermissions("c1")), requested = false)
        assertEquals(1, core.invitesRead)
        assertEquals(Load.Ready(emptyList<InviteItem>()), store.model.value.invites)
    }

    @Test
    fun reReadsOnlyForItsOwnViews() = runTest {
        val core = FakeBackend()
        val store = CommunityAdminStore("c1", core, this)
        store.read()
        store.refresh(setOf(ViewKey.Invites("c2"), ViewKey.CommunityPermissions("c2"), ViewKey.Rail), requested = false)
        assertEquals(1, core.invitesRead)
        store.refresh(setOf(ViewKey.Invites("c1")), requested = false)
        store.refresh(emptySet(), requested = true)
        assertEquals(3, core.invitesRead)
    }

    @Test
    fun invitePeopleReusesMyGoodDefaultLink() = runTest {
        val core = FakeBackend().apply { invites = Load.Ready(listOf(mine("old", now - 2 * day), mine("keep"))) }
        val store = CommunityAdminStore("c1", core, this)
        store.read()
        store.openSheet("Lumen")
        advanceUntilIdle()
        assertEquals(InviteLinkState.Ready("keep", "https://chat.example/#/join/keep", InviteOptions()), store.model.value.sheet?.link)
        assertTrue(core.created.isEmpty())
    }

    @Test
    fun invitePeopleWaitsForTheListThenMakesOneWithTheDefaults() = runTest {
        val core = FakeBackend().apply { invites = Load.Loading }
        val store = CommunityAdminStore("c1", core, this)
        store.read()
        store.openSheet("Lumen")
        advanceUntilIdle()
        assertTrue(core.created.isEmpty())
        assertEquals(InviteLinkState.Making, store.model.value.sheet?.link)
        // The list arrives with nothing to reuse: one link, 7 days and 10 uses.
        core.invites = Load.Ready(listOf(mine("other").copy(mine = false)))
        store.refresh(setOf(ViewKey.Invites("c1")), requested = false)
        store.refresh(setOf(ViewKey.Invites("c1")), requested = false)
        advanceUntilIdle()
        assertEquals(listOf(InviteDraft(10u, now + 7 * day)), core.created)
        assertEquals("new1", (store.model.value.sheet?.link as InviteLinkState.Ready).code)
    }

    @Test
    fun aFailedListStillMakesALink() = runTest {
        val core = FakeBackend().apply { invites = Load.Failed("Couldn't load") }
        val store = CommunityAdminStore("c1", core, this)
        store.read()
        store.openSheet("Lumen")
        advanceUntilIdle()
        assertEquals(1, core.created.size)
    }

    @Test
    fun aRefusedFirstLinkSaysWhyAndTriesAgain() = runTest {
        val core = FakeBackend().apply { createFails = true }
        val store = CommunityAdminStore("c1", core, this)
        store.read()
        store.openSheet("Lumen")
        advanceUntilIdle()
        val failed = store.model.value.sheet?.link as InviteLinkState.Failed
        assertTrue(failed.message, failed.message.contains("Missing permissions"))
        core.createFails = false
        store.retrySheet()
        advanceUntilIdle()
        assertEquals("new1", (store.model.value.sheet?.link as InviteLinkState.Ready).code)
    }

    @Test
    fun aNewLinkForChangedOptionsKeepsTheShownOneUntilItLands() = runTest {
        val core = FakeBackend()
        val store = CommunityAdminStore("c1", core, this)
        store.read()
        store.openSheet("Lumen")
        advanceUntilIdle()
        val options = InviteOptions(maxUses = InviteMaxUses.NoLimit)
        store.setOptions(options)
        assertTrue(store.model.value.sheet!!.changed)
        core.createGate = CompletableDeferred()
        store.createNew()
        store.createNew()
        runCurrent()
        assertEquals("new1", (store.model.value.sheet?.link as InviteLinkState.Ready).code)
        assertTrue(store.model.value.sheet!!.making)
        core.createFails = true
        core.createGate!!.complete(Unit)
        advanceUntilIdle()
        // Refused: the shown link stays, with why.
        assertEquals("new1", (store.model.value.sheet?.link as InviteLinkState.Ready).code)
        assertTrue(store.model.value.sheet?.error != null)
        core.createFails = false
        store.createNew()
        advanceUntilIdle()
        val ready = store.model.value.sheet?.link as InviteLinkState.Ready
        assertEquals("new2", ready.code)
        assertEquals(options, ready.options)
        assertEquals(InviteDraft(null, now + 7 * day), core.created.last())
        assertTrue(!store.model.value.sheet!!.changed)
    }

    @Test
    fun closingTheSheetDropsALateLink() = runTest {
        val core = FakeBackend().apply { createGate = CompletableDeferred() }
        val store = CommunityAdminStore("c1", core, this)
        store.read()
        store.openSheet("Lumen")
        runCurrent()
        store.closeSheet()
        core.createGate!!.complete(Unit)
        advanceUntilIdle()
        assertNull(store.model.value.sheet)
    }

    /** A link shown, then Create new link left on its way, the sheet closed and opened again. */
    private fun TestScope.reopenedWhileANewLinkIsOnItsWay(core: FakeBackend): CommunityAdminStore {
        val store = CommunityAdminStore("c1", core, this)
        store.read()
        store.openSheet("Lumen")
        advanceUntilIdle()
        store.setOptions(InviteOptions(maxUses = InviteMaxUses.NoLimit))
        core.answers = mutableListOf()
        store.createNew()
        runCurrent()
        store.closeSheet()
        store.openSheet("Lumen")
        runCurrent()
        // The reopened sheet asked for its own link; the old request doesn't hold it up.
        assertEquals(2, core.answers!!.size)
        assertEquals(InviteLinkState.Making, store.model.value.sheet?.link)
        return store
    }

    @Test
    fun aReopenedSheetIgnoresTheOldRequestsFailure() = runTest {
        val core = FakeBackend()
        val store = reopenedWhileANewLinkIsOnItsWay(core)
        core.answers!![0].complete(true)
        runCurrent()
        assertEquals(InviteLinkState.Making, store.model.value.sheet?.link)
        assertNull(store.model.value.sheet?.error)
        core.answers!![1].complete(false)
        advanceUntilIdle()
        val ready = store.model.value.sheet?.link as InviteLinkState.Ready
        assertEquals(InviteOptions(), ready.options)
        assertTrue(!store.model.value.sheet!!.making)
        assertTrue(!store.model.value.sheet!!.changed)
    }

    @Test
    fun aReopenedSheetIgnoresTheOldRequestsLink() = runTest {
        val core = FakeBackend()
        val store = reopenedWhileANewLinkIsOnItsWay(core)
        core.answers!![0].complete(false)
        runCurrent()
        // The old request's no-limit link doesn't land in the reopened sheet.
        assertEquals(InviteLinkState.Making, store.model.value.sheet?.link)
        assertEquals(InviteDraft(null, now + 7 * day), core.created.last())
        core.answers!![1].complete(false)
        advanceUntilIdle()
        val ready = store.model.value.sheet?.link as InviteLinkState.Ready
        assertEquals("new3", ready.code)
        assertEquals(InviteOptions(), ready.options)
        assertEquals(InviteDraft(10u, now + 7 * day), core.created.last())
        // A burst after it lands makes nothing more.
        store.read()
        advanceUntilIdle()
        assertEquals(3, core.created.size)
    }

    @Test
    fun deleteRunsOnceAndReportsARefusal() = runTest {
        val core = FakeBackend()
        val store = CommunityAdminStore("c1", core, this)
        var done = 0
        core.deleteFails = true
        store.delete("a") { done++ }
        advanceUntilIdle()
        assertEquals(0, done)
        assertTrue(store.model.value.deleteError != null)
        core.deleteFails = false
        store.delete("a") { done++ }
        store.delete("a") { done++ }
        advanceUntilIdle()
        assertEquals(1, done)
        assertEquals(listOf("a"), core.deleted)
        assertNull(store.model.value.deleteError)
        assertNull(store.model.value.deleting)
    }

    /** Without the read lock the second read stores Ready first, then the stale Loading overwrites it. */
    private fun aLateReadDoesNotOverwriteANewerOne(
        core: FakeBackend,
        snapshotReady: () -> Boolean,
        firstRead: () -> Unit,
        secondRead: () -> Unit,
    ) {
        val firstFailure = AtomicReference<Throwable?>()
        val secondFailure = AtomicReference<Throwable?>()
        val first = Thread({
            try {
                firstRead()
            } catch (failure: Throwable) {
                firstFailure.set(failure)
            }
        }, "community-admin-first-read")
        val second = Thread({
            try {
                secondRead()
            } catch (failure: Throwable) {
                secondFailure.set(failure)
            }
        }, "community-admin-second-read")
        try {
            first.start()
            assertTrue(
                "the first read never took its Loading snapshot",
                core.firstHeld.await(HOLD_RELEASE_SECONDS, TimeUnit.SECONDS),
            )
            second.start()
            if (core.secondHeld.await(SECOND_READ_WAIT_MS, TimeUnit.MILLISECONDS)) {
                second.join(HOLD_RELEASE_SECONDS * 1000)
                assertFalse("the second read did not finish", second.isAlive)
            }
        } finally {
            core.releaseHeld.countDown()
        }
        first.join(HOLD_RELEASE_SECONDS * 1000)
        assertFalse("the first read did not finish", first.isAlive)
        second.join(HOLD_RELEASE_SECONDS * 1000)
        assertFalse("the second read did not finish", second.isAlive)
        firstFailure.get()?.let { throw AssertionError("the first read failed", it) }
        secondFailure.get()?.let { throw AssertionError("the second read failed", it) }
        assertTrue("the older Loading snapshot overwrote the newer Ready one", snapshotReady())
    }

    @Test
    fun aLateReadDoesNotOverwriteANewerOne() = runTest {
        val core = FakeBackend().apply { held = true }
        val store = CommunityAdminStore("c1", core, this)
        aLateReadDoesNotOverwriteANewerOne(
            core,
            { store.model.value.invites is Load.Ready },
            { store.read() },
            { store.refresh(emptySet(), requested = true) },
        )
    }

    private companion object {
        const val HOLD_RELEASE_SECONDS = 10L
        const val SECOND_READ_WAIT_MS = 500L
    }
}
