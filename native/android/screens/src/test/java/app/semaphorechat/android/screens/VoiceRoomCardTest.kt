// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import androidx.activity.ComponentActivity
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTouchInput
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.kit.stories.STORY_THEMES
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** Who is in a voice room on the community home: their marks, and what a press on a person does. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h800dp-xhdpi")
class VoiceRoomCardTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private val log = mutableListOf<String>()
    private val sam = PersonItem("sam", "Sam", muted = true)
    private val noor = PersonItem("noor", "Noor", serverMuted = true, deafened = true)
    private val ivan = PersonItem("ivan", "Ivan")

    private fun show(room: VoiceRoomItem) {
        rule.setContent {
            SemaphoreTheme(STORY_THEMES.first().palette) {
                KitRoot {
                    VoiceRoomCard(room, onWatchLive = { log += "watch $it" }, onOpenPerson = { log += "profile $it" })
                }
            }
        }
    }

    @Test
    fun everyoneIsNamedWithTheirMarks() {
        show(VoiceRoomItem("v", "Lounge", listOf(sam, noor, ivan)))
        rule.onNodeWithText("Ivan").assertExists()
        rule.onNodeWithContentDescription(VoiceMarkText.MUTED, useUnmergedTree = true).assertExists()
        rule.onNodeWithContentDescription(VoiceMarkText.SERVER_MUTED, useUnmergedTree = true).assertExists()
        rule.onNodeWithContentDescription(VoiceMarkText.DEAFENED, useUnmergedTree = true).assertExists()
    }

    @Test
    fun aPressOpensTheProfileAndOnSomeoneLiveTheShare() {
        show(VoiceRoomItem("v", "Lounge", listOf(sam, ivan), live = listOf(sam)))
        rule.onNodeWithText("Ivan").performClick()
        rule.onNodeWithText("Sam").performClick()
        rule.onNodeWithText("Sam").performTouchInput { longClick() }
        assertEquals(listOf("profile ivan", "watch sam", "profile sam"), log)
    }

    @Test
    fun anEmptyRoomSaysSo() {
        show(VoiceRoomItem("v", "Standup"))
        rule.onNodeWithText(LoungeText.NOBODY_HERE).assertExists()
    }
}
