// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import androidx.activity.ComponentActivity
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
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
        val reports = mutableListOf<Pair<Long, Boolean>>()
        val actions = ChatActions(
            onAtNewest = { landing, at ->
                lines += if (at) "seenNewest" else "notAtNewest"
                reports += landing to at
            },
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
        assertEquals(listOf("jumpToUnread", "markAllRead"), log.lines.filter { it != "notAtNewest" })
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

    /** Shows [first], then each later model in turn, as the store publishes them. */
    private fun showInTurn(list: LazyListState, log: Log, first: ChatModel): (ChatModel) -> Unit {
        var model by mutableStateOf(first)
        rule.setContent {
            SemaphoreTheme(STORY_THEMES.first().palette) {
                KitRoot { ChatScreen(ChatHeaderModel("general"), model, format, log.actions, list) }
            }
        }
        rule.waitForIdle()
        return { next ->
            model = next
            rule.waitForIdle()
        }
    }

    @Test
    fun openedAgainItWaitsForThisVisitsLandingAndPlacesTheNewDivider() {
        val list = LazyListState()
        val log = Log()
        val rows = messages(60)
        // The last visit's rows and divider while this visit's open is on its way: not placed from.
        val publish = showInTurn(list, log, ChatModel(ChatFace.Ready, rows, unread = UnreadModel(afterKey = 10, count = 49), landing = 0))
        assertEquals("nothing placed before the open lands", 0, list.firstVisibleItemIndex)
        assertFalse("nothing marked read before it lands", "seenNewest" in log.lines)

        // It lands with a new divider: the list goes to it.
        publish(ChatModel(ChatFace.Ready, rows, unread = UnreadModel(afterKey = 29, count = 30), atLiveEdge = true, landing = 3))
        val divider = chatEntries(rows, format, 29L).asReversed().indexOfFirst { it is ChatEntry.Unread }
        assertTrue("the new divider is on screen: ${shownIndices(list)}", divider in shownIndices(list))
        assertFalse(log.lines.toString(), "seenNewest" in log.lines)
    }

    @Test
    fun openedAgainWithEverythingReadItStaysAtTheNewest() {
        val list = LazyListState()
        val log = Log()
        val rows = messages(60)
        val publish = showInTurn(list, log, ChatModel(ChatFace.Ready, rows, unread = UnreadModel(afterKey = 10, count = 49), landing = 0))
        publish(ChatModel(ChatFace.Ready, rows, landing = 3))
        assertEquals("no jump into history", 0, list.firstVisibleItemIndex)
        assertTrue(log.lines.toString(), "seenNewest" in log.lines)
    }

    @Test
    fun aDividerThatComesAfterItsLandingMovesNothing() {
        val list = LazyListState()
        val log = Log()
        val rows = messages(60)
        // Opened short of the newest, the divider's row not loaded: the bar.
        val model = ChatModel(ChatFace.Ready, rows, atLiveEdge = false, unread = UnreadModel(afterKey = null, count = 80), landing = 1)
        val publish = showInTurn(list, log, model)
        rule.runOnUiThread { runBlocking { list.scrollToItem(8) } }
        rule.waitForIdle()
        rule.onNodeWithText("80 new messages").performClick()
        // Later the divider's row arrives (rows read toward the newest): the list stays where it is.
        publish(model.copy(unread = UnreadModel(afterKey = 5, count = 80)))
        assertEquals("not moved unasked", 8, list.firstVisibleItemIndex)
        assertEquals(listOf("jumpToUnread"), log.lines.filter { it != "notAtNewest" })
    }

    @Test
    fun aLandingThatKeepsThePlaceMovesNothingAndIsStillAnswered() {
        val list = LazyListState()
        val log = Log()
        val rows = messages(60)
        val publish = showInTurn(list, log, ChatModel(ChatFace.Ready, rows, landing = 1, landingAt = LandingAt.Newest))
        rule.runOnUiThread { runBlocking { list.scrollToItem(8) } }
        rule.waitForIdle()
        publish(ChatModel(ChatFace.Ready, rows, landing = 2, landingAt = LandingAt.Kept, unread = UnreadModel(afterKey = 19, count = 40)))
        assertEquals("kept", 8, list.firstVisibleItemIndex)
        assertEquals("core waits for a word on every landing", 2L to false, log.reports.last())

        // Back at the newest, a kept landing is answered with it.
        rule.runOnUiThread { runBlocking { list.scrollToItem(0) } }
        rule.waitForIdle()
        publish(ChatModel(ChatFace.Ready, rows, landing = 3, landingAt = LandingAt.Kept))
        assertEquals(3L to true, log.reports.last())
    }

    /**
     * Back from under a sheet or from a thread, with more than a screenful arrived: core lands at
     * the divider, and the list is there before it says anything of that landing.
     */
    private fun returnsToTheDivider(composed: Boolean) {
        val list = LazyListState()
        val log = Log()
        val read = messages(60)
        val rows = messages(100)
        // Covered: the landing is the last one, kept. A list composed again starts from this.
        val covered = ChatModel(ChatFace.Ready, rows, landing = 1, landingAt = LandingAt.Kept)
        val publish = if (composed) {
            val publish = showInTurn(list, log, ChatModel(ChatFace.Ready, read, landing = 1, landingAt = LandingAt.Newest))
            publish(covered)
            publish
        } else {
            showInTurn(list, log, covered)
        }
        log.reports.clear()
        publish(ChatModel(ChatFace.Ready, rows, landing = 2, landingAt = LandingAt.Unread, unread = UnreadModel(afterKey = 59, count = 40)))
        val divider = chatEntries(rows, format, 59L).asReversed().indexOfFirst { it is ChatEntry.Unread }
        assertTrue("the divider is on screen: ${shownIndices(list)}", divider in shownIndices(list))
        assertEquals(listOf(2L to false), log.reports.filter { it.first == 2L }.distinct())
    }

    @Test
    fun aListStillComposedReturnsToTheDivider() = returnsToTheDivider(composed = true)

    @Test
    fun aListComposedAgainReturnsToTheDivider() = returnsToTheDivider(composed = false)

    @Test
    fun aLandingAtTheNewestLeavesAKeptPositionForTheNewest() {
        val list = LazyListState()
        val log = Log()
        val rows = messages(60)
        val publish = showInTurn(list, log, ChatModel(ChatFace.Ready, rows, landing = 1, landingAt = LandingAt.Newest))
        rule.runOnUiThread { runBlocking { list.scrollToItem(20) } }
        rule.waitForIdle()
        publish(ChatModel(ChatFace.Ready, rows, landing = 2, landingAt = LandingAt.Newest))
        assertEquals(0, list.firstVisibleItemIndex)
        assertEquals(2L to true, log.reports.last())
    }

    @Test
    fun aLandingOnAMessageScrollsToItAndPlacesNoDivider() {
        val list = LazyListState()
        val rows = messages(60)
        val publish = showInTurn(list, Log(), ChatModel(ChatFace.Ready, rows, landing = 0))
        publish(ChatModel(ChatFace.Ready, rows, landing = 1, landingAt = LandingAt.Message, focusKey = 50, unread = UnreadModel(afterKey = 5, count = 54)))
        val entries = chatEntries(rows, format, 5L).asReversed()
        assertTrue("the message is on screen: ${shownIndices(list)}", entries.indexOfFirst { it.key == "m-50" } in shownIndices(list))
        assertFalse(entries.indexOfFirst { it is ChatEntry.Unread } in shownIndices(list))
    }

    /**
     * 200 messages with 100 unread on a tablet: core loads the rows around the first unread, fewer
     * below it than the screen holds, so the list is at the end of what is loaded. Newer pages must
     * not pull it on, and nothing is at the newest until the newest itself is on screen.
     */
    @Test
    @Config(qualifiers = "w800dp-h1280dp-xhdpi")
    fun newerPagesNeverPullAListThatIsAtTheEndOfAPageOfHistory() {
        val list = LazyListState()
        val log = Log()
        val all = messages(200)
        val unread = UnreadModel(afterKey = 99, count = 100)
        fun model(until: Int) = ChatModel(ChatFace.Ready, all.subList(75, until), atLiveEdge = until == 200, unread = unread, landing = 1)
        val publish = showInTurn(list, log, model(106))
        assertEquals("the few rows below the divider all fit", 0, list.firstVisibleItemIndex)
        // The row at the list's bottom edge (the padding under it may show a sliver of the next).
        fun newestShown() = list.layoutInfo.visibleItemsInfo.first { it.index == list.firstVisibleItemIndex }.key
        val end = newestShown()

        publish(model(150))
        assertEquals("the page arrived below", end, newestShown())
        // Scrolled to the last row loaded, then the last page arrives: it is not followed.
        rule.runOnUiThread { runBlocking { list.scrollToItem(0) } }
        rule.waitForIdle()
        val last = newestShown()
        publish(model(200))
        assertEquals(last, newestShown())
        assertTrue(list.firstVisibleItemIndex > 0)
        assertFalse(log.lines.toString(), "seenNewest" in log.lines)

        // At the newest itself, a new message is followed as ever.
        rule.runOnUiThread { runBlocking { list.scrollToItem(0) } }
        rule.waitForIdle()
        publish(model(200).copy(messages = all.subList(75, 200) + ChatMessage(200, "m200", "u-sam", "Sam", now, listOf(ChatPiece("message 200")))))
        assertEquals(0, list.firstVisibleItemIndex)
    }

    /** Placing the divider passes through no bottom of the list: a page asked for there would move it. */
    @Test
    fun aPageThatArrivesWhileTheListIsPlacedDoesNotPullItFromTheDivider() {
        val list = LazyListState()
        val all = messages(200)
        val unread = UnreadModel(afterKey = 99, count = 100)
        // Far more below the divider than is read ahead: nothing here is near the newest end.
        var until by mutableStateOf(170)
        var landing by mutableStateOf(0L)
        val actions = ChatActions(onLoadNewer = { if (until < 200) until += 10 })
        rule.setContent {
            SemaphoreTheme(STORY_THEMES.first().palette) {
                KitRoot {
                    val model = ChatModel(ChatFace.Ready, all.subList(75, until), atLiveEdge = until == 200, unread = unread, landing = landing)
                    ChatScreen(ChatHeaderModel("general"), model, format, actions, list)
                }
            }
        }
        rule.waitForIdle()
        landing = 1
        rule.waitForIdle()
        rule.onNodeWithText(ChatText.UNREAD).assertIsDisplayed()
        rule.onNodeWithText("message 100").assertIsDisplayed()
        assertEquals("placing asked for no newer page", 170, until)
    }

    /** Core's window around the unread: few rows above the divider, more than a screen below it. */
    @Test
    fun aDividerWithLessThanAScreenOfOlderRowsIsStillPlacedOnScreen() {
        val list = LazyListState()
        val unread = UnreadModel(afterKey = 99, count = 100)
        var landing by mutableStateOf(0L)
        rule.setContent {
            SemaphoreTheme(STORY_THEMES.first().palette) {
                KitRoot {
                    val model = ChatModel(ChatFace.Ready, messages(200).subList(95, 140), atLiveEdge = false, unread = unread, landing = landing)
                    ChatScreen(ChatHeaderModel("general"), model, format, ChatActions(), list)
                }
            }
        }
        rule.waitForIdle()
        landing = 1
        rule.waitForIdle()
        rule.onNodeWithText(ChatText.UNREAD).assertIsDisplayed()
        rule.onNodeWithText("message 100").assertIsDisplayed()
    }

    private fun androidx.compose.ui.test.junit4.ComposeContentTestRule.onAllNodesWithTextCount(text: String) =
        onAllNodes(androidx.compose.ui.test.hasText(text)).fetchSemanticsNodes().size
}
