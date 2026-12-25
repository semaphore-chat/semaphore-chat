// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import androidx.activity.ComponentActivity
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.state.ToggleableState
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.onFirst
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTouchInput
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.kit.chat.ChatKitText
import app.semaphorechat.android.kit.chat.ChatPiece
import app.semaphorechat.android.kit.stories.STORY_THEMES
import app.semaphorechat.android.kit.stories.storyEmojiData
import java.time.Duration
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowSystemClock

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

    private fun message(key: Long, words: String, mine: Boolean, reactions: List<ReactionModel> = emptyList()) = ChatMessage(
        key, "m$key", if (mine) "u-me" else "u-ann", if (mine) "You" else "Ann", 1_789_763_400_000L,
        listOf(ChatPiece(words)), mine = mine, copyText = words, reactions = reactions,
    )

    private class Calls {
        val reacted = mutableListOf<Pair<String, String>>()
        val copied = mutableListOf<String>()
        val linked = mutableListOf<String?>()
        val deleted = mutableListOf<String>()
        val removed = mutableListOf<Pair<String, String?>>()
        val pinned = mutableListOf<String>()
        val people = mutableListOf<Pair<String, String?>>()
        val threads = mutableListOf<String?>()
        var cannotReact = 0
    }

    private fun show(chat: ChatModel, calls: Calls, more: Boolean = false, composer: ComposerModel = ComposerModel()) {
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
                            onCopyLink = { calls.linked += it.id },
                            onDelete = { calls.deleted += it },
                            onRemove = { id, reason -> calls.removed += id to reason },
                            onPin = { calls.pinned += it },
                            onShowPeople = { id, first -> calls.people += id to first },
                            onOpenThread = { calls.threads += it.id },
                            onCannotReact = { calls.cannotReact++ },
                        ),
                        emoji = if (more) storyEmojiData() else null,
                        composer = composer,
                    )
                }
            }
        }
    }

    private fun ready(vararg messages: ChatMessage, rights: MessageRights = MessageRights()) =
        ChatModel(face = ChatFace.Ready, messages = messages.toList(), atStart = true, rights = rights)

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
    fun replyInThreadOpensTheMessagesThread() {
        val calls = Calls()
        show(ready(message(1, "hello there", mine = false)), calls)
        rule.onNodeWithText("hello there").performTouchInput { longClick() }
        rule.onNodeWithText(MessageActionText.REPLY_IN_THREAD).performClick()
        assertEquals(listOf("m1"), calls.threads)
        rule.onNodeWithText(MessageActionText.REPLY_IN_THREAD).assertDoesNotExist()
    }

    @Test
    fun aReadOnlyChannelWhoseThreadsAreOpenStillOffersReplyInThread() {
        val readOnly = ComposerModel(ComposerAccess.Blocked("Only Moderator can post", BlockedKind.ReadOnly), canReplyInThread = true)
        show(ready(message(1, "hello there", mine = false)), Calls(), composer = readOnly)
        rule.onNodeWithText("hello there").performTouchInput { longClick() }
        rule.onNodeWithText(MessageActionText.REPLY_IN_THREAD).assertExists()
        rule.onNodeWithText(MessageActionText.REPLY).assertDoesNotExist()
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
    fun copyMessageLinkHandsOverTheMessageAndCloses() {
        val calls = Calls()
        show(ready(message(1, "link me", mine = false)), calls)
        rule.onNodeWithText("link me").performTouchInput { longClick() }
        rule.onNodeWithText(MessageActionText.COPY_LINK).performClick()
        assertEquals(listOf<String?>("m1"), calls.linked)
        rule.onNodeWithText(MessageActionText.COPY_LINK).assertDoesNotExist()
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
        rule.onNodeWithText(MessageActionText.CONFIRM_TITLE).assertExists()
        // Past the double-tap window, Delete answers the question.
        ShadowSystemClock.advanceBy(Duration.ofMillis(300))
        rule.onNodeWithText(MessageActionText.CONFIRM_DELETE).performClick()
        assertEquals(listOf("m2"), calls.deleted)
        rule.onNodeWithText(MessageActionText.CONFIRM_TITLE).assertDoesNotExist()
    }

    @Test
    fun aModeratorsRemovalAsksForAReasonAndSendsItTrimmed() {
        val calls = Calls()
        show(ready(message(1, "theirs", mine = false), rights = MessageRights(removeAny = true)), calls)
        rule.onNodeWithText("theirs").performTouchInput { longClick() }
        rule.onNodeWithText(MessageActionText.DELETE).performClick()
        rule.onNodeWithText(MessageActionText.REMOVAL_LINE).assertExists()
        rule.onNode(hasSetTextAction() and hasAnyAncestor(hasTestTag(ModerationText.REASON_TAG)), useUnmergedTree = true)
            .performTextInput("  spam links  ")
        ShadowSystemClock.advanceBy(Duration.ofMillis(300))
        rule.onNodeWithText(MessageActionText.CONFIRM_DELETE).performClick()
        assertEquals(listOf<Pair<String, String?>>("m1" to "spam links"), calls.removed)
        assertTrue("a removal is not the author's delete", calls.deleted.isEmpty())
    }

    @Test
    fun aRemovalWithNoReasonSendsNone() {
        val calls = Calls()
        show(ready(message(1, "theirs", mine = false), rights = MessageRights(removeAny = true)), calls)
        rule.onNodeWithText("theirs").performTouchInput { longClick() }
        rule.onNodeWithText(MessageActionText.DELETE).performClick()
        rule.onNodeWithText(MessageActionText.REMOVAL_LINE).assertExists()
        ShadowSystemClock.advanceBy(Duration.ofMillis(300))
        rule.onNodeWithText(MessageActionText.CONFIRM_DELETE).performClick()
        assertEquals(listOf<Pair<String, String?>>("m1" to null), calls.removed)
    }

    @Test
    fun theReadersOwnDeleteAsksNoReason() {
        show(ready(message(2, "mine", mine = true), rights = MessageRights(removeAny = true)), Calls())
        rule.onNodeWithText("mine").performTouchInput { longClick() }
        rule.onNodeWithText(MessageActionText.DELETE).performClick()
        rule.onNodeWithText(MessageActionText.REMOVAL_LINE).assertDoesNotExist()
        rule.onNodeWithTag(ModerationText.REASON_TAG, useUnmergedTree = true).assertDoesNotExist()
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
        val reactions = listOf(ReactionModel(thumbs, thumbs, "thumbs up", 3, mine = true), ReactionModel("❤️", "❤️", "heart", 1, mine = false))
        show(ready(message(1, "reacted", mine = false, reactions)), calls)
        rule.onNodeWithContentDescription("thumbs up reaction, 3").performClick()
        assertEquals(listOf("m1" to thumbs), calls.reacted)
        rule.onNodeWithContentDescription("heart reaction, 1").performTouchInput { longClick() }
        assertEquals(listOf("m1" to "❤️"), calls.people)
        // The chip's long press does not also open the message's actions.
        rule.onNodeWithText("Message from Ann").assertDoesNotExist()
        // The chip says it is the reader's.
        val state = rule.onNodeWithContentDescription("thumbs up reaction, 3").fetchSemanticsNode().config
        assertEquals(ToggleableState.On, state.getOrNull(SemanticsProperties.ToggleableState))
        assertEquals("You reacted", state.getOrNull(SemanticsProperties.StateDescription))
    }

    @Test
    fun aChipTheReaderMayNotPressSaysSoInsteadOfToggling() {
        val calls = Calls()
        val reactions = listOf(ReactionModel(thumbs, thumbs, "thumbs up", 3, mine = false), ReactionModel("❤️", "❤️", "heart", 1, mine = false))
        show(ready(message(1, "read only", mine = false, reactions), rights = MessageRights(canReact = false)), calls)
        rule.onNodeWithContentDescription("thumbs up reaction, 3").performClick()
        assertTrue("no toggle where the reader may not react", calls.reacted.isEmpty())
        assertEquals(1, calls.cannotReact)
        // Who reacted is still readable.
        rule.onNodeWithContentDescription("heart reaction, 1").performTouchInput { longClick() }
        assertEquals(listOf("m1" to "❤️"), calls.people)
    }

    @Test
    fun aBusyChipIgnoresTaps() {
        val calls = Calls()
        val busy = listOf(ReactionModel(thumbs, thumbs, "thumbs up", 1, mine = true, busy = true))
        show(ready(message(1, "busy", mine = false, busy)), calls)
        rule.onNodeWithContentDescription("thumbs up reaction, 1").performClick()
        assertTrue(calls.reacted.isEmpty())
        val state = rule.onNodeWithContentDescription("thumbs up reaction, 1").fetchSemanticsNode().config
        assertEquals(ToggleableState.On, state.getOrNull(SemanticsProperties.ToggleableState))
        assertEquals("You reacted, Busy", state.getOrNull(SemanticsProperties.StateDescription))
    }

    @Test
    fun aDoubleTapOnDeleteCannotAnswerTheQuestion() {
        val calls = Calls()
        show(ready(message(2, "mine", mine = true)), calls)
        rule.onNodeWithText("mine").performTouchInput { longClick() }
        rule.onNodeWithText(MessageActionText.DELETE).performClick()
        rule.onNodeWithText(MessageActionText.CONFIRM_TITLE).assertExists()
        // The second tap of a double tap lands inside the double-tap window: it is ignored.
        ShadowSystemClock.advanceBy(Duration.ofMillis(100))
        rule.onNodeWithText(MessageActionText.CONFIRM_DELETE).performClick()
        assertTrue("nothing deleted by the double tap", calls.deleted.isEmpty())
        rule.onNodeWithText(MessageActionText.CONFIRM_TITLE).assertExists()
        // Past the window, a tap answers the question.
        ShadowSystemClock.advanceBy(Duration.ofMillis(300))
        rule.onNodeWithText(MessageActionText.CONFIRM_DELETE).performClick()
        assertEquals(listOf("m2"), calls.deleted)
    }

    @Test
    fun aFailedRowsButtonsDoNotOpenTheActions() {
        val calls = Calls()
        val failed = message(4, "oops", mine = true).copy(id = null, state = MessageState.Failed("Not sent"), clientNonce = "n4")
        show(ready(failed), calls)
        rule.onNodeWithText(ChatKitText.RETRY).performTouchInput { longClick() }
        rule.onNodeWithText(MessageActionText.title("You")).assertDoesNotExist()
        rule.onNodeWithText(ChatKitText.DELETE).performTouchInput { longClick() }
        rule.onNodeWithText(MessageActionText.title("You")).assertDoesNotExist()
    }

    @Test
    fun moreReactionsIsDrawnOnlyWithEmojiData() {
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
