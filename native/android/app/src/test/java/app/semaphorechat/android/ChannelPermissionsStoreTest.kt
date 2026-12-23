// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.screens.ChannelAdminItem
import app.semaphorechat.android.screens.ChannelPermissionsInfo
import app.semaphorechat.android.screens.ChannelPermissionsText
import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.PresetCard
import app.semaphorechat.android.screens.PresetChoice
import app.semaphorechat.android.screens.PresetRole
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
import uniffi.semaphore.CoreException
import uniffi.semaphore.ViewKey
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import kotlin.concurrent.thread

/**
 * A channel's Permissions over a fake core. As core does, the fake changes nothing the store reads
 * until [FakeBackend.land] (core reads the set again after the server answers).
 */
@OptIn(ExperimentalCoroutinesApi::class)
class ChannelPermissionsStoreTest {
    private class FakeBackend : ChannelPermissionsBackend {
        val roles = listOf(PresetRole("admin", "Admin", belowMe = false), PresetRole("mods", "Mods", belowMe = true), PresetRole("member", "Member", belowMe = true))
        var editable = true
        var missing: Map<PresetCard, List<String>> = emptyMap()
        /** What core's read shows. */
        var shown = PresetChoice(PresetCard.Normal)
        /** What the server has, shown once [land]ed. */
        var server = shown
        var failing: String? = null
        /** [failing] is the overrides' own read (not the roles' or the rights'). */
        var overridesFailed = true
        var loading = false
        var fails: String? = null
        var gate: CompletableDeferred<Unit>? = null
        val saves = mutableListOf<PresetChoice>()
        var revision: String? = null
        /** Core is reading the overrides again. */
        var rereading = false
        /** The revision the server gives the next taken save. */
        var saved: String? = null
        /** The `expectedRevision` of every save tried. */
        val expected = mutableListOf<String?>()
        /** The server refuses the next save: the set has changed. */
        var conflict = false
        /** Called inside a read, between core's answer and the store applying it. */
        var duringRead: (() -> Unit)? = null

        fun land() {
            shown = server
        }

        override fun read(communityId: String, channelId: String): PermissionsRead {
            val read = when {
                failing != null -> PermissionsRead(Load.Failed(failing!!), failing.takeIf { overridesFailed }, rereading, revision)
                loading -> PermissionsRead(Load.Loading)
                else -> PermissionsRead(
                    Load.Ready(ChannelPermissionsInfo(shown, editable = editable, roles = roles, missing = missing, defaultPosters = listOf("mods"), revision = revision)),
                    rereading = rereading,
                    revision = revision,
                )
            }
            duringRead?.invoke()
            return read
        }

        override fun preview(channelId: String, choice: PresetChoice) = if (choice.card.hasPosters) listOf("admin") else emptyList()

        override suspend fun save(channelId: String, choice: PresetChoice, expectedRevision: String?) {
            gate?.await()
            expected += expectedRevision
            if (conflict) throw CoreException.Refused("CONFLICT", "Someone else changed this channel's permissions.")
            fails?.let { throw CoreException.Failed(it) }
            saves += choice
            saved?.let { revision = it }
            // Core's detect puts the kept roles among the posters, and reads a read-only kind with attach off.
            server = if (choice.card.hasPosters) choice.copy(postRoleIds = choice.postRoleIds + "admin", membersCanAttach = false).normalized() else choice
        }
    }

    private val channel = ChannelAdminItem("c1", "general", managePermissions = true)

    private fun TestScope.store(core: FakeBackend = FakeBackend()) = ChannelPermissionsStore("c1", "k1", core, this).also { it.read() }

    private val ChannelPermissionsStore.page get() = model.value.page(channel)

    private fun ChannelPermissionsStore.reread() = refresh(setOf(ViewKey.ChannelOverwrites("c1")), requested = false)

    @Test
    fun aChoiceIsADraftWithItsPreviewAndResetDropsIt() = runTest {
        val store = store()
        assertFalse(store.page.dirty)
        store.pick(PresetCard.ReadOnly)
        assertEquals(PresetChoice(PresetCard.ReadOnly, listOf("mods")), store.page.draft)
        assertTrue(store.page.dirty)
        assertNull(store.page.autoAllowed)
        advanceUntilIdle()
        assertEquals(listOf("admin"), store.page.autoAllowed)
        store.poster("member")
        assertEquals(listOf("member", "mods"), store.page.draft?.postRoleIds)
        // A role at or above the user isn't the user's to pick.
        store.poster("admin")
        assertEquals(listOf("member", "mods"), store.page.draft?.postRoleIds)
        store.reset()
        assertNull(store.page.draft)
        assertFalse(store.page.dirty)
    }

    @Test
    fun whatCantBeChosenIsNot() = runTest {
        val core = FakeBackend().apply { missing = mapOf(PresetCard.ReadOnly to listOf("CREATE_REACTION"), PresetCard.Normal to listOf("ATTACH_FILES")) }
        val store = store(core)
        store.pick(PresetCard.ReadOnly)
        store.pick(PresetCard.ModsOnly)
        store.pick(PresetCard.Custom)
        assertNull(store.page.draft)
        // Normal's attach switch stays on without Attach files.
        store.setAttach(false)
        assertNull(store.page.draft)
        store.pick(PresetCard.Announcement)
        assertEquals(PresetCard.Announcement, store.page.draft?.card)
    }

    @Test
    fun aReadOnlyPageTakesNoChoice() = runTest {
        val store = store(FakeBackend().apply { editable = false })
        store.pick(PresetCard.ReadOnly)
        store.save()
        assertNull(store.page.draft)
    }

    @Test
    fun saveStaysBusyUntilTheAnswerThenUntilCoresReadShowsIt() = runTest {
        val core = FakeBackend().apply { gate = CompletableDeferred() }
        val store = store(core)
        store.pick(PresetCard.Announcement)
        store.save()
        runCurrent()
        assertTrue(store.page.saving)
        // Nothing changes while it is on its way.
        store.poster("member")
        store.reset()
        assertEquals(PresetChoice(PresetCard.Announcement, listOf("mods")), store.page.draft)
        core.gate!!.complete(Unit)
        advanceUntilIdle()
        assertEquals(listOf(PresetChoice(PresetCard.Announcement, listOf("mods"))), core.saves)
        // The server took it; core's read doesn't show it yet.
        assertTrue(store.page.saving)
        core.land()
        store.reread()
        assertFalse(store.page.saving)
        assertNull(store.page.draft)
        assertFalse(store.page.dirty)
        assertEquals(ChannelPermissionsText.SAVED, store.page.notice)
        assertEquals(PresetCard.Announcement, store.page.choice?.card)
    }

    @Test
    fun aRefusalSaysTheServersWordsAndKeepsTheChoice() = runTest {
        val core = FakeBackend().apply { fails = "You can only change overwrites for roles below your highest role: Admin" }
        val store = store(core)
        store.pick(PresetCard.ReadOnly)
        store.save()
        advanceUntilIdle()
        assertFalse(store.page.saving)
        assertEquals("You can only change overwrites for roles below your highest role: Admin", store.page.saveError)
        assertTrue(store.page.dirty)
    }

    @Test
    fun anotherAdminsChangeUnderAnUnsavedChoiceIsSaid() = runTest {
        val core = FakeBackend()
        val store = store(core)
        store.pick(PresetCard.ReadOnly)
        core.shown = PresetChoice(PresetCard.Announcement, listOf("member"))
        store.reread()
        assertTrue(store.page.changedElsewhere)
        assertEquals(PresetCard.ReadOnly, store.page.draft?.card)
        // Saving again clears it.
        store.save()
        assertFalse(store.page.changedElsewhere)
    }

    @Test
    fun aSaveExpectsTheRevisionTheChoiceStartedFrom() = runTest {
        val core = FakeBackend().apply { revision = "one" }
        val store = store(core)
        store.pick(PresetCard.ReadOnly)
        // Someone else's save lands under the unsaved choice.
        core.revision = "two"
        core.shown = PresetChoice(PresetCard.Announcement, listOf("member"))
        core.conflict = true
        store.save()
        advanceUntilIdle()
        assertEquals(listOf<String?>("one"), core.expected)
        // Refused: the choice stays, and only the refusal says so.
        assertEquals(PresetCard.ReadOnly, store.page.draft?.card)
        assertEquals(ChannelPermissionsText.NOT_SAVED, store.page.saveError)
        assertEquals("Someone else changed this channel's permissions.", store.page.conflict)
        assertFalse(store.page.changedElsewhere)
        core.conflict = false
        store.save()
        advanceUntilIdle()
        assertEquals(listOf<String?>("one", "two"), core.expected)
    }

    @Test
    fun useTheirsDropsTheRefusedChoiceForTheStoredSet() = runTest {
        val core = FakeBackend().apply { revision = "one" }
        val store = store(core)
        store.pick(PresetCard.ReadOnly)
        core.revision = "two"
        core.shown = PresetChoice(PresetCard.Announcement, listOf("member"))
        core.conflict = true
        store.save()
        advanceUntilIdle()
        assertTrue(store.page.conflict != null)
        store.reset()
        assertNull(store.page.conflict)
        assertNull(store.page.draft)
        assertEquals(PresetCard.Announcement, store.page.choice?.card)
    }

    @Test
    fun aChoicePickedBackFollowsTheReload() = runTest {
        val core = FakeBackend()
        val store = store(core)
        store.pick(PresetCard.ReadOnly)
        store.pick(PresetCard.Normal)
        core.shown = PresetChoice(PresetCard.Announcement, listOf("member"))
        store.reread()
        assertNull(store.page.draft)
        assertFalse(store.page.changedElsewhere)
    }

    @Test
    fun aServerWithoutRevisionsIsSentNone() = runTest {
        val core = FakeBackend()
        val store = store(core)
        store.pick(PresetCard.ReadOnly)
        store.save()
        advanceUntilIdle()
        assertEquals(listOf<String?>(null), core.expected)
    }

    @Test
    fun aStoredSetCatchingUpWithTheChoiceEndsTheDraft() = runTest {
        val core = FakeBackend()
        val store = store(core)
        store.pick(PresetCard.ReadOnly)
        core.shown = PresetChoice(PresetCard.ReadOnly, listOf("admin", "mods"))
        store.reread()
        assertNull(store.page.draft)
        assertFalse(store.page.changedElsewhere)
    }

    @Test
    fun someoneElsesSetLandingInsteadOfTheSaveKeepsTheChoice() = runTest {
        val core = FakeBackend().apply { gate = CompletableDeferred() }
        val store = store(core)
        store.pick(PresetCard.ReadOnly)
        store.save()
        runCurrent()
        core.gate!!.complete(Unit)
        advanceUntilIdle()
        core.shown = PresetChoice(PresetCard.Normal, membersCanAttach = false)
        store.reread()
        assertFalse(store.page.saving)
        assertEquals(ChannelPermissionsText.CHANGED_WHILE_SAVING, store.page.saveError)
        assertEquals(PresetCard.ReadOnly, store.page.draft?.card)
    }

    @Test
    fun aFailedReadEndsTheWaitWithItsWords() = runTest {
        val core = FakeBackend()
        val store = store(core)
        store.pick(PresetCard.ReadOnly)
        store.save()
        core.failing = "The server didn't answer."
        advanceUntilIdle()
        assertFalse(store.page.saving)
        assertEquals(ChannelPermissionsText.recheckFailed("The server didn't answer."), store.page.saveError)
        // What was shown still shows.
        assertTrue(store.page.info is Load.Ready)
    }

    @Test
    fun aFailedReadOfTheRolesDoesntEndTheWait() = runTest {
        val core = FakeBackend().apply { gate = CompletableDeferred() }
        val store = store(core)
        store.pick(PresetCard.ReadOnly)
        store.save()
        runCurrent()
        core.gate!!.complete(Unit)
        // The roles' read failed, the overrides' didn't: still waiting, the set still shown.
        core.failing = "Couldn't load the roles."
        core.overridesFailed = false
        advanceUntilIdle()
        assertTrue(store.page.saving)
        assertNull(store.page.saveError)
        assertTrue(store.page.info is Load.Ready)
        core.failing = null
        core.land()
        store.reread()
        assertFalse(store.page.saving)
        assertEquals(ChannelPermissionsText.SAVED, store.page.notice)
    }

    /** Read-only chosen on revision "one", saved, and refused: someone else made it "two". */
    private fun TestScope.refused(core: FakeBackend): ChannelPermissionsStore {
        core.revision = "one"
        val store = store(core)
        store.pick(PresetCard.ReadOnly)
        core.revision = "two"
        core.shown = PresetChoice(PresetCard.Announcement, listOf("member"))
        core.conflict = true
        store.save()
        return store
    }

    @Test
    fun nothingIsTheirsUntilCoreHasReadTheSetAgain() = runTest {
        val core = FakeBackend().apply { rereading = true }
        val store = refused(core)
        advanceUntilIdle()
        assertTrue(store.page.readingAgain)
        core.conflict = false
        store.save()
        advanceUntilIdle()
        assertEquals("Save is off while it is read", 1, core.expected.size)
        core.rereading = false
        store.reread()
        assertFalse(store.page.readingAgain)
        store.save()
        advanceUntilIdle()
        assertEquals(listOf<String?>("one", "two"), core.expected)
    }

    @Test
    fun aRefusalWhoseReadFailsSaysSoAndKeepsTheChoice() = runTest {
        val core = FakeBackend().apply { rereading = true }
        val store = refused(core)
        advanceUntilIdle()
        core.rereading = false
        core.failing = "The server didn't answer."
        store.reread()
        // The set from before the change isn't shown as the current one.
        assertEquals(Load.Failed("The server didn't answer."), store.page.info)
        assertEquals(PresetCard.ReadOnly, store.page.draft?.card)
        core.failing = null
        store.reread()
        assertEquals(PresetCard.ReadOnly, store.page.draft?.card)
        assertTrue(store.page.conflict != null)
        assertFalse(store.page.readingAgain)
    }

    @Test
    fun aChangeShownUnderTheChoiceIsSavedOver() = runTest {
        val core = FakeBackend().apply { revision = "one" }
        val store = store(core)
        store.pick(PresetCard.ReadOnly)
        core.revision = "two"
        core.shown = PresetChoice(PresetCard.Announcement, listOf("member"))
        store.reread()
        assertTrue(store.page.changedElsewhere)
        store.save()
        advanceUntilIdle()
        assertEquals(listOf<String?>("two"), core.expected)
    }

    @Test
    fun savingAgainAfterAnotherSetLandedExpectsThatOne() = runTest {
        val core = FakeBackend().apply { revision = "one" }
        val store = store(core)
        store.pick(PresetCard.ReadOnly)
        store.save()
        advanceUntilIdle()
        core.revision = "three"
        core.shown = PresetChoice(PresetCard.Normal, membersCanAttach = false)
        store.reread()
        assertEquals(ChannelPermissionsText.CHANGED_WHILE_SAVING, store.page.saveError)
        store.save()
        advanceUntilIdle()
        assertEquals(listOf<String?>("one", "three"), core.expected)
    }

    @Test
    fun savingAgainAfterATakenSaveCouldntBeCheckedExpectsWhatItStored() = runTest {
        val core = FakeBackend().apply {
            revision = "one"
            saved = "two"
        }
        val store = store(core)
        store.pick(PresetCard.ReadOnly)
        core.failing = "The server didn't answer."
        store.save()
        advanceUntilIdle()
        assertEquals(ChannelPermissionsText.recheckFailed("The server didn't answer."), store.page.saveError)
        store.save()
        advanceUntilIdle()
        assertEquals(listOf<String?>("one", "two"), core.expected)
    }

    @Test
    fun choosingTheStoredSetEndsTheRefusalForGood() = runTest {
        val core = FakeBackend()
        val store = refused(core)
        advanceUntilIdle()
        assertTrue(store.page.conflict != null)
        store.pick(PresetCard.Announcement)
        store.poster("mods")
        store.poster("member")
        assertEquals(PresetCard.Announcement, store.page.draft?.card)
        assertNull(store.page.conflict)
        store.pick(PresetCard.ReadOnly)
        assertNull("an old alert doesn't come back", store.page.conflict)
    }

    @Test
    fun aFirstReadFailingOrLoadingShowsSo() = runTest {
        val store = store(FakeBackend().apply { loading = true })
        assertEquals(Load.Loading, store.page.info)
        val failed = store(FakeBackend().apply { failing = "Not allowed" })
        assertEquals(Load.Failed("Not allowed"), failed.page.info)
    }

    @Test
    fun anOlderReadNeverLandsOverANewerOne() = runTest {
        val core = FakeBackend()
        val store = store(core)
        val inside = CountDownLatch(1)
        val release = CountDownLatch(1)
        // The first read has core's old answer and stalls before applying it.
        core.duringRead = {
            core.duringRead = null
            inside.countDown()
            release.await(5, TimeUnit.SECONDS)
        }
        val first = thread { store.read() }
        assertTrue(inside.await(5, TimeUnit.SECONDS))
        core.shown = PresetChoice(PresetCard.Announcement, listOf("mods"))
        // The second read waits for the first, then lands last.
        val second = thread { store.read() }
        release.countDown()
        first.join(5_000)
        second.join(5_000)
        assertEquals(PresetCard.Announcement, store.page.choice?.card)
    }

    @Test
    fun onlyItsOwnViewsReadItAgain() = runTest {
        val core = FakeBackend()
        val store = store(core)
        core.shown = PresetChoice(PresetCard.ReadOnly, listOf("mods"))
        store.refresh(setOf(ViewKey.ChannelOverwrites("other")), requested = false)
        assertEquals(PresetCard.Normal, store.page.choice?.card)
        store.refresh(setOf(ViewKey.Roles("k1")), requested = false)
        assertEquals(PresetCard.ReadOnly, store.page.choice?.card)
    }
}
