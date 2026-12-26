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
import uniffi.semaphore.ChannelDraft
import uniffi.semaphore.ChannelKind
import uniffi.semaphore.ChannelMove
import uniffi.semaphore.CoreException
import uniffi.semaphore.ViewKey
import uniffi.semaphore.slowmodeHelper
import uniffi.semaphore.slowmodeOptions

/** Settings > Channels, Create channel and Edit channel over a fake core. */
@OptIn(ExperimentalCoroutinesApi::class)
class CommunityChannelsStoreTest {
    private class FakeBackend : ChannelAdminBackend {
        var bitrates = false
        override fun takesChannelBitrate() = bitrates
        var rights: CommunityRights? = CommunityRights(createChannel = true, updateChannel = true, deleteChannel = true)
        var list = mutableListOf(
            ChannelAdminItem("general", "general", managePermissions = true),
            ChannelAdminItem("clips", "clips", managePermissions = true),
            ChannelAdminItem("lounge", "Lounge", ChannelType.Voice),
        )
        var failing: Load.Failed? = null
        var reads = 0
        var rightsReads = 0
        /** Core's delete: the row leaves the list at once and comes back if the server refuses. */
        var earlyRemoval = false
        val created = mutableListOf<ChannelDraft>()
        val updates = mutableListOf<Pair<String, ChannelDraft>>()
        val moves = mutableListOf<Pair<String, ChannelMove>>()
        val deletes = mutableListOf<String>()
        var fails: String? = null
        var gate: CompletableDeferred<Unit>? = null
        var held = false
        private val heldCalls = AtomicInteger(0)
        val firstHeld = CountDownLatch(1)
        val releaseHeld = CountDownLatch(1)
        val secondHeld = CountDownLatch(1)

        override fun rights(communityId: String): CommunityRights? {
            rightsReads++
            return rights
        }
        override fun channels(communityId: String): Load<List<ChannelAdminItem>> {
            reads++
            if (!held) return failing ?: Load.Ready(list.toList())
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
                    failing ?: Load.Ready(list.toList())
                }
                else -> failing ?: Load.Ready(list.toList())
            }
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
        /** The store, to read the list the way core's burst would make it. */
        var onRemoved: () -> Unit = {}

        override suspend fun deleteChannel(channelId: String) {
            val index = list.indexOfFirst { it.id == channelId }
            val row = list[index]
            if (earlyRemoval) {
                list.removeAt(index)
                onRemoved()
            }
            gate?.await()
            fails?.let {
                if (earlyRemoval) list.add(index, row)
                throw CoreException.Failed(it)
            }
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
        // A channels burst (every unread bump) reads the list, not the rights.
        store.refresh(setOf(ViewKey.Channels("c1")), requested = false)
        assertEquals(2 to 1, core.reads to core.rightsReads)
        store.refresh(setOf(ViewKey.CommunityPermissions("c1")), requested = false)
        assertEquals(2 to 2, core.reads to core.rightsReads)
        store.refresh(emptySet(), requested = true)
        assertEquals(3 to 3, core.reads to core.rightsReads)
    }

    @Test
    fun theEditorsSlowmodeOptionsAndHelperComeFromCore() = runTest {
        val core = FakeBackend()
        core.list[1] = core.list[1].copy(slowmodeSeconds = 45)
        val store = store(core)
        store.openEditor("clips")
        val form = store.form("clips")
        assertEquals(slowmodeHelper(), form.slowmodeHelper)
        assertEquals(slowmodeOptions(45u).map { it.seconds.toInt() to it.label }, form.slowmodeOptions)
        assertEquals("45 seconds", form.slowmodeOptions.first { it.first == 45 }.second)
        // After another value is picked, the stored one stays listed.
        store.setSlowmode("clips", 30)
        assertTrue(store.form("clips").slowmodeOptions.any { it.first == 45 })
        // A picked value core doesn't preset is listed in its place too, beside the stored one.
        store.setSlowmode("clips", 90)
        val odd = store.form("clips").slowmodeOptions
        assertEquals("90 seconds", odd.first { it.first == 90 }.second)
        assertEquals(listOf(45, 90, 120), odd.map { it.first }.filter { it == 45 || it == 90 || it == 120 })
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
    fun aFailedMoveSaysTheServersWordsElseWhichChannel() = runTest {
        val core = FakeBackend().apply { fails = "You can't move channels here." }
        val store = store(core)
        store.move("clips", up = true)
        advanceUntilIdle()
        assertEquals("You can't move channels here.", store.state.moveError)
        core.fails = ""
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
        store.askDelete("gone")
        assertEquals("clips", store.state.confirmDelete?.id)
        core.fails = "Forbidden"
        store.confirmDelete()
        advanceUntilIdle()
        assertEquals("Forbidden", store.state.deleteError)
        assertEquals("clips", store.state.confirmDelete?.id)
        core.fails = null
        store.confirmDelete()
        advanceUntilIdle()
        assertEquals(listOf("clips"), core.deletes)
        assertNull(store.state.confirmDelete)
        assertFalse("clips" in names(store))
    }

    @Test
    fun aVoiceRoomsBitrateIsOfferedOnlyWhereTheServerHasItAndSaved() = runTest {
        val core = FakeBackend()
        val store = store(core)
        store.openEditor("lounge")
        assertTrue(store.form("lounge").bitrateOptions.isEmpty())
        core.bitrates = true
        store.read()
        assertEquals(null to "Default", store.form("lounge").bitrateOptions.first())
        store.setBitrate("lounge", 64)
        assertEquals(1, store.form("lounge").changes)
        store.save("lounge")
        advanceUntilIdle()
        assertEquals("lounge" to ChannelDraft("Lounge", ChannelKind.VOICE, false, 0u, 64u), core.updates.single())
        store.openEditor("clips")
        assertTrue(store.form("clips").bitrateOptions.isEmpty())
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
        store.setSlowmode("clips", 60)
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
        // A stack change that raced the page's opening dropped its state: typing starts it again.
        store.setName("clips", "again")
        assertEquals("again", store.form("clips").draft.name)
    }

    @Test
    fun aRefusedDeleteFromTheEditorKeepsThePageAndSaysWhy() = runTest {
        val core = FakeBackend().apply { earlyRemoval = true; gate = CompletableDeferred() }
        val store = store(core)
        core.onRemoved = { store.refresh(setOf(ViewKey.Channels("c1")), requested = false) }
        store.openEditor("clips")
        store.askDeleteEdited("clips")
        store.confirmDeleteEdited("clips")
        runCurrent()
        // Core took the row out already: the page is not gone while the server decides.
        assertFalse("clips" in names(store))
        assertFalse(store.state.gone("clips"))
        assertTrue(store.form("clips").deleting)
        core.fails = "You can't delete this channel."
        core.gate!!.complete(Unit)
        advanceUntilIdle()
        assertFalse(store.state.gone("clips"))
        assertTrue("clips" in names(store))
        val form = store.form("clips")
        assertEquals("You can't delete this channel.", form.deleteError)
        assertTrue(form.confirmDelete)
        assertFalse(form.deleting)
    }

    @Test
    fun anAcceptedDeleteFromTheEditorIsGoneOnlyOnceTheServerSaysSo() = runTest {
        val core = FakeBackend().apply { earlyRemoval = true; gate = CompletableDeferred() }
        val store = store(core)
        core.onRemoved = { store.refresh(setOf(ViewKey.Channels("c1")), requested = false) }
        store.openEditor("clips")
        store.askDeleteEdited("clips")
        store.confirmDeleteEdited("clips")
        runCurrent()
        assertFalse(store.state.gone("clips"))
        core.gate!!.complete(Unit)
        advanceUntilIdle()
        assertTrue(store.state.gone("clips"))
    }

    @Test
    fun theListsQuestionHoldsItsChannelWhileTheDeleteRuns() = runTest {
        val core = FakeBackend().apply { earlyRemoval = true; gate = CompletableDeferred() }
        val store = store(core)
        core.onRemoved = { store.refresh(setOf(ViewKey.Channels("c1")), requested = false) }
        store.askDelete("clips")
        store.confirmDelete()
        runCurrent()
        // The row is out of core's list, but the question still names it and stays busy.
        assertEquals("clips", store.state.page().confirmDelete?.id)
        assertTrue(store.state.page().deleting)
        // Another channel's question can't open over it.
        store.askDelete("lounge")
        assertEquals("clips", store.state.confirmDelete?.id)
        core.fails = "Nope."
        core.gate!!.complete(Unit)
        advanceUntilIdle()
        assertEquals("Nope.", store.state.deleteError)
        assertEquals("clips", store.state.confirmDelete?.id)
        assertTrue("clips" in names(store))
    }

    @Test
    fun leavingThePageClearsItsSheetAndQuestion() = runTest {
        val core = FakeBackend()
        val store = store(core)
        store.openRow("clips")
        store.askDelete("clips")
        store.leavePage()
        assertNull(store.state.open)
        assertNull(store.state.confirmDelete)
        // Left while a delete runs: the question stays until the answer, then goes, error and all.
        core.gate = CompletableDeferred()
        core.fails = "Nope."
        store.askDelete("clips")
        store.confirmDelete()
        runCurrent()
        store.leavePage()
        assertEquals("clips", store.state.confirmDelete?.id)
        core.gate!!.complete(Unit)
        advanceUntilIdle()
        assertNull(store.state.confirmDelete)
        assertNull(store.state.deleteError)
        assertFalse(store.state.deleting)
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
        }, "channels-first-read")
        val second = Thread({
            try {
                secondRead()
            } catch (failure: Throwable) {
                secondFailure.set(failure)
            }
        }, "channels-second-read")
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
        val store = CommunityChannelsStore("c1", core, this)
        aLateReadDoesNotOverwriteANewerOne(
            core,
            { store.state.channels is Load.Ready },
            { store.read() },
            { store.refresh(emptySet(), requested = true) },
        )
    }

    private companion object {
        const val HOLD_RELEASE_SECONDS = 10L
        const val SECOND_READ_WAIT_MS = 500L
    }
}
