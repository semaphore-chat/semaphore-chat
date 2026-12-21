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
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assertIsFocused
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
class SettingsLayoutTest {
    @get:Rule
    val compose = createAndroidComposeRule<ComponentActivity>()

    private val palette = StoryPalettes.palette("#8E75FF", "dark", "minimal")

    private fun pane(label: String) =
        compose.onNode(SemanticsMatcher.expectValue(SemanticsProperties.PaneTitle, label))

    private fun show(
        phonePane: PhonePane = PhonePane.Left,
        call: (@Composable () -> Unit)? = null,
        nav: @Composable () -> Unit = { Text("Nav pane") },
        content: @Composable () -> Unit = { Text("Content pane") },
    ) {
        compose.setContent {
            SemaphoreTheme(palette) {
                KitRoot {
                    SettingsLayout(
                        nav = nav,
                        navLabel = "Settings sections",
                        content = content,
                        contentLabel = "Roles",
                        callSlot = call,
                        phonePane = phonePane,
                    )
                }
            }
        }
    }

    @Test
    @Config(sdk = [34], qualifiers = "w360dp-h800dp-xhdpi")
    fun aPhoneShowsTheChosenPane() {
        show(phonePane = PhonePane.Left)
        compose.onNodeWithText("Nav pane").assertExists()
        compose.onNodeWithText("Content pane").assertDoesNotExist()
        pane("Settings sections").assertExists()
        pane("Roles").assertDoesNotExist()
    }

    @Test
    @Config(sdk = [34], qualifiers = "w673dp-h841dp-xhdpi")
    fun compactShowsNavBesideContent() {
        show()
        compose.onNodeWithText("Nav pane").assertExists()
        compose.onNodeWithText("Content pane").assertExists()
        pane("Settings sections").assertExists()
        pane("Roles").assertExists()
    }

    @Test
    @Config(sdk = [34], qualifiers = "w1280dp-h800dp-xhdpi")
    fun wideShowsNavBesideContent() {
        show()
        compose.onNodeWithText("Nav pane").assertExists()
        compose.onNodeWithText("Content pane").assertExists()
    }

    @Test
    @Config(sdk = [34], qualifiers = "w800dp-h360dp-xhdpi")
    fun aShortWindowUsesThePhoneLayoutWhateverItsWidth() {
        show(phonePane = PhonePane.Centre)
        compose.onNodeWithText("Content pane").assertExists()
        compose.onNodeWithText("Nav pane").assertDoesNotExist()
        pane("Settings sections").assertDoesNotExist()
    }

    @Test
    @Config(sdk = [34], qualifiers = "w360dp-h800dp-xhdpi")
    fun theHiddenPaneLeavesSemanticsAndFocusMovesToTheShownPane() {
        var phonePane by mutableStateOf(PhonePane.Centre)
        lateinit var contentFocus: FocusRequester
        compose.setContent {
            SemaphoreTheme(palette) {
                KitRoot {
                    SettingsLayout(
                        nav = { Box(Modifier.fillMaxSize().testTag("nav-content")) },
                        navLabel = "Settings sections",
                        content = {
                            val requester = remember { FocusRequester() }
                            contentFocus = requester
                            Box(Modifier.fillMaxSize().testTag("content-content").focusRequester(requester).focusable())
                        },
                        contentLabel = "Roles",
                        phonePane = phonePane,
                    )
                }
            }
        }
        compose.waitForIdle()
        compose.runOnIdle { contentFocus.requestFocus() }
        compose.waitForIdle()
        compose.onNodeWithTag("content-content").assertIsFocused()

        compose.runOnIdle { phonePane = PhonePane.Left }
        compose.waitForIdle()

        compose.onNodeWithTag("content-content").assertDoesNotExist()
        compose.onNodeWithTag("nav-content").assertExists()
        pane("Settings sections").assertIsFocused()
    }

    @Test
    @Config(sdk = [34], qualifiers = "w1280dp-h800dp-xhdpi")
    fun focusFollowsTheShownPaneWhenTheRangeChanges() {
        var range by mutableStateOf(WidthRange.Compact)
        var phonePane by mutableStateOf(PhonePane.Centre)
        lateinit var navFocus: FocusRequester
        compose.setContent {
            SemaphoreTheme(palette) {
                KitRoot {
                    ProvideWidthRange(range) {
                        SettingsLayout(
                            nav = {
                                val requester = remember { FocusRequester() }
                                navFocus = requester
                                Box(Modifier.fillMaxSize().testTag("nav-content").focusRequester(requester).focusable())
                            },
                            navLabel = "Settings sections",
                            content = { Box(Modifier.fillMaxSize().testTag("content-content")) },
                            contentLabel = "Roles",
                            phonePane = phonePane,
                        )
                    }
                }
            }
        }
        compose.waitForIdle()
        compose.runOnIdle { navFocus.requestFocus() }
        compose.waitForIdle()
        compose.onNodeWithTag("nav-content").assertIsFocused()

        compose.runOnIdle { range = WidthRange.Phone }
        compose.waitForIdle()
        compose.onNodeWithTag("nav-content").assertDoesNotExist()
        compose.onNodeWithTag("content-content").assertExists()
        pane("Roles").assertIsFocused()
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
        var navList: LazyListState? = null
        var contentList: LazyListState? = null
        compose.setContent {
            SemaphoreTheme(palette) {
                KitRoot {
                    ProvideWidthRange(range) {
                        SettingsLayout(
                            nav = { CounterPane("nav") { navList = it } },
                            navLabel = "Settings sections",
                            content = { CounterPane("content") { contentList = it } },
                            contentLabel = "Roles",
                            phonePane = phonePane,
                        )
                    }
                }
            }
        }
        compose.waitForIdle()
        compose.onNodeWithTag("content-plus").performClick()
        compose.onNodeWithText("content 1").assertExists()
        compose.onNodeWithTag("content-list").performScrollToIndex(30)
        compose.onNodeWithText("content item 30").assertExists()
        val contentIndex = contentList!!.firstVisibleItemIndex
        assertTrue("the content scrolled", contentIndex > 0)

        compose.runOnIdle { range = WidthRange.Compact }
        compose.waitForIdle()
        compose.onNodeWithText("content 1").assertExists()
        compose.onNodeWithTag("nav-plus").performClick()
        compose.onNodeWithText("nav 1").assertExists()
        compose.onNodeWithTag("nav-list").performScrollToIndex(30)
        compose.onNodeWithText("nav item 30").assertExists()
        val navIndex = navList!!.firstVisibleItemIndex
        assertTrue("the nav scrolled", navIndex > 0)

        compose.runOnIdle { range = WidthRange.Phone }
        compose.waitForIdle()
        compose.onNodeWithText("content 1").assertExists()
        compose.onNodeWithTag("nav-list").assertDoesNotExist()
        assertEquals(contentIndex, contentList!!.firstVisibleItemIndex)

        compose.runOnIdle { phonePane = PhonePane.Left }
        compose.waitForIdle()
        compose.onNodeWithText("nav 1").assertExists()
        compose.onNodeWithTag("content-list").assertDoesNotExist()
        assertEquals(navIndex, navList!!.firstVisibleItemIndex)

        compose.runOnIdle { range = WidthRange.Compact }
        compose.waitForIdle()
        compose.onNodeWithText("nav 1").assertExists()
        compose.onNodeWithText("content 1").assertExists()
        assertEquals(navIndex, navList!!.firstVisibleItemIndex)
        assertEquals(contentIndex, contentList!!.firstVisibleItemIndex)
    }

    @Test
    @Config(sdk = [34], qualifiers = "w1280dp-h800dp-xhdpi")
    fun detailBesideIsTrueInTheContentAtCompactAndWideOnly() {
        var range by mutableStateOf(WidthRange.Phone)
        compose.setContent {
            SemaphoreTheme(palette) {
                KitRoot {
                    ProvideWidthRange(range) {
                        SettingsLayout(
                            nav = {},
                            navLabel = "Settings sections",
                            content = { Text(if (LocalDetailBeside.current) "beside" else "alone") },
                            contentLabel = "Roles",
                            phonePane = PhonePane.Centre,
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

    private val callBox: @Composable () -> Unit = {
        Box(Modifier.fillMaxWidth().height(Tokens.Layout.Dock).testTag("call"))
    }

    private fun bounds(tag: String) =
        compose.onNodeWithTag(tag, useUnmergedTree = true).getUnclippedBoundsInRoot()

    @Test
    @Config(sdk = [34], qualifiers = "w360dp-h800dp-xhdpi")
    fun phonePutsTheCallSlotUnderTheShownPane() {
        show(phonePane = PhonePane.Centre, call = callBox)
        val content = pane("Roles").getUnclippedBoundsInRoot()
        val call = bounds("call")
        assertTrue("call slot is below the content pane", call.top.value >= content.bottom.value - 1f)
        assertEquals(content.left.value, call.left.value, 1f)
        assertEquals(content.right.value, call.right.value, 1f)
    }

    @Test
    @Config(sdk = [34], qualifiers = "w673dp-h841dp-xhdpi")
    fun compactPutsTheCallSlotUnderTheNavIsland() {
        show(call = callBox)
        val nav = pane("Settings sections").getUnclippedBoundsInRoot()
        val content = pane("Roles").getUnclippedBoundsInRoot()
        val call = bounds("call")
        assertEquals(288f, (nav.right - nav.left).value, 1f)
        assertTrue("content is beside the nav island", content.left.value >= nav.right.value - 1f)
        assertTrue("call slot is under the nav island", call.top.value >= nav.bottom.value - 1f)
        assertEquals(nav.left.value, call.left.value, 1f)
        assertEquals(nav.right.value, call.right.value, 1f)
    }

    @Test
    @Config(sdk = [34], qualifiers = "w1280dp-h800dp-xhdpi")
    fun widePutsTheCallSlotUnderTheNavIsland() {
        show(call = callBox)
        val nav = pane("Settings sections").getUnclippedBoundsInRoot()
        val content = pane("Roles").getUnclippedBoundsInRoot()
        val call = bounds("call")
        assertEquals(288f, (nav.right - nav.left).value, 1f)
        assertTrue("content is beside the nav island", content.left.value >= nav.right.value - 1f)
        assertTrue("call slot is under the nav island", call.top.value >= nav.bottom.value - 1f)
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
                        SettingsLayout(
                            nav = {
                                LazyColumn(Modifier.fillMaxSize()) {
                                    item {
                                        val requester = remember { FocusRequester() }
                                        hiddenField = requester
                                        BasicTextField(
                                            value = "",
                                            onValueChange = {},
                                            modifier = Modifier.testTag("nav-field").focusRequester(requester),
                                        )
                                    }
                                }
                            },
                            navLabel = "Settings sections",
                            content = {
                                val requester = remember { FocusRequester() }
                                shownField = requester
                                BasicTextField(
                                    value = "",
                                    onValueChange = {},
                                    modifier = Modifier.testTag("content-field").focusRequester(requester),
                                )
                            },
                            contentLabel = "Roles",
                            phonePane = phonePane,
                        )
                    }
                }
            }
        }
        compose.waitForIdle()
        compose.runOnIdle { shownField.requestFocus() }
        compose.waitForIdle()
        compose.onNodeWithTag("content-field").assertIsFocused()

        compose.runOnIdle { range = WidthRange.Phone }
        compose.waitForIdle()
        compose.onNodeWithTag("content-field").assertIsFocused()

        compose.runOnIdle { hiddenField.requestFocus() }
        compose.waitForIdle()

        pane("Roles").assertIsFocused()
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
                        SettingsLayout(
                            nav = { Text("Nav pane") },
                            navLabel = "Settings sections",
                            content = { Text("Content pane") },
                            contentLabel = "Roles",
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
        val slots = mutableListOf("call" to bounds("call").bottom.value)
        slots += "content" to pane("Roles").getUnclippedBoundsInRoot().bottom.value
        if (range != "Phone") slots += "nav" to pane("Settings sections").getUnclippedBoundsInRoot().bottom.value
        for ((name, bottom) in slots) {
            assertTrue("$range: $name bottom $bottom is past the window ($rootBottom)", bottom <= rootBottom + 1f)
        }
    }
}
