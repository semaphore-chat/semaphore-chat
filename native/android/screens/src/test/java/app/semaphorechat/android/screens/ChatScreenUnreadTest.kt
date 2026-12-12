// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import androidx.activity.ComponentActivity
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.kit.chat.ChatPiece
import app.semaphorechat.android.kit.chat.UNREAD_BAR_MARK_READ
import app.semaphorechat.android.kit.stories.STORY_THEMES
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** The unread divider and bar in the chat list (#1173): where the list opens, and what it marks read. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h800dp-xhdpi")
class ChatScreenUnreadTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private val now = 1_789_763_400_000L
    private val format = ChatFormat.fixed(now)

    private fun messages(count: Int) = (0 until count).map { n ->
        ChatMessage(n.toLong(), "m$n", if (n % 2 == 0) "u-sam" else "u-ava", if (n % 2 == 0) "Sam" else "Ava", now - (count - n) * 60_000L, listOf(ChatPiece("message $n")))
    }

    private class Log {
        val lines = mutableListOf<String>()
        val actions = ChatActions(
            onSeenNewest = { lines += "seenNewest" },
            onJumpToUnread = { lines += "jumpToUnread" },
            onMarkAllRead = { lines += "markAllRead" },
        )
    }

    private fun show(model: ChatModel, list: LazyListState = LazyListState(), log: Log = Log()): Log {
        rule.setContent {
            SemaphoreTheme(STORY_THEMES.first().palette) {
                KitRoot { ChatScreen(ChatHeaderModel("general"), model, format, log.actions, list) }
            }
        }
        rule.waitForIdle()
        return log
    }

    private fun shownIndices(list: LazyListState) = list.layoutInfo.visibleItemsInfo.map { it.index }

    @Test
    fun manyUnreadOpenWithTheDividerOnScreenAndMarkNothing() {
        val list = LazyListState()
        val rows = messages(60)
        val log = show(ChatModel(ChatFace.Ready, rows, unread = UnreadModel(afterKey = 19, count = 40)), list)
        // Reversed: the divider's index counts from the newest row (40 rows below it, plus days).
        val entries = chatEntries(rows, format, 19L).asReversed()
        val divider = entries.indexOfFirst { it is ChatEntry.Unread }
        assertTrue("the divider is on screen: ${shownIndices(list)}", divider in shownIndices(list))
        assertTrue("the list moved up from the newest", list.firstVisibleItemIndex > 0)
        rule.onNodeWithText(ChatText.UNREAD).assertIsDisplayed()
        assertFalse("nothing marked read: ${log.lines}", "seenNewest" in log.lines)
        assertTrue("no bar with the divider in view", rule.onAllNodesWithTextCount(UNREAD_BAR_MARK_READ) == 0)
    }

    @Test
    fun aFewUnreadOpenAtTheNewestAndMarkItRead() {
        val list = LazyListState()
        val log = show(ChatModel(ChatFace.Ready, messages(60), unread = UnreadModel(afterKey = 56, count = 3)), list)
        assertEquals(0, list.firstVisibleItemIndex)
        rule.onNodeWithText(ChatText.UNREAD).assertIsDisplayed()
        assertTrue(log.lines.toString(), "seenNewest" in log.lines)
    }

    @Test
    fun aDividerNotLoadedShowsTheBarWhichAsksForItsRowsAndMarksRead() {
        // Rows short of the newest (opened into history), the divider's row not among them.
        val log = show(ChatModel(ChatFace.Ready, messages(30), atLiveEdge = false, unread = UnreadModel(afterKey = null, count = 80)))
        rule.onNodeWithText("80 new messages").assertIsDisplayed()
        rule.onNodeWithText("80 new messages").performClick()
        rule.onNodeWithText(UNREAD_BAR_MARK_READ).performClick()
        rule.waitForIdle()
        assertEquals(listOf("jumpToUnread", "markAllRead"), log.lines)
    }

    @Test
    fun readingOnBelowTheDividerShowsTheBarUntilTheNewestIsReached() {
        val list = LazyListState()
        val rows = messages(60)
        val log = show(ChatModel(ChatFace.Ready, rows, unread = UnreadModel(afterKey = 19, count = 40)), list)
        assertEquals("opened at the divider, no bar", 0, rule.onAllNodesWithTextCount(UNREAD_BAR_MARK_READ))

        // Read on, toward the newest: the divider goes above the screen and the bar says so.
        rule.runOnUiThread { runBlocking { list.scrollToItem(5) } }
        rule.waitForIdle()
        rule.onNodeWithText(ChatText.unreadSince(40, format.listTime(rows[20].sentAtMs))).assertIsDisplayed()

        // Its tap brings the divider back to the top of the screen.
        rule.onNodeWithText(ChatText.unreadSince(40, format.listTime(rows[20].sentAtMs))).performClick()
        rule.waitForIdle()
        val divider = chatEntries(rows, format, 19L).asReversed().indexOfFirst { it is ChatEntry.Unread }
        assertTrue(divider in shownIndices(list))
        assertEquals(0, rule.onAllNodesWithTextCount(UNREAD_BAR_MARK_READ))

        // At the newest: read, and the bar doesn't come back.
        rule.runOnUiThread { runBlocking { list.scrollToItem(0) } }
        rule.waitForIdle()
        assertTrue(log.lines.toString(), "seenNewest" in log.lines)
        rule.runOnUiThread { runBlocking { list.scrollToItem(5) } }
        rule.waitForIdle()
        assertEquals(0, rule.onAllNodesWithTextCount(UNREAD_BAR_MARK_READ))
    }

    private fun androidx.compose.ui.test.junit4.ComposeContentTestRule.onAllNodesWithTextCount(text: String) =
        onAllNodes(androidx.compose.ui.test.hasText(text)).fetchSemanticsNodes().size
}
