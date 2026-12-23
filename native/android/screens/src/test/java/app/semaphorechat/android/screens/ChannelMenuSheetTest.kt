// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import androidx.activity.ComponentActivity
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.assertIsSelected
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.longClick
import androidx.test.espresso.Espresso
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.kit.stories.STORY_THEMES
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** The channel sheet, its header ways in and the channel row's long press. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h800dp-xhdpi")
class ChannelMenuSheetTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private fun themed(content: @androidx.compose.runtime.Composable () -> Unit) =
        rule.setContent { SemaphoreTheme(STORY_THEMES.first().palette) { KitRoot { content() } } }

    private val default = ChannelLevelModel(own = null, defaultLevel = ChannelLevel.Mentions)

    private fun sheet(model: ChannelMenuModel, actions: ChannelMenuActions = ChannelMenuActions(), onClose: () -> Unit = {}) = themed {
        var levels by remember { mutableStateOf(false) }
        ChannelMenuSheet(open = true, model = model, levelsOpen = levels, onLevelsOpenChange = { levels = it }, actions = actions, onClose = onClose)
    }

    @Test
    fun actionsShowTheLevelAndLeaveOutTheFutureRows() {
        sheet(ChannelMenuModel("general", unread = true, level = default))
        rule.onNodeWithText("#general").assertExists()
        rule.onNodeWithText("Mark as read").assertIsEnabled()
        rule.onNodeWithText("Only @mentions (default)").assertExists()
        rule.onNodeWithText("Search messages").assertDoesNotExist()
        rule.onNodeWithText("Pinned messages").assertDoesNotExist()
        rule.onNodeWithText(ChannelMenuText.COPY_LINK).assertDoesNotExist()
    }

    @Test
    fun copyLinkRunsWhenGiven() {
        var copied = 0
        sheet(ChannelMenuModel("general", level = default), ChannelMenuActions(onCopyLink = { copied++ }))
        rule.onNodeWithText(ChannelMenuText.COPY_LINK).performClick()
        assertEquals(1, copied)
    }

    @Test
    fun theFutureRowsShowWhenGiven() {
        var searched = 0
        var pinned = 0
        sheet(ChannelMenuModel("general", level = default, pinnedCount = 3), ChannelMenuActions(onSearch = { searched++ }, onPins = { pinned++ }))
        rule.onNodeWithText("Search messages").performClick()
        rule.onNodeWithText("Pinned messages (3)").performClick()
        assertEquals(1, searched)
        assertEquals(1, pinned)
    }

    @Test
    fun markAsReadRunsWhenUnread() {
        var marked = 0
        sheet(ChannelMenuModel("general", unread = true, level = default), ChannelMenuActions(onMarkRead = { marked++ }))
        rule.onNodeWithText("Mark as read").performClick()
        assertEquals(1, marked)
    }

    @Test
    fun markAsReadIsOffWithNothingUnread() {
        var marked = 0
        sheet(ChannelMenuModel("general", unread = false, level = default), ChannelMenuActions(onMarkRead = { marked++ }))
        rule.onNodeWithText("Mark as read").assertIsNotEnabled()
        assertEquals(0, marked)
    }

    @Test
    fun markAsReadWhileBusyDoesNothing() {
        var marked = 0
        sheet(ChannelMenuModel("general", unread = true, level = default, markingRead = true, markFailed = false), ChannelMenuActions(onMarkRead = { marked++ }))
        rule.onNodeWithText("Mark as read").assertIsNotEnabled()
        assertEquals(0, marked)
    }

    @Test
    fun aMarkFailureShowsAnAlert() {
        var dismissed = 0
        sheet(ChannelMenuModel("general", unread = true, level = default, markFailed = true), ChannelMenuActions(onDismissError = { dismissed++ }))
        rule.onNodeWithText(ChannelMenuText.MARK_FAILED).assertExists()
        rule.onNodeWithContentDescription("Dismiss").performClick()
        assertEquals(1, dismissed)
    }

    @Test
    fun notificationsWaitsWhileTheLevelLoads() {
        sheet(ChannelMenuModel("general", level = null))
        rule.onNodeWithText("Notifications").assertIsNotEnabled()
        rule.onNodeWithText("Loading").assertExists()
    }

    @Test
    fun theLevelsPageSetsALevelAndDefaultAndBackReturns() {
        val picked = mutableListOf<ChannelLevel?>()
        var closed = 0
        sheet(
            ChannelMenuModel("general", unread = true, level = ChannelLevelModel(ChannelLevel.Nothing, ChannelLevel.All)),
            ChannelMenuActions(onSetLevel = { picked += it }),
            onClose = { closed++ },
        )
        rule.onNodeWithText("Nothing").assertExists()
        rule.onNodeWithText("Notifications").performClick()
        rule.onNodeWithText("Default (All messages)").assertExists()
        rule.onNodeWithText("Nothing").assertIsSelected()
        rule.onNodeWithText("Only @mentions").performClick()
        rule.onNodeWithText("Default (All messages)").performClick()
        assertEquals(listOf(ChannelLevel.Mentions, null), picked)
        // Back goes to the actions, not out of the sheet.
        Espresso.pressBack()
        rule.onNodeWithText("Mark as read").assertExists()
        assertEquals(0, closed)
        Espresso.pressBack()
        assertEquals(1, closed)
    }

    @Test
    fun onTheLevelsPageCloseClosesAndTheBackArrowReturns() {
        var closed = 0
        sheet(ChannelMenuModel("general", level = default), onClose = { closed++ })
        rule.onNodeWithText("Notifications").performClick()
        rule.onNodeWithContentDescription("Back").performClick()
        rule.onNodeWithText("Mark as read").assertExists()
        assertEquals(0, closed)
        rule.onNodeWithText("Notifications").performClick()
        rule.onNodeWithContentDescription("Close").performClick()
        assertEquals(1, closed)
    }

    @Test
    fun aFailedLoadSaysSoWithTryAgainNotADefault() {
        var retried = 0
        sheet(ChannelMenuModel("general", level = null, levelLoadFailed = true), ChannelMenuActions(onRetryLevel = { retried++ }))
        rule.onNodeWithText(ChannelMenuText.LOAD_FAILED).assertExists()
        rule.onNodeWithText("(default)", substring = true).assertDoesNotExist()
        rule.onNodeWithText(ChannelMenuText.TRY_AGAIN).performClick()
        assertEquals(1, retried)
    }

    @Test
    fun theLevelsPageSaysAFailedLoadWithTryAgain() {
        var retried = 0
        themed {
            ChannelMenuSheet(
                open = true,
                model = ChannelMenuModel("general", level = null, levelLoadFailed = true),
                levelsOpen = true,
                onLevelsOpenChange = {},
                actions = ChannelMenuActions(onRetryLevel = { retried++ }),
                onClose = {},
            )
        }
        rule.onNodeWithText(ChannelMenuText.LOAD_FAILED_LONG).assertExists()
        rule.onNodeWithText("Default", substring = true).assertDoesNotExist()
        rule.onNodeWithText(ChannelMenuText.TRY_AGAIN).performClick()
        assertEquals(1, retried)
    }

    @Test
    fun aRefusedLevelShowsUnderTheChoices() {
        sheet(ChannelMenuModel("general", level = default, levelFailed = true))
        rule.onNodeWithText("Notifications").performClick()
        rule.onNodeWithText(ChannelMenuText.LEVEL_FAILED).assertExists()
    }

    @Test
    fun aChannelHeaderOpensTheSheetFromItsTitleAndOptions() {
        var opened = 0
        themed {
            ChatScreen(
                ChatHeaderModel("general", community = "Lumen Studio", members = true, menu = true),
                ChatModel(face = ChatFace.Ready, atStart = true),
                ChatFormat.fixed(1_789_763_400_000L),
                ChatActions(onOpenChannelMenu = { opened++ }),
            )
        }
        rule.onNodeWithContentDescription("Channel options").performClick()
        rule.onNodeWithText("general").performClick()
        assertEquals(2, opened)
    }

    @Test
    fun aDmOrThreadHeaderHasNoChannelOptions() {
        themed {
            ChatScreen(
                ChatHeaderModel("general"),
                ChatModel(face = ChatFace.Ready, atStart = true),
                ChatFormat.fixed(1_789_763_400_000L),
                ChatActions(),
            )
        }
        rule.onNodeWithContentDescription("Channel options").assertDoesNotExist()
    }

    @Test
    fun aLongPressOnAChannelRowOpensItsSheetAndTalkBackNamesIt() {
        var opened: String? = null
        var entered: String? = null
        themed {
            LoungeScreen(
                communities = Load.Ready(listOf(CommunitySummary("c-1", "Lumen"))),
                home = CommunityHomeModel(
                    CommunitySummary("c-1", "Lumen"),
                    Load.Ready(CommunityChannels(text = listOf(TextChannelItem("ch-1", "general", unread = true)), voice = emptyList())),
                ),
                allOpen = false,
                sheetQuery = "",
                onSheetQuery = {},
                onOpenCommunity = {},
                onOpenAll = {},
                onCloseAll = {},
                onOpenChannel = { entered = it },
                onRetry = {},
                onChannelOptions = { opened = it },
            )
        }
        rule.onNodeWithText("general").assert(SemanticsMatcher("long click named") {
            it.config.getOrNull(SemanticsActions.OnLongClick)?.label == "Channel options"
        })
        rule.onNodeWithText("general").performTouchInput { longClick() }
        assertEquals("ch-1", opened)
        assertNull(entered)
        rule.onNodeWithText("general").performClick()
        assertEquals("ch-1", entered)
    }

    @Test
    fun aMutedChannelRowSaysSoAndIsNeverUnread() {
        themed {
            LoungeScreen(
                communities = Load.Ready(listOf(CommunitySummary("c-1", "Lumen"))),
                home = CommunityHomeModel(
                    CommunitySummary("c-1", "Lumen"),
                    Load.Ready(
                        CommunityChannels(
                            text = listOf(
                                TextChannelItem("ch-1", "general", unread = true, muted = true),
                                TextChannelItem("ch-2", "design", unread = true, mentions = 2, muted = true),
                                TextChannelItem("ch-3", "dev", unread = true),
                            ),
                            voice = emptyList(),
                        ),
                    ),
                ),
                allOpen = false,
                sheetQuery = "",
                onSheetQuery = {},
                onOpenCommunity = {},
                onOpenAll = {},
                onCloseAll = {},
                onOpenChannel = {},
                onRetry = {},
            )
        }
        fun says(name: String, state: String) = rule.onNodeWithText(name).assert(
            SemanticsMatcher.expectValue(SemanticsProperties.StateDescription, state),
        )
        says("general", "muted")
        says("design", "muted")
        says("dev", "unread")
        rule.onNodeWithContentDescription("2 mentions").assertExists()
    }
}
