// Semaphore Chat's Android Compose kit. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.kit.layout

import androidx.activity.ComponentActivity
import androidx.compose.foundation.focusable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusDirection
import androidx.compose.ui.focus.FocusManager
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assertIsFocused
import androidx.compose.ui.test.assertIsNotFocused
import androidx.compose.ui.test.getUnclippedBoundsInRoot
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollToIndex
import androidx.compose.ui.unit.dp
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.Button
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.stories.StoryPalettes
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class ThreeIslandsTest {
    @get:Rule
    val compose = createAndroidComposeRule<ComponentActivity>()

    private val palette = StoryPalettes.palette("#8E75FF", "dark", "minimal")

    private fun pane(label: String) =
        compose.onNode(SemanticsMatcher.expectValue(SemanticsProperties.PaneTitle, label))

    private fun show(
        phonePane: PhonePane = PhonePane.Centre,
        dock: (@Composable () -> Unit)? = { Text("Dock") },
        call: (@Composable () -> Unit)? = null,
        left: @Composable () -> Unit = { Text("Left pane") },
        centre: @Composable () -> Unit = { Text("Centre pane") },
        range: WidthRange? = null,
        right: (@Composable () -> Unit)? = null,
    ) {
        compose.setContent {
            SemaphoreTheme(palette) {
                KitRoot {
                    val content: @Composable () -> Unit = {
                        ThreeIslands(
                            left = left,
                            leftLabel = "Channels",
                            centre = centre,
                            centreLabel = "Conversation",
                            dock = dock,
                            callSlot = call,
                            phonePane = phonePane,
                            right = right,
                            rightLabel = "Members",
                        )
                    }
                    if (range == null) content() else ProvideWidthRange(range) { content() }
                }
            }
        }
    }

    @Test
    @Config(sdk = [34], qualifiers = "w360dp-h800dp-xhdpi")
    fun aPhoneShowsOnlyTheChosenPane() {
        show(phonePane = PhonePane.Left)
        compose.onNodeWithText("Left pane").assertExists()
        compose.onNodeWithText("Centre pane").assertDoesNotExist()
        pane("Channels").assertExists()
        pane("Conversation").assertDoesNotExist()
        compose.onNodeWithText("Dock").assertExists()
    }

    @Test
    @Config(sdk = [34], qualifiers = "w673dp-h841dp-xhdpi")
    fun compactShowsBothPanes() {
        show()
        compose.onNodeWithText("Left pane").assertExists()
        compose.onNodeWithText("Centre pane").assertExists()
        pane("Channels").assertExists()
        pane("Conversation").assertExists()
    }

    @Test
    @Config(sdk = [34], qualifiers = "w1280dp-h800dp-xhdpi")
    fun wideShowsBothPanes() {
        show()
        compose.onNodeWithText("Left pane").assertExists()
        compose.onNodeWithText("Centre pane").assertExists()
    }

    @Test
    @Config(sdk = [34], qualifiers = "w1280dp-h800dp-xhdpi")
    fun wideShowsTheRightIslandAfterTheCentre() {
        show(right = { Text("Right pane") })
        pane("Members").assertExists()
        val right = compose.onNodeWithText("Right pane").getUnclippedBoundsInRoot()
        val centre = pane("Conversation").getUnclippedBoundsInRoot()
        assertTrue("right of the centre", right.left >= centre.right)
        assertEquals(Tokens.Layout.RightColumn.value, pane("Members").getUnclippedBoundsInRoot().let { (it.right - it.left).value }, 1f)
    }

    @Test
    @Config(sdk = [34], qualifiers = "w1199dp-h800dp-xhdpi")
    fun belowWideTheRightContentIsNotComposed() {
        show(right = { Text("Right pane") })
        compose.onNodeWithText("Right pane").assertDoesNotExist()
        pane("Members").assertDoesNotExist()
        pane("Conversation").assertExists()
    }

    @Test
    @Config(sdk = [34], qualifiers = "w800dp-h360dp-xhdpi")
    fun aShortWindowUsesThePhoneLayoutWhateverItsWidth() {
        show(phonePane = PhonePane.Centre)
        compose.onNodeWithText("Centre pane").assertExists()
        compose.onNodeWithText("Left pane").assertDoesNotExist()
        pane("Channels").assertDoesNotExist()
    }

    @Test
    @Config(sdk = [34], qualifiers = "w360dp-h800dp-xhdpi")
    fun theHiddenPaneLeavesSemanticsAndFocusMovesToTheShownPane() {
        var phonePane by mutableStateOf(PhonePane.Centre)
        lateinit var centreFocus: FocusRequester
        compose.setContent {
            SemaphoreTheme(palette) {
                KitRoot {
                    ThreeIslands(
                        left = { Box(Modifier.fillMaxSize().testTag("left-content")) },
                        leftLabel = "Channels",
                        centre = {
                            val requester = remember { FocusRequester() }
                            centreFocus = requester
                            Box(Modifier.fillMaxSize().testTag("centre-content").focusRequester(requester).focusable())
                        },
                        centreLabel = "Conversation",
                        phonePane = phonePane,
                    )
                }
            }
        }
        compose.waitForIdle()
        compose.runOnIdle { centreFocus.requestFocus() }
        compose.waitForIdle()
        compose.onNodeWithTag("centre-content").assertIsFocused()

        compose.runOnIdle { phonePane = PhonePane.Left }
        compose.waitForIdle()

        compose.onNodeWithTag("centre-content").assertDoesNotExist()
        compose.onNodeWithTag("left-content").assertExists()
        pane("Channels").assertIsFocused()
    }

    @Test
    @Config(sdk = [34], qualifiers = "w1280dp-h800dp-xhdpi")
    fun focusFollowsTheShownPaneWhenTheRangeChanges() {
        var range by mutableStateOf(WidthRange.Compact)
        var phonePane by mutableStateOf(PhonePane.Centre)
        lateinit var leftFocus: FocusRequester
        compose.setContent {
            SemaphoreTheme(palette) {
                KitRoot {
                    ProvideWidthRange(range) {
                        ThreeIslands(
                            left = {
                                val requester = remember { FocusRequester() }
                                leftFocus = requester
                                Box(Modifier.fillMaxSize().testTag("left-content").focusRequester(requester).focusable())
                            },
                            leftLabel = "Channels",
                            centre = { Box(Modifier.fillMaxSize().testTag("centre-content")) },
                            centreLabel = "Conversation",
                            phonePane = phonePane,
                        )
                    }
                }
            }
        }
        compose.waitForIdle()
        compose.runOnIdle { leftFocus.requestFocus() }
        compose.waitForIdle()
        compose.onNodeWithTag("left-content").assertIsFocused()

        compose.runOnIdle { range = WidthRange.Phone }
        compose.waitForIdle()
        compose.onNodeWithTag("left-content").assertDoesNotExist()
        compose.onNodeWithTag("centre-content").assertExists()
        pane("Conversation").assertIsFocused()
    }

    @Composable
    private fun CounterPane(name: String, onList: (LazyListState) -> Unit) {
        var count by remember { mutableIntStateOf(0) }
        val list = rememberLazyListState()
        onList(list)
        Column(Modifier.fillMaxSize()) {
            Button("$name $count", onClick = { count++ }, modifier = Modifier.testTag("$name-plus"))
            LazyColumn(
                modifier = Modifier.weight(1f).fillMaxWidth().testTag("$name-list"),
                state = list,
            ) {
                items(60) { Text("$name item $it") }
            }
        }
    }

    @Test
    @Config(sdk = [34], qualifiers = "w1280dp-h800dp-xhdpi")
    fun stateInBothPanesSurvivesPhoneCompactPhone() {
        var range by mutableStateOf(WidthRange.Phone)
        var phonePane by mutableStateOf(PhonePane.Centre)
        var leftList: LazyListState? = null
        var centreList: LazyListState? = null
        compose.setContent {
            SemaphoreTheme(palette) {
                KitRoot {
                    ProvideWidthRange(range) {
                        ThreeIslands(
                            left = { CounterPane("left") { leftList = it } },
                            leftLabel = "Channels",
                            centre = { CounterPane("centre") { centreList = it } },
                            centreLabel = "Conversation",
                            phonePane = phonePane,
                        )
                    }
                }
            }
        }
        compose.waitForIdle()
        compose.onNodeWithTag("centre-plus").performClick()
        compose.onNodeWithText("centre 1").assertExists()
        compose.onNodeWithTag("centre-list").performScrollToIndex(30)
        compose.onNodeWithText("centre item 30").assertExists()
        val centreIndex = centreList!!.firstVisibleItemIndex
        assertTrue("the centre scrolled", centreIndex > 0)

        compose.runOnIdle { range = WidthRange.Compact }
        compose.waitForIdle()
        compose.onNodeWithText("centre 1").assertExists()
        compose.onNodeWithTag("left-plus").performClick()
        compose.onNodeWithText("left 1").assertExists()
        compose.onNodeWithTag("left-list").performScrollToIndex(30)
        compose.onNodeWithText("left item 30").assertExists()
        val leftIndex = leftList!!.firstVisibleItemIndex
        assertTrue("the left pane scrolled", leftIndex > 0)

        compose.runOnIdle { range = WidthRange.Phone }
        compose.waitForIdle()
        compose.onNodeWithText("centre 1").assertExists()
        compose.onNodeWithTag("left-list").assertDoesNotExist()
        assertEquals(centreIndex, centreList!!.firstVisibleItemIndex)

        compose.runOnIdle { phonePane = PhonePane.Left }
        compose.waitForIdle()
        compose.onNodeWithText("left 1").assertExists()
        compose.onNodeWithTag("centre-list").assertDoesNotExist()
        assertEquals(leftIndex, leftList!!.firstVisibleItemIndex)

        compose.runOnIdle { range = WidthRange.Compact }
        compose.waitForIdle()
        compose.onNodeWithText("left 1").assertExists()
        compose.onNodeWithText("centre 1").assertExists()
        assertEquals(leftIndex, leftList!!.firstVisibleItemIndex)
        assertEquals(centreIndex, centreList!!.firstVisibleItemIndex)
    }

    @Test
    @Config(sdk = [34], qualifiers = "w1280dp-h800dp-xhdpi")
    fun detailBesideIsTrueInTheCentreAtCompactAndWideOnly() {
        var range by mutableStateOf(WidthRange.Phone)
        compose.setContent {
            SemaphoreTheme(palette) {
                KitRoot {
                    ProvideWidthRange(range) {
                        ThreeIslands(
                            left = {},
                            leftLabel = "Channels",
                            centre = { Text(if (LocalDetailBeside.current) "beside" else "alone") },
                            centreLabel = "Conversation",
                        )
                    }
                }
            }
        }
        compose.onNodeWithText("alone").assertExists()
        compose.runOnIdle { range = WidthRange.Compact }
        compose.waitForIdle()
        compose.onNodeWithText("beside").assertExists()
        compose.runOnIdle { range = WidthRange.Wide }
        compose.waitForIdle()
        compose.onNodeWithText("beside").assertExists()
    }

    private val dockBox: @Composable () -> Unit = {
        Box(Modifier.fillMaxWidth().height(Tokens.Layout.Dock).testTag("dock"))
    }
    private val callBox: @Composable () -> Unit = {
        Box(Modifier.fillMaxWidth().height(Tokens.Layout.Dock).testTag("call"))
    }

    private fun bounds(tag: String) =
        compose.onNodeWithTag(tag, useUnmergedTree = true).getUnclippedBoundsInRoot()

    @Test
    @Config(sdk = [34], qualifiers = "w360dp-h800dp-xhdpi")
    fun phonePutsTheCallSlotThenTheDockUnderThePane() {
        show(phonePane = PhonePane.Centre, dock = dockBox, call = callBox)
        val shown = pane("Conversation").getUnclippedBoundsInRoot()
        val call = bounds("call")
        val dock = bounds("dock")
        assertTrue("call slot is below the pane", call.top.value >= shown.bottom.value - 1f)
        assertTrue("dock is below the call slot", dock.top.value >= call.bottom.value - 1f)
        assertEquals(shown.left.value, call.left.value, 1f)
        assertEquals(shown.left.value, dock.left.value, 1f)
    }

    @Test
    @Config(sdk = [34], qualifiers = "w673dp-h841dp-xhdpi")
    fun compactPutsTheDockAboveTheLeftIslandAndTheCallSlotUnderIt() {
        show(phonePane = PhonePane.Centre, dock = dockBox, call = callBox)
        val left = pane("Channels").getUnclippedBoundsInRoot()
        val centre = pane("Conversation").getUnclippedBoundsInRoot()
        val dock = bounds("dock")
        val call = bounds("call")
        assertEquals(288f, (left.right - left.left).value, 1f)
        assertTrue("centre is beside the left island", centre.left.value >= left.right.value - 1f)
        assertTrue("dock is above the left island", dock.bottom.value <= left.top.value + 1f)
        assertTrue("call slot is under the left island", call.top.value >= left.bottom.value - 1f)
        assertEquals(left.left.value, dock.left.value, 1f)
        assertEquals(left.right.value, dock.right.value, 1f)
        assertEquals(left.left.value, call.left.value, 1f)
        assertEquals(left.right.value, call.right.value, 1f)
    }

    @Test
    @Config(sdk = [34], qualifiers = "w1280dp-h800dp-xhdpi")
    fun widePutsTheDockAboveTheLeftIslandAndTheCallSlotUnderIt() {
        show(phonePane = PhonePane.Centre, dock = dockBox, call = callBox)
        val left = pane("Channels").getUnclippedBoundsInRoot()
        val centre = pane("Conversation").getUnclippedBoundsInRoot()
        val dock = bounds("dock")
        val call = bounds("call")
        assertEquals(288f, (left.right - left.left).value, 1f)
        assertTrue("centre is beside the left island", centre.left.value >= left.right.value - 1f)
        assertTrue("dock is above the left island", dock.bottom.value <= left.top.value + 1f)
        assertTrue("call slot is under the left island", call.top.value >= left.bottom.value - 1f)
    }

    @Test
    @Config(sdk = [34], qualifiers = "w360dp-h800dp-xhdpi")
    fun contentThatFocusesItselfWhenShownKeepsFocusAfterThePaneSwitch() {
        var phonePane by mutableStateOf(PhonePane.Left)
        lateinit var leftFocus: FocusRequester
        compose.setContent {
            SemaphoreTheme(palette) {
                KitRoot {
                    ThreeIslands(
                        left = {
                            val requester = remember { FocusRequester() }
                            leftFocus = requester
                            Box(Modifier.fillMaxSize().testTag("left-content").focusRequester(requester).focusable())
                        },
                        leftLabel = "Channels",
                        centre = {
                            if (phonePane == PhonePane.Centre) {
                                val requester = remember { FocusRequester() }
                                Box(Modifier.fillMaxSize().testTag("centre-content").focusRequester(requester).focusable())
                                LaunchedEffect(Unit) { requester.requestFocus() }
                            }
                        },
                        centreLabel = "Conversation",
                        phonePane = phonePane,
                    )
                }
            }
        }
        compose.waitForIdle()
        compose.runOnIdle { leftFocus.requestFocus() }
        compose.waitForIdle()
        compose.onNodeWithTag("left-content").assertIsFocused()

        compose.runOnIdle { phonePane = PhonePane.Centre }
        compose.waitForIdle()

        compose.onNodeWithTag("centre-content").assertIsFocused()
    }

    @Test
    @Config(sdk = [34], qualifiers = "w360dp-h800dp-xhdpi")
    fun returningToAPaneDoesNotFocusTheFieldLastUsedThere() {
        // A focused field opens the keyboard: opening a channel must not, though the composer had
        // focus before the user went back to the list.
        var phonePane by mutableStateOf(PhonePane.Centre)
        lateinit var composer: FocusRequester
        compose.setContent {
            SemaphoreTheme(palette) {
                KitRoot {
                    ThreeIslands(
                        left = { Box(Modifier.fillMaxSize()) },
                        leftLabel = "Channels",
                        centre = {
                            val requester = remember { FocusRequester() }
                            composer = requester
                            BasicTextField("", {}, Modifier.testTag("composer").focusRequester(requester))
                        },
                        centreLabel = "Conversation",
                        phonePane = phonePane,
                    )
                }
            }
        }
        compose.waitForIdle()
        compose.runOnIdle { composer.requestFocus() }
        compose.waitForIdle()
        compose.onNodeWithTag("composer").assertIsFocused()

        compose.runOnIdle { phonePane = PhonePane.Left }
        compose.waitForIdle()
        pane("Channels").assertIsFocused()

        compose.runOnIdle { phonePane = PhonePane.Centre }
        compose.waitForIdle()
        pane("Conversation").assertIsFocused()
        compose.onNodeWithTag("composer").assertIsNotFocused()
    }

    @Test
    @Config(sdk = [34], qualifiers = "w673dp-h841dp-xhdpi")
    fun aShownPaneIsNotATabStop() {
        lateinit var focusManager: FocusManager
        lateinit var beforeFocus: FocusRequester
        compose.setContent {
            SemaphoreTheme(palette) {
                KitRoot {
                    focusManager = LocalFocusManager.current
                    Column(Modifier.fillMaxSize()) {
                        val before = remember { FocusRequester() }
                        beforeFocus = before
                        Box(Modifier.fillMaxWidth().height(40.dp).testTag("before").focusRequester(before).focusable())
                        Box(Modifier.weight(1f)) {
                            ThreeIslands(
                                left = { Box(Modifier.fillMaxSize().testTag("left-content").focusable()) },
                                leftLabel = "Channels",
                                centre = { Box(Modifier.fillMaxSize().testTag("centre-content").focusable()) },
                                centreLabel = "Conversation",
                            )
                        }
                    }
                }
            }
        }
        compose.waitForIdle()
        compose.runOnIdle { beforeFocus.requestFocus() }
        compose.waitForIdle()
        compose.onNodeWithTag("before").assertIsFocused()

        compose.runOnIdle { focusManager.moveFocus(FocusDirection.Next) }
        compose.waitForIdle()
        compose.onNodeWithTag("left-content").assertIsFocused()

        compose.runOnIdle { focusManager.moveFocus(FocusDirection.Next) }
        compose.waitForIdle()
        compose.onNodeWithTag("centre-content").assertIsFocused()
    }

    @Test
    @Config(sdk = [34], qualifiers = "w360dp-h800dp-xhdpi")
    fun focusInAHiddenPanesLazyFieldGoesToTheShownPane() {
        var range by mutableStateOf(WidthRange.Compact)
        var phonePane by mutableStateOf(PhonePane.Centre)
        lateinit var hiddenField: FocusRequester
        lateinit var shownField: FocusRequester
        compose.setContent {
            SemaphoreTheme(palette) {
                KitRoot {
                    ProvideWidthRange(range) {
                        ThreeIslands(
                            left = {
                                LazyColumn(Modifier.fillMaxSize()) {
                                    item {
                                        val requester = remember { FocusRequester() }
                                        hiddenField = requester
                                        BasicTextField(
                                            value = "",
                                            onValueChange = {},
                                            modifier = Modifier.testTag("left-field").focusRequester(requester),
                                        )
                                    }
                                }
                            },
                            leftLabel = "Channels",
                            centre = {
                                val requester = remember { FocusRequester() }
                                shownField = requester
                                BasicTextField(
                                    value = "",
                                    onValueChange = {},
                                    modifier = Modifier.testTag("centre-field").focusRequester(requester),
                                )
                            },
                            centreLabel = "Conversation",
                            phonePane = phonePane,
                        )
                    }
                }
            }
        }
        compose.waitForIdle()
        compose.runOnIdle { shownField.requestFocus() }
        compose.waitForIdle()
        compose.onNodeWithTag("centre-field").assertIsFocused()

        compose.runOnIdle { range = WidthRange.Phone }
        compose.waitForIdle()
        compose.onNodeWithTag("centre-field").assertIsFocused()

        compose.runOnIdle { hiddenField.requestFocus() }
        compose.waitForIdle()

        pane("Conversation").assertIsFocused()
    }

    @Test
    @Config(sdk = [34], qualifiers = "w360dp-h800dp-xhdpi")
    fun aHiddenPanesFieldLeavesFocusOnTheShownPaneWhenNobodyHadIt() {
        var range by mutableStateOf(WidthRange.Compact)
        lateinit var hiddenField: FocusRequester
        compose.setContent {
            SemaphoreTheme(palette) {
                KitRoot {
                    ProvideWidthRange(range) {
                        ThreeIslands(
                            left = {
                                LazyColumn(Modifier.fillMaxSize()) {
                                    item {
                                        val requester = remember { FocusRequester() }
                                        hiddenField = requester
                                        BasicTextField(
                                            value = "",
                                            onValueChange = {},
                                            modifier = Modifier.testTag("left-field").focusRequester(requester),
                                        )
                                    }
                                }
                            },
                            leftLabel = "Channels",
                            centre = { Box(Modifier.fillMaxSize().testTag("centre-content")) },
                            centreLabel = "Conversation",
                            phonePane = PhonePane.Centre,
                        )
                    }
                }
            }
        }
        compose.waitForIdle()
        compose.runOnIdle { range = WidthRange.Phone }
        compose.waitForIdle()

        compose.runOnIdle { hiddenField.requestFocus() }
        compose.waitForIdle()

        pane("Conversation").assertIsFocused()
    }

    @Test
    @Config(sdk = [34], qualifiers = "w1280dp-h130dp-xhdpi")
    fun aShortWindowKeepsEveryShownSlotInsideEveryRange() {
        var range by mutableStateOf(WidthRange.Phone)
        val oversized: @Composable () -> Unit = {
            Box(Modifier.fillMaxWidth().height(400.dp).testTag("call"))
        }
        compose.setContent {
            SemaphoreTheme(palette) {
                KitRoot {
                    ProvideWidthRange(range) {
                        ThreeIslands(
                            left = { Text("Left pane") },
                            leftLabel = "Channels",
                            centre = { Text("Centre pane") },
                            centreLabel = "Conversation",
                            dock = dockBox,
                            callSlot = oversized,
                            phonePane = PhonePane.Centre,
                        )
                    }
                }
            }
        }
        compose.waitForIdle()
        assertShortWindowSlotsFit("Phone")

        compose.runOnIdle { range = WidthRange.Compact }
        compose.waitForIdle()
        assertShortWindowSlotsFit("Compact")

        compose.runOnIdle { range = WidthRange.Wide }
        compose.waitForIdle()
        assertShortWindowSlotsFit("Wide")
    }

    private fun assertShortWindowSlotsFit(range: String) {
        val rootBottom = compose.onRoot().getUnclippedBoundsInRoot().bottom.value
        val slots = mutableListOf("call" to bounds("call").bottom.value, "dock" to bounds("dock").bottom.value)
        slots += "centre" to pane("Conversation").getUnclippedBoundsInRoot().bottom.value
        if (range != "Phone") slots += "left" to pane("Channels").getUnclippedBoundsInRoot().bottom.value
        for ((name, bottom) in slots) {
            assertTrue("$range: $name bottom $bottom is past the window ($rootBottom)", bottom <= rootBottom + 1f)
        }
    }
}
