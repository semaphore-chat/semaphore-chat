// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import android.app.Application
import androidx.activity.ComponentActivity
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assertIsNotFocused
import androidx.compose.ui.test.getUnclippedBoundsInRoot
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollToIndex
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import app.semaphorechat.android.kit.KitPalette
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.LocalSheetWatch
import app.semaphorechat.android.kit.SheetWatch
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.layout.LocalDetailBeside
import app.semaphorechat.android.kit.layout.LocalInPane
import app.semaphorechat.android.kit.layout.LocalWidthRange
import app.semaphorechat.android.kit.layout.WidthRange
import app.semaphorechat.android.screens.CommunityChannels
import app.semaphorechat.android.screens.CommunitySummary
import app.semaphorechat.android.screens.Frame
import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.LoungeLayout
import app.semaphorechat.android.screens.LoungePaneText
import app.semaphorechat.android.screens.Navigator
import app.semaphorechat.android.screens.LoungeSettler
import app.semaphorechat.android.screens.Route
import app.semaphorechat.android.screens.TextChannelItem
import app.semaphorechat.android.screens.frameOf
import app.semaphorechat.android.screens.phonePaneOf
import kotlinx.coroutines.flow.MutableStateFlow
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.annotation.Config

/**
 * The Lounge on a tablet or an unfolded phone, with the app's own navigator, frame and settle
 * rules and [LoungeLayout], over stand-in panes (a list; a chat with a draft field and a message
 * list, which keep their state in the composition like the real ones): the list and the chat side
 * by side, the default channel opened for a bare list, a width change that keeps the draft and the
 * scroll position, and Back at each width. The real panes need a signed-in core, which the device
 * tests drive (DeviceChatTest).
 */
@RunWith(NativeSharingTestRunner::class)
@Config(sdk = [34], application = Application::class, qualifiers = "w1280dp-h800dp-xhdpi")
class TabletLayoutRobolectricTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private val communities = listOf(CommunitySummary("c1", "Lumen Studio"))
    private val channels = CommunityChannels(
        listOf(TextChannelItem("general", "general"), TextChannelItem("design", "design")),
        emptyList(),
    )
    private val palette = KitPalette.fromPacked(List(16) { 0x808080FFL }, dark = true)
    private val navigator = Navigator(Route.Community("c1"))
    private val width = MutableStateFlow(WidthRange.Wide)
    private val channelLoads = MutableStateFlow<Load<CommunityChannels>>(Load.Ready(channels))
    private val settler = LoungeSettler(navigator, width) { channelLoads }
    private lateinit var scroll: LazyListState
    private var chatInPane: Boolean? = null
    private var chatBeside: Boolean? = null

    private fun pane(label: String) = rule.onNode(SemanticsMatcher.expectValue(SemanticsProperties.PaneTitle, label))

    /** The production settler and Screens' Lounge branch, over stand-in panes. */
    @Composable
    private fun Lounge() {
        val stack by navigator.stack.collectAsState()
        val current by width.collectAsState()
        LaunchedEffect(settler) { settler.run() }
        val frame = frameOf(stack) as Frame.Lounge
        CompositionLocalProvider(LocalWidthRange provides current) {
            LoungeLayout(
                communities = Load.Ready(communities),
                current = "c1",
                inboxCurrent = false,
                inboxCount = 0,
                allOpen = false,
                sheetQuery = "",
                onSheetQuery = {},
                onOpenCommunity = {},
                onOpenInbox = {},
                onOpenAll = {},
                onCloseAll = {},
                leftLabel = LoungePaneText.CHANNELS,
                left = { Text("the channel list") },
                centre = { (frame.detail as? Route.Channel)?.let { Chat(it) } },
                onRetry = {},
                phonePane = phonePaneOf(frame),
                right = if (panelOpen) ({ Panel() }) else null,
                rightLabel = "Members",
            )
        }
    }

    @Composable
    private fun Chat(route: Route.Channel) {
        // As ConversationChat: keyed by the channel, so another channel is a new chat.
        key(route.channelId) {
            chatInPane = LocalInPane.current
            chatBeside = LocalDetailBeside.current
            // Plain remember: only staying composed across the width change keeps these.
            var draft by remember { mutableStateOf(TextFieldValue()) }
            var menuOpen by remember { mutableStateOf(false) }
            observedDraft = draft
            scroll = rememberLazyListState()
            Column {
                Text("chat in ${route.channelId}")
                Text(
                    if (menuOpen) "message menu open" else "open message menu",
                    Modifier.testTag("message-menu").clickable { menuOpen = true },
                )
                // Reversed like the real chat: item 0 is the newest message, at the bottom, and the list anchors there.
                LazyColumn(Modifier.testTag("messages"), state = scroll, reverseLayout = true) { items((0 until MESSAGES).toList()) { Text("message $it") } }
                BasicTextField(draft, { draft = it }, Modifier.testTag("draft"))
            }
        }
    }

    /** Enough rows that the list is not clamped at its oldest end in a tall window (then the newest in view moves). */
    private val MESSAGES = 600

    private var panelOpen by mutableStateOf(false)
    private val sheets = SheetWatch()

    @Composable
    private fun Panel() {
        Text("Members", Modifier.semantics { heading() })
        Text("a member")
    }

    private fun show() {
        rule.setContent {
            SemaphoreTheme(palette) {
                KitRoot { CompositionLocalProvider(LocalSheetWatch provides sheets) { Lounge() } }
            }
        }
        rule.waitForIdle()
    }

    private var observedDraft: TextFieldValue? = null

    @Test
    fun aTabletOpensTheDefaultChannelBesideTheList() {
        show()
        assertEquals(listOf(Route.Community("c1"), Route.Channel("c1", "general")), navigator.stack.value)
        pane(LoungePaneText.CHANNELS).assertExists()
        pane(LoungePaneText.CENTRE).assertExists()
        rule.onNodeWithText("the channel list").assertExists()
        rule.onNodeWithText("chat in general").assertExists()
        assertEquals("in the centre island", true, chatInPane)
        assertEquals("with the list beside it", true, chatBeside)
        // Opening a channel puts focus on a pane, never in the field: no keyboard by itself.
        rule.onNodeWithTag("draft").assertIsNotFocused()
    }

    @Test
    fun theDraftAndTheScrollPositionSurviveAWidthChangeInOneComposition() {
        show()
        rule.onNodeWithTag("draft").performTextInput("half a thought")
        rule.onNodeWithTag("messages").performScrollToIndex(MESSAGES / 2)
        rule.waitForIdle()
        // The newest message in view: the list's anchor, at the bottom of a reversed list.
        val newest = scroll.firstVisibleItemIndex
        assertTrue("scrolled", newest > 0)
        val chat = scroll

        rule.runOnIdle { width.value = WidthRange.Phone }
        rule.waitForIdle()
        // A phone: the chat alone, as the screen draws itself; the list is kept but not shown.
        rule.onNodeWithText("chat in general").assertExists()
        rule.onNodeWithText("the channel list").assertDoesNotExist()
        pane(LoungePaneText.CHANNELS).assertDoesNotExist()
        assertEquals("a bare detail on a phone", false, chatInPane)
        assertEquals(false, chatBeside)
        rule.onNodeWithTag("draft").assertExists()
        assertTrue("the same list state", chat === scroll)
        assertEquals("the same newest message in view on a phone", newest, scroll.firstVisibleItemIndex)

        rule.runOnIdle { width.value = WidthRange.Compact }
        rule.waitForIdle()
        rule.onNodeWithText("the channel list").assertExists()
        assertEquals(true, chatInPane)
        assertTrue("the same list state after unfolding", chat === scroll)
        assertEquals("the same newest message in view after unfolding", newest, scroll.firstVisibleItemIndex)
        rule.onNodeWithText("half a thought", useUnmergedTree = true).assertExists()
    }

    @Test
    fun theSidePanelSitsBesideTheChatWithoutResettingItAndCoversNothing() {
        show()
        rule.onNodeWithTag("draft").performTextInput("half a thought")
        rule.onNodeWithTag("messages").performScrollToIndex(MESSAGES / 2)
        rule.onNodeWithTag("message-menu").performClick()
        rule.waitForIdle()
        val chat = scroll
        val newest = scroll.firstVisibleItemIndex

        rule.runOnIdle { panelOpen = true }
        rule.waitForIdle()
        pane("Members").assertExists()
        rule.onNode(SemanticsMatcher.keyIsDefined(SemanticsProperties.Heading) and hasText("Members")).assertExists()
        assertTrue(
            "right of the conversation",
            rule.onNodeWithText("a member").getUnclippedBoundsInRoot().left >= pane(LoungePaneText.CENTRE).getUnclippedBoundsInRoot().right,
        )
        assertFalse("a pane is not a sheet: the chat is read", sheets.covering)
        rule.onNodeWithTag("draft").assertExists()
        assertTrue(chat === scroll)
        assertEquals(newest, scroll.firstVisibleItemIndex)
        rule.onNodeWithText("message menu open").assertExists()

        // Folding to two panes takes the island away and leaves the chat as it was.
        rule.runOnIdle { width.value = WidthRange.Compact }
        rule.waitForIdle()
        pane("Members").assertDoesNotExist()
        rule.onNodeWithText("a member").assertDoesNotExist()
        assertEquals("half a thought", observedDraft?.text)
        rule.onNodeWithText("message menu open").assertExists()

        rule.runOnIdle { panelOpen = false; width.value = WidthRange.Wide }
        rule.waitForIdle()
        pane("Members").assertDoesNotExist()
    }

    @Test
    fun aListAtTheNewestMessageStaysThereAcrossAWidthChange() {
        show()
        rule.onNodeWithTag("messages").performScrollToIndex(MESSAGES / 2)
        rule.waitForIdle()
        rule.onNodeWithTag("messages").performScrollToIndex(0)
        rule.waitForIdle()
        assertEquals(0, scroll.firstVisibleItemIndex)
        assertEquals(0, scroll.firstVisibleItemScrollOffset)

        for (to in listOf(WidthRange.Phone, WidthRange.Compact, WidthRange.Wide)) {
            rule.runOnIdle { width.value = to }
            rule.waitForIdle()
            assertEquals("still at the newest message at $to", 0, scroll.firstVisibleItemIndex)
            assertEquals("still at the end at $to", 0, scroll.firstVisibleItemScrollOffset)
        }
    }

    @Test
    fun aPhoneShowsTheListAndBackFromAChatReturnsToIt() {
        width.value = WidthRange.Phone
        show()
        // A phone never settles: the list is what it shows.
        assertEquals(listOf<Route>(Route.Community("c1")), navigator.stack.value)
        rule.onNodeWithText("the channel list").assertExists()
        navigator.openChannelFromList("c1", "design")
        rule.waitForIdle()
        rule.onNodeWithText("chat in design").assertExists()
        rule.onNodeWithText("the channel list").assertDoesNotExist()
        assertTrue(navigator.canBack(WidthRange.Phone))
        assertTrue(navigator.back(WidthRange.Phone))
        rule.waitForIdle()
        rule.onNodeWithText("the channel list").assertExists()
        rule.onNodeWithText("chat in design").assertDoesNotExist()
    }

    @Test
    fun backAtTheRootOfATabletLeavesTheAppAndAChannelTapReplacesTheChannel() {
        show()
        assertFalse("[community, channel] has no Back inside the app", navigator.canBack(WidthRange.Wide))
        assertFalse(navigator.back(WidthRange.Wide))
        navigator.openChannelFromList("c1", "design")
        rule.waitForIdle()
        rule.onNodeWithText("chat in design").assertExists()
        assertEquals(
            "the stack does not grow channel after channel",
            listOf(Route.Community("c1"), Route.Channel("c1", "design")),
            navigator.stack.value,
        )
    }

    // Guards the layout and the navigator: one composition crosses the width ranges without
    // resetting the stack, the draft and its selection, or the open menu. It cannot tell whether the
    // activity restarts (DeviceUnfoldTest does), and the real panes' focus is LoungeUnfoldTest's.
    @Test
    fun phoneToTabletAndBackKeepsTheOpenChannelTheDraftSelectionAndTheOpenMessageMenu() {
        width.value = WidthRange.Phone
        show()
        navigator.openChannelFromList("c1", "design")
        rule.waitForIdle()
        rule.onNodeWithText("chat in design").assertExists()

        rule.onNodeWithTag("draft").performTextInput("half a thought")
        rule.waitForIdle()
        assertEquals("half a thought", observedDraft?.text)
        assertEquals(TextRange("half a thought".length), observedDraft?.selection)
        rule.onNodeWithTag("message-menu").performClick()
        rule.waitForIdle()
        rule.onNodeWithText("message menu open").assertExists()

        rule.runOnIdle { width.value = WidthRange.Wide }
        rule.waitForIdle()
        assertEquals(
            "the open channel stays open",
            listOf<Route>(Route.Community("c1"), Route.Channel("c1", "design")),
            navigator.stack.value,
        )
        rule.onNodeWithText("the channel list").assertExists()
        rule.onNodeWithText("chat in design").assertExists()
        rule.onNodeWithText("message menu open").assertExists()
        assertEquals("the draft text", "half a thought", observedDraft?.text)
        assertEquals("the draft selection", TextRange("half a thought".length), observedDraft?.selection)

        rule.runOnIdle { width.value = WidthRange.Phone }
        rule.waitForIdle()
        assertEquals(
            "still on the same channel",
            listOf<Route>(Route.Community("c1"), Route.Channel("c1", "design")),
            navigator.stack.value,
        )
        rule.onNodeWithText("the channel list").assertDoesNotExist()
        rule.onNodeWithText("chat in design").assertExists()
        rule.onNodeWithText("message menu open").assertExists()
        assertEquals("the draft text after folding", "half a thought", observedDraft?.text)
        assertEquals("the draft selection after folding", TextRange("half a thought".length), observedDraft?.selection)
    }

    @Test
    fun foldingAfterTheDefaultChannelOpenedKeepsTheLastViewedOneOnTheNextUnfold() {
        show()
        navigator.openChannelFromList("c1", "design")
        rule.waitForIdle()
        rule.runOnIdle { width.value = WidthRange.Phone }
        rule.waitForIdle()
        assertTrue(navigator.back(WidthRange.Phone))
        rule.waitForIdle()
        rule.onNodeWithText("the channel list").assertExists()
        rule.onNodeWithText("chat in design").assertDoesNotExist()
        rule.runOnIdle { width.value = WidthRange.Compact }
        rule.waitForIdle()
        rule.onNodeWithText("chat in design").assertExists()
        rule.onNodeWithText("the channel list").assertExists()
    }
}
