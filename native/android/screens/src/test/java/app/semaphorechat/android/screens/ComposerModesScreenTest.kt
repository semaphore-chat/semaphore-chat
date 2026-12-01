// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import androidx.activity.ComponentActivity
import androidx.activity.compose.BackHandler
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performKeyInput
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.pressKey
import androidx.compose.ui.test.requestFocus
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.kit.chat.AttachmentText
import app.semaphorechat.android.kit.chat.ChatPiece
import app.semaphorechat.android.kit.chat.ComposerText
import app.semaphorechat.android.kit.chat.EmojiPickerText
import app.semaphorechat.android.kit.stories.STORY_THEMES
import app.semaphorechat.android.kit.stories.storyEmojiData
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/**
 * Reply and Edit on the chat screen: the sheet offers them, the composer's bar shows the mode and
 * its X ends it, Save stands in for Send while editing, and Back and Escape end the mode only
 * after a sheet or the emoji panel.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h800dp-xhdpi")
class ComposerModesScreenTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private fun message(key: Long, words: String, mine: Boolean) = ChatMessage(
        key, "m$key", if (mine) "u-me" else "u-ann", if (mine) "You" else "Ann", 1_789_763_400_000L,
        listOf(ChatPiece(words)), mine = mine, copyText = words,
    )

    private class Calls {
        val replied = mutableListOf<String?>()
        val edited = mutableListOf<String?>()
        var cancelled = 0
        var editEnded = 0
        var sent = 0
        var back = 0
    }

    private val chat = ChatModel(
        face = ChatFace.Ready,
        messages = listOf(message(1, "hello there", mine = false), message(2, "my words", mine = true)),
        atStart = true,
    )

    private fun show(mode: ComposerMode, calls: Calls, draft: String = "", emojiPanel: Boolean = false) {
        rule.setContent {
            SemaphoreTheme(STORY_THEMES.first().palette) {
                KitRoot {
                    // The activity's Back handler, behind the screen's: with no mode and no panel
                    // open, Back leaves the screen.
                    BackHandler { calls.back++ }
                    ChatScreen(
                        ChatHeaderModel("general"),
                        chat,
                        ChatFormat.fixed(1_789_763_400_000L),
                        ChatActions(
                            onBack = { calls.back++ },
                            onSend = { calls.sent++ },
                            onReply = { calls.replied += it.id },
                            onEdit = { calls.edited += it.id },
                            onCancelMode = { calls.cancelled++ },
                            onEditEnded = { calls.editEnded++ },
                        ),
                        draft = TextFieldValue(draft, TextRange(draft.length)),
                        composer = ComposerModel(mode = mode),
                        emoji = storyEmojiData(),
                        initialEmojiPanel = emojiPanel,
                    )
                }
            }
        }
    }

    private fun back() {
        rule.runOnUiThread { rule.activity.onBackPressedDispatcher.onBackPressed() }
        rule.waitForIdle()
    }

    @Test
    fun theSheetOffersReplyOnAnyMessageAndEditOnYourOwn() {
        val calls = Calls()
        show(ComposerMode.Normal, calls)
        rule.onNodeWithText("hello there").performTouchInput { longClick() }
        rule.onNodeWithText(MessageActionText.EDIT).assertDoesNotExist()
        rule.onNodeWithText(MessageActionText.REPLY).performClick()
        assertEquals(listOf<String?>("m1"), calls.replied)
        rule.onNodeWithText("Message from Ann").assertDoesNotExist()
        rule.onNodeWithText("my words").performTouchInput { longClick() }
        rule.onNodeWithText(MessageActionText.EDIT).performClick()
        assertEquals(listOf<String?>("m2"), calls.edited)
    }

    @Test
    fun theReplyBarNamesTheMessageAndItsXEndsTheReply() {
        val calls = Calls()
        show(ComposerMode.Replying("m1", "Ann", "hello there"), calls)
        rule.onNodeWithText(ComposerText.replyingTo("Ann")).assertExists()
        rule.onNodeWithContentDescription(ComposerText.SEND).assertExists()
        rule.onNodeWithContentDescription(ComposerText.CANCEL_REPLY).performClick()
        assertEquals(1, calls.cancelled)
    }

    @Test
    fun editingShowsSaveAndNoAttachButton() {
        val calls = Calls()
        show(ComposerMode.Editing("m2"), calls, draft = "my words changed")
        rule.onNodeWithText(ComposerText.EDITING).assertExists()
        rule.onNodeWithContentDescription(ComposerText.SEND).assertDoesNotExist()
        rule.onNodeWithContentDescription(AttachmentText.ATTACH).assertDoesNotExist()
        rule.onNodeWithContentDescription(ComposerText.SAVE).assertIsEnabled().performClick()
        assertEquals(1, calls.sent)
    }

    @Test
    fun aBlankEditCanBeSavedOnlyWithAttachments() {
        show(ComposerMode.Editing("m2"), Calls())
        rule.onNodeWithContentDescription(ComposerText.SAVE).assertIsNotEnabled()
        rule.onNodeWithTag(ComposerText.FIELD_TAG).assertExists()
    }

    @Test
    fun aBlankEditWithAttachmentsCanBeSaved() {
        show(ComposerMode.Editing("m2", allowBlank = true), Calls())
        rule.onNodeWithContentDescription(ComposerText.SAVE).assertIsEnabled()
    }

    @Test
    fun anEditOfAMessageThatWentEnds() {
        val calls = Calls()
        show(ComposerMode.Editing("m-gone"), calls, draft = "x")
        rule.waitForIdle()
        assertEquals(1, calls.cancelled)
        assertEquals("the chat says the message is gone", 1, calls.editEnded)
    }

    @Test
    fun backClosesTheEmojiPanelThenEndsTheModeThenLeaves() {
        val calls = Calls()
        show(ComposerMode.Replying("m1", "Ann", "hello there"), calls, emojiPanel = true)
        rule.onNodeWithTag(EmojiPickerText.PANEL_TAG).assertExists()
        back()
        rule.onNodeWithTag(EmojiPickerText.PANEL_TAG).assertDoesNotExist()
        assertEquals("the panel first", 0, calls.cancelled)
        back()
        assertEquals(1, calls.cancelled)
        assertEquals("the mode is still shown here (a fixed model), so Back keeps ending it", 0, calls.back)
    }

    @Test
    fun backClosesASheetBeforeTheMode() {
        val calls = Calls()
        show(ComposerMode.Editing("m2"), calls, draft = "my words")
        rule.onNodeWithText("hello there").performTouchInput { longClick() }
        rule.onNodeWithText("Message from Ann").assertExists()
        back()
        rule.onNodeWithText("Message from Ann").assertDoesNotExist()
        assertEquals(0, calls.cancelled)
        back()
        assertEquals(1, calls.cancelled)
    }

    @Test
    fun withNoModeBackLeavesTheScreen() {
        val calls = Calls()
        show(ComposerMode.Normal, calls)
        back()
        assertEquals(0, calls.cancelled)
        assertEquals("with no mode and no panel, Back is the activity's", 1, calls.back)
    }

    @OptIn(ExperimentalTestApi::class)
    @Test
    fun escapeClosesTheEmojiPanelBeforeTheMode() {
        val calls = Calls()
        show(ComposerMode.Replying("m1", "Ann", "hello there"), calls, draft = "hi", emojiPanel = true)
        rule.onNodeWithTag(EmojiPickerText.PANEL_TAG).assertExists()
        // The panel's search has the focus while the panel is open (the composer's field closes it
        // when it takes focus), so Escape is pressed there; the panel still closes before the mode.
        rule.onNodeWithContentDescription(EmojiPickerText.SEARCH).requestFocus()
        rule.onNodeWithContentDescription(EmojiPickerText.SEARCH).performKeyInput { pressKey(Key.Escape) }
        rule.onNodeWithTag(EmojiPickerText.PANEL_TAG).assertDoesNotExist()
        assertEquals("the panel first, the mode after", 0, calls.cancelled)
    }

    @OptIn(ExperimentalTestApi::class)
    @Test
    fun escapeEndsTheMode() {
        val calls = Calls()
        show(ComposerMode.Replying("m1", "Ann", "hello there"), calls, draft = "hi")
        rule.onNodeWithTag(ComposerText.FIELD_TAG).requestFocus()
        rule.onNodeWithTag(ComposerText.FIELD_TAG).performKeyInput { pressKey(Key.Escape) }
        assertEquals(1, calls.cancelled)
    }
}
