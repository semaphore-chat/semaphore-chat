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
    fun aTabIsEmptyOnlyWhenItHasNothingToList() {
        assertFalse(tabIsEmpty(FriendsTab.Online, data))
        assertTrue(tabIsEmpty(FriendsTab.Online, data.copy(friends = data.friends.map { it.copy(online = false) })))
        assertFalse(tabIsEmpty(FriendsTab.Pending, data.copy(incoming = emptyList())))
        assertTrue(tabIsEmpty(FriendsTab.Pending, data.copy(incoming = emptyList(), outgoing = emptyList())))
        assertTrue(tabIsEmpty(FriendsTab.All, FriendsData()))
        assertTrue(tabIsEmpty(FriendsTab.Blocked, data.copy(blocked = emptyList())))
    }

    @Test
    fun theRelationIsCoresAndYouAreYou() {
        val told = data.copy(relations = mapOf("u-ava" to Relation.Friends("f-ava")))
        assertEquals(Relation.Me, relationOf("u-me", "u-me", told))
        assertEquals(Relation.Friends("f-ava"), relationOf("u-ava", "u-me", told))
        assertEquals(Relation.None, relationOf("u-new", null, told))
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
    fun busyFollowsCoresRows() {
        assertTrue(busyFor("u-dee", data))
        assertFalse(busyFor("u-ava", data))
    }

    @Test
    fun theEntrysWords() {
        assertEquals("2 online", FriendsText.entryLine(FriendsSummary(online = 2, incoming = 1)))
        assertEquals("1 friend request", FriendsText.requests(1))
        assertEquals("3 friend requests", FriendsText.requests(3))
    }
}
