// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.screens.CommunityRights
import app.semaphorechat.android.screens.InviteItem
import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.OverviewDraft
import app.semaphorechat.android.screens.OverviewField
import app.semaphorechat.android.screens.OverviewForm
import app.semaphorechat.android.screens.OverviewText
import app.semaphorechat.android.screens.Picture
import app.semaphorechat.android.screens.PictureKind
import app.semaphorechat.android.screens.PictureRules
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.StandardTestDispatcher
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
import uniffi.semaphore.ImageChange
import uniffi.semaphore.InviteDraft
import uniffi.semaphore.ViewKey

/** Settings > Overview's draft, save and Delete community, over a fake core. */
@OptIn(ExperimentalCoroutinesApi::class)
class CommunityOverviewStoreTest {
    private class FakeBackend : CommunityAdminBackend {
        var rights: CommunityRights? = CommunityRights(updateCommunity = true, deleteCommunity = true)
        var saved: Load<SavedOverview> = Load.Ready(SavedOverview("Lumen Studio", "Light and lenses", iconFileId = "f-icon"))
        var upload: OverviewUpload? = null
        val patches = mutableListOf<CommunityPatch>()
        var updateFails: String? = null
        var updateGate: CompletableDeferred<Unit>? = null
        var deletes = 0
        var deleteFails: String? = null

        override fun rights(communityId: String) = rights
        override fun invites(communityId: String): Load<List<InviteItem>> = Load.Ready(emptyList())
        override suspend fun createInvite(communityId: String, draft: InviteDraft) = "code"
        override suspend fun deleteInvite(communityId: String, code: String) = Unit
        override fun inviteLink(code: String): String? = null
        override fun overview(communityId: String) = saved
        override fun overviewUpload(communityId: String) = upload
        override suspend fun updateCommunity(communityId: String, patch: CommunityPatch) {
            updateGate?.await()
            updateFails?.let { throw CoreException.Failed(it) }
            patches += patch
        }
        override suspend fun deleteCommunity(communityId: String) {
            deletes++
            deleteFails?.let { throw CoreException.Failed(it) }
        }
        // Core's own rules, without the native library: the name must not be blank.
        override fun validate(draft: OverviewDraft): Map<OverviewField, String> =
            if (draft.name.isBlank()) mapOf(OverviewField.Name to "Community name is required") else emptyMap()
    }

    private class Run(val core: FakeBackend, val store: CommunityOverviewStore, val deleted: MutableList<String>) {
        val form get() = (store.form.value as Load.Ready<OverviewForm>).value
    }

    private fun TestScope.open(core: FakeBackend = FakeBackend()): Run {
        val deleted = mutableListOf<String>()
        val store = CommunityOverviewStore("c1", core, this, onDeleted = { deleted += it }, io = StandardTestDispatcher(testScheduler))
        store.open()
        return Run(core, store, deleted)
    }

    private fun picked(name: String = "icon.png", type: String = "image/png", size: Long = 1000) =
        PickedFile(name, size, type) { byteArrayOf(1, 2, 3) }

    @Test
    fun itReadsTheSavedCommunityAndWaitsUntilOpen() = runTest {
        val core = FakeBackend()
        val store = CommunityOverviewStore("c1", core, this, io = StandardTestDispatcher(testScheduler))
        // Not open: nothing read for it, even on a burst.
        store.refresh(setOf(ViewKey.CommunitySettings("c1")), requested = true)
        assertEquals(Load.Loading, store.form.value)
        store.open()
        val form = (store.form.value as Load.Ready).value
        assertEquals("Lumen Studio", form.name)
        assertEquals(OverviewDraft("Lumen Studio", "Light and lenses"), form.draft)
        assertTrue(form.canEdit && form.canDelete)
        assertTrue(form.icon.shown)
        assertFalse(form.dirty)
        // A failed first read says so; core retries.
        val failing = FakeBackend().apply { saved = Load.Failed("Couldn't reach the server.") }
        val other = CommunityOverviewStore("c1", failing, this)
        other.open()
        assertEquals(Load.Failed("Couldn't reach the server."), other.form.value)
    }

    @Test
    fun withoutTheRightTheFieldsDontChange() = runTest {
        val run = open(FakeBackend().apply { rights = CommunityRights(deleteCommunity = true) })
        assertFalse(run.form.canEdit)
        run.store.change(OverviewField.Name, "Other")
        run.store.pick(Picture.Avatar, picked())
        run.store.remove(Picture.Avatar)
        run.store.save()
        assertFalse(run.form.dirty)
        assertEquals("Lumen Studio", run.form.draft.name)
        assertTrue(run.form.canDelete)
    }

    @Test
    fun saveSendsOnlyWhatChangedAndAWrongNameWaits() = runTest {
        val run = open()
        run.store.change(OverviewField.Name, "  ")
        assertTrue(run.form.dirty)
        // Errors show once Save is pressed, and nothing is sent.
        assertTrue(run.form.errors.isEmpty())
        run.store.save()
        assertEquals("Community name is required", run.form.errors[OverviewField.Name])
        assertTrue(run.core.patches.isEmpty())
        run.store.change(OverviewField.Name, " Lumen Lab ")
        run.store.remove(Picture.Avatar)
        assertEquals(PictureKind.Remove, run.form.icon.kind)
        assertEquals(2, run.form.changes)
        run.store.save()
        advanceUntilIdle()
        val patch = run.core.patches.single()
        assertEquals("Lumen Lab", patch.name)
        assertNull(patch.description)
        assertEquals(ImageChange.Remove, patch.avatar)
        assertNull(patch.banner)
        // Saved: the draft goes, and the page says so.
        assertFalse(run.form.dirty)
        assertEquals(OverviewText.SAVED, run.form.notice)
    }

    @Test
    fun aPickedPictureIsCheckedAndSentAsAFile() = runTest {
        val run = open()
        assertEquals("Pick a JPEG, PNG, GIF or WebP image.", run.store.pick(Picture.Banner, picked("a.txt", "text/plain")))
        assertEquals(PictureKind.Keep, run.form.banner.kind)
        assertEquals("Pick a JPEG, PNG, GIF or WebP image.", run.form.bannerProblem)
        assertNull(run.store.pick(Picture.Banner, picked("wide.png")))
        assertEquals(PictureKind.Replace, run.form.banner.kind)
        assertEquals("wide.png", run.form.banner.fileName)
        // Removing a picked picture with none saved only drops the pick.
        run.store.remove(Picture.Banner)
        assertEquals(PictureKind.Keep, run.form.banner.kind)
        assertFalse(run.form.dirty)
        run.store.pick(Picture.Banner, picked("wide.png"))
        run.core.updateGate = CompletableDeferred()
        run.core.upload = OverviewUpload("wide.png", 400, 1000)
        run.store.save()
        runCurrent()
        // While saving, the bar says what is going up.
        run.store.refresh(setOf(ViewKey.CommunitySettings("c1")), requested = false)
        assertTrue(run.form.saving)
        assertEquals("Uploading wide.png… 40%", run.form.uploading)
        run.core.upload = null
        run.core.updateGate!!.complete(Unit)
        advanceUntilIdle()
        val banner = run.core.patches.single().banner as ImageChange.Set
        assertEquals("wide.png", banner.file.name)
        assertEquals(3, banner.file.bytes.size)
        assertFalse(run.form.saving)
        assertNull(run.form.uploading)
    }

    @Test
    fun aRefusedSaveKeepsTheDraftAndSaysWhy() = runTest {
        val run = open()
        run.store.change(OverviewField.Description, "New words")
        run.core.updateFails = "Name already taken"
        run.store.save()
        advanceUntilIdle()
        assertEquals("Name already taken", run.form.saveError)
        assertEquals("New words", run.form.draft.description)
        assertTrue(run.form.dirty)
        // An edit clears the error; Reset drops the draft.
        run.store.change(OverviewField.Description, "Newer words")
        assertNull(run.form.saveError)
        run.store.discard()
        assertFalse(run.form.dirty)
        assertEquals("Light and lenses", run.form.draft.description)
    }

    @Test
    fun aFieldBeingEditedKeepsItsTextWhenCoreChangesTheRest() = runTest {
        val run = open()
        run.store.change(OverviewField.Name, "Lumen Lab")
        run.core.saved = Load.Ready(SavedOverview("Lumen Studio", "Changed elsewhere", iconFileId = "f-icon"))
        run.store.refresh(setOf(ViewKey.CommunitySettings("c1")), requested = false)
        assertEquals(OverviewDraft("Lumen Lab", "Changed elsewhere"), run.form.draft)
        // Back with changes flags the bar instead of leaving.
        run.store.flag()
        assertTrue(run.form.flagged)
    }

    @Test
    fun deleteWaitsForTheNameAndAFailureStaysToRetry() = runTest {
        val run = open()
        run.store.askDelete()
        assertEquals("", run.form.delete?.typed)
        run.store.type("lumen studio")
        run.store.confirmDelete()
        advanceUntilIdle()
        assertEquals(0, run.core.deletes)
        run.store.type(" Lumen Studio ")
        run.core.deleteFails = "Service Unavailable"
        run.store.confirmDelete()
        advanceUntilIdle()
        assertEquals(1, run.core.deletes)
        assertEquals("Service Unavailable", run.form.delete?.error)
        assertTrue(run.deleted.isEmpty())
        run.core.deleteFails = null
        run.store.confirmDelete()
        advanceUntilIdle()
        assertEquals(2, run.core.deletes)
        assertNull(run.form.delete)
        assertEquals(listOf("Lumen Studio was deleted."), run.deleted)
        // Without the right there is no question to ask.
        val other = open(FakeBackend().apply { rights = CommunityRights(updateCommunity = true) })
        other.store.askDelete()
        assertNull(other.form.delete)
    }

    @Test
    fun aDeleteOnItsWayCantBeWithdrawnOrRetyped() = runTest {
        val gate = CompletableDeferred<Unit>()
        val core = FakeBackend()
        // Hold the delete: a cancel and a retype do nothing while it works.
        val slow = object : CommunityAdminBackend by core {
            override suspend fun deleteCommunity(communityId: String) {
                gate.await()
                core.deleteCommunity(communityId)
            }
        }
        val store = CommunityOverviewStore("c1", slow, this, io = StandardTestDispatcher(testScheduler))
        store.open()
        store.askDelete()
        store.type("Lumen Studio")
        store.confirmDelete()
        runCurrent()
        store.cancelDelete()
        store.type("x")
        val form = (store.form.value as Load.Ready).value
        assertTrue(form.delete!!.busy)
        assertEquals("Lumen Studio", form.delete!!.typed)
        gate.complete(Unit)
        advanceUntilIdle()
        assertNull((store.form.value as Load.Ready).value.delete)
    }

    @Test
    fun losingTheRightMidEditDropsTheDraft() = runTest {
        val run = open()
        run.store.change(OverviewField.Name, "Lumen Lab")
        run.store.pick(Picture.Banner, picked("wide.png"))
        assertTrue(run.form.dirty)
        // Another admin takes UPDATE_COMMUNITY away; DELETE_COMMUNITY keeps the page open.
        run.core.rights = CommunityRights(deleteCommunity = true)
        run.store.refresh(setOf(ViewKey.CommunityPermissions("c1")), requested = false)
        assertFalse(run.form.canEdit)
        assertFalse(run.form.dirty)
        assertEquals("Lumen Studio", run.form.draft.name)
        assertEquals(PictureKind.Keep, run.form.banner.kind)
        run.store.save()
        advanceUntilIdle()
        assertTrue(run.core.patches.isEmpty())
    }

    @Test
    fun aPictureThatCantBeReadSaysSoAndOneTooLargeSaysThat() = runTest {
        val run = open()
        // The picker's details couldn't be read: said under the picker, nothing picked.
        run.store.pickFailed(Picture.Avatar)
        assertEquals(OverviewText.UNREADABLE, run.form.iconProblem)
        assertEquals(PictureKind.Keep, run.form.icon.kind)
        // No size from the picker: only reading it at Save finds it too large.
        run.store.pick(Picture.Avatar, PickedFile("huge.png", null, "image/png") { throw UnreadableFile("huge.png", tooLarge = true) })
        assertNull(run.form.iconProblem)
        run.store.save()
        advanceUntilIdle()
        assertEquals(PictureRules.TOO_LARGE, run.form.saveError)
        assertTrue(run.form.dirty)
        run.store.discard()
        run.store.pick(Picture.Avatar, PickedFile("gone.png", 10, "image/png") { throw UnreadableFile("gone.png") })
        run.store.save()
        advanceUntilIdle()
        assertEquals(OverviewText.UNREADABLE, run.form.saveError)
    }

    @Test
    fun theDraftOutlivesThePageAndCoreStoreKeepsItWhileTheSettingsAreOpen() = runTest {
        val run = open()
        run.store.change(OverviewField.Description, "Kept")
        run.store.askDelete()
        run.store.type("Lumen")
        // The activity goes (a rotation) and the page comes back on the same store.
        run.store.hide()
        run.core.saved = Load.Ready(SavedOverview("Lumen Studio", "Light and lenses"))
        run.store.open()
        assertEquals("Kept", run.form.draft.description)
        assertEquals("Lumen", run.form.delete?.typed)
    }
}
