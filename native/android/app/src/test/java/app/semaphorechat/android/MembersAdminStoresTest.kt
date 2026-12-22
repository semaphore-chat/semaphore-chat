// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.screens.CommunityRights
import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.MemberAdminRow
import app.semaphorechat.android.screens.MentionGroupDetail
import app.semaphorechat.android.screens.MentionGroupForm
import app.semaphorechat.android.screens.MentionGroupItem
import app.semaphorechat.android.screens.MentionGroupText
import app.semaphorechat.android.screens.PersonRow
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger
import java.util.concurrent.atomic.AtomicReference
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
import uniffi.semaphore.CoreException
import uniffi.semaphore.ViewKey

/** Settings > Members and Settings > Mention groups over a fake core. */
@OptIn(ExperimentalCoroutinesApi::class)
class MembersAdminStoresTest {
    private enum class HeldRead { Members, Groups }

    private class FakeBackend : MembersAdminBackend {
        var rights: CommunityRights? = CommunityRights(
            addMembers = true,
            moderate = true,
            createAliasGroup = true,
            updateAliasGroup = true,
            manageAliasMembers = true,
            deleteAliasGroup = true,
        )
        val ada = PersonRow("ada", "Ada", "@ada")
        val bob = PersonRow("bob", "bob")
        val cy = PersonRow("cy", "Cy", "@cyrus")
        var members = mutableListOf(MemberAdminRow(PersonRow("me", "Me"), me = true), MemberAdminRow(ada, "Mod"), MemberAdminRow(bob))
        var membersLoad: Load<List<MemberAdminRow>>? = null
        var truncated = false
        var groups = mutableListOf(MentionGroupItem("g1", "design", 1))
        var groupMembers = mutableMapOf("g1" to listOf(ada))
        var groupLoad: Load<MentionGroupDetail>? = null
        var fails: String? = null
        var failsOn: String? = null
        var gate: CompletableDeferred<Unit>? = null
        val searches = mutableListOf<String>()
        var memberReads = 0
        var groupReads = 0
        val calls = mutableListOf<String>()
        var heldRead: HeldRead? = null
        private val heldCalls = AtomicInteger(0)
        val firstHeld = CountDownLatch(1)
        val releaseHeld = CountDownLatch(1)
        val secondHeld = CountDownLatch(1)

        private fun <T> heldIf(kind: HeldRead, loading: T, ready: T): T {
            if (heldRead != kind) return ready
            return when (heldCalls.incrementAndGet()) {
                1 -> {
                    firstHeld.countDown()
                    if (!releaseHeld.await(HOLD_RELEASE_SECONDS, TimeUnit.SECONDS)) {
                        throw AssertionError("$kind: the held read was never released")
                    }
                    loading
                }
                2 -> {
                    secondHeld.countDown()
                    ready
                }
                else -> ready
            }
        }

        private fun fail(call: String) {
            val message = fails ?: return
            if (failsOn == null || failsOn == call) throw CoreException.Failed(message)
        }

        override fun rights(communityId: String) = rights
        override fun meId() = "me"
        override fun members(communityId: String): Load<List<MemberAdminRow>> {
            memberReads++
            return heldIf(HeldRead.Members, Load.Loading, membersLoad ?: Load.Ready(members.toList()))
        }
        override fun truncated(communityId: String) = truncated
        override suspend fun searchUsersToAdd(communityId: String, query: String): List<PersonRow> {
            searches += query
            gate?.await()
            fail("search")
            return listOf(cy, ada).filter { it.name.lowercase().contains(query.lowercase()) }
        }
        override suspend fun addMember(communityId: String, userId: String) {
            gate?.await()
            fail("add")
            calls += "add $userId"
            members += MemberAdminRow(cy)
        }
        override fun groups(communityId: String): Load<List<MentionGroupItem>> {
            return heldIf(HeldRead.Groups, Load.Loading, Load.Ready(groups.toList()))
        }
        override fun group(groupId: String): Load<MentionGroupDetail> {
            groupReads++
            groupLoad?.let { return it }
            val group = groups.firstOrNull { it.id == groupId } ?: return Load.Failed("Alias group not found")
            return Load.Ready(MentionGroupDetail(groupId, group.name, groupMembers[groupId].orEmpty()))
        }
        override suspend fun createGroup(communityId: String, name: String, memberIds: List<String>): String {
            gate?.await()
            fail("create")
            calls += "create $name ${memberIds.sorted()}"
            groups += MentionGroupItem("g2", name, memberIds.size)
            return "g2"
        }
        /** Core's rename: shown at once, back if refused. */
        override suspend fun renameGroup(groupId: String, name: String) {
            val index = groups.indexOfFirst { it.id == groupId }
            val old = groups[index]
            groups[index] = old.copy(name = name)
            gate?.await()
            try {
                fail("rename")
            } catch (refused: CoreException) {
                groups[index] = old
                throw refused
            }
            calls += "rename $groupId $name"
        }
        /** Core's delete: the row goes at once and comes back if the server refuses. */
        override suspend fun deleteGroup(groupId: String) {
            val index = groups.indexOfFirst { it.id == groupId }
            val removed = groups.removeAt(index)
            gate?.await()
            try {
                fail("delete")
            } catch (refused: CoreException) {
                groups.add(index, removed)
                throw refused
            }
            calls += "delete $groupId"
        }
        override suspend fun setGroupMembers(groupId: String, memberIds: List<String>) {
            gate?.await()
            fail("members")
            calls += "members $groupId ${memberIds.sorted()}"
            groupMembers[groupId] = listOf(ada, bob, cy).filter { it.id in memberIds }
        }
    }

    private fun TestScope.membersStore(core: FakeBackend) = MembersAdminStore("c1", core, this).also { it.read() }

    private fun TestScope.groupsStore(core: FakeBackend) = MentionGroupsStore("c1", core, this).also { it.read() }

    private fun MentionGroupsStore.form(id: String?): MentionGroupForm = (model.value.form(id) as Load.Ready).value

    // ----- Members ---------------------------------------------------------------------------------

    @Test
    fun membersReadOnTheirCommunitysBurstsOnly() = runTest {
        val core = FakeBackend()
        val store = membersStore(core)
        store.refresh(setOf(ViewKey.Members("c2")), requested = false)
        assertEquals(1, core.memberReads)
        store.refresh(setOf(ViewKey.Members("c1")), requested = false)
        store.refresh(emptySet(), requested = true)
        assertEquals(3, core.memberReads)
    }

    @Test
    fun thePageOffersAddAndActionsByRight() = runTest {
        val core = FakeBackend().apply { rights = CommunityRights(moderate = true) }
        val store = membersStore(core)
        assertFalse(store.model.value.page().canAdd)
        assertTrue(store.model.value.page().canModerate)
        core.rights = CommunityRights(addMembers = true)
        store.refresh(setOf(ViewKey.CommunityPermissions("c1")), requested = false)
        assertTrue(store.model.value.page().canAdd)
        assertFalse(store.model.value.page().canModerate)
        assertFalse(store.model.value.page().canAssignRoles)
        core.rights = CommunityRights(assignRoles = true)
        store.refresh(setOf(ViewKey.CommunityPermissions("c1")), requested = false)
        assertTrue(store.model.value.page().canAssignRoles)
    }

    @Test
    fun searchWaitsForTheTypingToStopAndAnOlderAnswerNeverLands() = runTest {
        val core = FakeBackend()
        val store = membersStore(core)
        store.setSearch("a")
        advanceTimeBy(100)
        store.setSearch("ad")
        advanceTimeBy(MEMBER_SEARCH_DEBOUNCE_MS - 1)
        assertEquals(Load.Loading, store.model.value.search.results)
        advanceUntilIdle()
        assertEquals(listOf("ad"), core.searches)
        assertEquals(Load.Ready(listOf(core.ada)), store.model.value.search.results)
        store.setSearch("  ")
        assertNull(store.model.value.search.results)
    }

    @Test
    fun aFailedSearchShowsTheServersWords() = runTest {
        val core = FakeBackend().apply { fails = "You can only search within your own communities" }
        val store = membersStore(core)
        store.setSearch("cy")
        advanceUntilIdle()
        assertEquals(Load.Failed("You can only search within your own communities"), store.model.value.search.results)
    }

    @Test
    fun addingSpinsUntilTheServerAnswersThenSaysAdded() = runTest {
        val core = FakeBackend().apply { gate = CompletableDeferred() }
        val store = membersStore(core)
        store.add(core.cy)
        store.add(core.cy)
        runCurrent()
        assertEquals(setOf("cy"), store.model.value.adding)
        core.gate!!.complete(Unit)
        advanceUntilIdle()
        assertEquals(listOf("add cy"), core.calls)
        assertEquals(emptySet<String>(), store.model.value.adding)
        assertTrue(store.model.value.page().isMember("cy"))
        // The list has them now: they are a member by the list's word.
        assertEquals(emptySet<String>(), store.model.value.added)
    }

    @Test
    fun aRefusedAddShowsTheServersWordsAndCanBeTriedAgain() = runTest {
        val core = FakeBackend().apply { fails = "User is already a member of this community" }
        val store = membersStore(core)
        store.add(core.cy)
        advanceUntilIdle()
        assertEquals("User is already a member of this community", store.model.value.addError)
        assertFalse(store.model.value.page().isMember("cy"))
        store.dismissError()
        assertNull(store.model.value.addError)
        core.fails = null
        store.add(core.cy)
        advanceUntilIdle()
        assertEquals(listOf("add cy"), core.calls)
    }

    @Test
    fun withoutAddMembersNothingIsAdded() = runTest {
        val core = FakeBackend().apply { rights = CommunityRights(moderate = true) }
        val store = membersStore(core)
        store.add(core.cy)
        advanceUntilIdle()
        assertEquals(emptyList<String>(), core.calls)
    }

    @Test
    fun leavingThePageClearsItsSearchAndFilter() = runTest {
        val core = FakeBackend()
        val store = membersStore(core)
        store.setFilter("ada")
        store.setSearch("cy")
        store.leavePage()
        advanceUntilIdle()
        assertEquals("", store.model.value.filter)
        assertNull(store.model.value.search.results)
        assertEquals(emptyList<String>(), core.searches)
    }

    @Test
    fun aFailedListWithNothingLoadedShowsTheFailure() = runTest {
        val core = FakeBackend().apply { membersLoad = Load.Failed("No server") }
        val store = membersStore(core)
        assertEquals(Load.Failed("No server"), store.model.value.page().members)
    }

    // ----- Mention groups --------------------------------------------------------------------------

    @Test
    fun anEditorStartsFromTheSavedGroup() = runTest {
        val core = FakeBackend()
        val store = groupsStore(core)
        store.openEditor("g1")
        val form = store.form("g1")
        assertEquals("design", form.savedName)
        assertEquals("design", form.name)
        assertEquals(setOf("ada"), form.selected)
        assertEquals(0, form.changes)
        assertFalse(form.dirty)
        // The community's members are offered: me, ada and bob.
        assertEquals(listOf("me", "ada", "bob"), (form.people as Load.Ready).value.map { it.id })
    }

    @Test
    fun theGroupsOwnMembersBeyondTheLoadedPageAreOffered() = runTest {
        val core = FakeBackend().apply { groupMembers["g1"] = listOf(PersonRow("far", "Far Away")) }
        val store = groupsStore(core)
        store.openEditor("g1")
        assertEquals(listOf("me", "ada", "bob", "far"), (store.form("g1").people as Load.Ready).value.map { it.id })
    }

    @Test
    fun theEditorReadsItsGroupOnItsOwnBurst() = runTest {
        val core = FakeBackend()
        val store = groupsStore(core)
        store.openEditor("g1")
        val reads = core.groupReads
        store.refresh(setOf(ViewKey.AliasGroup("other")), requested = false)
        assertEquals(reads, core.groupReads)
        store.refresh(setOf(ViewKey.AliasGroup("g1")), requested = false)
        assertEquals(reads + 1, core.groupReads)
    }

    @Test
    fun aNewGroupNeedsAGoodNameThenCreatesAndCloses() = runTest {
        val core = FakeBackend().apply { gate = CompletableDeferred() }
        val store = groupsStore(core)
        store.openEditor(null)
        store.save(null)
        assertEquals(MentionGroupText.NAME_REQUIRED, store.form(null).nameError)
        store.setName(null, "the team")
        store.save(null)
        assertEquals(MentionGroupText.NAME_CHARACTERS, store.form(null).nameError)
        store.setName(null, "team")
        store.toggle(null, "bob")
        store.toggle(null, "ada")
        store.save(null)
        runCurrent()
        assertTrue(store.form(null).saving)
        core.gate!!.complete(Unit)
        advanceUntilIdle()
        assertEquals(listOf("create team [ada, bob]"), core.calls)
        assertTrue(store.model.value.editor!!.done)
        assertEquals(listOf("design", "team"), (store.model.value.groups as Load.Ready).value.map { it.name })
        store.closed(null)
        assertNull(store.model.value.editor)
    }

    @Test
    fun aRefusedCreateKeepsTheDraftWithTheServersWords() = runTest {
        val core = FakeBackend().apply { fails = "An alias group with this name already exists" }
        val store = groupsStore(core)
        store.openEditor(null)
        store.setName(null, "design")
        store.save(null)
        advanceUntilIdle()
        val form = store.form(null)
        assertEquals("An alias group with this name already exists", form.saveError)
        assertEquals("design", form.name)
        assertFalse(form.saving)
        assertFalse(store.model.value.editor!!.done)
    }

    @Test
    fun saveRenamesThenSetsTheMembersOnlyWhatChanged() = runTest {
        val core = FakeBackend()
        val store = groupsStore(core)
        store.openEditor("g1")
        store.toggle("g1", "bob")
        assertEquals(1, store.form("g1").changes)
        store.save("g1")
        advanceUntilIdle()
        assertEquals(listOf("members g1 [ada, bob]"), core.calls)
        assertTrue(store.model.value.editor!!.done)

        store.closed("g1")
        core.calls.clear()
        store.openEditor("g1")
        store.setName("g1", "designers")
        store.save("g1")
        advanceUntilIdle()
        assertEquals(listOf("rename g1 designers"), core.calls)
    }

    @Test
    fun aRefusedMemberChangeAfterARenameDoesNotRenameAgain() = runTest {
        val core = FakeBackend().apply {
            fails = "Forbidden"
            failsOn = "members"
        }
        val store = groupsStore(core)
        store.openEditor("g1")
        store.setName("g1", "designers")
        store.toggle("g1", "bob")
        store.save("g1")
        advanceUntilIdle()
        var form = store.form("g1")
        assertEquals("Forbidden", form.saveError)
        assertEquals("designers", form.savedName)
        assertEquals(1, form.changes)
        core.fails = null
        store.save("g1")
        advanceUntilIdle()
        assertEquals(listOf("rename g1 designers", "members g1 [ada, bob]"), core.calls)
        form = store.form("g1")
        assertNull(form.saveError)
    }

    @Test
    fun aBadNameIsNotSentButAMemberChangeAloneNeedsNoName() = runTest {
        val core = FakeBackend()
        val store = groupsStore(core)
        store.openEditor("g1")
        store.setName("g1", "no spaces")
        store.save("g1")
        advanceUntilIdle()
        assertEquals(MentionGroupText.NAME_CHARACTERS, store.form("g1").nameError)
        assertEquals(emptyList<String>(), core.calls)
    }

    @Test
    fun withOnlyMembersRightsTheNameIsLockedAndNotSent() = runTest {
        val core = FakeBackend().apply { rights = CommunityRights(manageAliasMembers = true) }
        val store = groupsStore(core)
        store.openEditor("g1")
        store.setName("g1", "renamed")
        store.toggle("g1", "bob")
        val form = store.form("g1")
        assertFalse(form.canRename)
        assertTrue(form.canPick)
        assertFalse(form.canDelete)
        assertEquals(1, form.changes)
        store.save("g1")
        advanceUntilIdle()
        assertEquals(listOf("members g1 [ada, bob]"), core.calls)
    }

    @Test
    fun withoutMembersRightsTheSelectionDoesNotMove() = runTest {
        val core = FakeBackend().apply { rights = CommunityRights(deleteAliasGroup = true) }
        val store = groupsStore(core)
        store.openEditor("g1")
        store.toggle("g1", "bob")
        store.selectAll("g1", true)
        val form = store.form("g1")
        assertEquals(setOf("ada"), form.selected)
        assertTrue(form.readOnly)
        assertTrue(form.canDelete)
    }

    @Test
    fun selectAllTakesThePeopleShownOnly() = runTest {
        val core = FakeBackend()
        val store = groupsStore(core)
        store.openEditor("g1")
        store.setQuery("g1", "b")
        store.selectAll("g1", true)
        assertEquals(setOf("ada", "bob"), store.form("g1").selected)
        store.setQuery("g1", "")
        store.selectAll("g1", false)
        assertEquals(emptySet<String>(), store.form("g1").selected)
        store.reset("g1")
        assertEquals(setOf("ada"), store.form("g1").selected)
    }

    @Test
    fun deleteHoldsTheQuestionUntilTheServerAnswersThenCloses() = runTest {
        val core = FakeBackend().apply { gate = CompletableDeferred() }
        val store = groupsStore(core)
        store.openEditor("g1")
        store.askDelete("g1")
        store.confirmDelete("g1")
        runCurrent()
        // Core took the row out already; the editor is not "gone" while its delete is on its way.
        store.refresh(setOf(ViewKey.AliasGroups("c1")), requested = false)
        assertTrue(store.form("g1").deleting)
        assertFalse(store.model.value.gone("g1"))
        store.cancelDelete("g1")
        assertTrue(store.form("g1").confirmDelete)
        core.gate!!.complete(Unit)
        advanceUntilIdle()
        assertEquals(listOf("delete g1"), core.calls)
        assertTrue(store.model.value.editor!!.done)
        assertFalse(store.form("g1").confirmDelete)
    }

    @Test
    fun aRefusedDeleteKeepsTheQuestionWithTheServersWordsAndTheRowBack() = runTest {
        val core = FakeBackend().apply { fails = "Forbidden resource" }
        val store = groupsStore(core)
        store.openEditor("g1")
        store.askDelete("g1")
        store.confirmDelete("g1")
        advanceUntilIdle()
        val form = store.form("g1")
        assertTrue(form.confirmDelete)
        assertEquals("Forbidden resource", form.deleteError)
        assertFalse(form.deleting)
        assertEquals(listOf("g1"), (store.model.value.groups as Load.Ready).value.map { it.id })
        assertFalse(store.model.value.editor!!.done)
    }

    @Test
    fun aGroupDeletedElsewhereIsGone() = runTest {
        val core = FakeBackend()
        val store = groupsStore(core)
        store.openEditor("g1")
        assertFalse(store.model.value.gone("g1"))
        core.groups.clear()
        store.refresh(setOf(ViewKey.AliasGroups("c1")), requested = false)
        assertTrue(store.model.value.gone("g1"))
    }

    @Test
    fun aGroupThatFailsToLoadShowsTheFailure() = runTest {
        val core = FakeBackend().apply { groupLoad = Load.Failed("Alias group not found") }
        val store = groupsStore(core)
        store.openEditor("g1")
        assertEquals(Load.Failed("Alias group not found"), store.model.value.form("g1"))
    }

    @Test
    fun anEditorLeavingTheStackDropsItsDraftButNotWhileSaving() = runTest {
        val core = FakeBackend().apply { gate = CompletableDeferred() }
        val store = groupsStore(core)
        store.openEditor("g1")
        store.toggle("g1", "bob")
        store.save("g1")
        runCurrent()
        store.forgetEditor(emptySet())
        assertTrue(store.model.value.editor != null)
        core.gate!!.complete(Unit)
        advanceUntilIdle()
        store.forgetEditor(emptySet())
        assertNull(store.model.value.editor)
        store.openEditor(null)
        store.setName(null, "x")
        store.forgetEditor(setOf(null))
        assertEquals("x", store.form(null).name)
    }

    @Test
    fun aSaveAnsweringAfterAnotherGroupOpenedNeverTouchesItsDraft() = runTest {
        val core = FakeBackend().apply {
            gate = CompletableDeferred()
            groups += MentionGroupItem("g9", "ops", 0)
        }
        val store = groupsStore(core)
        store.openEditor(null)
        store.setName(null, "team")
        store.save(null)
        runCurrent()
        assertTrue(store.form(null).saving)
        // Back out and open another group while the create is still on its way.
        store.openEditor("g9")
        store.setName("g9", "ops team")
        core.gate!!.complete(Unit)
        advanceUntilIdle()
        assertEquals(listOf("create team []"), core.calls)
        assertEquals("g9", store.model.value.editor!!.groupId)
        assertEquals("ops team", store.form("g9").name)
        assertFalse(store.form("g9").saving)
        assertFalse(store.model.value.editor!!.done)
    }

    @Test
    fun aRefreshDuringOrAfterADeleteDoesNotReadTheGroup() = runTest {
        val core = FakeBackend().apply { gate = CompletableDeferred() }
        val store = groupsStore(core)
        store.openEditor("g1")
        store.askDelete("g1")
        store.confirmDelete("g1")
        runCurrent()
        val reads = core.groupReads
        store.refresh(setOf(ViewKey.AliasGroup("g1")), requested = false)
        assertEquals(reads, core.groupReads)
        core.gate!!.complete(Unit)
        advanceUntilIdle()
        assertTrue(store.model.value.editor!!.done)
        store.refresh(emptySet(), requested = true)
        assertEquals(reads, core.groupReads)
    }

    @Test
    fun aNameDraftLeftWithoutTheRenameRightIsKeptBackWithItsReason() = runTest {
        val core = FakeBackend()
        val store = groupsStore(core)
        store.openEditor("g1")
        store.setName("g1", "designers")
        store.toggle("g1", "bob")
        core.rights = CommunityRights(manageAliasMembers = true)
        store.refresh(setOf(ViewKey.CommunityPermissions("c1")), requested = false)
        val form = store.form("g1")
        assertFalse(form.canRename)
        assertTrue(form.canPick)
        store.save("g1")
        advanceUntilIdle()
        assertEquals(listOf("members g1 [ada, bob]"), core.calls)
        val after = store.form("g1")
        assertEquals(MentionGroupText.NO_LONGER_RENAME, after.saveError)
        assertEquals("design", after.name)
        assertFalse(after.saving)
        assertFalse(store.model.value.editor!!.done)
    }

    @Test
    fun anotherGroupsEditorStartsAfresh() = runTest {
        val core = FakeBackend().apply { groups += MentionGroupItem("g9", "ops", 0) }
        val store = groupsStore(core)
        store.openEditor("g1")
        store.toggle("g1", "bob")
        store.openEditor("g1")
        assertEquals(1, store.form("g1").changes)
        store.openEditor("g9")
        assertEquals(0, store.form("g9").changes)
        assertEquals("ops", store.form("g9").savedName)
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
        }, "members-first-read")
        val second = Thread({
            try {
                secondRead()
            } catch (failure: Throwable) {
                secondFailure.set(failure)
            }
        }, "members-second-read")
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
    fun aLateMembersAdminReadDoesNotOverwriteANewerOne() = runTest {
        val core = FakeBackend().apply { heldRead = HeldRead.Members }
        val store = MembersAdminStore("c1", core, this)
        aLateReadDoesNotOverwriteANewerOne(
            core,
            { store.model.value.members is Load.Ready },
            { store.read() },
            { store.refresh(emptySet(), requested = true) },
        )
    }

    @Test
    fun aLateMentionGroupsReadDoesNotOverwriteANewerOne() = runTest {
        val core = FakeBackend().apply { heldRead = HeldRead.Groups }
        val store = MentionGroupsStore("c1", core, this)
        aLateReadDoesNotOverwriteANewerOne(
            core,
            { store.model.value.groups is Load.Ready },
            { store.read() },
            { store.refresh(emptySet(), requested = true) },
        )
    }

    private companion object {
        const val HOLD_RELEASE_SECONDS = 10L
        const val SECOND_READ_WAIT_MS = 500L
    }
}
