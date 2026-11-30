// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import androidx.activity.ComponentActivity
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.onFirst
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTouchInput
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.kit.chat.ChatPiece
import app.semaphorechat.android.kit.stories.STORY_THEMES
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/**
 * The actions sheet and the reaction chips as the screen drives them: a long press (or TalkBack's
 * custom action) opens the sheet, a quick reaction and a chip toggle, Delete asks first, and who
 * reacted opens from a chip's long press.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h800dp-xhdpi")
class MessageActionsSheetTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private val thumbs = "👍"
    private val quick = listOf(thumbs, "❤️")

    private fun message(key: Long, words: String, mine: Boolean, reactions: List<ReactionModel> = emptyList()) = ChatMessage(
        key, "m$key", if (mine) "u-me" else "u-ann", if (mine) "You" else "Ann", 1_789_763_400_000L,
        listOf(ChatPiece(words)), mine = mine, copyText = words, reactions = reactions,
    )

    private class Calls {
        val reacted = mutableListOf<Pair<String, String>>()
        val copied = mutableListOf<String>()
        val deleted = mutableListOf<String>()
        val pinned = mutableListOf<String>()
        val people = mutableListOf<Pair<String, String?>>()
    }

    private fun show(chat: ChatModel, calls: Calls, more: Boolean = false) {
        rule.setContent {
            SemaphoreTheme(STORY_THEMES.first().palette) {
                KitRoot {
                    ChatScreen(
                        ChatHeaderModel("general"),
                        chat,
                        ChatFormat.fixed(1_789_763_400_000L),
                        ChatActions(
                            onReact = { id, emoji -> calls.reacted += id to emoji },
                            onCopy = { calls.copied += it },
                            onDelete = { calls.deleted += it },
                            onPin = { calls.pinned += it },
                            onShowPeople = { id, first -> calls.people += id to first },
                            onMoreReactions = if (more) ({}) else null,
                        ),
                    )
                }
            }
        }
    }

    private fun ready(vararg messages: ChatMessage, rights: MessageRights = MessageRights()) =
        ChatModel(face = ChatFace.Ready, messages = messages.toList(), atStart = true, rights = rights, quickReactions = quick)

    @Test
    fun aLongPressOpensTheSheetAndAQuickReactionToggles() {
        val calls = Calls()
        show(ready(message(1, "hello there", mine = false)), calls)
        rule.onNodeWithText("hello there").performTouchInput { longClick() }
        rule.onNodeWithText("Message from Ann").assertExists()
        rule.onNodeWithContentDescription("React with thumbs up").performClick()
        assertEquals(listOf("m1" to thumbs), calls.reacted)
        // The sheet closed with the choice.
        rule.onNodeWithText("Message from Ann").assertDoesNotExist()
    }

    @Test
    fun talkBackGetsTheSameAsACustomAction() {
        show(ready(message(1, "hello there", mine = false)), Calls())
        val node = rule.onAllNodes(SemanticsMatcher("has custom actions") {
            it.config.getOrNull(SemanticsActions.CustomActions)?.any { action -> action.label == "Message actions" } == true
        }).onFirst().fetchSemanticsNode()
        val open = node.config[SemanticsActions.CustomActions].first { it.label == "Message actions" }
        rule.runOnUiThread { open.action() }
        rule.waitForIdle()
        rule.onNodeWithText("Message from Ann").assertExists()
    }

    @Test
    fun copyHandsOverTheWordsAndCloses() {
        val calls = Calls()
        show(ready(message(1, "copy me", mine = false)), calls)
        rule.onNodeWithText("copy me").performTouchInput { longClick() }
        rule.onNodeWithText(MessageActionText.COPY).performClick()
        assertEquals(listOf("copy me"), calls.copied)
        rule.onNodeWithText(MessageActionText.COPY).assertDoesNotExist()
    }

    @Test
    fun deleteAsksFirstAndCancelKeepsTheMessage() {
        val calls = Calls()
        show(ready(message(2, "mine", mine = true)), calls)
        rule.onNodeWithText("mine").performTouchInput { longClick() }
        rule.onNodeWithText(MessageActionText.DELETE).performClick()
        rule.onNodeWithText(MessageActionText.CONFIRM_TITLE).assertExists()
        rule.onNodeWithText(MessageActionText.CONFIRM_LINE).assertExists()
        assertTrue("nothing deleted before the answer", calls.deleted.isEmpty())
        rule.onNodeWithText(MessageActionText.CANCEL).performClick()
        // Back to the actions, with the message still there.
        rule.onNodeWithText(MessageActionText.DELETE).assertExists()
        assertTrue(calls.deleted.isEmpty())
        rule.onNodeWithText(MessageActionText.DELETE).performClick()
        rule.onNodeWithText(MessageActionText.CONFIRM_DELETE).performClick()
        assertEquals(listOf("m2"), calls.deleted)
        rule.onNodeWithText(MessageActionText.CONFIRM_TITLE).assertDoesNotExist()
    }

    @Test
    fun deleteIsNotOfferedOnSomeoneElsesMessageWithoutRights() {
        show(ready(message(1, "theirs", mine = false)), Calls())
        rule.onNodeWithText("theirs").performTouchInput { longClick() }
        rule.onNodeWithText(MessageActionText.COPY).assertExists()
        rule.onNodeWithText(MessageActionText.DELETE).assertDoesNotExist()
        rule.onNodeWithText(MessageActionText.PIN).assertDoesNotExist()
    }

    @Test
    fun pinShowsForModeratorsInAChannel() {
        val calls = Calls()
        show(ready(message(1, "pin me", mine = false), rights = MessageRights(pin = true, unpin = true, removeAny = true)), calls)
        rule.onNodeWithText("pin me").performTouchInput { longClick() }
        rule.onNodeWithText(MessageActionText.DELETE).assertExists()
        rule.onNodeWithText(MessageActionText.PIN).performClick()
        assertEquals(listOf("m1"), calls.pinned)
    }

    @Test
    fun aChipTogglesAndItsLongPressAsksWhoReacted() {
        val calls = Calls()
        val reactions = listOf(ReactionModel(thumbs, thumbs, thumbs, 3, mine = true), ReactionModel("❤️", "❤️", "❤️", 1, mine = false))
        show(ready(message(1, "reacted", mine = false, reactions)), calls)
        rule.onNodeWithContentDescription("$thumbs reaction, 3").performClick()
        assertEquals(listOf("m1" to thumbs), calls.reacted)
        rule.onNodeWithContentDescription("❤️ reaction, 1").performTouchInput { longClick() }
        assertEquals(listOf("m1" to "❤️"), calls.people)
        // The chip says it is the reader's.
        val state = rule.onNodeWithContentDescription("$thumbs reaction, 3").fetchSemanticsNode().config
        assertEquals("You reacted", state.getOrNull(SemanticsProperties.StateDescription))
    }

    @Test
    fun aBusyChipIgnoresTaps() {
        val calls = Calls()
        val busy = listOf(ReactionModel(thumbs, thumbs, thumbs, 1, mine = true, busy = true))
        show(ready(message(1, "busy", mine = false, busy)), calls)
        rule.onNodeWithContentDescription("$thumbs reaction, 1").performClick()
        assertTrue(calls.reacted.isEmpty())
    }

    @Test
    fun moreReactionsIsAHookShownOnlyWhenGiven() {
        show(ready(message(1, "hook", mine = false)), Calls())
        rule.onNodeWithText("hook").performTouchInput { longClick() }
        rule.onNodeWithContentDescription(MessageActionText.MORE_REACTIONS).assertDoesNotExist()
    }

    @Test
    fun whoReactedListsEachGroupWithItsPeopleAndTheRest() {
        val people = ReactionPeopleModel(
            "m1",
            listOf(ReactionPeopleGroup(thumbs, thumbs, thumbs, 18, listOf(ReactionPerson("u1", "Sam")), more = 17)),
        )
        show(ready(message(1, "x", mine = false)).copy(people = people), Calls())
        rule.onNodeWithText(MessageActionText.REACTIONS_TITLE).assertExists()
        rule.onNode(hasText("$thumbs · 18")).assertExists()
        rule.onNodeWithText("Sam").assertExists()
        rule.onNodeWithText("and 17 more").assertExists()
    }
}
