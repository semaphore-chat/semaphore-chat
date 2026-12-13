// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.screens.Blocked
import app.semaphorechat.android.screens.CommunityRights
import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.MemberRoleRow
import app.semaphorechat.android.screens.MemberRolesInfo
import app.semaphorechat.android.screens.PersonRow
import app.semaphorechat.android.screens.RoleAssignText
import app.semaphorechat.android.screens.RoleBlock
import app.semaphorechat.android.screens.RoleChange
import app.semaphorechat.android.screens.RoleItem
import app.semaphorechat.android.screens.RoleMembersModel
import app.semaphorechat.android.screens.RolesInfo
import app.semaphorechat.android.screens.roleBlockReason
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
import uniffi.semaphore.AdminAction
import uniffi.semaphore.AdminActionKind
import uniffi.semaphore.AdminActionState
import uniffi.semaphore.AdminOp
import uniffi.semaphore.CoreException
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import uniffi.semaphore.ViewKey

/**
 * Manage roles and a role's Members over a fake core. As core does, the fake changes nothing the
 * store reads until [FakeBackend.land] (core reads the member's roles and the holders again after
 * a change).
 */
@OptIn(ExperimentalCoroutinesApi::class)
class RoleAssignStoreTest {
    private class FakeBackend : RoleAssignBackend {
        var rights: CommunityRights? = CommunityRights(updateRole = true, assignRoles = true)
        val roles = listOf(
            RoleItem("admin", "Admin", listOf("UPDATE_ROLE"), assignBlocked = RoleBlock.Rank),
            RoleItem("mods", "Mods", listOf("KICK_USER"), assignable = true),
            RoleItem("crew", "Crew", listOf("SPEAK"), assignable = true),
            RoleItem("member", "Member", listOf("SPEAK"), isDefault = true, fixed = true, assignable = true),
        )
        var rolesShown: List<RoleItem> = roles
        val people = listOf(PersonRow("ada", "Ada", "@ada"), PersonRow("bo", "Bo", "@bo", avatarFileId = "pic-bo"), PersonRow("cy", "Cy"))
        var community: List<PersonRow> = people
        /** What core shows: each member's roles. */
        var shown = mapOf("ada" to setOf("member", "crew"), "bo" to setOf("member"), "cy" to setOf("member"))
        /** What the server has, shown once [land]ed. */
        var server = shown
        var changeable = setOf("mods", "crew", "member")
        var notAllowed: Blocked? = null
        /** Core's last read of a member's roles or a role's holders failed (its rows still shown). */
        var readFailure: String? = null
        /** The gives (true) and takes (false) core has on their way, by member and role. */
        var running: Map<String, Map<String, Boolean>> = emptyMap()
        /** The next member read takes what core shows, then waits here before it returns. */
        var holdNextRead: Pair<CountDownLatch, CountDownLatch>? = null
        var fails: String? = null
        var gate: CompletableDeferred<Unit>? = null
        val calls = mutableListOf<String>()

        fun land() {
            shown = server
        }

        override fun rights(communityId: String) = rights
        override fun roles(communityId: String) = RolesRead(Load.Ready(RolesInfo(rolesShown)))
        override fun memberRoles(communityId: String, userId: String): MemberRolesRead {
            val read = MemberRolesRead(
                Load.Ready(MemberRolesInfo(shown[userId].orEmpty(), changeable, notAllowed, running[userId].orEmpty())),
                readFailure,
            )
            holdNextRead?.let { (entered, release) ->
                holdNextRead = null
                entered.countDown()
                check(release.await(10, TimeUnit.SECONDS))
            }
            return read
        }
        override fun roleMembers(communityId: String, roleId: String) = HoldersRead(
            // Core's holders carry no picture.
            Load.Ready(people.filter { roleId in shown[it.id].orEmpty() }.map { it.copy(avatarFileId = null) }),
            readFailure,
        )
        override fun community(communityId: String) = CommunityPeople(Load.Ready(community))

        private suspend fun call(what: String) {
            gate?.await()
            fails?.let { throw CoreException.Failed(it) }
            calls += what
        }

        override suspend fun assignRole(communityId: String, userId: String, roleId: String) {
            call("give $userId $roleId")
            server = server + (userId to server[userId].orEmpty() + roleId)
        }
        override suspend fun unassignRole(communityId: String, userId: String, roleId: String) {
            call("take $userId $roleId")
            server = server + (userId to server[userId].orEmpty() - roleId)
        }
    }

    private fun TestScope.store(core: FakeBackend = FakeBackend()) = RoleAssignStore("c1", core, this)

    private fun RoleAssignStore.rows(userId: String): List<MemberRoleRow> = (model.value.memberPage(userId).rows as Load.Ready).value

    private fun RoleAssignStore.row(userId: String, roleId: String) = rows(userId).single { it.role.id == roleId }

    private fun RoleAssignStore.page(roleId: String): RoleMembersModel = model.value.rolePage(roleId)

    private fun RoleMembersModel.holderIds() = (holders as Load.Ready).value.map { it.person.id }

    private fun RoleMembersModel.candidateIds() = (candidates as Load.Ready).value.map { it.id }

    @Test
    fun manageRolesShowsEveryRoleWithWhatTheyHoldAndCoresLocks() = runTest {
        val store = store()
        store.openMember("ada")
        assertEquals(listOf("admin", "mods", "crew", "member"), store.rows("ada").map { it.role.id })
        assertEquals(listOf(false, false, true, true), store.rows("ada").map { it.checked })
        // Outside the changeable set: the role's own reason from core.
        assertEquals(roleBlockReason(RoleBlock.Rank, RoleChange.Assign), store.row("ada", "admin").blocked)
        assertFalse(store.row("ada", "admin").enabled)
        assertTrue(store.row("ada", "mods").enabled)
        assertEquals("Ada", store.model.value.memberPage("ada").person?.name)
        assertNull(store.model.value.memberPage("ada").locked)
    }

    @Test
    fun aMemberWhoOutranksTheUserLocksEveryBoxWithWhy() = runTest {
        val core = FakeBackend().apply {
            notAllowed = Blocked.Rank
            changeable = emptySet()
        }
        val store = store(core)
        store.openMember("ada")
        assertEquals(RoleAssignText.MEMBER_RANK, store.model.value.memberPage("ada").locked)
        assertTrue(store.rows("ada").none { it.enabled })
    }

    @Test
    fun aRoleTheyCanGiveButTheMemberOutranksSaysSo() = runTest {
        val core = FakeBackend().apply { changeable = setOf("crew", "member") }
        val store = store(core)
        store.openMember("ada")
        assertEquals(RoleAssignText.MEMBER_RANK, store.row("ada", "mods").blocked)
    }

    @Test
    fun aTickSpinsUntilTheServerAnswersAndCoreShowsIt() = runTest {
        val core = FakeBackend()
        val store = store(core)
        store.openMember("ada")
        core.gate = CompletableDeferred()
        store.change("ada", "mods", give = true)
        runCurrent()
        // On its way: the box shows the tick, busy; a second tap does nothing.
        assertTrue(store.row("ada", "mods").checked)
        assertTrue(store.row("ada", "mods").busy)
        store.change("ada", "mods", give = false)
        core.gate!!.complete(Unit)
        advanceUntilIdle()
        assertEquals(listOf("give ada mods"), core.calls)
        // The server took it, core hasn't read it again: still busy, still ticked.
        assertTrue(store.row("ada", "mods").busy)
        assertTrue(store.row("ada", "mods").checked)
        core.land()
        store.refresh(setOf(ViewKey.MemberRoles("c1", "ada")), requested = false)
        assertFalse(store.row("ada", "mods").busy)
        assertTrue(store.row("ada", "mods").checked)
    }

    @Test
    fun aRefusalPutsTheBoxBackWithTheServersWords() = runTest {
        val core = FakeBackend().apply { fails = "You can only change the roles of members ranked below you" }
        val store = store(core)
        store.openMember("ada")
        store.change("ada", "crew", give = false)
        advanceUntilIdle()
        val row = store.row("ada", "crew")
        assertTrue(row.checked)
        assertFalse(row.busy)
        assertEquals("You can only change the roles of members ranked below you", row.error)
        // Trying again clears it.
        core.fails = null
        store.change("ada", "crew", give = false)
        assertNull(store.row("ada", "crew").error)
    }

    @Test
    fun aRefusalWithoutWordsSaysWhichWayItFailed() = runTest {
        val core = FakeBackend().apply { fails = "" }
        val store = store(core)
        store.openMember("bo")
        store.change("bo", "crew", give = true)
        advanceUntilIdle()
        assertEquals(RoleAssignText.GIVE_FAILED, store.row("bo", "crew").error)
        store.change("bo", "member", give = false)
        advanceUntilIdle()
        assertEquals(RoleAssignText.TAKE_FAILED, store.row("bo", "member").error)
    }

    @Test
    fun anAcceptedChangeEndsWhenCoresReReadFails() = runTest {
        val core = FakeBackend()
        val store = store(core)
        store.openMember("ada")
        store.change("ada", "mods", give = true)
        advanceUntilIdle()
        assertTrue(store.row("ada", "mods").busy)
        core.readFailure = "The server didn't answer."
        store.read()
        val row = store.row("ada", "mods")
        assertFalse(row.busy)
        assertFalse(row.checked)
        assertEquals(RoleAssignText.recheckFailed("The server didn't answer."), row.error)
    }

    @Test
    fun severalRolesCanBeOnTheirWayAtOnce() = runTest {
        val core = FakeBackend()
        val store = store(core)
        store.openMember("bo")
        core.gate = CompletableDeferred()
        store.change("bo", "mods", give = true)
        store.change("bo", "crew", give = true)
        runCurrent()
        assertTrue(store.row("bo", "mods").busy && store.row("bo", "crew").busy)
        core.gate!!.complete(Unit)
        advanceUntilIdle()
        assertEquals(setOf("give bo mods", "give bo crew"), core.calls.toSet())
    }

    @Test
    fun theMemberRoleIsAnOrdinaryBox() = runTest {
        val core = FakeBackend()
        val store = store(core)
        store.openMember("cy")
        assertTrue(store.row("cy", "member").enabled)
        store.change("cy", "member", give = false)
        advanceUntilIdle()
        core.land()
        store.read()
        assertFalse(store.row("cy", "member").checked)
        assertEquals(listOf("take cy member"), core.calls)
    }

    @Test
    fun aRolesMembersListsHoldersWithPicturesAndTheRestToAdd() = runTest {
        val core = FakeBackend()
        val store = store(core)
        store.openRole("member")
        val page = store.page("member")
        assertEquals(listOf("ada", "bo", "cy"), page.holderIds())
        // Core's holders have no picture: the community's row gives it.
        assertEquals("pic-bo", (page.holders as Load.Ready).value.single { it.person.id == "bo" }.person.avatarFileId)
        assertEquals(3, page.total)
        assertEquals(emptyList<String>(), page.candidateIds())
        assertTrue(page.canChange)
        store.openRole("crew")
        assertEquals(listOf("ada"), store.page("crew").holderIds())
        assertEquals(listOf("bo", "cy"), store.page("crew").candidateIds())
    }

    @Test
    fun theSearchFiltersHoldersAndCandidates() = runTest {
        val store = store()
        store.openRole("crew")
        store.setQuery("crew", "@b")
        assertEquals(emptyList<String>(), store.page("crew").holderIds())
        assertEquals(1, store.page("crew").total)
        assertEquals(listOf("bo"), store.page("crew").candidateIds())
        store.setQuery("crew", "ADA")
        assertEquals(listOf("ada"), store.page("crew").holderIds())
    }

    @Test
    fun addingSpinsUntilTheHolderShowsThenMovesThemOver() = runTest {
        val core = FakeBackend()
        val store = store(core)
        store.openRole("crew")
        store.change("bo", "crew", give = true)
        assertEquals(setOf("bo"), store.page("crew").adding)
        advanceUntilIdle()
        assertEquals(setOf("bo"), store.page("crew").adding)
        assertEquals(listOf("bo", "cy"), store.page("crew").candidateIds())
        core.land()
        store.refresh(setOf(ViewKey.RoleMembers("c1", "crew")), requested = false)
        assertEquals(emptySet<String>(), store.page("crew").adding)
        assertEquals(listOf("ada", "bo"), store.page("crew").holderIds())
        assertEquals(listOf("cy"), store.page("crew").candidateIds())
    }

    @Test
    fun removingSpinsOnTheRowAndARefusalStaysOnIt() = runTest {
        val core = FakeBackend().apply { gate = CompletableDeferred() }
        val store = store(core)
        store.openRole("crew")
        store.change("ada", "crew", give = false)
        runCurrent()
        assertTrue((store.page("crew").holders as Load.Ready).value.single().removing)
        core.fails = "You cannot remove a role that restricts you in a channel"
        core.gate!!.complete(Unit)
        advanceUntilIdle()
        val holder = (store.page("crew").holders as Load.Ready).value.single()
        assertFalse(holder.removing)
        assertEquals("You cannot remove a role that restricts you in a channel", holder.error)
    }

    @Test
    fun anAddRefusalShowsOnTheCandidate() = runTest {
        val core = FakeBackend().apply { fails = "User is banned from this community" }
        val store = store(core)
        store.openRole("crew")
        store.change("cy", "crew", give = true)
        advanceUntilIdle()
        assertEquals(mapOf("cy" to "User is banned from this community"), store.page("crew").addErrors)
        assertEquals(emptySet<String>(), store.page("crew").adding)
    }

    @Test
    fun bothPagesOpenAChangeEndsOnlyOnceBothShowIt() = runTest {
        val core = FakeBackend()
        val store = store(core)
        store.openMember("bo")
        store.openRole("crew")
        store.change("bo", "crew", give = true)
        advanceUntilIdle()
        core.land()
        store.read()
        assertFalse(store.row("bo", "crew").busy)
        assertEquals(emptySet<String>(), store.page("crew").adding)
    }

    @Test
    fun aRoleTheUserCantGiveIsReadOnlyWithWhy() = runTest {
        val core = FakeBackend()
        val store = store(core)
        store.openRole("admin")
        val page = store.page("admin")
        assertEquals(roleBlockReason(RoleBlock.Rank, RoleChange.Assign), page.locked)
        assertFalse(page.canChange)
        core.rights = CommunityRights(updateRole = true)
        store.read()
        store.openRole("crew")
        assertEquals(roleBlockReason(RoleBlock.Missing, RoleChange.Assign), store.page("crew").locked)
    }

    @Test
    fun goneRolesAndMembersAreKnownOnlyOnceTheListsAre() = runTest {
        val core = FakeBackend()
        val store = store(core)
        assertFalse(store.model.value.roleGone("crew"))
        store.openRole("crew")
        assertFalse(store.model.value.roleGone("crew"))
        core.rolesShown = core.roles.filterNot { it.id == "crew" }
        store.read()
        assertTrue(store.model.value.roleGone("crew"))
        store.openMember("cy")
        assertFalse(store.model.value.memberGone("cy"))
        core.community = core.people.filterNot { it.id == "cy" }
        store.refresh(setOf(ViewKey.Members("c1")), requested = false)
        assertTrue(store.model.value.memberGone("cy"))
    }

    @Test
    fun onlyThisCommunitysBurstsReadAgain() = runTest {
        val core = FakeBackend()
        val store = store(core)
        store.openMember("bo")
        core.shown = core.shown + ("bo" to setOf("member", "mods"))
        store.refresh(setOf(ViewKey.MemberRoles("c2", "bo"), ViewKey.Roles("c2")), requested = false)
        assertFalse(store.row("bo", "mods").checked)
        store.refresh(setOf(ViewKey.Roles("c1")), requested = false)
        assertTrue(store.row("bo", "mods").checked)
    }

    @Test
    fun keepDropsClosedPagesButNotACallOnItsWay() = runTest {
        val core = FakeBackend().apply { gate = CompletableDeferred() }
        val store = store(core)
        store.openMember("bo")
        store.openRole("crew")
        store.setQuery("crew", "a")
        store.change("bo", "mods", give = true)
        runCurrent()
        store.keep(users = emptySet(), roles = emptySet())
        assertTrue(store.model.value.members.isEmpty())
        assertTrue(store.model.value.holders.isEmpty())
        assertTrue(store.model.value.queries.isEmpty())
        assertTrue(AssignKey("bo", "mods") in store.model.value.pending)
        core.gate!!.complete(Unit)
        advanceUntilIdle()
        // Answered with no page left to show it: it goes.
        assertTrue(store.model.value.pending.isEmpty())
        assertEquals(listOf("give bo mods"), core.calls)
    }

    @Test
    fun aPageOpenedAgainStartsWithItsSearchCleared() = runTest {
        val store = store()
        store.openRole("crew")
        store.setQuery("crew", "bo")
        store.keep(users = emptySet(), roles = setOf("crew"))
        assertEquals("bo", store.page("crew").query)
        store.keep(users = emptySet(), roles = emptySet())
        store.openRole("crew")
        assertEquals("", store.page("crew").query)
    }

    @Test
    fun coresRunningRolesComeFromItsOpOnTheMember() {
        fun state(kind: AdminActionKind, target: String?, busy: Boolean) =
            AdminActionState(AdminAction(kind, target), busy, null, null)
        val op = AdminOp(
            busy = true,
            upload = null,
            error = null,
            action = null,
            actions = listOf(
                state(AdminActionKind.ASSIGN_ROLE, "mods", busy = true),
                state(AdminActionKind.UNASSIGN_ROLE, "crew", busy = true),
                // Failed, not running: the box is the user's again.
                state(AdminActionKind.ASSIGN_ROLE, "admin", busy = false),
                state(AdminActionKind.ASSIGN_ROLE, null, busy = true),
            ),
            finished = emptyList(),
        )
        assertEquals(mapOf("mods" to true, "crew" to false), runningRoles(op))
    }

    @Test
    fun aGiveCoreStillHasOnItsWayShowsBusyWhenThePageComesBackAndIsNotSentAgain() = runTest {
        // Back, then Manage roles again before the server answered: a new store, core's op still running.
        val core = FakeBackend().apply {
            running = mapOf("ada" to mapOf("mods" to true, "crew" to false))
        }
        val store = store(core)
        store.openMember("ada")
        val mods = store.row("ada", "mods")
        assertTrue(mods.checked)
        assertTrue(mods.busy)
        assertFalse(mods.enabled)
        val crew = store.row("ada", "crew")
        assertFalse(crew.checked)
        assertFalse(crew.enabled)

        store.change("ada", "mods", give = true)
        advanceUntilIdle()
        assertTrue(core.calls.isEmpty())
        // The role's Members (with Manage roles open) shows the same.
        store.openRole("mods")
        assertTrue("ada" in store.page("mods").adding)
        store.openRole("crew")
        assertTrue((store.page("crew").holders as Load.Ready).value.single { it.person.id == "ada" }.removing)

        // Core's change ends: the box is the user's again, as core shows it.
        core.running = emptyMap()
        core.shown = mapOf("ada" to setOf("member", "mods"), "bo" to setOf("member"), "cy" to setOf("member"))
        store.refresh(setOf(ViewKey.MemberRoles("c1", "ada")), requested = false)
        assertTrue(store.row("ada", "mods").checked)
        assertTrue(store.row("ada", "mods").enabled)
        assertFalse(store.row("ada", "crew").checked)
        assertTrue(store.row("ada", "crew").enabled)
    }

    @Test
    fun anOlderReadFinishingAfterANewerOneIsDropped() = runTest {
        val core = FakeBackend()
        val store = store(core)
        store.openMember("ada")
        val entered = CountDownLatch(1)
        val release = CountDownLatch(1)
        core.holdNextRead = entered to release
        // The older read takes what core shows now (no Mods), then stalls.
        val older = Thread { store.read() }.apply { start() }
        assertTrue(entered.await(10, TimeUnit.SECONDS))
        // Core now shows Mods; a newer read writes it.
        core.shown = core.shown + ("ada" to setOf("member", "crew", "mods"))
        store.read()
        assertTrue(store.row("ada", "mods").checked)
        // The older read finishes last: what it read is dropped.
        release.countDown()
        older.join(10_000)
        assertFalse(older.isAlive)
        assertTrue(store.row("ada", "mods").checked)
    }
}
