// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import androidx.activity.ComponentActivity
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.junit4.StateRestorationTester
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTouchInput
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.kit.chat.ChatPiece
import app.semaphorechat.android.kit.stories.STORY_THEMES
import org.junit.Assert.assertEquals
import java.time.Duration
import org.robolectric.shadows.ShadowSystemClock
import app.semaphorechat.android.kit.stories.storyEmojiData
import app.semaphorechat.android.kit.chat.EmojiPickerText
import androidx.compose.ui.test.onNodeWithContentDescription
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/**
 * What is open over a message (its actions, "Delete message?", the reaction picker, "Select text")
 * after process death: row keys start over in the new process, so the message is found by its id
 * (or an unsent one's local id), never by its key.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h800dp-xhdpi")
class ChatRestoreTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private val now = 1_789_763_400_000L
    private var messages by mutableStateOf(emptyList<ChatMessage>())
    private var face by mutableStateOf<ChatFace>(ChatFace.Ready)
    private val deleted = mutableListOf<String>()
    private val restoration = StateRestorationTester(rule)

    private fun message(key: Long, id: String?, words: String, nonce: String? = null) = ChatMessage(
        key, id, "u-ann", "Ann", now, listOf(ChatPiece(words)),
        state = if (id == null) MessageState.Failed("Not sent") else MessageState.Sent,
        clientNonce = nonce,
        copyText = words,
    )

    private fun open(on: ChatMessage) {
        messages = listOf(on)
        val emoji = storyEmojiData()
        restoration.setContent {
            SemaphoreTheme(STORY_THEMES.first().palette) {
                KitRoot {
                    ChatScreen(
                        ChatHeaderModel("general"),
                        ChatModel(face = face, messages = messages, atStart = true),
                        ChatFormat.fixed(now),
                        ChatActions(onDelete = { deleted += it }),
                        emoji = emoji,
                    )
                }
            }
        }
    }

    private fun selectText(on: ChatMessage) {
        open(on)
        rule.onNodeWithText(on.copyText).performTouchInput { longClick() }
        rule.onNodeWithText(MessageActionText.SELECT).performScrollTo().performClick()
        rule.onNodeWithText(MessageActionText.SELECT).assertExists()
    }

    /** How often [words] are on screen: in the list, and once more in the open sheet. */
    private fun shown(words: String) = rule.onAllNodesWithText(words).fetchSemanticsNodes().size

    private fun restoreWith(vararg after: ChatMessage) {
        messages = after.toList()
        restoration.emulateSavedInstanceStateRestore()
        rule.waitForIdle()
    }

    @Test
    fun theSameMessageComesBackUnderANewKey() {
        selectText(message(1, "m1", "mine"))
        restoreWith(message(1, "m2", "other"), message(2, "m1", "mine"))
        rule.onNodeWithText(MessageActionText.SELECT).assertExists()
        assertEquals(2, shown("mine"))
        assertEquals(1, shown("other"))
    }

    @Test
    fun aMissingMessageLeavesTheSheetClosedEvenWithItsOldKeyTaken() {
        selectText(message(1, "m1", "mine"))
        restoreWith(message(1, "m2", "other"))
        rule.onNodeWithText(MessageActionText.SELECT).assertDoesNotExist()
        assertEquals(1, shown("other"))
        // Dropped, not waiting for the message to turn up later.
        messages = listOf(message(2, "m1", "mine"))
        rule.waitForIdle()
        rule.onNodeWithText(MessageActionText.SELECT).assertDoesNotExist()
    }

    @Test
    fun anUnsentMessageIsNamedByItsLocalId() {
        selectText(message(1, null, "mine", nonce = "n1"))
        restoreWith(message(1, null, "other", nonce = "n2"), message(2, null, "mine", nonce = "n1"))
        assertEquals(2, shown("mine"))
        assertEquals(1, shown("other"))
    }

    private fun mine(key: Long, id: String, words: String) = message(key, id, words).copy(mine = true)

    private fun askToDelete() {
        open(mine(1, "m1", "mine"))
        rule.onNodeWithText("mine").performTouchInput { longClick() }
        rule.onNodeWithText(MessageActionText.DELETE).performScrollTo().performClick()
        rule.onNodeWithText(MessageActionText.CONFIRM_TITLE).assertExists()
    }

    private fun answerDelete() {
        ShadowSystemClock.advanceBy(Duration.ofMillis(300))
        rule.onNodeWithText(MessageActionText.CONFIRM_DELETE).performClick()
    }

    @Test
    fun theDeleteQuestionNamesTheSameMessage() {
        askToDelete()
        restoreWith(mine(1, "m2", "other"), mine(2, "m1", "mine"))
        answerDelete()
        assertEquals(listOf("m1"), deleted)
    }

    @Test
    fun theDeleteQuestionWaitsForTheListToLoad() {
        askToDelete()
        face = ChatFace.Loading
        restoreWith()
        messages = listOf(mine(1, "m2", "other"), mine(2, "m1", "mine"))
        face = ChatFace.Ready
        rule.waitForIdle()
        answerDelete()
        assertEquals(listOf("m1"), deleted)
    }

    @Test
    fun theDeleteQuestionIsClosedWithItsMessageGone() {
        askToDelete()
        restoreWith(mine(1, "m2", "other"))
        rule.onNodeWithText(MessageActionText.CONFIRM_TITLE).assertDoesNotExist()
        rule.onNodeWithText(MessageActionText.DELETE).assertDoesNotExist()
        // The question went with it: the next message opens on its actions.
        rule.onNodeWithText("other").performTouchInput { longClick() }
        rule.onNodeWithText(MessageActionText.DELETE).assertExists()
        rule.onNodeWithText(MessageActionText.CONFIRM_TITLE).assertDoesNotExist()
    }

    private fun openReactionPicker() {
        open(message(1, "m1", "mine"))
        rule.onNodeWithText("mine").performTouchInput { longClick() }
        rule.onNodeWithContentDescription(MessageActionText.MORE_REACTIONS).performClick()
        rule.onNodeWithText(EmojiPickerText.ADD_REACTION).assertExists()
    }

    @Test
    fun theReactionPickerComesBackForTheSameMessage() {
        openReactionPicker()
        restoreWith(message(1, "m2", "other"), message(2, "m1", "mine"))
        rule.onNodeWithText(EmojiPickerText.ADD_REACTION).assertExists()
    }

    @Test
    fun theReactionPickerIsClosedWithItsMessageGone() {
        openReactionPicker()
        restoreWith(message(1, "m2", "other"))
        rule.onNodeWithText(EmojiPickerText.ADD_REACTION).assertDoesNotExist()
    }
}
