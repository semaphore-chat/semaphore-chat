// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import uniffi.semaphore.LoadState
import uniffi.semaphore.ErrorView
import uniffi.semaphore.CustomLinkView
import app.semaphorechat.android.screens.CustomLinkWords
import app.semaphorechat.android.screens.CustomLinkCardState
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

    // ----- the custom link ---------------------------------------------------------------------

    private val linkTexts = CustomLinkTexts(
        words = CustomLinkWords("Title", "Loading", "Failed", "Set", "Change it", "Name", "our-name", "Helper", "Save", "Copy", "Off?", "Off"),
        saved = "saved",
        turnedOff = "turned off",
        taken = "taken",
        takenCode = "CUSTOM_LINK_TAKEN",
        saveFailed = "save failed",
        turnOffFailed = "turn off failed",
    )

    private inner class FakeLink : CustomLinkBackend {
        var rights: CommunityRights? = CommunityRights(createInvite = true, updateCommunity = true)
        var state: LoadState = LoadState.Ready
        var supported = true
        var name: String? = null
        var saving = false
        var reads = 0
        val sets = mutableListOf<String>()
        var removes = 0
        var failure: CoreException? = null
        var gate: CompletableDeferred<Unit>? = null

        override fun texts() = linkTexts
        override fun rights(communityId: String) = rights
        override fun read(communityId: String): CustomLinkRead {
            reads++
            return CustomLinkRead(CustomLinkView(state, supported, name, name?.let(::link), 2u, false), saving)
        }
        override fun link(name: String) = "https://chat.example/#/join/$name"
        override fun note(allowsSignUp: Boolean) = "note"
        override fun joined(uses: UInt) = "$uses joined"
        override fun problem(name: String) = if (name.length < 3) "short" else null
        override fun changeWarning(old: String) = "$old stops"
        override fun turnOffText(name: String) = "$name goes"
        override suspend fun set(communityId: String, name: String) {
            sets += name
            gate?.await()
            failure?.let { throw it }
            this.name = name
        }
        override suspend fun remove(communityId: String) {
            removes++
            gate?.await()
            failure?.let { throw it }
            name = null
        }
    }

    private fun TestScope.linkStore(core: FakeLink) = CustomLinkStore("c1", core, this).apply { open() }
    private fun CustomLinkStore.shown() = model.value.model.card as CustomLinkCardState.Shown

    @Test
    fun theCardFollowsWhatCoreSaysAndWhatTheUserMayDo() = runTest {
        val core = FakeLink().apply { state = LoadState.Loading }
        val store = linkStore(core)
        assertEquals(CustomLinkCardState.Loading, store.model.value.model.card)
        core.state = LoadState.Failed(ErrorView("UNKNOWN", "no", false, null))
        store.read()
        assertEquals(CustomLinkCardState.Failed, store.model.value.model.card)
        core.state = LoadState.Ready
        store.read()
        assertEquals(CustomLinkCardState.Shown(null, null, "2 joined", "note", true), store.model.value.model.card)
        // Somebody else set it.
        core.name = "theirs"
        store.refresh(setOf(ViewKey.Invites("c1")), requested = false)
        assertEquals("https://chat.example/#/join/theirs", store.shown().link)
        // Only may invite: sees it, without Change; nothing at all once it is off.
        core.rights = CommunityRights(createInvite = true)
        store.read()
        assertEquals(false, store.shown().canEdit)
        core.name = null
        store.read()
        assertEquals(CustomLinkCardState.Hidden, store.model.value.model.card)
        // A server without custom links, and someone without the right: nothing, and no read.
        core.rights = CommunityRights(createInvite = true, updateCommunity = true)
        core.supported = false
        store.read()
        assertEquals(CustomLinkCardState.Hidden, store.model.value.model.card)
        val reads = core.reads
        core.rights = CommunityRights()
        store.read()
        assertEquals(CustomLinkCardState.Hidden, store.model.value.model.card)
        assertEquals(reads, core.reads)
    }

    @Test
    fun aNameIsLoweredCheckedAndSaved() = runTest {
        val core = FakeLink()
        val store = linkStore(core)
        store.edit()
        assertEquals("https://chat.example/#/join/our-name", store.model.value.model.sheet?.preview)
        assertEquals(false, store.model.value.model.sheet?.canSave)
        store.type("Ab")
        assertEquals("ab", store.model.value.model.sheet?.name)
        assertNull(store.model.value.model.sheet?.error)
        store.save()
        assertEquals("short", store.model.value.model.sheet?.error)
        store.type("Abc")
        assertNull(store.model.value.model.sheet?.error)
        store.save()
        assertEquals(true, store.model.value.model.sheet?.saving)
        store.save()
        store.closeSheet()
        assertEquals(true, store.model.value.model.sheet?.saving)
        advanceUntilIdle()
        assertEquals(listOf("abc"), core.sets)
        assertNull(store.model.value.model.sheet)
        assertEquals("saved", store.model.value.notice)
        assertEquals("abc", store.shown().name)
        store.noticeShown()
        assertNull(store.model.value.notice)
        store.edit()
        assertEquals("abc stops", store.model.value.model.sheet?.warning)
        assertEquals(false, store.model.value.model.sheet?.canSave)
    }

    @Test
    fun aTakenNameAndAServerErrorStayInTheSheet() = runTest {
        val core = FakeLink().apply { failure = CoreException.Refused("CUSTOM_LINK_TAKEN", "That name is taken.") }
        val store = linkStore(core)
        store.edit()
        store.type("gaming")
        store.save()
        advanceUntilIdle()
        assertEquals("taken", store.model.value.model.sheet?.error)
        assertNull(store.model.value.model.sheet?.failed)
        store.type("gaming2")
        assertNull(store.model.value.model.sheet?.error)
        core.failure = CoreException.Server("INTERNAL", 500u, "boom", true, null)
        store.save()
        advanceUntilIdle()
        assertEquals("save failed", store.model.value.model.sheet?.failed)
        assertNull(store.model.value.model.sheet?.error)
        assertEquals(false, store.model.value.model.sheet?.saving)
    }

    @Test
    fun aSaveAnsweredAfterTheSheetWentChangesNothing() = runTest {
        val core = FakeLink().apply { gate = CompletableDeferred() }
        val store = linkStore(core)
        store.edit()
        store.type("gaming")
        store.save()
        runCurrent()
        // The right goes (the same as leaving: the sheet that asked is gone), then comes back.
        core.rights = CommunityRights(createInvite = true)
        store.read()
        assertNull(store.model.value.model.sheet)
        core.rights = CommunityRights(createInvite = true, updateCommunity = true)
        store.read()
        store.edit()
        core.gate?.complete(Unit)
        advanceUntilIdle()
        assertEquals("", store.model.value.model.sheet?.name)
        assertNull(store.model.value.notice)
    }

    @Test
    fun anEarlierSaveStillRunningHoldsTheButton() = runTest {
        val core = FakeLink().apply { saving = true }
        val store = linkStore(core)
        store.edit()
        store.type("gaming")
        assertEquals(true, store.model.value.model.sheet?.saving)
        store.save()
        advanceUntilIdle()
        assertTrue(core.sets.isEmpty())
    }

    @Test
    fun aPageOffScreenReadsNothingAndItsReturnDropsAnOldNotice() = runTest {
        val core = FakeLink().apply { gate = CompletableDeferred() }
        val store = linkStore(core)
        store.edit()
        store.type("gaming")
        store.save()
        runCurrent()
        store.hide()
        val reads = core.reads
        core.gate?.complete(Unit)
        advanceUntilIdle()
        store.refresh(emptySet(), requested = true)
        assertEquals(reads, core.reads)
        store.open()
        assertNull(store.model.value.notice)
        assertEquals("gaming", store.shown().name)
    }

    @Test
    fun turningOffAsksFirstAndKeepsAFailureInTheQuestion() = runTest {
        val core = FakeLink().apply { name = "gaming" }
        val store = linkStore(core)
        store.askTurnOff()
        assertEquals("gaming goes", store.model.value.model.turnOff?.text)
        store.cancelTurnOff()
        assertNull(store.model.value.model.turnOff)
        core.failure = CoreException.Failed("no")
        store.askTurnOff()
        store.confirmTurnOff()
        advanceUntilIdle()
        assertEquals("turn off failed", store.model.value.model.turnOff?.error)
        core.failure = null
        core.gate = CompletableDeferred()
        store.confirmTurnOff()
        store.confirmTurnOff()
        store.cancelTurnOff()
        assertEquals(true, store.model.value.model.turnOff?.busy)
        core.gate?.complete(Unit)
        advanceUntilIdle()
        assertEquals(2, core.removes)
        assertNull(store.model.value.model.turnOff)
        assertEquals("turned off", store.model.value.notice)
        assertNull(store.shown().name)
    }

    @Test
    fun typingWaitsForTheSheetsOwnSaveNotAnEarlierOne() = runTest {
        val core = FakeLink().apply { gate = CompletableDeferred() }
        val store = linkStore(core)
        store.edit()
        store.type("gaming")
        store.save()
        runCurrent()
        store.type("gaming2")
        assertEquals("gaming", store.model.value.model.sheet?.name)
        assertEquals(true, store.model.value.model.sheet?.sending)
        core.gate?.complete(Unit)
        advanceUntilIdle()
        core.saving = true
        store.read()
        store.edit()
        store.type("other")
        assertEquals("other", store.model.value.model.sheet?.name)
        assertEquals(true, store.model.value.model.sheet?.saving)
        assertEquals(false, store.model.value.model.sheet?.sending)
    }

    @Test
    fun onlyABurstThatCanChangeTheCardReadsIt() = runTest {
        val core = FakeLink()
        val store = linkStore(core)
        fun readsFor(view: ViewKey): Int {
            val before = core.reads
            store.refresh(setOf(view), requested = false)
            return core.reads - before
        }
        assertEquals(0, readsFor(ViewKey.Invites("c2")))
        assertEquals(0, readsFor(ViewKey.CommunityPermissions("c2")))
        assertEquals(1, readsFor(ViewKey.Invites("c1")))
        assertEquals(1, readsFor(ViewKey.CommunityPermissions("c1")))
    }

    @Test
    fun someoneWhoMayNotEditIsAskedNothing() = runTest {
        val core = FakeLink().apply {
            rights = CommunityRights(createInvite = true)
            name = "gaming"
        }
        val store = linkStore(core)
        store.edit()
        assertNull(store.model.value.model.sheet)
        store.askTurnOff()
        assertNull(store.model.value.model.turnOff)
    }

    @Test
    fun rightsNotReadYetKeepTheSheetButSendNothing() = runTest {
        val core = FakeLink()
        val store = linkStore(core)
        store.edit()
        store.type("gaming")
        core.rights = null
        store.read()
        assertEquals("gaming", store.model.value.model.sheet?.name)
        store.save()
        advanceUntilIdle()
        assertTrue(core.sets.isEmpty())
    }

    @Test
    fun rightsNotReadYetKeepTheQuestionButTurnNothingOff() = runTest {
        val core = FakeLink().apply { name = "gaming" }
        val store = linkStore(core)
        store.askTurnOff()
        core.rights = null
        store.read()
        assertEquals("gaming goes", store.model.value.model.turnOff?.text)
        store.confirmTurnOff()
        advanceUntilIdle()
        assertEquals(0, core.removes)
    }

    @Test
    fun aTurnOffAnsweredAfterTheQuestionWentChangesNothing() = runTest {
        val core = FakeLink().apply {
            name = "gaming"
            gate = CompletableDeferred()
        }
        val store = linkStore(core)
        store.askTurnOff()
        store.confirmTurnOff()
        runCurrent()
        core.rights = CommunityRights(createInvite = true)
        store.read()
        assertNull(store.model.value.model.turnOff)
        core.rights = CommunityRights(createInvite = true, updateCommunity = true)
        store.read()
        store.askTurnOff()
        core.gate?.complete(Unit)
        advanceUntilIdle()
        assertEquals("gaming goes", store.model.value.model.turnOff?.text)
        assertNull(store.model.value.notice)
    }
}
