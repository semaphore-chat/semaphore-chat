// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.screens.ChannelAdminItem
import app.semaphorechat.android.screens.ChannelEditForm
import app.semaphorechat.android.screens.ChannelText
import app.semaphorechat.android.screens.ChannelType
import app.semaphorechat.android.screens.CommunityRights
import app.semaphorechat.android.screens.CreateOrigin
import app.semaphorechat.android.screens.Load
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
import uniffi.semaphore.ChannelDraft
import uniffi.semaphore.ChannelKind
import uniffi.semaphore.ChannelMove
import uniffi.semaphore.CoreException
import uniffi.semaphore.ViewKey

/** Settings > Channels, Create channel and Edit channel over a fake core. */
@OptIn(ExperimentalCoroutinesApi::class)
class CommunityChannelsStoreTest {
    private class FakeBackend : ChannelAdminBackend {
        var rights: CommunityRights? = CommunityRights(createChannel = true, updateChannel = true, deleteChannel = true)
        var list = mutableListOf(
            ChannelAdminItem("general", "general", managePermissions = true),
            ChannelAdminItem("clips", "clips", managePermissions = true),
            ChannelAdminItem("lounge", "Lounge", ChannelType.Voice),
        )
        var failing: Load.Failed? = null
        var reads = 0
        val created = mutableListOf<ChannelDraft>()
        val updates = mutableListOf<Pair<String, ChannelDraft>>()
        val moves = mutableListOf<Pair<String, ChannelMove>>()
        val deletes = mutableListOf<String>()
        var fails: String? = null
        var gate: CompletableDeferred<Unit>? = null

        override fun rights(communityId: String) = rights
        override fun channels(communityId: String): Load<List<ChannelAdminItem>> {
            reads++
            return failing ?: Load.Ready(list.toList())
        }
        override suspend fun createChannel(communityId: String, draft: ChannelDraft): String {
            gate?.await()
            fails?.let { throw CoreException.Failed(it) }
            created += draft
            val id = "new-${created.size}"
            list += ChannelAdminItem(id, draft.name, if (draft.kind == ChannelKind.VOICE) ChannelType.Voice else ChannelType.Text, draft.isPrivate)
            return id
        }
        override suspend fun updateChannel(channelId: String, draft: ChannelDraft) {
            gate?.await()
            fails?.let { throw CoreException.Failed(it) }
            updates += channelId to draft
            list = list.map {
                if (it.id == channelId) it.copy(name = draft.name, isPrivate = draft.isPrivate, slowmodeSeconds = draft.slowmodeSeconds.toInt()) else it
            }.toMutableList()
        }
        override suspend fun deleteChannel(channelId: String) {
            gate?.await()
            fails?.let { throw CoreException.Failed(it) }
            deletes += channelId
            list.removeAll { it.id == channelId }
        }
        override suspend fun moveChannel(channelId: String, step: ChannelMove) {
            gate?.await()
            fails?.let { throw CoreException.Failed(it) }
            moves += channelId to step
            val index = list.indexOfFirst { it.id == channelId }
            val other = if (step == ChannelMove.UP) index - 1 else index + 1
            list[index] = list[other].also { list[other] = list[index] }
        }
    }

    private fun TestScope.store(core: FakeBackend = FakeBackend()) = CommunityChannelsStore("c1", core, this).also { it.read() }

    private val CommunityChannelsStore.state get() = model.value

    private fun CommunityChannelsStore.form(id: String) = (state.editForm(id) as Load.Ready<ChannelEditForm>).value

    private fun names(store: CommunityChannelsStore) = (store.state.channels as Load.Ready).value.map { it.id }

    @Test
    fun itReadsTheListAndTheRightsAndAgainOnItsBursts() = runTest {
        val core = FakeBackend()
        val store = store(core)
        assertEquals(listOf("general", "clips", "lounge"), names(store))
        assertTrue(store.state.page().rights.create)
        store.refresh(setOf(ViewKey.Channels("other")), requested = false)
        assertEquals(1, core.reads)
        store.refresh(setOf(ViewKey.Channels("c1")), requested = false)
        store.refresh(setOf(ViewKey.CommunityPermissions("c1")), requested = false)
        store.refresh(emptySet(), requested = true)
        assertEquals(4, core.reads)
    }

    @Test
    fun aFailedListShowsAsFailedAndSoDoesTheEditor() = runTest {
        val core = FakeBackend().apply { failing = Load.Failed("No server") }
        val store = store(core)
        assertEquals(Load.Failed("No server"), store.state.page().channels)
        assertEquals(Load.Failed("No server"), store.state.editForm("clips"))
    }

    @Test
    fun createChecksTheNameThenSendsItTrimmedAndHandsTheChannelToItsOpener() = runTest {
        val core = FakeBackend()
        val store = store(core)
        store.openCreate(CreateOrigin.Home)
        store.setCreateName("   ")
        store.create()
        assertEquals(ChannelText.NAME_EMPTY, store.state.create?.nameError)
        assertTrue(core.created.isEmpty())

        store.setCreateName("  photo-walks ")
        store.setCreatePrivate(true)
        store.create()
        assertTrue(store.state.create!!.busy)
        advanceUntilIdle()
        assertEquals(ChannelDraft("photo-walks", ChannelKind.TEXT, true, 0u), core.created.single())
        assertNull(store.state.create)
        val made = store.state.created!!
        assertEquals(CreatedChannel("new-1", ChannelType.Text, CreateOrigin.Home), made)
        assertTrue("new-1" in names(store))
        store.consumeCreated(made)
        assertNull(store.state.created)
    }

    @Test
    fun aFailedCreateKeepsTheSheetWithTheServersWords() = runTest {
        val core = FakeBackend().apply { fails = "A channel with that name already exists." }
        val store = store(core)
        store.openCreate(CreateOrigin.Settings)
        store.setCreateType(ChannelType.Voice)
        store.setCreateName("Lounge")
        store.create()
        advanceUntilIdle()
        val sheet = store.state.create!!
        assertFalse(sheet.busy)
        assertEquals("A channel with that name already exists.", sheet.error)
        assertEquals(ChannelType.Voice, sheet.type)
        // Typing again clears it.
        store.setCreateName("Lounge 2")
        assertNull(store.state.create!!.error)
    }

    @Test
    fun theSheetCantCloseWhileTheCreateIsOnItsWay() = runTest {
        val core = FakeBackend().apply { gate = CompletableDeferred() }
        val store = store(core)
        store.openCreate(CreateOrigin.Settings)
        store.setCreateName("news")
        store.create()
        runCurrent()
        store.closeCreate()
        assertTrue(store.state.create != null)
        store.create()
        core.gate!!.complete(Unit)
        advanceUntilIdle()
        assertEquals(1, core.created.size)
    }

    @Test
    fun moveIsOneAtATimeAndTheListFollows() = runTest {
        val core = FakeBackend().apply { gate = CompletableDeferred() }
        val store = store(core)
        store.openRow("clips")
        store.move("clips", up = true)
        store.move("general", up = false)
        runCurrent()
        assertEquals("clips", store.state.moving)
        core.gate!!.complete(Unit)
        advanceUntilIdle()
        assertEquals(listOf("clips" to ChannelMove.UP), core.moves)
        assertNull(store.state.moving)
        assertEquals(listOf("clips", "general", "lounge"), names(store))
        // The sheet stays open on the moved channel.
        assertEquals("clips", store.state.open)
    }

    @Test
    fun aFailedMoveSaysWhichChannel() = runTest {
        val core = FakeBackend().apply { fails = "nope" }
        val store = store(core)
        store.move("clips", up = true)
        advanceUntilIdle()
        assertEquals(ChannelText.moveFailed("#clips"), store.state.moveError)
        store.openRow(null)
        assertNull(store.state.moveError)
    }

    @Test
    fun deleteAsksThenDeletesAndAFailureStaysToBeRead() = runTest {
        val core = FakeBackend()
        val store = store(core)
        store.askDelete("clips")
        assertEquals("clips", store.state.page().confirmDelete?.id)
        core.fails = "Forbidden"
        store.confirmDelete()
        advanceUntilIdle()
        assertEquals("Forbidden", store.state.deleteError)
        assertEquals("clips", store.state.confirmDelete)
        core.fails = null
        store.confirmDelete()
        advanceUntilIdle()
        assertEquals(listOf("clips"), core.deletes)
        assertNull(store.state.confirmDelete)
        assertFalse("clips" in names(store))
    }

    @Test
    fun theEditorsDraftCountsChangesAndSavesThemInOneUpdate() = runTest {
        val core = FakeBackend()
        val store = store(core)
        store.openEditor("clips")
        assertFalse(store.form("clips").dirty)
        store.setName("clips", "  best-clips ")
        store.setSlowmode("clips", 30)
        assertEquals(2, store.form("clips").changes)
        store.save("clips")
        assertTrue(store.form("clips").saving)
        advanceUntilIdle()
        assertEquals("clips" to ChannelDraft("best-clips", ChannelKind.TEXT, false, 30u), core.updates.single())
        val form = store.form("clips")
        assertFalse(form.dirty)
        assertEquals(ChannelText.SAVED, form.notice)
        assertEquals("best-clips", form.channel.name)
        // The next edit takes the notice away.
        store.setPrivate("clips", true)
        assertNull(store.form("clips").notice)
    }

    @Test
    fun anEmptyNameIsRefusedAtSaveAndAFailedSaveKeepsTheDraft() = runTest {
        val core = FakeBackend()
        val store = store(core)
        store.openEditor("clips")
        store.setName("clips", " ")
        assertNull(store.form("clips").nameError)
        store.save("clips")
        assertEquals(ChannelText.NAME_EMPTY, store.form("clips").nameError)
        assertTrue(core.updates.isEmpty())

        store.setName("clips", "renamed")
        core.fails = "Server down"
        store.save("clips")
        advanceUntilIdle()
        val form = store.form("clips")
        assertEquals("Server down", form.saveError)
        assertEquals("renamed", form.draft.name)
        store.resetEdits("clips")
        assertFalse(store.form("clips").dirty)
    }

    @Test
    fun theDraftOutlivesTheScreenButNotTheRoute() = runTest {
        val store = store()
        store.openEditor("clips")
        store.setName("clips", "renamed")
        // A rotation: the same page opens again and keeps its draft.
        store.openEditor("clips")
        assertEquals("renamed", store.form("clips").draft.name)
        store.forgetEditor(setOf("clips"))
        assertEquals("renamed", store.form("clips").draft.name)
        // The page left the stack: the draft goes.
        store.forgetEditor(emptySet())
        assertEquals("clips", store.form("clips").draft.name)
    }

    @Test
    fun backWithChangesFlagsTheBar() = runTest {
        val store = store()
        store.openEditor("clips")
        store.setSlowmode("clips", 60)
        store.flag("clips")
        assertTrue(store.form("clips").flagged)
        store.setSlowmode("clips", 120)
        assertFalse(store.form("clips").flagged)
    }

    @Test
    fun theEditorsRightsFollowTheCommunitys() = runTest {
        val core = FakeBackend().apply { rights = CommunityRights(updateChannel = true) }
        val store = store(core)
        val form = store.form("clips")
        assertTrue(form.canEdit)
        assertFalse(form.canDelete)
        assertTrue(form.canChangePrivate)
        core.rights = CommunityRights(deleteChannel = true)
        store.read()
        assertFalse(store.form("clips").canEdit)
        assertTrue(store.form("clips").canDelete)
        // Never general.
        assertFalse(store.form("general").canDelete)
        // A gone channel reads as loading: its page closes.
        assertEquals(Load.Loading, store.state.editForm("gone"))
    }

    @Test
    fun deletingFromTheEditorRemovesTheChannel() = runTest {
        val core = FakeBackend()
        val store = store(core)
        store.openEditor("clips")
        store.confirmDeleteEdited("clips")
        advanceUntilIdle()
        assertTrue(core.deletes.isEmpty())
        store.askDeleteEdited("clips")
        assertTrue(store.form("clips").confirmDelete)
        store.confirmDeleteEdited("clips")
        advanceUntilIdle()
        assertEquals(listOf("clips"), core.deletes)
        assertEquals(Load.Loading, store.state.editForm("clips"))
    }
}
