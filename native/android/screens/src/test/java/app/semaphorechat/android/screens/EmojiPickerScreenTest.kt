// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import androidx.activity.ComponentActivity
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.assertIsFocused
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.onAllNodesWithContentDescription
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.requestFocus
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.kit.chat.AttachmentImages
import app.semaphorechat.android.kit.chat.ComposerText
import app.semaphorechat.android.kit.chat.EmojiPickerText
import app.semaphorechat.android.kit.chat.ImageLoad
import app.semaphorechat.android.kit.chat.LocalAttachmentImages
import app.semaphorechat.android.kit.chat.ChatPiece
import app.semaphorechat.android.kit.stories.STORY_THEMES
import app.semaphorechat.android.kit.stories.storyEmojiData
import kotlinx.coroutines.flow.MutableStateFlow
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/**
 * The emoji picker as the chat screen drives it: "More reactions" opens it in a sheet and a pick
 * toggles that reaction; the composer's emoji button opens a panel under the field and each pick
 * goes in at the caret, the panel staying open.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h800dp-xhdpi")
class EmojiPickerScreenTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private val message = ChatMessage(
        1, "m1", "u-ann", "Ann", 1_789_763_400_000L, listOf(ChatPiece("hello there")), copyText = "hello there",
    )

    private val reacted = mutableListOf<Pair<String, String>>()
    private var draft by mutableStateOf(TextFieldValue("hello world", TextRange(5)))

    private fun show(rights: MessageRights = MessageRights(), emoji: Boolean = true, blocked: Boolean = false) {
        rule.setContent {
            SemaphoreTheme(STORY_THEMES.first().palette) {
                KitRoot {
                    // Pictures stay loading: Robolectric has no bitmaps to draw them with (the stories do).
                    CompositionLocalProvider(LocalAttachmentImages provides AttachmentImages { _, _, _ -> MutableStateFlow(ImageLoad.Loading) }) {
                        ChatScreen(
                            ChatHeaderModel("general"),
                            ChatModel(face = ChatFace.Ready, messages = listOf(message), atStart = true, rights = rights),
                            ChatFormat.fixed(1_789_763_400_000L),
                            ChatActions(
                                onReact = { id, key -> reacted += id to key },
                                onDraftChange = { draft = it },
                            ),
                            draft = draft,
                            composer = if (blocked) ComposerModel(access = ComposerAccess.Blocked("You can't send messages in #general", BlockedKind.NoPermission)) else ComposerModel(),
                            emoji = if (emoji) storyEmojiData() else null,
                        )
                    }
                }
            }
        }
    }

    private fun openMoreReactions() {
        rule.onNodeWithText("hello there").performTouchInput { longClick() }
        rule.onNodeWithContentDescription(MessageActionText.MORE_REACTIONS).performClick()
    }

    /** The grid is searched off the main thread: wait for its first result. */
    private fun waitForEmoji(label: String) {
        rule.waitUntil(5_000) { rule.onAllNodesWithContentDescription(label).fetchSemanticsNodes().isNotEmpty() }
    }

    private fun waitForText(text: String) {
        rule.waitUntil(5_000) { rule.onAllNodesWithText(text).fetchSemanticsNodes().isNotEmpty() }
    }

    @Test
    fun moreReactionsOpensTheSheetAndAPickToggleThatReactionAndCloses() {
        show()
        openMoreReactions()
        // The actions sheet gave way to the picker.
        rule.onNodeWithText(MessageActionText.COPY).assertDoesNotExist()
        rule.onNodeWithText(EmojiPickerText.ADD_REACTION).assertExists()
        rule.onNodeWithContentDescription(EmojiPickerText.SEARCH).assertExists()
        waitForEmoji("grinning face")
        rule.onNodeWithContentDescription("grinning face").performClick()
        assertEquals(listOf("m1" to "😀"), reacted)
        rule.onNodeWithText(EmojiPickerText.ADD_REACTION).assertDoesNotExist()
    }

    @Test
    fun aCustomEmojiReactsWithItsCustomKey() {
        show()
        openMoreReactions()
        waitForEmoji("party_parrot")
        rule.onNodeWithContentDescription("party_parrot").performClick()
        assertEquals(listOf("m1" to "custom:e1"), reacted)
    }

    @Test
    fun theCommunitysEmojiComeFirstUnderTheirOwnHeading() {
        show()
        openMoreReactions()
        waitForText(EmojiPickerText.CUSTOM)
        rule.onNodeWithText(EmojiPickerText.CUSTOM).assertExists()
        rule.onNodeWithContentDescription("party_parrot").assertExists()
        // The categories are tabs, the first one selected by where the grid is.
        rule.onNodeWithContentDescription(EmojiPickerText.TABS).assertExists()
    }

    @Test
    fun searchAnswersAsTheReaderTypesAndAPickFromTheResultsReacts() {
        show()
        openMoreReactions()
        rule.onNodeWithContentDescription(EmojiPickerText.SEARCH).performTextInput("thumbs")
        waitForText("People & Body (1)")
        // The tabs give way to the matches, headed by the category and its count.
        rule.onNodeWithContentDescription(EmojiPickerText.TABS).assertDoesNotExist()
        rule.onNodeWithText("People & Body (1)").assertExists()
        rule.onNodeWithContentDescription("grinning face").assertDoesNotExist()
        rule.onNodeWithContentDescription("thumbs up").performClick()
        assertEquals(listOf("m1" to "👍"), reacted)
    }

    @Test
    fun nothingFoundSaysSo() {
        show()
        openMoreReactions()
        rule.onNodeWithContentDescription(EmojiPickerText.SEARCH).performTextInput("qqqqqq")
        waitForText(EmojiPickerText.EMPTY_TITLE)
        rule.onNodeWithText(EmojiPickerText.EMPTY_TITLE).assertExists()
        rule.onNodeWithText(EmojiPickerText.EMPTY_LINE).assertExists()
    }

    @Test
    fun withoutEmojiDataNeitherButtonIsDrawn() {
        show(emoji = false)
        rule.onNodeWithContentDescription(EmojiPickerText.ADD_EMOJI).assertDoesNotExist()
        rule.onNodeWithText("hello there").performTouchInput { longClick() }
        rule.onNodeWithContentDescription(MessageActionText.MORE_REACTIONS).assertDoesNotExist()
    }

    @Test
    fun aReaderWhoCannotReactGetsNoMoreReactions() {
        show(rights = MessageRights(canReact = false))
        rule.onNodeWithText("hello there").performTouchInput { longClick() }
        rule.onNodeWithText(MessageActionText.COPY).assertExists()
        rule.onNodeWithContentDescription(MessageActionText.MORE_REACTIONS).assertDoesNotExist()
    }

    @Test
    fun theComposersButtonOpensAPanelAndEachPickGoesInAtTheCaret() {
        show()
        rule.onNodeWithContentDescription(EmojiPickerText.ADD_EMOJI).performClick()
        rule.onNodeWithContentDescription(EmojiPickerText.SEARCH).assertExists()
        waitForEmoji("grinning face")
        rule.onNodeWithContentDescription("grinning face").performClick()
        assertEquals("hello😀 world", draft.text)
        // The panel stays open, and the caret moved past the first pick.
        waitForEmoji("party_parrot")
        rule.onNodeWithContentDescription("party_parrot").performClick()
        assertEquals("hello😀:party_parrot: world", draft.text)
        rule.onNodeWithContentDescription(EmojiPickerText.SEARCH).assertExists()
        assertTrue(reacted.isEmpty())
    }

    @Test
    fun theButtonAgainClosesThePanel() {
        show()
        rule.onNodeWithContentDescription(EmojiPickerText.ADD_EMOJI).performClick()
        rule.onNodeWithContentDescription(EmojiPickerText.SEARCH).assertExists()
        rule.onNodeWithContentDescription(EmojiPickerText.ADD_EMOJI).performClick()
        rule.onNodeWithContentDescription(EmojiPickerText.SEARCH).assertDoesNotExist()
    }

    @Test
    fun openingThePanelFocusesTheSearchAndClosingReturnsToTheMessageField() {
        show()
        rule.onNodeWithContentDescription(EmojiPickerText.ADD_EMOJI).performClick()
        rule.onNodeWithContentDescription(EmojiPickerText.SEARCH).assertIsFocused()
        rule.onNodeWithContentDescription(EmojiPickerText.ADD_EMOJI).performClick()
        rule.waitForIdle()
        rule.onNodeWithTag(ComposerText.FIELD_TAG).assertIsFocused()
        rule.onNodeWithContentDescription(EmojiPickerText.SEARCH).assertDoesNotExist()
    }

    @Test
    fun focusingTheMessageFieldClosesThePanel() {
        show()
        rule.onNodeWithContentDescription(EmojiPickerText.ADD_EMOJI).performClick()
        rule.onNodeWithContentDescription(EmojiPickerText.SEARCH).assertExists()
        rule.onNodeWithTag(ComposerText.FIELD_TAG).requestFocus()
        rule.waitForIdle()
        rule.onNodeWithContentDescription(EmojiPickerText.SEARCH).assertDoesNotExist()
        rule.onNodeWithTag(ComposerText.FIELD_TAG).assertIsFocused()
    }

    @Test
    fun noEmojiButtonWhereTheReaderCannotPost() {
        show(blocked = true)
        rule.onNodeWithContentDescription(EmojiPickerText.ADD_EMOJI).assertDoesNotExist()
    }
}
