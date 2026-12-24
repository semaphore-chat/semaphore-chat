// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import app.semaphorechat.android.screens.dmMemberGroups
import uniffi.semaphore.LoadState
import uniffi.semaphore.DmRow
import uniffi.semaphore.DmPresence
import uniffi.semaphore.DmPersonPresence
import app.semaphorechat.android.kit.Presence
import app.semaphorechat.android.screens.LeavePhase
import app.semaphorechat.android.screens.MessagePhase
import app.semaphorechat.android.screens.PeopleText
import app.semaphorechat.android.screens.PickPerson
import app.semaphorechat.android.screens.PickerMode
import app.semaphorechat.android.screens.SearchStatus
import app.semaphorechat.android.screens.presenceOf
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.cancel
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
import uniffi.semaphore.UserView

/** The picker's and the leave's stores over a fake directory: no core, a virtual clock. */
@OptIn(ExperimentalCoroutinesApi::class)
class PeopleStoreTest {
    private class FakeDirectory : PeopleDirectory {
        val searches = mutableListOf<String>()
        val limits = mutableListOf<UInt>()
        val created = mutableListOf<List<String>>()
        val added = mutableListOf<Pair<String, List<String>>>()
        val names = mutableListOf<String?>()
        val left = mutableListOf<String>()
        var users = listOf(user("u-me", "me"), user("u-ava", "ava", "Ava Stone"), user("u-sam", "sam"), user("u-noor", "noor", "Noor"))
        var searchFails = false
        var createFails = false
        var gate: CompletableDeferred<Unit>? = null
        var createdId = "dm-new"

        override suspend fun search(query: String, limit: UInt): List<UserView> {
            searches += query
            limits += limit
            gate?.await()
            if (searchFails) throw CoreException.Server("CLIENT_UNREACHABLE", 0u, "offline", false, null)
            return users.filter { it.username.contains(query, ignoreCase = true) || it.displayName?.contains(query, ignoreCase = true) == true }
        }

        override suspend fun createDm(userIds: List<String>, name: String?): String {
            gate?.await()
            if (createFails) throw CoreException.Server("FORBIDDEN", 403u, "no", false, null)
            created += userIds
            names += name
            return createdId
        }

        override suspend fun addMembers(dmId: String, userIds: List<String>) {
            gate?.await()
            if (createFails) throw CoreException.Server("FORBIDDEN", 403u, "no", false, null)
            added += dmId to userIds
        }

        override suspend fun leave(dmId: String) {
            gate?.await()
            if (createFails) throw CoreException.Server("FORBIDDEN", 403u, "no", false, null)
            left += dmId
        }
    }

    private companion object {
        fun user(id: String, username: String, displayName: String? = null) = UserView(id, username, displayName, null)
    }

    private fun TestScope.picker(
        directory: FakeDirectory,
        mode: PickerMode = PickerMode.NewMessage,
        dmId: String? = null,
        exclude: Set<String> = emptySet(),
    ) = PeoplePickerStore(directory, this, mode, dmId, exclude)

    @Test
    fun theSearchWaitsForThreeHundredMillisecondsOfQuiet() = runTest {
        val directory = FakeDirectory()
        val store = picker(directory)
        store.setQuery("a")
        // Typing is loading at once; nothing is asked yet.
        assertEquals(SearchStatus.Loading, store.model.value.status)
        advanceTimeBy(299)
        runCurrent()
        assertTrue(directory.searches.isEmpty())
        advanceTimeBy(1)
        runCurrent()
        assertEquals(listOf("a"), directory.searches)
        assertEquals(SearchStatus.Ready, store.model.value.status)
        store.close()
    }

    @Test
    fun eachKeystrokeRestartsTheWaitAndOnlyTheLastIsSearched() = runTest {
        val directory = FakeDirectory()
        val store = picker(directory)
        store.setQuery("a")
        advanceTimeBy(200)
        store.setQuery("av")
        advanceTimeBy(200)
        store.setQuery("ava")
        advanceTimeBy(299)
        runCurrent()
        assertTrue("still waiting: ${directory.searches}", directory.searches.isEmpty())
        advanceTimeBy(1)
        runCurrent()
        assertEquals(listOf("ava"), directory.searches)
        assertEquals(listOf(25u), directory.limits)
        assertEquals(listOf("Ava Stone"), store.model.value.people.map { it.name })
        assertEquals("@ava", "@" + store.model.value.people.single().username)
        store.close()
    }

    @Test
    fun theQueryIsTrimmedAndTheReaderAndTheMembersAreLeftOut() = runTest {
        val directory = FakeDirectory()
        val store = picker(directory, mode = PickerMode.AddPeople, dmId = "dm-1", exclude = setOf("u-sam"))
        // "m" matches me, sam; the reader is never offered (core drops them) and sam is in the group already.
        directory.users = directory.users.filter { it.id != "u-me" } + user("u-mae", "mae")
        store.setQuery("  ma ")
        advanceUntilIdle()
        assertEquals(listOf("ma"), directory.searches)
        assertEquals(listOf("u-mae"), store.model.value.people.map { it.id })
        store.close()
    }

    @Test
    fun anEmptyQueryIsIdleAndSearchesNothing() = runTest {
        val directory = FakeDirectory()
        val store = picker(directory)
        store.setQuery("ava")
        advanceUntilIdle()
        assertEquals(1, store.model.value.people.size)
        store.setQuery("   ")
        advanceUntilIdle()
        assertEquals(SearchStatus.Idle, store.model.value.status)
        assertTrue(store.model.value.people.isEmpty())
        assertEquals("one search only", 1, directory.searches.size)
        store.close()
    }

    @Test
    fun aQueryThatFindsNoOneIsReadyAndEmpty() = runTest {
        val store = picker(FakeDirectory())
        store.setQuery("zzz")
        advanceUntilIdle()
        assertEquals(SearchStatus.Ready, store.model.value.status)
        assertTrue(store.model.value.people.isEmpty())
        store.close()
    }

    @Test
    fun aFailedSearchIsAnErrorAndRetryAsksAgain() = runTest {
        val directory = FakeDirectory().apply { searchFails = true }
        val store = picker(directory)
        store.setQuery("ava")
        advanceUntilIdle()
        assertEquals(SearchStatus.Error, store.model.value.status)
        directory.searchFails = false
        store.retry()
        assertEquals(SearchStatus.Loading, store.model.value.status)
        advanceUntilIdle()
        assertEquals(SearchStatus.Ready, store.model.value.status)
        assertEquals(listOf("ava", "ava"), directory.searches)
        store.close()
    }

    @Test
    fun anAnswerForAnOlderQueryIsDropped() = runTest {
        val directory = FakeDirectory().apply { gate = CompletableDeferred() }
        val store = picker(directory)
        store.setQuery("ava")
        advanceTimeBy(300)
        runCurrent()
        // The first search is in flight; the reader types on and clears the box.
        store.setQuery("")
        directory.gate!!.complete(Unit)
        advanceUntilIdle()
        assertEquals(SearchStatus.Idle, store.model.value.status)
        assertTrue(store.model.value.people.isEmpty())
        store.close()
    }

    @Test
    fun picksOutliveTheSearchAndToggleOff() = runTest {
        val store = picker(FakeDirectory())
        val ava = PickPerson("u-ava", "Ava Stone", "ava")
        val sam = PickPerson("u-sam", "sam", "sam")
        store.toggle(ava)
        store.toggle(sam)
        store.setQuery("zzz")
        advanceUntilIdle()
        assertEquals(listOf("u-ava", "u-sam"), store.model.value.selected.map { it.id })
        store.toggle(ava)
        assertEquals(listOf("u-sam"), store.model.value.selected.map { it.id })
        store.close()
    }

    @Test
    fun oneBecomesADirectMessageAndSeveralAGroupAndTheIdComesBack() = runTest {
        val directory = FakeDirectory()
        val store = picker(directory)
        var done: String? = null
        store.toggle(PickPerson("u-ava", "Ava", "ava"))
        store.submit { done = it }
        advanceUntilIdle()
        assertEquals("dm-new", done)
        assertEquals(listOf(listOf("u-ava")), directory.created)
        assertFalse(store.model.value.submitting)

        store.toggle(PickPerson("u-sam", "Sam", "sam"))
        done = null
        store.submit { done = it }
        advanceUntilIdle()
        assertEquals(listOf("u-ava"), directory.created[0])
        assertEquals(listOf("u-ava", "u-sam"), directory.created[1])
        assertEquals("dm-new", done)
        store.close()
    }

    @Test
    fun submitWithNoPicksDoesNothing() = runTest {
        val directory = FakeDirectory()
        val store = picker(directory)
        var done = false
        store.submit { done = true }
        advanceUntilIdle()
        assertFalse(done)
        assertTrue(directory.created.isEmpty())
        store.close()
    }

    @Test
    fun whileCreatingThePicksAreFrozenAndASecondPressIsIgnored() = runTest {
        val directory = FakeDirectory().apply { gate = CompletableDeferred() }
        val store = picker(directory)
        val ava = PickPerson("u-ava", "Ava", "ava")
        store.toggle(ava)
        var done = 0
        store.submit { done++ }
        runCurrent()
        assertTrue(store.model.value.submitting)
        store.submit { done++ }
        store.toggle(PickPerson("u-sam", "Sam", "sam"))
        store.toggle(ava)
        assertEquals(listOf("u-ava"), store.model.value.selected.map { it.id })
        directory.gate!!.complete(Unit)
        advanceUntilIdle()
        assertEquals(1, done)
        assertEquals("a single create", 1, directory.created.size)
        store.close()
    }

    @Test
    fun aFailedCreateKeepsThePicksSaysSoAndTheSamePressTriesAgain() = runTest {
        val directory = FakeDirectory().apply { createFails = true }
        val store = picker(directory)
        store.toggle(PickPerson("u-ava", "Ava", "ava"))
        var done: String? = null
        store.submit { done = it }
        advanceUntilIdle()
        assertNull(done)
        assertEquals(PeopleText.CREATE_FAILED, store.model.value.error)
        assertFalse(store.model.value.submitting)
        assertEquals(1, store.model.value.selected.size)

        directory.createFails = false
        store.submit { done = it }
        advanceUntilIdle()
        assertEquals("dm-new", done)
        assertNull(store.model.value.error)
        store.close()
    }

    @Test
    fun addingPeopleGoesToTheGroupAndResolvesWithItsId() = runTest {
        val directory = FakeDirectory()
        val store = picker(directory, mode = PickerMode.AddPeople, dmId = "dm-group")
        store.toggle(PickPerson("u-noor", "Noor", "noor"))
        var done: String? = null
        store.submit { done = it }
        advanceUntilIdle()
        assertEquals("dm-group", done)
        assertEquals(listOf("dm-group" to listOf("u-noor")), directory.added)
        assertTrue(directory.created.isEmpty())

        directory.createFails = true
        store.toggle(PickPerson("u-sam", "Sam", "sam"))
        store.submit { done = "again" }
        advanceUntilIdle()
        assertEquals("dm-group", done)
        assertEquals(PeopleText.ADD_FAILED, store.model.value.error)
        store.close()
    }

    @Test
    fun aClosedStoreSearchesNoMore() = runTest {
        val directory = FakeDirectory()
        val store = picker(directory)
        store.setQuery("ava")
        store.close()
        advanceUntilIdle()
        assertTrue(directory.searches.isEmpty())
    }

    @Test
    fun leavingAsksThenGoesAndTellsTheScreen() = runTest {
        val directory = FakeDirectory()
        val leave = LeaveStore(directory, this)
        assertEquals(LeavePhase.Idle, leave.phase.value)
        leave.ask()
        assertEquals(LeavePhase.Confirming, leave.phase.value)
        leave.cancel()
        assertEquals(LeavePhase.Idle, leave.phase.value)

        leave.ask()
        var left = 0
        leave.confirm("dm-group") { left++ }
        advanceUntilIdle()
        assertEquals(listOf("dm-group"), directory.left)
        assertEquals(1, left)
        assertEquals(LeavePhase.Idle, leave.phase.value)
    }

    @Test
    fun leavingIsBusyUntilTheServerAnswersAndCannotBeWithdrawnOrRepeated() = runTest {
        val directory = FakeDirectory().apply { gate = CompletableDeferred() }
        val leave = LeaveStore(directory, this)
        leave.ask()
        var left = 0
        leave.confirm("dm-group") { left++ }
        runCurrent()
        assertEquals(LeavePhase.Working, leave.phase.value)
        leave.cancel()
        leave.ask()
        leave.confirm("dm-group") { left++ }
        assertEquals(LeavePhase.Working, leave.phase.value)
        directory.gate!!.complete(Unit)
        advanceUntilIdle()
        assertEquals(1, left)
        assertEquals(listOf("dm-group"), directory.left)
    }

    @Test
    fun aFailedLeaveStaysInTheDialogForTheSameButtonToRetry() = runTest {
        val directory = FakeDirectory().apply { createFails = true }
        val leave = LeaveStore(directory, this)
        leave.ask()
        var left = 0
        leave.confirm("dm-group") { left++ }
        advanceUntilIdle()
        assertEquals(LeavePhase.Failed(PeopleText.LEAVE_FAILED), leave.phase.value)
        assertEquals(0, left)

        directory.createFails = false
        leave.confirm("dm-group") { left++ }
        advanceUntilIdle()
        assertEquals(1, left)
        assertEquals(LeavePhase.Idle, leave.phase.value)
    }

    @Test
    fun theDetailsListTheOthersThenTheReader() {
        val row = uniffi.semaphore.DmRow(
            id = "dm-1", name = null, isGroup = true,
            members = listOf(user("u-sam", "sam", "Sam"), user("u-noor", "noor")),
            lastMessage = null, unread = 0u, mentions = 0u, online = false, idle = false,
        )
        val details = dmDetails(row, user("u-me", "me", "Alex"))
        assertEquals(listOf("Sam", "noor", "Alex"), details.members.map { it.name })
        assertEquals(listOf(false, false, true), details.members.map { it.you })
        assertEquals("Sam, noor", details.name)
        assertTrue(details.isGroup)
        assertNull("no presence for a group", details.online)

        val one = dmDetails(row.copy(isGroup = false, members = listOf(user("u-sam", "sam", "Sam")), online = true), null)
        assertEquals(listOf("Sam"), one.members.map { it.name })
        assertEquals("Sam", one.name)
        assertNull("unknown until core says", one.online)
        assertFalse("not idle", one.idle)

        val idle = withPresence(
            dmDetails(row.copy(isGroup = false, members = listOf(user("u-sam", "sam", "Sam")), online = true, idle = true), null),
            DmPresence(LoadState.Ready, listOf(DmPersonPresence("u-sam", online = true, idle = true))),
        )
        assertEquals(true, idle.online)
        assertTrue(idle.idle)
        assertEquals(Presence.Away, presenceOf(idle.online, idle.idle))
        val groupIdle = dmDetails(row.copy(idle = true), null)
        assertFalse("a group has no idle state", groupIdle.idle)
    }

    @Test
    fun aPickedPersonCarriesTheirAvatar() {
        assertEquals("f-sam", pickPerson(user("u-sam", "sam", "Sam").copy(avatarFileId = "f-sam")).avatarFileId)
        assertNull(pickPerson(user("u-noor", "noor")).avatarFileId)
    }

    @Test
    fun theDetailsCarryEachPersonsAvatar() {
        val row = uniffi.semaphore.DmRow(
            id = "dm-1", name = null, isGroup = true,
            members = listOf(user("u-sam", "sam", "Sam").copy(avatarFileId = "f-sam"), user("u-noor", "noor")),
            lastMessage = null, unread = 0u, mentions = 0u, online = false, idle = false,
        )
        val details = dmDetails(row, user("u-me", "me", "Alex").copy(avatarFileId = "f-me"))
        assertEquals(listOf("f-sam", null, "f-me"), details.members.map { it.avatarFileId })
    }

    @Test
    fun messageOpensTheOneToOneOnceTheServerAnswers() = runTest {
        val directory = FakeDirectory().apply { gate = CompletableDeferred(); createdId = "dm-ann" }
        val store = MessagePersonStore(directory, this)
        val opened = mutableListOf<String>()
        store.message("u-ann") { opened += it }
        runCurrent()
        assertEquals(MessagePhase.Working, store.phase.value)
        // A second press while it runs asks nothing more.
        store.message("u-ann") { opened += it }
        directory.gate!!.complete(Unit)
        advanceUntilIdle()
        assertEquals(listOf(listOf("u-ann")), directory.created)
        assertEquals(listOf("dm-ann"), opened)
        assertEquals(MessagePhase.Idle, store.phase.value)
    }

    @Test
    fun aFailedMessageSaysWhyAndTheButtonTriesAgain() = runTest {
        val directory = FakeDirectory().apply { createFails = true }
        val store = MessagePersonStore(directory, this)
        val opened = mutableListOf<String>()
        store.message("u-ann") { opened += it }
        advanceUntilIdle()
        assertTrue(store.phase.value is MessagePhase.Failed)
        assertTrue(opened.isEmpty())
        directory.createFails = false
        store.message("u-ann") { opened += it }
        advanceUntilIdle()
        assertEquals(listOf("dm-new"), opened)
        assertEquals(MessagePhase.Idle, store.phase.value)
    }

    @Test
    fun messageInTheirOwnConversationOnlyClosesTheSheet() = runTest {
        val directory = FakeDirectory()
        val store = MessagePersonStore(directory, this)
        var closed = 0
        val opened = mutableListOf<String>()
        store.open("u-ann", inTheirDm = true, onClose = { closed++ }) { opened += it }
        advanceUntilIdle()
        assertEquals(1, closed)
        assertTrue(directory.created.isEmpty())
        assertTrue(opened.isEmpty())
        assertEquals(MessagePhase.Idle, store.phase.value)
    }

    @Test
    fun theConversationOpensEvenAfterTheSheetThatAskedHasGone() = runTest {
        val directory = FakeDirectory().apply { gate = CompletableDeferred(); createdId = "dm-ann" }
        val store = MessagePersonStore(directory, this)
        // The sheet's own scope, cancelled when it is swiped away.
        val sheet = kotlinx.coroutines.CoroutineScope(coroutineContext + kotlinx.coroutines.Job())
        val opened = mutableListOf<String>()
        store.open("u-ann", inTheirDm = false, onClose = {}) { opened += it }
        runCurrent()
        sheet.cancel()
        directory.gate!!.complete(Unit)
        advanceUntilIdle()
        assertEquals(listOf("dm-ann"), opened)
    }

    @Test
    fun aGroupsNameIsSentAndAOneToOneSendsNone() = runTest {
        val directory = FakeDirectory()
        val group = picker(directory)
        group.toggle(PickPerson("u-ava", "Ava", "ava"))
        group.toggle(PickPerson("u-sam", "Sam", "sam"))
        group.setGroupName("x".repeat(GROUP_NAME_MAX + 5))
        assertEquals(GROUP_NAME_MAX, group.model.value.groupName.length)
        group.setGroupName("Launch crew")
        group.submit {}
        advanceUntilIdle()
        // Back to one person: the name typed before is not sent.
        val single = picker(directory)
        single.toggle(PickPerson("u-ava", "Ava", "ava"))
        single.toggle(PickPerson("u-sam", "Sam", "sam"))
        single.setGroupName("Launch crew")
        single.toggle(PickPerson("u-sam", "Sam", "sam"))
        single.submit {}
        advanceUntilIdle()
        assertEquals(listOf("Launch crew", null), directory.names)
        group.close()
        single.close()
    }

    @Test
    fun aGroupsNameIsNeverCutInsideAnEmoji() = runTest {
        val directory = FakeDirectory()
        val group = picker(directory)
        group.toggle(PickPerson("u-ava", "Ava", "ava"))
        group.toggle(PickPerson("u-sam", "Sam", "sam"))
        group.setGroupName("x".repeat(GROUP_NAME_MAX - 1) + "\uD83D\uDE80")
        assertEquals("x".repeat(GROUP_NAME_MAX - 1), group.model.value.groupName)
        // Half an emoji from a keyboard is not sent as it is.
        group.setGroupName("Crew\uD83D")
        group.submit {}
        advanceUntilIdle()
        assertEquals(listOf<String?>("Crew\uFFFD"), directory.names)
        group.close()
    }

    @Test
    fun eachPersonInTheDetailsHasTheirOwnState() {
        val me = user("u-me", "me")
        val row = DmRow("dm", null, false, listOf(user("u-ava", "ava")), null, 0u, 0u, online = false, idle = false)
        val before = dmDetails(row, me)
        assertEquals("unknown until core says; you are here", listOf(null, true), before.members.map { it.online })
        assertNull("the conversation's neither", before.online)
        assertEquals(before, withPresence(before, DmPresence(LoadState.Loading, emptyList())))
        val presence = DmPresence(
            LoadState.Ready,
            listOf(DmPersonPresence("u-ava", online = true, idle = true), DmPersonPresence("u-me", online = true, idle = false)),
        )
        assertEquals(listOf("u-ava" to true, "u-me" to false), withPresence(before, presence).members.map { it.id to it.idle })
        assertEquals(true to true, withPresence(before, presence).let { it.online to it.idle })
        val group = dmDetails(row.copy(isGroup = true), me)
        assertEquals("unknown until core says", listOf(null, null), group.members.map { it.online })
        assertEquals(group, withPresence(group, DmPresence(LoadState.Loading, presence.people)))
        val offline = DmPresence(LoadState.Ready, listOf(DmPersonPresence("u-ava", false, false), DmPersonPresence("u-me", true, false)))
        assertEquals(
            listOf("Online — 1" to listOf("u-me"), "Offline — 1" to listOf("u-ava")),
            dmMemberGroups(withPresence(group, offline).members).map { (title, people) -> title to people.map { it.id } },
        )
        assertEquals(listOf<String?>(null), dmMemberGroups(group.members).map { it.first })
    }
}
