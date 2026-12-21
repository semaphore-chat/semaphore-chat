// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class FriendsModelsTest {
    private val ava = FriendPerson("u-ava", "Ava Stone", "ava")
    private val bo = FriendPerson("u-bo", "bo", "BoTheBuilder")
    private val cy = FriendPerson("u-cy", "Cy", "cy")
    private val dee = FriendPerson("u-dee", "Dee", "dee")
    private val eve = FriendPerson("u-eve", "Eve", "eve")
    private val zed = FriendPerson("u-zed", "Zed", "zed")

    private val data = FriendsData(
        friends = listOf(
            FriendItem("f-zed", zed, online = true),
            FriendItem("f-bo", bo, online = false),
            FriendItem("f-ava", ava, online = true),
        ),
        incoming = listOf(RequestItem("r-cy", cy)),
        outgoing = listOf(RequestItem("r-dee", dee, busy = true)),
        blocked = listOf(BlockedItem(eve)),
    )

    @Test
    fun onlineKeepsTheOnlineOnesAndAllListsOnlineFirstThenByName() {
        assertEquals(listOf("u-ava", "u-zed"), shownFriends(FriendsTab.Online, data, "").map { it.person.id })
        assertEquals(listOf("u-ava", "u-zed", "u-bo"), shownFriends(FriendsTab.All, data, "").map { it.person.id })
        assertTrue(shownFriends(FriendsTab.Pending, data, "").isEmpty())
    }

    @Test
    fun theSearchMatchesNameOrUsernameInAnyCase() {
        assertEquals(listOf("u-bo"), shownFriends(FriendsTab.All, data, " builder ").map { it.person.id })
        assertEquals(listOf("u-ava"), shownFriends(FriendsTab.All, data, "STONE").map { it.person.id })
        assertTrue(shownFriends(FriendsTab.Online, data, "bo").isEmpty())
        assertTrue(matchesFriend(ava, "   "))
    }

    @Test
    fun aTabIsEmptyOnlyWhenItHasNothingToList() {
        assertFalse(tabIsEmpty(FriendsTab.Online, data))
        assertTrue(tabIsEmpty(FriendsTab.Online, data.copy(friends = data.friends.map { it.copy(online = false) })))
        assertFalse(tabIsEmpty(FriendsTab.Pending, data.copy(incoming = emptyList())))
        assertTrue(tabIsEmpty(FriendsTab.Pending, data.copy(incoming = emptyList(), outgoing = emptyList())))
        assertTrue(tabIsEmpty(FriendsTab.All, FriendsData()))
        assertTrue(tabIsEmpty(FriendsTab.Blocked, data.copy(blocked = emptyList())))
    }

    @Test
    fun theRelationIsReadFromTheLists() {
        assertEquals(Relation.Me, relationOf("u-me", "u-me", data))
        assertEquals(Relation.Friends("f-ava"), relationOf("u-ava", "u-me", data))
        assertEquals(Relation.Received("r-cy"), relationOf("u-cy", "u-me", data))
        assertEquals(Relation.Sent("r-dee"), relationOf("u-dee", "u-me", data))
        assertEquals(Relation.Blocked, relationOf("u-eve", "u-me", data))
        assertEquals(Relation.None, relationOf("u-new", "u-me", data))
        assertEquals(Relation.None, relationOf("u-new", null, data))
    }

    @Test
    fun personInFindsSomeoneOnAnyList() {
        assertEquals("Ava Stone", personIn("u-ava", data)?.name)
        assertEquals("Cy", personIn("u-cy", data)?.name)
        assertEquals("Dee", personIn("u-dee", data)?.name)
        assertEquals("Eve", personIn("u-eve", data)?.name)
        assertEquals(null, personIn("u-new", data))
    }

    @Test
    fun blockedWinsOverAFriendshipStillListed() {
        val both = data.copy(blocked = data.blocked + BlockedItem(ava))
        assertEquals(Relation.Blocked, relationOf("u-ava", "u-me", both))
    }

    @Test
    fun busyFollowsCoresRows() {
        assertTrue(busyFor("u-dee", data))
        assertFalse(busyFor("u-ava", data))
    }

    @Test
    fun anIdleFriendStaysInTheOnlineTabAndCount() {
        val idle = data.copy(friends = listOf(FriendItem("f-idle", ava, online = true, idle = true)))
        assertEquals(listOf("u-ava"), shownFriends(FriendsTab.Online, idle, "").map { it.person.id })
        assertEquals(1, idle.summary.online)
        assertFalse(tabIsEmpty(FriendsTab.Online, idle))
    }

    @Test
    fun theSummaryCountsOnlineFriendsAndIncomingRequests() {
        assertEquals(FriendsSummary(online = 2, incoming = 1), data.summary)
        assertEquals("2 online", FriendsText.entryLine(data.summary))
        assertEquals("1 friend request", FriendsText.requests(1))
        assertEquals("3 friend requests", FriendsText.requests(3))
    }
}
