// Semaphore Chat's Android screens. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens

/** The Friends screen's words, the desktop's (`semaphore-ui/src/friends`) and the web's. */
object FriendsText {
    const val TITLE = "Friends"
    const val TABS = "Friends"
    const val BACK = "Back to inbox"
    const val ADD_FRIEND = "Add friend"
    const val ADD = "Add"
    const val SENT = "Sent"
    const val FRIENDS = "Friends"
    const val BLOCKED = "Blocked"
    const val YOU = "You"
    const val ACCEPT = "Accept"
    const val DECLINE = "Decline"
    const val CANCEL_REQUEST = "Cancel request"
    const val UNBLOCK = "Unblock"
    const val BLOCK = "Block"
    const val REMOVE_FRIEND = "Remove friend"
    const val MESSAGE = "Message"
    const val REQUEST_SENT = "Friend request sent"
    const val WANTS_TO_BE_FRIENDS = "Wants to be your friend"
    const val INCOMING = "Incoming"
    const val OUTGOING = "Sent"
    const val SEARCH = "Search friends"
    const val FAILED = "Couldn't load your friends"
    const val TRY_AGAIN = "Try again"
    const val ONLINE = "Online"
    const val IDLE = "Idle"
    const val OFFLINE = "Offline"
    const val USERNAME = "Username"
    const val SEARCH_BY_USERNAME = "Search by username"
    const val ADD_IDLE = "Type part of a username. People you add get a request to accept."
    const val SEARCH_FAILED = "Couldn't search"
    const val SEARCH_FAILED_BODY = "Check your connection and try again."
    const val NO_MATCH = "No one matches that username."
    const val ACTION_FAILED = "That didn't work"
    const val LIST_TAG = "friends-list"
    const val RESULTS_TAG = "add-friend-results"
    const val ENTRY_TAG = "inbox-friends-entry"

    fun tab(tab: FriendsTab) = when (tab) {
        FriendsTab.Online -> "Online"
        FriendsTab.All -> "All"
        FriendsTab.Pending -> "Pending"
        FriendsTab.Blocked -> "Blocked"
    }

    fun emptyTitle(tab: FriendsTab) = when (tab) {
        FriendsTab.Online -> "No one's around"
        FriendsTab.All -> "No friends yet"
        FriendsTab.Pending -> "No pending requests"
        FriendsTab.Blocked -> "No one blocked"
    }

    fun emptyBody(tab: FriendsTab) = when (tab) {
        FriendsTab.Online -> "Friends who are online show up here."
        FriendsTab.All -> "Add someone by their username and they'll show up here once they accept."
        FriendsTab.Pending -> "Requests you send or get wait here until they're answered."
        FriendsTab.Blocked -> "People you block can't message you or send you requests."
    }

    /** No friend's name or username has [query] in it. */
    fun noMatch(query: String) = "No friends match \"${query.trim()}\"."

    /** The inbox entry's line: how many friends are online ("0 online" too); waiting requests are its badge. */
    fun entryLine(summary: FriendsSummary): String = "${summary.online} online"

    /** The badge's spoken words: "2 friend requests". */
    fun requests(count: Int) = if (count == 1) "1 friend request" else "$count friend requests"

    fun removeTitle(name: String) = "Remove $name?"
    const val REMOVE_BODY = "You'll stop being friends. You can send them a new request later."
    fun blockTitle(name: String) = "Block $name?"
    const val BLOCK_BODY = "They won't be able to message you or send you friend requests. Blocking also ends your friendship and any pending request."
}

/** The Friends screen's tabs, the desktop's (`FriendsTab`). */
enum class FriendsTab { Online, All, Pending, Blocked }

/** A person on the Friends screen. */
data class FriendPerson(val id: String, val name: String, val username: String, val avatarFileId: String? = null)

/** A friend: their row, online (idle counts), and their own status line. */
data class FriendItem(
    val friendshipId: String,
    val person: FriendPerson,
    val online: Boolean,
    val status: String? = null,
    /** A removal or block is on its way. */
    val busy: Boolean = false,
    /** Online but idle: still in the Online tab and count, with the away dot. */
    val idle: Boolean = false,
)

/** A request waiting on you ([FriendsData.incoming]) or on them ([FriendsData.outgoing]). */
data class RequestItem(val friendshipId: String, val person: FriendPerson, val busy: Boolean = false)

/** Someone you blocked. */
data class BlockedItem(val person: FriendPerson, val busy: Boolean = false)

/** Everything core's `friends()` lists. */
data class FriendsData(
    val friends: List<FriendItem> = emptyList(),
    val incoming: List<RequestItem> = emptyList(),
    val outgoing: List<RequestItem> = emptyList(),
    val blocked: List<BlockedItem> = emptyList(),
) {
    val summary: FriendsSummary get() = FriendsSummary(online = friends.count { it.online }, incoming = incoming.size)
}

/** The inbox entry: friends online, and requests waiting on you (its badge). */
data class FriendsSummary(val online: Int = 0, val incoming: Int = 0)

/** The Friends screen's state. */
data class FriendsModel(
    val tab: FriendsTab = FriendsTab.Online,
    val query: String = "",
    val data: Load<FriendsData> = Load.Loading,
    /** The last action the server refused, until the next one. */
    val error: String? = null,
)

/** Whether [person] matches the list's search: their name or username, any case (the desktop's `matches`). */
fun matchesFriend(person: FriendPerson, query: String): Boolean {
    val wanted = query.trim().lowercase()
    if (wanted.isEmpty()) return true
    return person.name.lowercase().contains(wanted) || person.username.lowercase().contains(wanted)
}

/** The friends a tab lists, filtered by [query]: Online keeps the online ones; online first, then by name. */
fun shownFriends(tab: FriendsTab, data: FriendsData, query: String): List<FriendItem> {
    val friends = when (tab) {
        FriendsTab.Online -> data.friends.filter { it.online }
        FriendsTab.All -> data.friends
        else -> emptyList()
    }
    return friends.filter { matchesFriend(it.person, query) }
        .sortedWith(compareByDescending<FriendItem> { it.online }.thenBy { it.person.name.lowercase() })
}

/** Whether the tab has nothing at all to list (before any search). */
fun tabIsEmpty(tab: FriendsTab, data: FriendsData): Boolean = when (tab) {
    FriendsTab.Online -> data.friends.none { it.online }
    FriendsTab.All -> data.friends.isEmpty()
    FriendsTab.Pending -> data.incoming.isEmpty() && data.outgoing.isEmpty()
    FriendsTab.Blocked -> data.blocked.isEmpty()
}

/** Where you stand with someone, from the friends lists: what their profile and the add search offer. */
sealed interface Relation {
    data object Me : Relation
    data object None : Relation
    data class Friends(val friendshipId: String) : Relation
    data class Sent(val friendshipId: String) : Relation
    data class Received(val friendshipId: String) : Relation
    data object Blocked : Relation
}

/** [userId]'s relation to the reader [meId]: blocked first (blocking ends the rest), then friends, then requests. */
fun relationOf(userId: String, meId: String?, data: FriendsData): Relation {
    if (userId == meId) return Relation.Me
    if (data.blocked.any { it.person.id == userId }) return Relation.Blocked
    data.friends.firstOrNull { it.person.id == userId }?.let { return Relation.Friends(it.friendshipId) }
    data.incoming.firstOrNull { it.person.id == userId }?.let { return Relation.Received(it.friendshipId) }
    data.outgoing.firstOrNull { it.person.id == userId }?.let { return Relation.Sent(it.friendshipId) }
    return Relation.None
}

/** [userId] as the friends lists know them (a friend, a request either way, or blocked), else null. */
fun personIn(userId: String, data: FriendsData): FriendPerson? =
    data.friends.firstOrNull { it.person.id == userId }?.person
        ?: data.incoming.firstOrNull { it.person.id == userId }?.person
        ?: data.outgoing.firstOrNull { it.person.id == userId }?.person
        ?: data.blocked.firstOrNull { it.person.id == userId }?.person

/** Whether a change to [userId] is on its way (core marks the row busy). */
fun busyFor(userId: String, data: FriendsData): Boolean =
    data.friends.any { it.person.id == userId && it.busy } ||
        data.incoming.any { it.person.id == userId && it.busy } ||
        data.outgoing.any { it.person.id == userId && it.busy } ||
        data.blocked.any { it.person.id == userId && it.busy }

/** Add friend's search: the field, how the search is going, who it found. */
data class AddFriendModel(
    val query: String = "",
    val status: SearchStatus = SearchStatus.Idle,
    val people: List<FriendPerson> = emptyList(),
    /** Asked, not yet answered: their row's button spins. */
    val sending: Set<String> = emptySet(),
    val error: String? = null,
)

/** A confirm the Friends screen or a profile asks before a change. */
sealed interface FriendConfirm {
    val name: String
    data class Remove(val friendshipId: String, override val name: String) : FriendConfirm
    data class Block(val userId: String, override val name: String) : FriendConfirm
}

/** A profile's friend actions: where you stand, whether a change is on its way, and the friends list's state. */
data class ProfileFriendModel(
    val relation: Relation?,
    val busy: Boolean = false,
    val error: String? = null,
)
