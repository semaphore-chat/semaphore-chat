// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import androidx.activity.ComponentActivity
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.test.assertIsFocused
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.unit.dp
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.chat.ChatPiece
import app.semaphorechat.android.kit.chat.ComposerText
import app.semaphorechat.android.kit.layout.PhonePane
import app.semaphorechat.android.kit.stories.STORY_THEMES
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/**
 * Unfolding and folding inside one composition (MainActivity handles the size change itself), with
 * the real [ChatScreen] and its [Overlay] in the Lounge's centre. Moving the centre with
 * movableContentOf crashed here on Compose runtime 1.8 ("Missed recording an endGroup",
 * b/409439507), and the composer lost its focus: the centre must stay where it is composed.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w1280dp-h800dp-xhdpi")
class LoungeUnfoldTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private var width by mutableStateOf(PHONE)

    private fun show(messages: List<ChatMessage>, actionsFor: Long? = null) {
        val chat = ChatModel(ChatFace.Ready, messages, atStart = true)
        val format = ChatFormat.fixed(NOW)
        val actions = ChatActions()
        rule.setContent {
            SemaphoreTheme(STORY_THEMES.first().palette) {
                Box(Modifier.size(width.dp, 700.dp)) {
                    KitRoot {
                        LoungeLayout(
                            communities = Load.Ready(listOf(CommunitySummary("c1", "Lumen Studio"))),
                            current = "c1",
                            inboxCurrent = false,
                            inboxCount = 0,
                            allOpen = false,
                            sheetQuery = "",
                            onSheetQuery = {},
                            onOpenCommunity = {},
                            onOpenInbox = {},
                            onOpenAll = {},
                            onCloseAll = {},
                            leftLabel = LoungePaneText.CHANNELS,
                            left = { Text("the channel list") },
                            centre = { ChatScreen(ChatHeaderModel("design"), chat, format, actions, initialActionsFor = actionsFor) },
                            onRetry = {},
                            phonePane = PhonePane.Centre,
                        )
                    }
                }
            }
        }
        rule.waitForIdle()
    }

    private fun resize(to: Int) {
        rule.runOnIdle { width = to }
        rule.waitForIdle()
    }

    private val message = ChatMessage(1, "m-1", "u-ann", "Ann", NOW, listOf(ChatPiece("hello there")), copyText = "hello there")

    @Test
    fun theComposerKeepsItsFocusAcrossEveryUnfoldAndFold() {
        show(listOf(message))
        rule.onNodeWithTag(ComposerText.FIELD_TAG).performClick()
        rule.onNodeWithTag(ComposerText.FIELD_TAG).assertIsFocused()
        for (to in listOf(COMPACT, PHONE, WIDE, PHONE)) {
            resize(to)
            rule.onNodeWithText("hello there").assertExists()
            rule.onNodeWithTag(ComposerText.FIELD_TAG).assertIsFocused()
        }
    }

    @Test
    fun anOpenMessageMenuStaysOpenAcrossAnUnfoldAndAFold() {
        show(listOf(message), actionsFor = 1)
        for (to in listOf(COMPACT, PHONE)) {
            resize(to)
            rule.onNodeWithText(MessageActionText.title("Ann")).assertExists()
        }
    }

    private companion object {
        const val NOW = 1_789_763_400_000L
        const val PHONE = 392
        const val COMPACT = 800
        const val WIDE = 1250
    }
}
