// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import app.semaphorechat.android.kit.voice.WatchText
import androidx.compose.ui.semantics.SemanticsActions
import androidx.activity.ComponentActivity
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.getUnclippedBoundsInRoot
import androidx.compose.ui.test.onRoot
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.layout.LocalDetailBeside
import app.semaphorechat.android.kit.layout.LocalInPane
import app.semaphorechat.android.kit.layout.PhonePane
import app.semaphorechat.android.kit.stories.STORY_THEMES
import app.semaphorechat.android.kit.voice.FocusedShareText
import app.semaphorechat.android.kit.voice.VoiceParticipant
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/**
 * The Lounge frame at each width: the list and the detail together at Compact and Wide, one of
 * them on a phone with the detail bare, the sheets over the whole frame, the header's Back left
 * out beside the list, and the community home for a community with no channel open.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w1280dp-h800dp-xhdpi")
class LoungeLayoutTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private val communities = listOf(CommunitySummary("c1", "Lumen Studio"), CommunitySummary("c2", "Synth Club"))
    private val channels = CommunityChannels(
        listOf(TextChannelItem("general", "general"), TextChannelItem("design", "design")),
        emptyList(),
    )

    private fun pane(label: String) = rule.onNode(SemanticsMatcher.expectValue(SemanticsProperties.PaneTitle, label))

    private fun themed(content: @Composable () -> Unit) {
        rule.setContent { SemaphoreTheme(STORY_THEMES.first().palette) { KitRoot { content() } } }
    }

    @Composable
    private fun Lounge(
        home: CommunityHomeModel? = CommunityHomeModel(communities[0], Load.Ready(channels)),
        phonePane: PhonePane = PhonePane.Left,
        allOpen: Boolean = false,
        menuOpenAtStart: Boolean = false,
        callSlot: (@Composable () -> Unit)? = null,
        centre: (@Composable () -> Unit)? = { Text("Centre page") },
    ) = LoungeScreen(
        communities = Load.Ready(communities),
        home = home,
        allOpen = allOpen,
        sheetQuery = "",
        onSheetQuery = {},
        onOpenCommunity = {},
        onOpenAll = {},
        onCloseAll = {},
        onOpenChannel = {},
        onRetry = {},
        leaveActions = CommunityLeaveActions({}, {}, {}),
        menuOpenAtStart = menuOpenAtStart,
        selectedChannelId = "design",
        centre = centre,
        phonePane = phonePane,
        callSlot = callSlot,
    )

    @Test
    fun wideShowsTheListAndTheDetailAndTheDock() {
        themed { Lounge() }
        pane(LoungePaneText.CHANNELS).assertExists()
        pane(LoungePaneText.CENTRE).assertExists()
        pane(LoungeText.DOCK).assertExists()
        rule.onNodeWithText("design").assertExists()
        rule.onNodeWithText("Centre page").assertExists()
    }

    @Test
    @Config(sdk = [34], qualifiers = "w673dp-h841dp-xhdpi")
    fun theCallBarGoesUnderTheListAtCompact() {
        themed { Lounge(callSlot = { Box(Modifier.testTag("call-slot").fillMaxSize()) { Text("In a call") } }) }
        rule.onNodeWithText("In a call").assertExists()
        val list = pane(LoungePaneText.CHANNELS).getUnclippedBoundsInRoot()
        val bar = rule.onNodeWithTag("call-slot").getUnclippedBoundsInRoot()
        assertTrue("the bar is under the list", bar.top >= list.bottom)
        assertTrue("in the list's column", kotlin.math.abs(bar.left.value - list.left.value) < 1f)
    }

    @Test
    @Config(sdk = [34], qualifiers = "w360dp-h800dp-xhdpi")
    fun aPhoneWithTheListShowsTheListAndTheDockOnly() {
        themed { Lounge(phonePane = PhonePane.Left) }
        // A phone keeps the semantics it had before the two-pane template: no pane landmarks.
        pane(LoungePaneText.CHANNELS).assertDoesNotExist()
        pane(LoungePaneText.CENTRE).assertDoesNotExist()
        pane(LoungeText.DOCK).assertExists()
        rule.onNodeWithText("Centre page").assertDoesNotExist()
    }

    @Test
    @Config(sdk = [34], qualifiers = "w360dp-h800dp-xhdpi")
    fun aPhoneWithADetailShowsItBareWithNoDock() {
        var inPane: Boolean? = null
        themed {
            Lounge(phonePane = PhonePane.Centre, centre = {
                inPane = LocalInPane.current
                Text("Centre page")
            })
        }
        rule.onNodeWithText("Centre page").assertExists()
        pane(LoungeText.DOCK).assertDoesNotExist()
        pane(LoungePaneText.CHANNELS).assertDoesNotExist()
        assertEquals("the screen draws its own frame, as when it is the whole window", false, inPane)
    }

    @Test
    fun theDetailIsInAPaneAndBesideTheListAtWide() {
        var inPane: Boolean? = null
        var beside: Boolean? = null
        themed {
            Lounge(centre = {
                inPane = LocalInPane.current
                beside = LocalDetailBeside.current
                Text("Centre page")
            })
        }
        assertEquals(true, inPane)
        assertEquals(true, beside)
    }

    @Test
    fun theCommunityMenuIsOverTheWholeFrameNotInsideTheList() {
        themed { Lounge(menuOpenAtStart = true) }
        rule.onNodeWithText(LoungeText.LEAVE).assertExists()
        val list = pane(LoungePaneText.CHANNELS).getUnclippedBoundsInRoot()
        val sheet = rule.onNodeWithTag(CommunitySettingsTags.MENU).getUnclippedBoundsInRoot()
        assertTrue("the sheet is wider than the list's 288 dp island", (sheet.right - sheet.left) > (list.right - list.left))
    }

    @Test
    fun aFullscreenShareCoversTheWholeWindowAndBackLeavesIt() {
        val me = VoiceParticipant("me", "Me", self = true)
        val bob = VoiceParticipant("bob", "Bob", screenTrack = "screen-bob", screenWatched = true)
        themed {
            Lounge(phonePane = PhonePane.Centre, centre = {
                VoiceCallScreen(
                    VoiceCallModel("Lounge", CallStatus.Connected, listOf(me, bob)),
                    {}, {}, {}, {}, {},
                    focusedShare = "bob",
                    onResume = {},
                )
            })
        }
        rule.onNodeWithTag(VoiceCallText.FULLSCREEN_TAG).assertDoesNotExist()
        rule.onNodeWithContentDescription(FocusedShareText.FULLSCREEN).performClick()
        rule.waitForIdle()
        val window = rule.onRoot().getUnclippedBoundsInRoot()
        val share = rule.onNodeWithTag(VoiceCallText.FULLSCREEN_TAG).getUnclippedBoundsInRoot()
        assertEquals("from the window's left edge, over the dock and the list", window.left, share.left)
        assertEquals(window.top, share.top)
        assertEquals("to the window's right edge", window.right, share.right)
        assertEquals(window.bottom, share.bottom)

        rule.runOnUiThread { rule.activity.onBackPressedDispatcher.onBackPressed() }
        rule.waitForIdle()
        rule.onNodeWithTag(VoiceCallText.FULLSCREEN_TAG).assertDoesNotExist()
        rule.onNodeWithContentDescription(FocusedShareText.FULLSCREEN).assertExists()
    }

    @Test
    @Config(sdk = [34], qualifiers = "w673dp-h841dp-xhdpi")
    fun aFullscreenShareCoversTheWholeWindowAtCompactToo() {
        val bob = VoiceParticipant("bob", "Bob", screenTrack = "screen-bob", screenWatched = true)
        themed {
            Lounge(phonePane = PhonePane.Centre, centre = {
                VoiceCallScreen(VoiceCallModel("Lounge", CallStatus.Connected, listOf(bob)), {}, {}, {}, {}, {}, onResume = {}, focusedShare = "bob", fullscreenOpen = true)
            })
        }
        val window = rule.onRoot().getUnclippedBoundsInRoot()
        val share = rule.onNodeWithTag(VoiceCallText.FULLSCREEN_TAG).getUnclippedBoundsInRoot()
        assertEquals(window.left, share.left)
        assertEquals(window.right, share.right)
        assertEquals(window.top, share.top)
        assertEquals(window.bottom, share.bottom)
        // The frame behind a fullscreen overlay is hidden from accessibility.
        rule.onNodeWithText("design").assertDoesNotExist()
    }

    @Test
    fun theAllCommunitiesSheetIsOverTheFrame() {
        themed { Lounge(allOpen = true) }
        rule.onNodeWithTag(LoungeTags.SHEET).assertExists()
        rule.onNodeWithText("Synth Club").assertExists()
    }

    @Test
    fun aHeaderBackIsLeftOutBesideTheListOnlyForAFirstLevelPage() {
        val header = ChatHeaderModel("general", community = "Lumen Studio", members = true, menu = true)
        var firstLevel by mutableStateOf(true)
        var beside by mutableStateOf(true)
        themed {
            CompositionLocalProvider(LocalDetailBeside provides beside) {
                ChatScreen(
                    header.copy(firstLevel = firstLevel),
                    ChatModel(ChatFace.Ready),
                    ChatFormat.fixed(1_789_763_400_000L),
                    ChatActions(),
                )
            }
        }
        rule.onNodeWithContentDescription(LoungeText.BACK).assertDoesNotExist()
        rule.runOnUiThread { firstLevel = false }
        rule.onNodeWithContentDescription(LoungeText.BACK).assertExists()
        rule.runOnUiThread {
            firstLevel = true
            beside = false
        }
        rule.onNodeWithContentDescription(LoungeText.BACK).assertExists()
    }

    @Test
    fun friendsHasNoBackBesideTheInboxButKeepsItOnAPhone() {
        var beside by mutableStateOf(true)
        themed {
            CompositionLocalProvider(LocalDetailBeside provides beside) {
                FriendsScreen(FriendsModel(FriendsTab.All, data = Load.Ready(FriendsData())), FriendsActions())
            }
        }
        rule.onNodeWithContentDescription(FriendsText.BACK).assertDoesNotExist()
        rule.runOnUiThread { beside = false }
        rule.onNodeWithContentDescription(FriendsText.BACK).assertExists()
    }

    @Test
    fun theCommunityHomeSaysWhatIsMissingAndOffersMembers() {
        var members = 0
        var home by mutableStateOf(CommunityHomeModel(communities[0], Load.Loading))
        themed { CommunityHomeCentre(home, onOpenMembers = { members++ }, onRetry = {}) }
        rule.onNodeWithText("Lumen Studio").assertExists()
        rule.runOnUiThread { home = CommunityHomeModel(communities[0], Load.Failed("Service Unavailable (503)")) }
        rule.onNodeWithText(LoungeText.CHANNELS_FAILED).assertExists()
        rule.runOnUiThread { home = CommunityHomeModel(communities[0], Load.Ready(CommunityChannels(emptyList(), emptyList()))) }
        rule.onNodeWithText(LoungeText.NO_CHANNELS).assertExists()
        rule.runOnUiThread { home = CommunityHomeModel(communities[0], Load.Ready(channels)) }
        rule.onNodeWithText(CommunityHomeCentreText.PICK_CHANNEL).assertExists()
        rule.onNodeWithText(MembersText.OPEN).performClick()
        assertEquals(1, members)
    }

    @Test
    fun theRoomsCardNamesWhoIsLiveAndAPressAsksForTheirShare() {
        val rooms = CommunityChannels(emptyList(), listOf(VoiceRoomItem("v1", "Lounge", live = listOf(PersonItem("u-sam", "Sam")))))
        val asked = mutableListOf<String>()
        themed {
            CommunityLeft(
                Load.Ready(communities), CommunityHomeModel(communities[0], Load.Ready(rooms)),
                onOpenChannel = {}, onRetry = {}, onJoinVoice = null, onOpenMembers = null, onAddCommunity = null,
                canCreateCommunity = false, onChannelOptions = null, selectedChannelId = null, onOpenMenu = null,
                menuOpen = false, onWatchLive = { asked += it },
            )
        }
        rule.onNodeWithText("Live", useUnmergedTree = true).assertExists()
        assertEquals(
            "TalkBack says what the press does",
            WatchText.watchScreen("Sam"),
            rule.onNodeWithText("Sam").fetchSemanticsNode().config[SemanticsActions.OnClick].label,
        )
        rule.onNodeWithText("Sam").performClick()
        assertEquals(listOf("u-sam"), asked)
    }

    @Test
    fun theHomeWithOnlyRoomsPointsAtTheRooms() {
        val rooms = CommunityChannels(emptyList(), listOf(VoiceRoomItem("v1", "Lounge", emptyList())))
        themed { CommunityHomeCentre(CommunityHomeModel(communities[0], Load.Ready(rooms)), null, {}) }
        rule.onNodeWithText(CommunityHomeCentreText.PICK_ROOM).assertExists()
        rule.onNodeWithText(MembersText.OPEN).assertDoesNotExist()
    }

    @Test
    fun noCommunityDrawsNothing() {
        themed { CommunityHomeCentre(null, null, {}) }
        assertFalse(rule.onRoot().fetchSemanticsNode().children.any())
    }

    private val mention = MentionItem("m1", "Priya in #design", "Mentioned you", null, 0L, read = false, isMention = true)

    @Composable
    private fun InboxWithMention() = InboxScreen(
        communities = Load.Ready(communities),
        inbox = InboxModel(
            tab = InboxTab.All,
            counts = InboxCounts(directMessages = 5, mentions = 2),
            dms = Load.Ready(emptyList()),
            mentions = Load.Ready(listOf(mention)),
        ),
        format = ChatFormat.fixed(1_789_763_400_000L),
        actions = InboxActions(),
        allOpen = false,
        sheetQuery = "",
        onSheetQuery = {},
        onOpenCommunity = {},
        onOpenAll = {},
        onCloseAll = {},
        centre = { Text("A conversation") },
    )

    @Test
    fun theListColumnKeepsTheTabLabelsWholeAndTheMentionTitleByLeavingOutCountsAndDots() {
        themed { InboxWithMention() }
        rule.onNodeWithContentDescription("Messages").assertExists()
        rule.onNodeWithContentDescription("Messages, 5").assertDoesNotExist()
        rule.onNodeWithContentDescription(InboxText.OPTIONS).assertDoesNotExist()
        rule.onNodeWithText("Priya in #design").assertExists()
    }

    @Test
    @Config(sdk = [34], qualifiers = "w360dp-h800dp-xhdpi")
    fun aPhoneKeepsTheTabCountsAndTheMentionOptionsButton() {
        themed { InboxWithMention() }
        rule.onNodeWithContentDescription("Messages, 5").assertExists()
        rule.onNodeWithContentDescription(InboxText.OPTIONS).assertExists()
    }

    @Test
    fun theInboxSelectsItsOpenConversationAndFriends() {
        val dms = listOf(DmItem("d1", "Ava", false, emptyList(), "hi", 0L), DmItem("d2", "Sam", false, emptyList(), "yo", 0L))
        themed {
            InboxScreen(
                communities = Load.Ready(communities),
                inbox = InboxModel(tab = InboxTab.All, dms = Load.Ready(dms), mentions = Load.Ready(emptyList())),
                format = ChatFormat.fixed(1_789_763_400_000L),
                actions = InboxActions(),
                allOpen = false,
                sheetQuery = "",
                onSheetQuery = {},
                onOpenCommunity = {},
                onOpenAll = {},
                onCloseAll = {},
                friends = FriendsSummary(online = 1),
                selectedDmId = "d2",
                centre = { Text("A conversation") },
            )
        }
        pane(LoungePaneText.CONVERSATIONS).assertExists()
        rule.onNodeWithText("A conversation").assertExists()
        rule.onNodeWithText("Sam").assertExists()
    }
}
