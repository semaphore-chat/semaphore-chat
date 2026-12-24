// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import androidx.activity.ComponentActivity
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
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
    fun aDeletedOriginalIsNotTappable() {
        show(message(QuoteItem("Bo", "", deleted = true)))
        rule.onNodeWithTag(ChatKitText.QUOTE_TAG).assertDoesNotExist()
    }
}
