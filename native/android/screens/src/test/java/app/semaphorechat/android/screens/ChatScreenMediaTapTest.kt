// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import androidx.activity.ComponentActivity
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.kit.stories.STORY_THEMES
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/**
 * A tap on a picture or video opens the viewer over the message's media (its pictures and videos,
 * in order, the files left out) at the one tapped; a file still opens as a file; and without a
 * viewer a picture opens as a file too.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h800dp-xhdpi")
class ChatScreenMediaTapTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private val photo = AttachmentModel("f-1", "sunset.png", "image/png", 1000, AttachmentLook.Image)
    private val notes = AttachmentModel("f-2", "notes.pdf", "application/pdf", 2000, AttachmentLook.File)
    private val clip = AttachmentModel("f-3", "launch.mp4", "video/mp4", 3000, AttachmentLook.Video)

    private val chat = ChatModel(
        face = ChatFace.Ready,
        messages = listOf(
            ChatMessage(1, "m1", "u-ann", "Ann", 1_789_763_400_000L, emptyList(), attachments = listOf(photo, notes, clip)),
        ),
        atStart = true,
    )

    private fun show(actions: ChatActions) = rule.setContent {
        SemaphoreTheme(STORY_THEMES.first().palette) {
            KitRoot { ChatScreen(ChatHeaderModel("general"), chat, ChatFormat.fixed(1_789_763_400_000L), actions) }
        }
    }

    @Test
    fun aVideoOpensTheViewerOverTheMessagesMediaAndAFileOpensAsAFile() {
        val viewed = mutableListOf<Pair<List<String>, Int>>()
        val opened = mutableListOf<String>()
        show(
            ChatActions(
                onOpenMedia = { media, index -> viewed += media.map { it.fileId } to index },
                onOpenAttachment = { opened += it.fileId },
            ),
        )
        rule.onNodeWithText("launch.mp4").performClick()
        assertEquals(listOf(listOf("f-1", "f-3") to 1), viewed)
        rule.onNodeWithText("notes.pdf").performClick()
        assertEquals(listOf("f-2"), opened)
    }

    @Test
    fun withoutAViewerAPictureOpensAsAFile() {
        val opened = mutableListOf<String>()
        show(ChatActions(onOpenAttachment = { opened += it.fileId }))
        rule.onNodeWithText("sunset.png").performClick()
        assertEquals(listOf("f-1"), opened)
    }
}
