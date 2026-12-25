// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import app.semaphorechat.android.kit.TriStateValue
import app.semaphorechat.android.screens.ChannelAdminItem
import app.semaphorechat.android.screens.ChannelPermissionsText
import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.PresetCard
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
import org.junit.Assume.assumeTrue
import org.junit.Before
import org.junit.Test
import uniffi.semaphore.AccessBase
import uniffi.semaphore.AccessDraft
import uniffi.semaphore.AccessMatrix
import uniffi.semaphore.AccessPreview
import uniffi.semaphore.AccessTexts
import uniffi.semaphore.ChannelOverwritesView
import uniffi.semaphore.ChannelPreset
import uniffi.semaphore.CoreException
import uniffi.semaphore.DetectedPreset
import uniffi.semaphore.LoadState
import uniffi.semaphore.OverrideState
import uniffi.semaphore.OverwriteRow
import uniffi.semaphore.OverwriteTarget
import uniffi.semaphore.OverwriteRoleOption
import uniffi.semaphore.PresetAccess
import uniffi.semaphore.ViewKey

/**
 * A channel's Permissions over a fake core: what the store does with the draft. The rules
 * themselves are core's (ChannelPermissionsCoreJvmTest runs the store over the real one).
 */
@OptIn(ExperimentalCoroutinesApi::class)
class ChannelPermissionsStoreTest {
    private class FakeBackend : ChannelPermissionsBackend {
        var editable = true
        var missing = emptyList<String>()
        var revision = 1
        var storedPreset = ChannelPreset.NORMAL
        var storedPrivate = false
        var load: LoadState = LoadState.Ready
        var roleLoading = false
        var rereading = false
        var fails: CoreException? = null
        var gate: CompletableDeferred<Unit>? = null
        val saves = mutableListOf<AccessDraft>()
        var retries = 0
        var storedRows = emptyList<OverwriteRow>()

        /** Core can't judge a draft (a role arrived between the reads). */
        var unknown = false
        var targets = mutableListOf<String?>()

        fun base() = AccessBase(
            "rev-$revision", storedPrivate, storedPrivate, storedRows,
            DetectedPreset(storedPreset, emptyList(), true), storedPreset,
        )

        fun stored() = AccessDraft("c1", storedPreset, emptyList(), true, emptyList(), null, null, base())

        override fun read(communityId: String, channelId: String): PermissionsRead {
            val roles = listOf(
                OverwriteRoleOption("member", "Member", 3, true),
                OverwriteRoleOption("admin", "Admin", 1, false),
                OverwriteRoleOption("mods", "Mods", 2, true),
            )
            val view = ChannelOverwritesView(
                load, "c1", storedPreset, emptyList(), editable, roles, DetectedPreset(storedPreset, emptyList(), true),
                listOf(PresetAccess(ChannelPreset.READ_ONLY, missing)), listOf("mods"), "rev-$revision",
                uniffi.semaphore.AdminOp(false, null, null, null, emptyList(), emptyList()), rereading, null, storedPrivate, true, false,
            )
            val shown = when (val state = load) {
                is LoadState.Failed -> Load.Failed(state.error.message)
                LoadState.Loading -> Load.Loading
                LoadState.Ready -> Load.Ready(view)
            }
            return PermissionsRead(shown, stored().takeIf { load == LoadState.Ready }, roleLoading, rereading)
        }

        override fun texts() = AccessTexts("Nothing left.", "A new role is still loading.", "Channel only.", "Permissions only.")

        private fun dirty(draft: AccessDraft) = draft.preset != draft.base.detected.preset ||
            (draft.isPrivate ?: draft.base.isPrivate) != draft.base.isPrivate || draft.rows != null || draft.view.isNotEmpty()

        override fun preview(draft: AccessDraft) = if (unknown) null else AccessPreview(
            draft.preset, emptyList(), emptyList(), dirty(draft), draft.isPrivate ?: draft.base.isPrivate,
            draft.isPrivate != null, false, true, emptyList(), emptyList(), emptyList(), false, emptyList(), null,
        )

        override fun matrix(draft: AccessDraft, roleId: String?): AccessMatrix? {
            if (unknown) return null
            targets += roleId
            return AccessMatrix(roleId.takeIf { it != "gone" }, emptyList(), false, false)
        }

        // Theirs, with what was chosen over the old base on top.
        override fun rebase(draft: AccessDraft) = stored().copy(
            preset = if (draft.preset != draft.base.detected.preset) draft.preset else storedPreset,
            isPrivate = draft.isPrivate?.takeIf { it != storedPrivate },
        )

        override fun setOverride(draft: AccessDraft, roleId: String?, action: String, state: OverrideState) = draft.copy(rows = emptyList())
        override fun clear(draft: AccessDraft, roleId: String?) = draft.copy(rows = null)
        override fun allowAbove(draft: AccessDraft, roleId: String, action: String) = draft
        override fun setView(draft: AccessDraft, roleId: String, on: Boolean) = draft
        override fun retry(channelId: String) {
            retries++
        }

        override suspend fun save(draft: AccessDraft) {
            gate?.await()
            fails?.let { throw it }
            saves += draft
            revision++
            storedPreset = draft.preset
            storedPrivate = draft.isPrivate ?: storedPrivate
        }
    }

    @Before
    fun needsCore() {
        assumeTrue("needs semaphore.hostLibDir (native/scripts/android.sh)", System.getProperty("semaphore.hostLibDir") != null)
    }

    private val channel = ChannelAdminItem("c1", "general", managePermissions = true)

    private fun TestScope.store(core: FakeBackend = FakeBackend()) = ChannelPermissionsStore("c1", "k1", core, this).also { it.read() }

    private val ChannelPermissionsStore.page get() = model.value.page(channel)

    private val ChannelPermissionsStore.choice get() = page.access!!.choice

    private fun ChannelPermissionsStore.reread() = refresh(setOf(ViewKey.ChannelOverwrites("c1")), requested = false)

    private val refusal = CoreException.Refused("CONFLICT", "Someone else changed this channel's permissions.")

    @Test
    fun choicesEditCoresDraftAndResetDropsThem() = runTest {
        val store = store()
        assertFalse(store.page.dirty)
        store.pick(PresetCard.ReadOnly)
        assertEquals(PresetCard.ReadOnly, store.choice.card)
        assertEquals(listOf("mods"), store.choice.postRoleIds)
        assertTrue(store.page.canSave)
        store.poster("member")
        // A role at or above the user isn't the user's to pick.
        store.poster("admin")
        assertEquals(listOf("member", "mods"), store.choice.postRoleIds)
        store.setPrivate(true)
        assertTrue(store.page.access!!.isPrivate)
        store.reset()
        assertFalse(store.page.dirty)
        assertEquals(PresetCard.Normal, store.choice.card)
        // Roles come highest first, whatever order core gave them in.
        assertEquals(listOf("admin", "mods", "member"), (store.page.info as Load.Ready).value.roles.map { it.id })
    }

    @Test
    fun whatCantBeChosenOrEditedIsNot() = runTest {
        val core = FakeBackend().apply { missing = listOf("CREATE_REACTION") }
        val store = store(core)
        store.pick(PresetCard.ReadOnly)
        store.pick(PresetCard.ModsOnly)
        assertFalse(store.page.dirty)
        core.editable = false
        store.read()
        store.setPrivate(true)
        store.setOverride("SPEAK", TriStateValue.Deny)
        assertFalse(store.page.dirty)
        store.save()
        advanceUntilIdle()
        assertTrue(core.saves.isEmpty())
    }

    @Test
    fun anUntouchedDraftFollowsWhatIsStored() = runTest {
        val core = FakeBackend()
        val store = store(core)
        core.storedPreset = ChannelPreset.ANNOUNCEMENT
        core.revision = 2
        store.reread()
        assertEquals(PresetCard.Announcement, store.choice.card)
        assertFalse(store.page.changedElsewhere)
    }

    @Test
    fun aDraftStaysUnderAnotherAdminsChangeAndSaysSo() = runTest {
        val core = FakeBackend()
        val store = store(core)
        store.pick(PresetCard.ReadOnly)
        core.storedPrivate = true
        core.revision = 2
        store.reread()
        assertEquals(PresetCard.ReadOnly, store.choice.card)
        assertEquals("rev-1", store.model.value.draft?.base?.revision)
        assertTrue(store.page.changedElsewhere)
    }

    @Test
    fun saveStaysBusyUntilTheAnswerThenTheDraftFollowsTheStoredSet() = runTest {
        val core = FakeBackend().apply { gate = CompletableDeferred() }
        val store = store(core)
        store.pick(PresetCard.ReadOnly)
        store.save()
        runCurrent()
        assertTrue(store.page.saving)
        store.save()
        store.setPrivate(true)
        // Core holds the new set before the answer: that isn't another admin's.
        core.storedPrivate = true
        core.revision = 5
        store.reread()
        assertFalse(store.page.changedElsewhere)
        core.storedPrivate = false
        core.gate!!.complete(Unit)
        advanceUntilIdle()
        assertEquals(1, core.saves.size)
        assertNull(core.saves.single().isPrivate)
        assertFalse(store.page.saving)
        assertFalse(store.page.dirty)
        assertEquals(ChannelPermissionsText.SAVED, store.page.notice)
    }

    @Test
    fun aRefusedSaveMovesTheDraftOntoTheirsOnceItIsRead() = runTest {
        val core = FakeBackend()
        val store = store(core)
        store.pick(PresetCard.ReadOnly)
        core.fails = refusal
        core.rereading = true
        core.storedPrivate = true
        core.revision = 2
        store.save()
        advanceUntilIdle()
        assertEquals(ChannelPermissionsText.NOT_SAVED, store.page.saveError)
        assertTrue(store.page.readingAgain)
        assertFalse(store.page.canSave)
        assertEquals("rev-1", store.model.value.draft?.base?.revision)

        core.rereading = false
        store.reread()
        assertEquals("rev-2", store.model.value.draft?.base?.revision)
        assertEquals(PresetCard.ReadOnly, store.choice.card)
        assertTrue(store.page.access!!.isPrivate)
        assertEquals("Someone else changed this channel's permissions.", store.page.conflict)
        assertTrue(store.page.canSave)

        core.fails = null
        store.save()
        advanceUntilIdle()
        assertEquals("rev-2", core.saves.single().base.revision)
        assertNull(store.page.conflict)
    }

    @Test
    fun whenTheirsHadEveryChangeThereIsNothingLeftToSave() = runTest {
        val core = FakeBackend()
        val store = store(core)
        store.pick(PresetCard.ReadOnly)
        core.fails = refusal
        core.storedPreset = ChannelPreset.READ_ONLY
        core.revision = 2
        store.save()
        advanceUntilIdle()
        assertFalse(store.page.dirty)
        assertEquals("Nothing left.", store.page.conflict)
        store.useTheirs()
        assertNull(store.page.conflict)
    }

    @Test
    fun aHalfSavedChangeKeepsTheDraftAndMovesItOntoWhatIsStored() = runTest {
        val core = FakeBackend()
        val store = store(core)
        store.pick(PresetCard.ReadOnly)
        core.fails = CoreException.Failed("Channel only.")
        core.revision = 2
        store.save()
        advanceUntilIdle()
        assertTrue(store.page.saveError!!, store.page.saveError!!.contains("Channel only."))
        assertEquals("rev-2", store.model.value.draft?.base?.revision)
        assertNull(store.page.conflict)
    }

    @Test
    fun aRoleStillLoadingBlocksEditsAndKeepsTheDraft() = runTest {
        val core = FakeBackend()
        val store = store(core)
        store.pick(PresetCard.ReadOnly)
        core.roleLoading = true
        store.reread()
        assertEquals("A new role is still loading.", store.page.roleLoading)
        assertFalse(store.page.canSave)
        store.setPrivate(true)
        store.retry()
        assertEquals(1, core.retries)
        core.roleLoading = false
        store.reread()
        assertEquals(PresetCard.ReadOnly, store.choice.card)
        assertFalse(store.page.access!!.isPrivate)
    }

    @Test
    fun aFailedReadSaysSoAndTheDraftWaits() = runTest {
        val core = FakeBackend()
        val store = store(core)
        store.pick(PresetCard.ReadOnly)
        core.load = LoadState.Failed(uniffi.semaphore.ErrorView("X", "No answer.", false, null))
        store.reread()
        assertTrue(store.page.info is Load.Failed)
        assertTrue(store.page.dirty)
        core.load = LoadState.Ready
        store.reread()
        assertEquals(PresetCard.ReadOnly, store.choice.card)
    }

    @Test
    fun theAdvancedTargetIsKeptAndADeletedRoleFallsBackToEveryone() = runTest {
        val core = FakeBackend()
        val store = store(core)
        store.setTarget("mods")
        store.reread()
        assertEquals("mods", store.page.matrix?.roleId)
        store.setOverride("SPEAK", TriStateValue.Deny)
        assertTrue(store.page.dirty)
        store.clearTarget()
        assertFalse(store.page.dirty)
        store.setTarget("gone")
        assertNull(store.model.value.target)
    }

    @Test
    fun aKeptDraftStillHoldsBackAndShowsWhileThePageCantShowIt() = runTest {
        val core = FakeBackend()
        val store = store(core)
        store.pick(PresetCard.ReadOnly)
        core.load = LoadState.Failed(uniffi.semaphore.ErrorView("X", "No answer.", false, null))
        store.reread()
        assertTrue(store.page.dirty)
        assertFalse(store.page.canSave)
        core.load = LoadState.Ready
        core.roleLoading = true
        store.reread()
        assertTrue(store.page.dirty)
        assertFalse(store.page.canSave)
        // Reset still drops it.
        store.reset()
        assertFalse(store.page.dirty)
    }

    @Test
    fun aDraftCoreCantJudgeJustNowIsKept() = runTest {
        val core = FakeBackend()
        val store = store(core)
        store.pick(PresetCard.ReadOnly)
        core.unknown = true
        store.reread()
        assertEquals(ChannelPreset.READ_ONLY, store.model.value.draft?.preset)
        assertTrue(store.page.dirty)
        core.unknown = false
        store.reread()
        assertEquals(PresetCard.ReadOnly, store.choice.card)
    }

    @Test
    fun anotherAdminsSaveShowsNextToOurOwnFailure() = runTest {
        val core = FakeBackend().apply { gate = CompletableDeferred() }
        val store = store(core)
        store.pick(PresetCard.ReadOnly)
        core.fails = CoreException.Failed("Server error.")
        store.save()
        runCurrent()
        core.storedPrivate = true
        core.revision = 2
        store.reread()
        assertFalse(store.page.changedElsewhere)
        core.gate!!.complete(Unit)
        advanceUntilIdle()
        assertEquals("Server error.", store.page.saveError)
        assertTrue(store.page.changedElsewhere)
    }

    @Test
    fun aRenamedRoleIsNotAPermissionChange() = runTest {
        fun row(name: String) = OverwriteRow(OverwriteTarget.Role("mods", name), listOf("SPEAK"), emptyList(), false)
        val core = FakeBackend().apply { storedRows = listOf(row("Mods")) }
        val store = store(core)
        store.pick(PresetCard.ReadOnly)
        core.storedRows = listOf(row("Moderators"))
        store.reread()
        assertFalse(store.page.changedElsewhere)
        core.storedRows = listOf(row("Moderators").copy(allow = emptyList(), deny = listOf("SPEAK")))
        store.reread()
        assertTrue(store.page.changedElsewhere)
    }

    @Test
    fun onlyItsOwnViewsReadItAgain() = runTest {
        val core = FakeBackend()
        val store = store(core)
        core.storedPreset = ChannelPreset.READ_ONLY
        store.refresh(setOf(ViewKey.ChannelOverwrites("other")), requested = false)
        assertEquals(PresetCard.Normal, store.choice.card)
        store.refresh(setOf(ViewKey.Roles("k1")), requested = false)
        assertEquals(PresetCard.ReadOnly, store.choice.card)
        // The channel's privacy on an older server, and who can view it.
        core.storedPreset = ChannelPreset.ANNOUNCEMENT
        store.refresh(setOf(ViewKey.Channels("other"), ViewKey.PrivateMembers("other")), requested = false)
        assertEquals(PresetCard.ReadOnly, store.choice.card)
        store.refresh(setOf(ViewKey.Channels("k1")), requested = false)
        assertEquals(PresetCard.Announcement, store.choice.card)
        // Whether the user is on the private list.
        core.storedPreset = ChannelPreset.NORMAL
        store.refresh(setOf(ViewKey.PrivateMembers("c1")), requested = false)
        assertEquals(PresetCard.Normal, store.choice.card)
    }
}
