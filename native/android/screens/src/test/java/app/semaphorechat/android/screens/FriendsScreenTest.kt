// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import androidx.activity.ComponentActivity
import androidx.compose.foundation.layout.Column
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.kit.stories.STORY_THEMES
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** The Friends screen, Add friend and a profile's friend actions as a reader meets them. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h800dp-xhdpi")
class FriendsScreenTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private val ava = FriendPerson("u-ava", "Ava", "ava")
    private val sam = FriendPerson("u-sam", "Sam", "sam")
    private val noor = FriendPerson("u-noor", "Noor", "noor")
    private val data = FriendsData(
        friends = listOf(FriendItem("f-ava", ava, online = true)),
        incoming = listOf(RequestItem("r-sam", sam)),
        outgoing = listOf(RequestItem("r-noor", noor)),
        blocked = listOf(BlockedItem(FriendPerson("u-eve", "Eve", "eve"))),
        relations = mapOf("u-ava" to Relation.Friends("f-ava"), "u-sam" to Relation.Received("r-sam")),
    )

    private fun themed(content: @androidx.compose.runtime.Composable () -> Unit) =
        rule.setContent { SemaphoreTheme(STORY_THEMES.first().palette) { KitRoot { content() } } }

    @Test
    fun aFriendsRowOpensTheProfileAndItsButtonMessagesThem() {
        val calls = mutableListOf<String>()
        themed {
            FriendsScreen(
                FriendsModel(FriendsTab.All, data = Load.Ready(data)),
                FriendsActions(onOpenProfile = { calls += "profile $it" }, onMessage = { calls += "message $it" }),
            )
        }
        rule.onNodeWithText("Ava").performClick()
        rule.onNodeWithContentDescription("Message Ava").performClick()
        assertEquals(listOf("profile u-ava", "message u-ava"), calls)
    }

    @Test
    fun anIdleFriendIsLabeledIdleAndStaysInTheOnlineTab() {
        val idle = data.copy(friends = listOf(FriendItem("f-ava", ava, online = true, idle = true)))
        themed { FriendsScreen(FriendsModel(FriendsTab.Online, data = Load.Ready(idle)), FriendsActions()) }
        rule.onNodeWithText(FriendsText.IDLE).assertExists()
        rule.onNodeWithText("Ava").assertExists()
    }

    @Test
    fun pendingAnswersIncomingAndCancelsOutgoing() {
        val calls = mutableListOf<String>()
        themed {
            FriendsScreen(
                FriendsModel(FriendsTab.Pending, data = Load.Ready(data)),
                FriendsActions(
                    onAccept = { calls += "accept $it" },
                    onDecline = { calls += "decline $it" },
                    onCancel = { calls += "cancel $it" },
                ),
            )
        }
        rule.onNodeWithContentDescription("Accept Sam").performClick()
        rule.onNodeWithContentDescription("Decline Sam").performClick()
        rule.onNodeWithContentDescription("Cancel request to Noor").performClick()
        assertEquals(listOf("accept r-sam", "decline r-sam", "cancel r-noor"), calls)
    }

    @Test
    fun blockedOffersUnblockAndTheTabsSwitch() {
        val calls = mutableListOf<String>()
        themed {
            FriendsScreen(
                FriendsModel(FriendsTab.Blocked, data = Load.Ready(data)),
                FriendsActions(onUnblock = { calls += "unblock $it" }, onTab = { calls += "tab $it" }),
            )
        }
        rule.onNodeWithText("Unblock").performClick()
        rule.onNodeWithText("Pending", useUnmergedTree = true).performClick()
        assertEquals(listOf("unblock u-eve", "tab Pending"), calls)
    }

    @Test
    fun aFailedLoadOffersTryAgain() {
        var retried = 0
        themed { FriendsScreen(FriendsModel(data = Load.Failed("offline")), FriendsActions(onRetry = { retried++ })) }
        rule.onNodeWithText(FriendsText.FAILED).assertExists()
        rule.onNodeWithText("Try again").performClick()
        assertEquals(1, retried)
    }

    @Test
    fun anEmptyListOffersAddFriend() {
        var added = 0
        themed { FriendsScreen(FriendsModel(FriendsTab.All, data = Load.Ready(FriendsData())), FriendsActions(onAddFriend = { added++ })) }
        rule.onNodeWithText(FriendsText.emptyTitle(FriendsTab.All)).assertExists()
        rule.onNodeWithText(FriendsText.ADD_FRIEND).performClick()
        assertEquals(1, added)
    }

    @Test
    fun onlineWithNoFriendsAtAllSaysAllsWordsAndOffersAddFriend() {
        val model = FriendsModel(FriendsTab.Online, data = Load.Ready(FriendsData()), emptyFace = FriendsTab.All)
        themed { FriendsScreen(model, FriendsActions()) }
        rule.onNodeWithText(FriendsText.emptyTitle(FriendsTab.All)).assertExists()
        rule.onNodeWithText(FriendsText.ADD_FRIEND).assertExists()
    }

    @Test
    fun addFriendOffersAddOrAcceptAndShowsWhereYouStand() {
        val calls = mutableListOf<String>()
        val found = listOf(FriendPerson("u-new", "Newcomer", "newcomer"), sam, ava, FriendPerson("u-me", "Me", "me"))
        themed {
            AddFriendSheet(
                true,
                AddFriendModel("a", SearchStatus.Ready, found),
                data,
                "u-me",
                AddFriendActions(onAdd = { calls += "add $it" }, onAccept = { calls += "accept $it" }),
            )
        }
        rule.onNodeWithText(FriendsText.ADD).performClick()
        rule.onNodeWithText(FriendsText.ACCEPT).performClick()
        rule.onNodeWithText(FriendsText.FRIENDS).assertExists()
        rule.onNodeWithText(FriendsText.YOU).assertExists()
        assertEquals(listOf("add u-new", "accept r-sam"), calls)
    }

    @Test
    fun theInboxEntryOpensFriendsAndCountsRequests() {
        var opened = 0
        themed { FriendsEntry(FriendsSummary(online = 2, incoming = 3)) { opened++ } }
        rule.onNodeWithText("2 online").assertExists()
        rule.onNodeWithContentDescription("3 friend requests", useUnmergedTree = true).assertExists()
        rule.onNodeWithTag(FriendsText.ENTRY_TAG).performClick()
        assertEquals(1, opened)
    }

    @Test
    fun aProfileOffersTheActionsForWhereYouStand() {
        val calls = mutableListOf<String>()
        val actions = ProfileFriendActions(
            onAdd = { calls += "add" },
            onRemove = { calls += "remove $it" },
            onBlock = { calls += "block" },
            onUnblock = { calls += "unblock" },
            onAccept = { calls += "accept $it" },
        )
        var relation: Relation by mutableStateOf(Relation.None)
        themed { Column { ProfileFriendButtons(ProfileFriendModel(relation), actions) } }
        rule.onNodeWithText(FriendsText.ADD_FRIEND).performClick()
        rule.onNodeWithText(FriendsText.BLOCK).performClick()
        relation = Relation.Friends("f-1")
        rule.onNodeWithText(FriendsText.REMOVE_FRIEND).performClick()
        relation = Relation.Received("r-1")
        rule.onNodeWithText(FriendsText.ACCEPT).performClick()
        relation = Relation.Blocked
        rule.onNodeWithText(FriendsText.UNBLOCK).performClick()
        rule.onNodeWithText(FriendsText.BLOCK).assertDoesNotExist()
        assertEquals(listOf("add", "block", "remove f-1", "accept r-1", "unblock"), calls)
    }

    @Test
    fun aProfileShowsNothingUntilTheListsLoad() {
        themed { Column { ProfileFriendButtons(ProfileFriendModel(null), ProfileFriendActions()) } }
        rule.onNodeWithText(FriendsText.BLOCK).assertDoesNotExist()
        rule.onNodeWithText(FriendsText.ADD_FRIEND).assertDoesNotExist()
    }
}
