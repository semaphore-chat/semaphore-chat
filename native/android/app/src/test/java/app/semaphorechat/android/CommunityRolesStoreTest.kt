// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.screens.CommunityRights
import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.PermissionGroupItem
import app.semaphorechat.android.screens.RoleBlock
import app.semaphorechat.android.screens.RoleEditForm
import app.semaphorechat.android.screens.RoleItem
import app.semaphorechat.android.screens.RoleText
import app.semaphorechat.android.screens.RolesInfo
import app.semaphorechat.android.screens.StoredDisplay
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
import uniffi.semaphore.CoreException
import uniffi.semaphore.ViewKey

/**
 * Settings > Roles and the role editor over a fake core. As core does, the fake changes nothing
 * the store reads until [FakeBackend.land] (core reads the roles again after a change).
 */
@OptIn(ExperimentalCoroutinesApi::class)
class CommunityRolesStoreTest {
    private val BLUE = "#6fb1f5"
    private val PINK = "#ff8fb8"
    private val GREEN = "#5fd49a"

    private class FakeBackend : RolesBackend {
        var rights: CommunityRights? = CommunityRights(createRole = true, updateRole = true, deleteRole = true)
        /** What core's list shows. */
        var shown = listOf(
            role("admin", "Admin", "UPDATE_ROLE"),
            role("mods", "Mods", "KICK_USER"),
            role("crew", "Crew", "SPEAK"),
            RoleItem("member", "Member", listOf("SPEAK"), isDefault = true, fixed = true, editable = true, deleteBlocked = RoleBlock.DefaultRole),
        )
        /** What the server has, shown once [land]ed. */
        var server = shown
        var failing: Load.Failed? = null
        /** Core's last read of the roles failed, its rows still shown. */
        var readFailure: String? = null
        var fails: String? = null
        var gate: CompletableDeferred<Unit>? = null
        val calls = mutableListOf<String>()
        var held = false
        private val heldCalls = AtomicInteger(0)
        val firstHeld = CountDownLatch(1)
        val releaseHeld = CountDownLatch(1)
        val secondHeld = CountDownLatch(1)

        fun land() {
            shown = server
        }

        private fun rolesRead() = RolesRead(
            failing ?: Load.Ready(RolesInfo(shown, setOf("KICK_USER", "SPEAK", "VIDEO"), canCreate = true, canReorder = true, canResetDefaults = true)),
            readFailure ?: failing?.message,
        )

        override fun rights(communityId: String) = rights
        override fun roles(communityId: String): RolesRead {
            if (!held) return rolesRead()
            return when (heldCalls.incrementAndGet()) {
                1 -> {
                    firstHeld.countDown()
                    if (!releaseHeld.await(HOLD_RELEASE_SECONDS, TimeUnit.SECONDS)) {
                        throw AssertionError("the held read was never released")
                    }
                    RolesRead(Load.Loading, null)
                }
                2 -> {
                    secondHeld.countDown()
                    rolesRead()
                }
                else -> rolesRead()
            }
        }
        override fun catalog() = listOf(PermissionGroupItem("voice", listOf("SPEAK", "VIDEO")), PermissionGroupItem("moderation", listOf("KICK_USER")))

        private suspend fun call(what: String) {
            gate?.await()
            fails?.let { throw CoreException.Failed(it) }
            calls += what
        }

        override suspend fun createRole(communityId: String, name: String, actions: List<String>, colour: String?, hoist: Boolean): String {
            call("create $name $actions")
            createdDisplay = colour to hoist
            server = server.dropLast(1) + role("new", name, *actions.toTypedArray()) + server.last()
            return "new"
        }
        /** The last update's `baseActions`. */
        var base: List<String>? = null
        /** The server's answer: it kept another admin's changes. */
        var merged = false

        var createdDisplay: Pair<String?, Boolean>? = null
        /** Every update's colour and grouping. */
        val displays = mutableListOf<DisplayChanges>()
        /** The next update is refused because someone else changed the role. */
        var refusal: CoreException.RoleChanged? = null

        override suspend fun updateRole(
            communityId: String,
            roleId: String,
            name: String?,
            actions: List<String>?,
            baseActions: List<String>?,
            display: DisplayChanges,
        ): Boolean {
            displays += display
            refusal?.let {
                refusal = null
                server = server.map { role -> if (role.id == roleId) role.copy(colour = it.colour, hoist = it.hoist ?: role.hoist) else role }
                throw it
            }
            call("update $roleId $name $actions")
            base = baseActions
            server = server.map {
                if (it.id != roleId) return@map it
                it.copy(
                    name = name ?: it.name,
                    actions = actions ?: it.actions,
                    colour = if (display.colourChanged) display.colour else it.colour,
                    hoist = display.hoist ?: it.hoist,
                )
            }
            return merged
        }
        override suspend fun deleteRole(communityId: String, roleId: String) {
            call("delete $roleId")
            server = server.filterNot { it.id == roleId }
        }
        override suspend fun reorderRoles(communityId: String, roleIds: List<String>) {
            call("reorder $roleIds")
            server = roleIds.map { id -> server.first { it.id == id } } + server.filter { it.fixed }
        }
        override suspend fun resetDefaultRoles(communityId: String) = call("reset")

        companion object {
            fun role(id: String, name: String, vararg actions: String) =
                RoleItem(id, name, actions.toList(), editable = true, deletable = true, canMoveUp = true, canMoveDown = true)
        }
    }

    /** A server with colour and grouping: Crew blue and not shown separately. */
    private fun coloured() = FakeBackend().apply {
        shown = shown.map { if (it.id == "crew") it.copy(colour = BLUE, hoist = false) else it.copy(hoist = false) }
        server = shown
    }

    @Test
    fun colourAndGroupingSaveWithTheirBasesAndCountAsUnsaved() = runTest {
        val core = coloured()
        val store = store(core)
        store.openEditor("crew")
        assertTrue(store.form("crew").showDisplay)
        store.setColour("crew", null)
        store.setHoist("crew", true)
        assertEquals(2, store.form("crew").changes)
        store.save("crew")
        runCurrent()
        assertEquals(DisplayChanges(colourChanged = true, colour = null, baseColour = BLUE, hoist = true, baseHoist = false), core.displays.single())
        core.land()
        store.read()
        assertEquals(RoleText.SAVED, store.form("crew").notice)
        assertFalse(store.form("crew").dirty)
    }

    @Test
    fun aRefusedSaveKeepsTheUsersEditsShowsWhatIsSavedAndOffersIt() = runTest {
        val core = coloured()
        val store = store(core)
        store.openEditor("crew")
        store.setColour("crew", PINK)
        core.refusal = CoreException.RoleChanged("This role changed", GREEN, true)
        store.save("crew")
        advanceUntilIdle()
        core.land()
        store.read()
        var form = store.form("crew")
        assertEquals(StoredDisplay(GREEN, true), form.stale)
        assertNull(form.saveError)
        // The colour the user chose stays; the grouping they left alone follows.
        assertEquals(PINK, form.draft.colour)
        assertTrue(form.draft.hoist)
        assertEquals(1, form.changes)
        store.useTheirs("crew")
        form = store.form("crew")
        assertNull(form.stale)
        assertEquals(GREEN, form.draft.colour)
        assertFalse(form.dirty)
    }

    @Test
    fun savingAgainAfterARefusalSendsWhatIsSavedAsTheBase() = runTest {
        val core = coloured()
        val store = store(core)
        store.openEditor("crew")
        store.setColour("crew", PINK)
        core.refusal = CoreException.RoleChanged("This role changed", GREEN, false)
        store.save("crew")
        advanceUntilIdle()
        core.land()
        store.read()
        store.save("crew")
        advanceUntilIdle()
        assertEquals(DisplayChanges(colourChanged = true, colour = PINK, baseColour = GREEN), core.displays.last())
    }

    @Test
    fun aRefusalThatMovedNeitherIsAnOrdinaryFailure() = runTest {
        val core = coloured()
        val store = store(core)
        store.openEditor("crew")
        store.setColour("crew", PINK)
        core.refusal = CoreException.RoleChanged("This role changed", BLUE, false)
        store.save("crew")
        advanceUntilIdle()
        assertNull(store.form("crew").stale)
        assertEquals("This role changed", store.form("crew").saveError)
    }

    /** Another admin turns Crew's grouping on. */
    private fun FakeBackend.othersGroupCrew() {
        server = server.map { if (it.id == "crew") it.copy(hoist = true) else it }
    }

    @Test
    fun aGroupingChangedElsewhereBeforeTheSaveIsShownNotReported() = runTest {
        val core = coloured()
        val store = store(core)
        store.openEditor("crew")
        store.setColour("crew", PINK)
        core.othersGroupCrew()
        core.land()
        store.read()
        store.save("crew")
        runCurrent()
        core.land()
        store.read()
        val form = store.form("crew")
        assertFalse(form.saving)
        assertNull(form.saveError)
        assertEquals(RoleText.SAVED, form.notice)
        assertTrue(form.draft.hoist)
        assertFalse(form.dirty)
    }

    @Test
    fun aColourChangedElsewhereDuringARenameIsShownNotReported() = runTest {
        val core = coloured()
        val store = store(core)
        store.openEditor("crew")
        store.setName("crew", "Pit crew")
        store.save("crew")
        runCurrent()
        core.server = core.server.map { if (it.id == "crew") it.copy(colour = GREEN) else it }
        core.land()
        store.read()
        val form = store.form("crew")
        assertFalse(form.saving)
        assertNull(form.saveError)
        assertEquals(GREEN, form.draft.colour)
        assertFalse(form.dirty)
    }

    @Test
    fun aSaveTheListNeverShowsStopsWaiting() = runTest {
        val core = coloured()
        val store = store(core)
        store.openEditor("crew")
        store.setColour("crew", PINK)
        store.save("crew")
        advanceUntilIdle()
        var form = store.form("crew")
        assertFalse(form.saving)
        assertEquals(RoleText.NOT_SHOWN, form.saveError)
        assertEquals(PINK, form.draft.colour)
        // It shows after all.
        core.land()
        store.read()
        form = store.form("crew")
        assertNull(form.saveError)
        assertEquals(RoleText.SAVED, form.notice)
        assertFalse(form.dirty)
    }

    @Test
    fun aSecondConflictShowsTheNewerValues() = runTest {
        val core = coloured()
        val store = store(core)
        store.openEditor("crew")
        store.setColour("crew", PINK)
        core.refusal = CoreException.RoleChanged("This role changed", GREEN, false)
        store.save("crew")
        advanceUntilIdle()
        core.land()
        store.read()
        core.refusal = CoreException.RoleChanged("This role changed", null, true)
        store.save("crew")
        advanceUntilIdle()
        core.land()
        store.read()
        val form = store.form("crew")
        assertEquals(StoredDisplay(null, true), form.stale)
        assertEquals(PINK, form.draft.colour)
        assertTrue(form.draft.hoist)
        assertEquals(DisplayChanges(colourChanged = true, colour = PINK, baseColour = GREEN), core.displays.last())
    }

    @Test
    fun aRoleDeletedDuringARefusedSaveClosesItsPage() = runTest {
        val core = coloured()
        val store = store(core)
        store.openEditor("crew")
        store.setColour("crew", PINK)
        core.refusal = CoreException.RoleChanged("This role changed", GREEN, false)
        core.server = core.server.filterNot { it.id == "crew" }
        store.save("crew")
        advanceUntilIdle()
        core.land()
        store.read()
        assertTrue(store.state.gone("crew"))
        assertEquals(Load.Loading, store.state.editForm("crew"))
    }

    @Test
    fun anOlderServerAndMemberHaveNoColourOrGrouping() = runTest {
        val old = store(FakeBackend())
        assertFalse(old.form("crew").showDisplay)
        assertFalse(old.form(null).showDisplay)
        val new = store(coloured())
        assertFalse(new.form("member").showDisplay)
        assertTrue(new.form(null).showDisplay)
    }

    @Test
    fun aHexThatIsNoColourHoldsTheSave() = runTest {
        val core = coloured()
        val store = store(core)
        store.openEditor("crew")
        store.setHoist("crew", true)
        store.setColourInvalid("crew", true)
        store.save("crew")
        advanceUntilIdle()
        assertTrue(core.displays.isEmpty())
        store.resetEdits("crew")
        assertEquals(1, store.form("crew").resets)
    }

    @Test
    fun createRoleSendsTheChosenColourAndGrouping() = runTest {
        val core = coloured()
        val store = store(core)
        store.openEditor(null)
        store.setName(null, "Hosts")
        store.setAction(null, "SPEAK", true)
        store.setColour(null, PINK)
        store.setHoist(null, true)
        store.save(null)
        advanceUntilIdle()
        assertEquals(PINK to true, core.createdDisplay)
    }

    private fun TestScope.store(core: FakeBackend = FakeBackend()) = CommunityRolesStore("c1", core, this).also { it.read() }

    private val CommunityRolesStore.state get() = model.value

    private fun CommunityRolesStore.form(id: String?): RoleEditForm = (state.editForm(id) as Load.Ready).value

    private fun CommunityRolesStore.ids() = (state.roles as Load.Ready).value.roles.map { it.id }

    @Test
    fun aMoveSpinsUntilCoresListShowsItThenTheNextMayGo() = runTest {
        val core = FakeBackend()
        val store = store(core)
        store.move("crew", up = true)
        assertEquals("crew", store.state.page().moving)
        // A second move waits for the first.
        store.move("admin", up = false)
        advanceUntilIdle()
        assertEquals(listOf("reorder [admin, crew, mods]"), core.calls)
        // The server took it, core's list doesn't show it yet: still moving.
        assertEquals("crew", store.state.page().moving)
        core.land()
        store.refresh(setOf(ViewKey.Roles("c1")), requested = false)
        assertNull(store.state.page().moving)
        assertEquals(listOf("admin", "crew", "mods", "member"), store.ids())
    }

    @Test
    fun aRefusedMoveSaysTheServersWords() = runTest {
        val core = FakeBackend().apply { fails = "You can only move roles below yours" }
        val store = store(core)
        store.move("mods", up = true)
        advanceUntilIdle()
        assertNull(store.state.page().moving)
        assertEquals("You can only move roles below yours", store.state.page().moveError)
        // No neighbour that way: nothing is sent.
        core.fails = null
        store.move("admin", up = true)
        assertNull(store.state.page().moving)
    }

    @Test
    fun theDeleteQuestionStaysBusyUntilTheAnswerAndTheRoleIsHiddenUntilCoreDropsIt() = runTest {
        val core = FakeBackend().apply { gate = CompletableDeferred() }
        val store = store(core)
        store.askDelete("mods")
        store.confirmDelete()
        runCurrent()
        // Cancel does nothing while the server has it.
        store.cancelDelete()
        assertTrue(store.state.page().deleting)
        assertEquals("mods", store.state.page().confirmDelete?.id)
        core.gate!!.complete(Unit)
        advanceUntilIdle()
        assertNull(store.state.page().confirmDelete)
        // Core's list still has it until it reads again: hidden meanwhile.
        assertEquals(listOf("admin", "crew", "member"), store.ids())
        core.land()
        store.read()
        assertEquals(emptySet<String>(), store.state.deleted)
    }

    @Test
    fun aRefusedDeleteKeepsTheQuestionWithTheServersWords() = runTest {
        val core = FakeBackend().apply { fails = "This role ranks at or above yours" }
        val store = store(core)
        store.askDelete("mods")
        store.confirmDelete()
        advanceUntilIdle()
        assertEquals("mods", store.state.page().confirmDelete?.id)
        assertEquals("This role ranks at or above yours", store.state.page().deleteError)
        assertTrue("mods" in store.ids())
        store.cancelDelete()
        assertNull(store.state.page().confirmDelete)
    }

    @Test
    fun resetAsksAndClosesOnlyOnSuccess() = runTest {
        val core = FakeBackend().apply { fails = "Nope" }
        val store = store(core)
        store.askReset()
        store.confirmReset()
        advanceUntilIdle()
        assertTrue(store.state.page().confirmReset)
        assertEquals("Nope", store.state.page().resetError)
        core.fails = null
        store.confirmReset()
        advanceUntilIdle()
        assertFalse(store.state.page().confirmReset)
        assertEquals(listOf("reset"), core.calls)
    }

    @Test
    fun aSavedEditKeepsItsDraftUntilCoreShowsIt() = runTest {
        val core = FakeBackend()
        val store = store(core)
        store.openEditor("crew")
        store.setName("crew", "Pit crew")
        store.setAction("crew", "VIDEO", true)
        // One the user can't grant stays as it is.
        store.setAction("crew", "BAN_USER", true)
        assertEquals(2, store.form("crew").changes)
        store.save("crew")
        runCurrent()
        assertEquals(listOf("update crew Pit crew [SPEAK, VIDEO]"), core.calls)
        // The server has it; core's list doesn't yet: the draft stays, the bar spins.
        assertEquals("Pit crew", store.form("crew").draft.name)
        assertTrue(store.form("crew").saving)
        core.land()
        store.refresh(setOf(ViewKey.Roles("c1")), requested = false)
        val form = store.form("crew")
        assertFalse(form.saving)
        assertFalse(form.dirty)
        assertEquals("Pit crew", form.draft.name)
        assertEquals(RoleText.SAVED, form.notice)
    }

    @Test
    fun resetAfterTheRoleMovedLeavesNothingUnsaved() = runTest {
        val core = FakeBackend()
        val store = store(core)
        store.openEditor("crew")
        store.setAction("crew", "VIDEO", true)
        core.shown = core.shown.map { if (it.id == "crew") it.copy(name = "Road crew", actions = listOf("SPEAK", "KICK_USER")) else it }
        store.refresh(setOf(ViewKey.Roles("c1")), requested = false)
        store.resetEdits("crew")
        val form = store.form("crew")
        assertEquals("Road crew", form.draft.name)
        assertFalse(form.dirty)
    }

    @Test
    fun aSaveCountsItsChangesFromWhatTheEditorOpenedWith() = runTest {
        val core = FakeBackend().apply { merged = true }
        val store = store(core)
        store.openEditor("crew")
        store.setAction("crew", "VIDEO", true)
        // Another admin renames the role and adds an action while it is being edited.
        core.shown = core.shown.map { if (it.id == "crew") it.copy(name = "Road crew", actions = listOf("SPEAK", "KICK_USER")) else it }
        core.server = core.shown
        store.refresh(setOf(ViewKey.Roles("c1")), requested = false)
        assertEquals(1, store.form("crew").changes)
        store.save("crew")
        advanceUntilIdle()
        // Neither the old name nor a removal of their action is sent.
        assertEquals("update crew null [SPEAK, VIDEO]", core.calls.single())
        assertEquals(listOf("SPEAK"), core.base)
        val form = store.form("crew")
        assertFalse(form.saving)
        assertFalse(form.dirty)
        assertEquals(RoleText.MERGED, form.notice)
    }

    @Test
    fun aRenameSendsNoBaseActions() = runTest {
        val core = FakeBackend()
        val store = store(core)
        store.openEditor("crew")
        store.setName("crew", "Pit crew")
        store.save("crew")
        advanceUntilIdle()
        assertNull(core.base)
    }

    @Test
    fun anotherAdminsVersionLandingEndsTheSaveAndKeepsTheDraftUnsaved() = runTest {
        val core = FakeBackend()
        val store = store(core)
        store.openEditor("crew")
        store.setName("crew", "Pit crew")
        store.save("crew")
        runCurrent()
        // Someone else's change to the role is what core reads next.
        core.server = core.server.map { if (it.id == "crew") it.copy(name = "Road crew", actions = listOf("VIDEO")) else it }
        core.land()
        store.refresh(setOf(ViewKey.Roles("c1")), requested = false)
        val form = store.form("crew")
        assertFalse(form.saving)
        assertEquals(RoleText.CHANGED_WHILE_SAVING, form.saveError)
        assertEquals("Pit crew", form.draft.name)
        assertEquals(setOf("VIDEO"), form.draft.actions)
        assertTrue(form.dirty)
        // The draft takes input again and saves against the new version.
        store.setAction("crew", "SPEAK", true)
        store.save("crew")
        advanceUntilIdle()
        assertEquals("update crew Pit crew [SPEAK, VIDEO]", core.calls.last())
    }

    @Test
    fun aFailedReReadEndsAnAcceptedSaveWithCoresWords() = runTest {
        val core = FakeBackend()
        val store = store(core)
        store.openEditor("crew")
        store.setName("crew", "Pit crew")
        core.gate = CompletableDeferred()
        store.save("crew")
        runCurrent()
        // The server takes it; core's read after fails, its old rows still shown.
        core.readFailure = "The server didn't answer."
        core.gate!!.complete(Unit)
        advanceUntilIdle()
        val form = store.form("crew")
        assertFalse(form.saving)
        assertEquals(RoleText.recheckFailed("The server didn't answer."), form.saveError)
        assertEquals("Pit crew", form.draft.name)
    }

    @Test
    fun aFailedReReadEndsAnAcceptedMove() = runTest {
        val core = FakeBackend().apply { readFailure = "The server didn't answer." }
        val store = store(core)
        store.move("crew", up = true)
        advanceUntilIdle()
        assertNull(store.state.page().moving)
        assertEquals(RoleText.recheckFailed("The server didn't answer."), store.state.page().moveError)
    }

    @Test
    fun anActionTheCatalogDoesntListIsKeptOnSave() = runTest {
        val core = FakeBackend()
        core.shown = core.shown.map { if (it.id == "crew") it.copy(actions = listOf("SPEAK", "FUTURE_X")) else it }
        core.server = core.shown
        val store = store(core)
        store.openEditor("crew")
        assertEquals("other", store.form("crew").groups.last().id)
        store.setAction("crew", "VIDEO", true)
        store.save("crew")
        advanceUntilIdle()
        assertEquals(listOf("update crew null [FUTURE_X, SPEAK, VIDEO]"), core.calls)
    }

    @Test
    fun aSaveChecksTheNameAndThePermissionsFirst() = runTest {
        val core = FakeBackend()
        val store = store(core)
        store.openEditor("crew")
        store.setName("crew", " Mods ")
        store.setAction("crew", "SPEAK", false)
        store.save("crew")
        assertEquals(RoleText.NAME_TAKEN, store.form("crew").nameError)
        assertEquals(RoleText.NO_ACTIONS, store.form("crew").actionsError)
        assertTrue(core.calls.isEmpty())
    }

    @Test
    fun aFailedSaveKeepsTheDraftWithTheServersWords() = runTest {
        val core = FakeBackend().apply { fails = "Role name already exists" }
        val store = store(core)
        store.openEditor("crew")
        store.setName("crew", "Crew 2")
        store.save("crew")
        advanceUntilIdle()
        assertEquals("Role name already exists", store.form("crew").saveError)
        assertEquals("Crew 2", store.form("crew").draft.name)
        assertFalse(store.form("crew").saving)
    }

    @Test
    fun aDefaultRolesNameNeverChanges() = runTest {
        val store = store()
        store.openEditor("member")
        store.setName("member", "Everyone")
        assertEquals("Member", store.form("member").draft.name)
        assertTrue(store.form("member").nameLocked)
    }

    @Test
    fun aRoleTheUserCantEditOpensReadOnly() = runTest {
        val core = FakeBackend()
        core.shown = core.shown.map { if (it.id == "admin") it.copy(editable = false, editBlocked = RoleBlock.Rank) else it }
        val store = store(core)
        store.openEditor("admin")
        store.setAction("admin", "SPEAK", true)
        assertEquals(RoleText.RANK, store.form("admin").readOnly)
        assertFalse(store.form("admin").dirty)
    }

    @Test
    fun createMakesTheRoleAndSaysSoOnce() = runTest {
        val core = FakeBackend()
        val store = store(core)
        store.openEditor(null)
        assertFalse(store.form(null).dirty)
        store.setName(null, "Crew 2")
        store.setAction(null, "SPEAK", true)
        store.save(null)
        advanceUntilIdle()
        assertEquals(listOf("create Crew 2 [SPEAK]"), core.calls)
        assertEquals("new", store.state.edit?.created)
        store.consumeCreated("new")
        assertNull(store.state.edit)
    }

    @Test
    fun deletingFromTheEditorHidesTheRoleSoItsPageCloses() = runTest {
        val core = FakeBackend()
        val store = store(core)
        store.openEditor("mods")
        store.askDeleteEdited("mods")
        store.confirmDeleteEdited("mods")
        advanceUntilIdle()
        assertTrue(store.state.gone("mods"))
        assertFalse(store.state.gone("crew"))
    }

    @Test
    fun leavingThePageDropsItsSheetAndQuestionsButNotOneOnItsWay() = runTest {
        val core = FakeBackend().apply { gate = CompletableDeferred() }
        val store = store(core)
        store.openRow("crew")
        store.askReset()
        store.askDelete("mods")
        store.confirmDelete()
        runCurrent()
        store.leavePage()
        assertNull(store.state.open)
        assertFalse(store.state.confirmReset)
        assertEquals("mods", store.state.confirmDelete?.id)
        core.gate!!.complete(Unit)
        advanceUntilIdle()
        assertNull(store.state.confirmDelete)
    }

    @Test
    fun anEditorsDraftGoesWithItsPage() = runTest {
        val store = store()
        store.openEditor("crew")
        store.setName("crew", "Pit crew")
        store.forgetEditor(setOf("crew"))
        assertEquals("Pit crew", store.form("crew").draft.name)
        store.forgetEditor(emptySet())
        assertNull(store.state.edit)
    }

    @Test
    fun onlyItsCommunitysRolesAndRightsReadItAgain() = runTest {
        val core = FakeBackend()
        val store = store(core)
        core.rights = null
        store.refresh(setOf(ViewKey.Roles("c2"), ViewKey.Channels("c1")), requested = false)
        assertEquals(CommunityRights(createRole = true, updateRole = true, deleteRole = true), store.state.rights)
        store.refresh(setOf(ViewKey.CommunityPermissions("c1")), requested = false)
        assertNull(store.state.rights)
    }

    @Test
    fun aFailedListShowsOnTheEditorToo() = runTest {
        val core = FakeBackend().apply { failing = Load.Failed("The server didn't answer.") }
        val store = store(core)
        assertEquals(Load.Failed("The server didn't answer."), store.state.editForm("crew"))
        assertEquals(Load.Failed("The server didn't answer."), store.state.page().roles)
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
        }, "roles-first-read")
        val second = Thread({
            try {
                secondRead()
            } catch (failure: Throwable) {
                secondFailure.set(failure)
            }
        }, "roles-second-read")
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
        val store = CommunityRolesStore("c1", core, this)
        aLateReadDoesNotOverwriteANewerOne(
            core,
            { store.state.roles is Load.Ready },
            { store.read() },
            { store.refresh(emptySet(), requested = true) },
        )
    }

    private companion object {
        const val HOLD_RELEASE_SECONDS = 10L
        const val SECOND_READ_WAIT_MS = 500L
    }
}
