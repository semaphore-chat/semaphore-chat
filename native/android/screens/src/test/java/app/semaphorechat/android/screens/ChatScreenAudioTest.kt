// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import androidx.activity.ComponentActivity
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performSemanticsAction
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.kit.chat.AudioPhase
import app.semaphorechat.android.kit.chat.AudioPlayback
import app.semaphorechat.android.kit.chat.AudioText
import app.semaphorechat.android.kit.stories.STORY_THEMES
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** An audio attachment draws the inline player (#1176) and drives the app's one player by its file. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h800dp-xhdpi")
class ChatScreenAudioTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private val now = 1_789_763_400_000L
    private val sound = AttachmentModel("f-audio", "theme.ogg", "audio/ogg", 640_000, AttachmentLook.File)
    private val pdf = AttachmentModel("f-pdf", "brief.pdf", "application/pdf", 1_250_000, AttachmentLook.File)
    private val chat = ChatModel(
        face = ChatFace.Ready,
        messages = listOf(ChatMessage(1, "m1", "u-sam", "Sam", now, emptyList(), attachments = listOf(sound, pdf))),
        atStart = true,
    )

    private fun show(audio: AudioPlayback, actions: ChatActions = ChatActions()) = rule.setContent {
        SemaphoreTheme(STORY_THEMES.first().palette) {
            KitRoot { ChatScreen(ChatHeaderModel("general"), chat, ChatFormat.fixed(now), actions, audio = audio) }
        }
    }

    @Test
    fun theRowPlaysPausesAndSeeksItsOwnFile() {
        val played = mutableListOf<String>()
        val seeks = mutableListOf<Pair<String, Long>>()
        show(
            AudioPlayback("f-audio", AudioPhase.Playing, 42_000, 185_000),
            ChatActions(onAudioPlayPause = { played += it }, onAudioSeek = { id, ms -> seeks += id to ms }),
        )
        rule.onNodeWithContentDescription(AudioText.pause("theme.ogg")).performClick()
        assertEquals(listOf("f-audio"), played)
        rule.onNodeWithContentDescription(AudioText.seek("theme.ogg"))
            .performSemanticsAction(SemanticsActions.SetProgress) { it(60_000f) }
        assertEquals(listOf("f-audio" to 60_000L), seeks)
    }

    @Test
    fun anAudioAttachmentIsAPlayerRowAndAFileStaysAFileCard() {
        val opened = mutableListOf<String>()
        show(AudioPlayback(), ChatActions(onOpenAttachment = { opened += it.fileId }))
        rule.onNodeWithText("theme.ogg").assertIsDisplayed()
        rule.onNodeWithContentDescription(AudioText.play("theme.ogg")).assertIsDisplayed()
        // A sound plays in its row; a tap on it hands nothing to another app.
        rule.onNodeWithText("theme.ogg").performClick()
        assertEquals(emptyList<String>(), opened)
        rule.onNodeWithText("brief.pdf").performClick()
        assertEquals(listOf("f-pdf"), opened)
    }
}
