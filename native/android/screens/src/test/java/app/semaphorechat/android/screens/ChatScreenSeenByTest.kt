// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import androidx.activity.ComponentActivity
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.kit.chat.ChatPiece
import app.semaphorechat.android.kit.chat.SEEN_LINE_TAG
import app.semaphorechat.android.kit.stories.STORY_THEMES
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** "Seen by" under the reader's own newest message in a DM (#1173): its words, its row, its sheet. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h800dp-xhdpi")
class ChatScreenSeenByTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private val now = 1_789_763_400_000L
    private val format = ChatFormat.fixed(now)

    private val rows = listOf(
        ChatMessage(1, "m1", "u-sam", "Sam", now - 120_000, listOf(ChatPiece("Did it land?"))),
        ChatMessage(2, "m2", "u-me", "You", now - 60_000, listOf(ChatPiece("Yes, on main.")), mine = true),
    )

    private fun person(n: Int) = ReactionPerson("u-$n", "Person $n")

    private fun seen(names: Int, count: Int = names) = SeenByModel(2, "m2", (1..names).map(::person), count)

    private fun show(model: ChatModel) {
        rule.setContent {
            SemaphoreTheme(STORY_THEMES.first().palette) {
                KitRoot { ChatScreen(ChatHeaderModel("Priya Raman"), model, format, ChatActions()) }
            }
        }
        rule.waitForIdle()
    }

    private fun label() = rule.onNodeWithTag(SEEN_LINE_TAG).fetchSemanticsNode().config
        .getOrNull(SemanticsProperties.ContentDescription)?.joinToString()

    @Test
    fun theLineNamesTwoAndCountsTheRest() {
        assertEquals("Seen by Person 1", ChatText.seenNames(seen(1)))
        assertNull(ChatText.seenMore(seen(1)))
        assertEquals("Seen by Person 1", ChatText.seenLabel(seen(1)))
        assertEquals("Seen by Person 1", ChatText.seenTitle(seen(1)))

        assertEquals("Seen by Person 1, Person 2", ChatText.seenNames(seen(2)))
        assertNull(ChatText.seenMore(seen(2)))
        assertEquals("Seen by 2", ChatText.seenTitle(seen(2)))

        // 15 named of 20: the line names two, "+18" is everyone else, named or not.
        val many = seen(15, count = 20)
        assertEquals("Seen by Person 1, Person 2", ChatText.seenNames(many))
        assertEquals("+18", ChatText.seenMore(many))
        assertEquals("Seen by Person 1, Person 2 and 18 more", ChatText.seenLabel(many))
        assertEquals("Seen by 20", ChatText.seenTitle(many))
        assertEquals(5, many.more)
        // A count short of the names (it can't be, but) never goes below them.
        assertEquals(0, seen(3, count = 1).more)
    }

    @Test
    fun oneReaderIsALineAndNotAButton() {
        show(ChatModel(ChatFace.Ready, rows, seen = seen(1)))
        rule.onNodeWithTag(SEEN_LINE_TAG).assertIsDisplayed()
        assertEquals("Seen by Person 1", label())
        assertTrue("no tap with one reader", rule.onAllNodes(hasTestTag(SEEN_LINE_TAG) and hasClickAction()).fetchSemanticsNodes().isEmpty())
    }

    @Test
    fun nobodyAndAnotherMessageDrawNoLine() {
        show(ChatModel(ChatFace.Ready, rows))
        assertTrue(rule.onAllNodes(hasTestTag(SEEN_LINE_TAG)).fetchSemanticsNodes().isEmpty())
    }

    @Test
    fun theLineGoesUnderItsOwnRowOnly() {
        // An answer for a row not in the list (the target moved on): no line anywhere.
        show(ChatModel(ChatFace.Ready, rows, seen = seen(1).copy(messageKey = 99, messageId = "m99")))
        assertTrue(rule.onAllNodes(hasTestTag(SEEN_LINE_TAG)).fetchSemanticsNodes().isEmpty())
    }

    @Test
    fun aGroupsLineOpensEveryoneAndTheSheetGoesWithTheLine() {
        var model by mutableStateOf(ChatModel(ChatFace.Ready, rows, seen = seen(15, count = 17)))
        rule.setContent {
            SemaphoreTheme(STORY_THEMES.first().palette) {
                KitRoot { ChatScreen(ChatHeaderModel("Launch crew"), model, format, ChatActions()) }
            }
        }
        rule.waitForIdle()
        assertEquals("Seen by Person 1, Person 2 and 15 more", label())
        rule.onNodeWithTag(SEEN_LINE_TAG).performClick()
        rule.waitForIdle()
        rule.onNodeWithText("Seen by 17").assertIsDisplayed()
        rule.onNodeWithText("Person 15").assertExists()
        rule.onNodeWithText(MessageActionText.more(2)).assertExists()

        // Nobody has seen the newest any more (a new message of mine): the line and the sheet go.
        model = model.copy(seen = null)
        rule.waitForIdle()
        assertTrue(rule.onAllNodes(hasTestTag(SEEN_LINE_TAG)).fetchSemanticsNodes().isEmpty())
        assertTrue(rule.onAllNodes(androidx.compose.ui.test.hasText("Seen by 17")).fetchSemanticsNodes().isEmpty())
        // And it doesn't come back open with the next line.
        model = model.copy(seen = seen(3))
        rule.waitForIdle()
        assertTrue(rule.onAllNodes(androidx.compose.ui.test.hasText("Seen by 3")).fetchSemanticsNodes().isEmpty())
    }
}
