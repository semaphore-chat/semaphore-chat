// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import androidx.activity.ComponentActivity
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTouchInput
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.kit.chat.ChatKitText
import app.semaphorechat.android.kit.chat.ChatPiece
import app.semaphorechat.android.kit.stories.STORY_THEMES
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** A message's marks in the chat: the integration's tag, the pin, who removed it, the last reply and the quote. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h800dp-xhdpi")
class ChatScreenMessageFactsTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private val now = 1_789_763_400_000L

    private fun message(quote: QuoteItem? = null) =
        ChatMessage(1, "m1", "u-ann", "Ann", now, listOf(ChatPiece("hello")), replyTo = quote)

    private fun show(message: ChatMessage, actions: ChatActions = ChatActions()) = rule.setContent {
        SemaphoreTheme(STORY_THEMES.first().palette) {
            KitRoot {
                ChatScreen(
                    ChatHeaderModel("general"),
                    ChatModel(face = ChatFace.Ready, messages = listOf(message), atStart = true),
                    ChatFormat.fixed(now),
                    actions,
                )
            }
        }
    }

    @Test
    fun anIntegrationsPostIsTaggedAndItsNameOpensNoProfile() {
        show(message().copy(author = "CI", authorId = "w1", webhook = true))
        rule.onNodeWithText(ChatKitText.APP_TAG).assertExists()
        rule.onNodeWithTag(ChatKitText.AUTHOR_TAG, useUnmergedTree = true).assertDoesNotExist()
    }

    @Test
    fun aPinnedMessageSaysSo() {
        show(message().copy(pinned = true))
        rule.onNodeWithContentDescription(ChatKitText.PINNED).assertExists()
    }

    @Test
    fun aRemovedMessageSaysWhoAndAThreadWhenItWasLastAnswered() {
        show(message().copy(removed = true, removedBy = "Removed by Mo: spam", replyCount = 2, lastReplyAtMs = now - 300_000))
        rule.onNodeWithText("Removed by Mo: spam").assertExists()
        rule.onNodeWithText("Last reply 5 minutes ago").assertExists()
    }

    @Test
    fun aQuoteGoesToItsOriginal() {
        val opened = mutableListOf<String>()
        show(message(QuoteItem("Bo", "the plan", messageId = "m0")), ChatActions(onOpenQuote = { opened += it }))
        rule.onNodeWithTag(ChatKitText.QUOTE_TAG).performClick()
        assertEquals(listOf("m0"), opened)
    }

    @Test
    fun selectTextShowsTheWordsInASheet() {
        show(message().copy(copyText = "hello there"))
        // The words themselves: the row's merged node has its middle on a tile.
        rule.onNodeWithText("hello", useUnmergedTree = true).performTouchInput { longClick() }
        rule.onNodeWithText(MessageActionText.SELECT).performScrollTo().performClick()
        rule.onNodeWithText("hello there").assertExists()
    }

    @Test
    fun aFileIsSavedFromItsTileAndFromTheMessagesActions() {
        val saved = mutableListOf<String>()
        val notes = AttachmentModel("f-2", "notes.pdf", "application/pdf", 2000, AttachmentLook.File)
        val photo = AttachmentModel("f-1", "sunset.png", "image/png", 1000, AttachmentLook.Image)
        show(message().copy(attachments = listOf(photo, notes)), ChatActions(onSaveAttachment = { saved += it.fileId }))
        rule.onNodeWithContentDescription("Save notes.pdf").performClick()
        // The words themselves: the row's merged node has its middle on a tile.
        rule.onNodeWithText("hello", useUnmergedTree = true).performTouchInput { longClick() }
        // One file (the picture is saved from the viewer): the row needs no name.
        rule.onNodeWithText(MessageActionText.SAVE_FILE).performScrollTo().performClick()
        assertEquals(listOf("f-2", "f-2"), saved)
    }

    @Test
    fun aDeletedOriginalIsNotTappable() {
        show(message(QuoteItem("Bo", "", deleted = true)))
        rule.onNodeWithTag(ChatKitText.QUOTE_TAG).assertDoesNotExist()
    }
}
