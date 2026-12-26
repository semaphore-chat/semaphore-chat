// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens.stories

import androidx.compose.runtime.Composable
import app.semaphorechat.android.kit.stories.Story
import app.semaphorechat.android.kit.stories.WithImages
import app.semaphorechat.android.screens.AddFriendActions
import app.semaphorechat.android.screens.AddFriendModel
import app.semaphorechat.android.screens.AddFriendSheet
import app.semaphorechat.android.screens.BlockedItem
import app.semaphorechat.android.screens.FriendItem
import app.semaphorechat.android.screens.FriendPerson
import app.semaphorechat.android.screens.FriendsActions
import app.semaphorechat.android.screens.FriendsData
import app.semaphorechat.android.screens.FriendsModel
import app.semaphorechat.android.screens.FriendsScreen
import app.semaphorechat.android.screens.FriendsTab
import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.Relation
import app.semaphorechat.android.screens.RequestItem
import app.semaphorechat.android.screens.SearchStatus

private val PRIYA = FriendPerson("u-priya", "Priya Raman", "priya", "avatar-warm-priya")
private val SAM = FriendPerson("u-sam", "Sam", "sam", "avatar-sam")
private val NOOR = FriendPerson("u-noor", "Noor", "noor")
private val DIEGO = FriendPerson("u-diego", "Diego", "diego")
private val GRACE = FriendPerson("u-grace", "gracie", "gracie")
private val MAE = FriendPerson("u-mae", "Mae", "mae")
private val IVAN = FriendPerson("u-ivan", "Ivan", "ivan")
private val ME = FriendPerson("u-me", "Alex", "alex")

private const val LONG_NAME = "Someone With A Display Name Long Enough To Never Fit On One Phone Row"
private val LONG = FriendPerson("u-long", LONG_NAME, "someone_with_a_username_that_is_also_far_too_long_for_a_phone")

private val DATA = FriendsData(
    // In core's order: online first, then by name.
    friends = listOf(
        FriendItem("f-diego", DIEGO, online = true, status = "In the studio"),
        FriendItem("f-priya", PRIYA, online = true, status = "Shipping the beta"),
        FriendItem("f-sam", SAM, online = true),
        FriendItem("f-grace", GRACE, online = false),
        FriendItem("f-noor", NOOR, online = false),
    ),
    incoming = listOf(RequestItem("r-mae", MAE), RequestItem("r-ivan", IVAN)),
    outgoing = listOf(RequestItem("r-long", LONG)),
    blocked = listOf(BlockedItem(FriendPerson("u-troll", "not_a_troll", "not_a_troll"))),
    relations = mapOf(
        "u-priya" to Relation.Friends("f-priya"),
        "u-mae" to Relation.Received("r-mae"),
        "u-long" to Relation.Sent("r-long"),
        "u-troll" to Relation.Blocked,
    ),
)

private val MANY = DATA.copy(
    friends = List(24) { index ->
        val name = if (index == 0) LONG_NAME else "Friend number ${index + 1}"
        FriendItem("f-$index", FriendPerson("u-$index", name, "friend_$index"), online = index % 3 != 0, status = if (index == 0) "A status line that runs well past the edge of a phone screen and keeps going" else null)
    }.sortedWith(compareBy({ !it.online }, { it.person.name.lowercase() })),
)

@Composable
private fun Friends(model: FriendsModel) {
    WithImages { FriendsScreen(model, FriendsActions()) }
}

private fun ready(tab: FriendsTab, data: FriendsData = DATA, query: String = ""): FriendsModel {
    // The app's list is core's; a story keeps what its tab and search would.
    fun keeps(person: FriendPerson) = person.name.contains(query, ignoreCase = true)
    val shown = data.copy(
        friends = data.friends.filter { (tab != FriendsTab.Online || it.online) && keeps(it.person) },
        incoming = data.incoming.filter { keeps(it.person) },
        outgoing = data.outgoing.filter { keeps(it.person) },
        blocked = data.blocked.filter { keeps(it.person) },
    )
    val face = if (tab == FriendsTab.Online && data.friends.isEmpty()) FriendsTab.All else tab
    return FriendsModel(tab = tab, query = query, data = Load.Ready(data), shown = shown, emptyFace = face)
}

@Composable
private fun Add(model: AddFriendModel) {
    Friends(ready(FriendsTab.All))
    AddFriendSheet(open = true, model = model, data = DATA, meId = ME.id, actions = AddFriendActions())
}

private val FOUND = listOf(PRIYA, MAE, LONG, FriendPerson("u-troll", "not_a_troll", "not_a_troll"), ME, FriendPerson("u-new", "Newcomer", "newcomer"))

/** The Friends screen and Add friend (`screen-friends-*`), each state (#1174). */
val FRIENDS_STORIES: List<Story> = listOf(
    Story("screen-friends-online") { Friends(ready(FriendsTab.Online)) },
    Story("screen-friends-idle") {
        Friends(
            ready(
                FriendsTab.Online,
                DATA.copy(
                    friends = DATA.friends.map {
                        if (it.person.id == "u-sam") it.copy(idle = true) else it
                    },
                ),
            ),
        )
    },
    Story("screen-friends-all") { Friends(ready(FriendsTab.All)) },
    Story("screen-friends-pending") { Friends(ready(FriendsTab.Pending)) },
    Story("screen-friends-blocked") { Friends(ready(FriendsTab.Blocked)) },
    Story("screen-friends-loading") { Friends(FriendsModel()) },
    Story("screen-friends-failed") { Friends(FriendsModel(data = Load.Failed("Can't reach the server. Check your connection and try again."))) },
    Story("screen-friends-empty-all") { Friends(ready(FriendsTab.All, FriendsData())) },
    Story("screen-friends-empty-online") { Friends(ready(FriendsTab.Online, DATA.copy(friends = DATA.friends.map { it.copy(online = false) }))) },
    Story("screen-friends-empty-online-no-friends") { Friends(ready(FriendsTab.Online, FriendsData())) },
    Story("screen-friends-empty-pending") { Friends(ready(FriendsTab.Pending, DATA.copy(incoming = emptyList(), outgoing = emptyList()))) },
    Story("screen-friends-empty-blocked") { Friends(ready(FriendsTab.Blocked, DATA.copy(blocked = emptyList()))) },
    Story("screen-friends-search") { Friends(ready(FriendsTab.All, query = "pri")) },
    Story("screen-friends-search-none") { Friends(ready(FriendsTab.All, query = "zzz")) },
    Story("screen-friends-pending-search") { Friends(ready(FriendsTab.Pending, query = "mae")) },
    Story("screen-friends-blocked-search-none") { Friends(ready(FriendsTab.Blocked, query = "zzz")) },
    Story("screen-friends-busy") {
        Friends(
            ready(
                FriendsTab.Pending,
                DATA.copy(incoming = listOf(RequestItem("r-mae", MAE, busy = true), RequestItem("r-ivan", IVAN)), outgoing = listOf(RequestItem("r-long", LONG, busy = true))),
            ),
        )
    },
    Story("screen-friends-action-failed") { Friends(ready(FriendsTab.Pending).copy(error = "The server answered with an error. Try again in a moment.")) },
    Story("screen-friends-long") { Friends(ready(FriendsTab.All, MANY)) },
    Story("screen-friends-add-idle") { Add(AddFriendModel()) },
    Story("screen-friends-add-loading") { Add(AddFriendModel(query = "pri", status = SearchStatus.Loading)) },
    Story("screen-friends-add-results") { Add(AddFriendModel(query = "a", status = SearchStatus.Ready, people = FOUND)) },
    Story("screen-friends-add-sending") { Add(AddFriendModel(query = "new", status = SearchStatus.Ready, people = FOUND.takeLast(1), sending = setOf("u-new"))) },
    Story("screen-friends-add-none") { Add(AddFriendModel(query = "zzz", status = SearchStatus.Ready)) },
    Story("screen-friends-add-error") { Add(AddFriendModel(query = "pri", status = SearchStatus.Error)) },
    Story("screen-friends-add-failed") {
        Add(AddFriendModel(query = "new", status = SearchStatus.Ready, people = FOUND.takeLast(1), error = "You can't send a friend request to this user."))
    },
)

/** Friends as the Lounge's centre: no Back arrow beside the inbox. */
@Composable
internal fun WideFriends() = Friends(ready(FriendsTab.All))
