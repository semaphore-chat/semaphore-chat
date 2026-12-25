// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import androidx.activity.ComponentActivity
import androidx.compose.foundation.layout.Column
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.kit.stories.STORY_THEMES
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** The pre-join sheet's people: the marks we know of before joining, read with the person's name. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h800dp-xhdpi")
class PrejoinSheetTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private fun show(vararg people: PrejoinPerson) {
        rule.setContent {
            SemaphoreTheme(STORY_THEMES.first().palette) {
                KitRoot { Column { PrejoinContent(PrejoinModel("Lounge", people.toList(), JoinMode.Full), onJoin = {}) } }
            }
        }
    }

    /** The marks read with [name], on its own node (the merged tree, as TalkBack stops on it). */
    private fun marksOf(name: String): List<String> =
        rule.onNodeWithText(name).fetchSemanticsNode().config.getOrElse(SemanticsProperties.ContentDescription) { emptyList() }
            .filter { it == VoiceMarkText.SERVER_MUTED || it == VoiceMarkText.DEAFENED || it == VoiceMarkText.MUTED }

    @Test
    fun yourOwnRowSaysYou() {
        show(PrejoinPerson("sam", "Sam"), PrejoinPerson("ivan", "Ivan", you = true))
        rule.onNodeWithText("Ivan (you)").assertExists()
        rule.onNodeWithText("Sam").assertExists()
    }

    @Test
    fun eachPersonIsReadWithTheirOwnMarks() {
        show(
            PrejoinPerson("priya", "Priya", deafened = true),
            PrejoinPerson("sam", "Sam", serverMuted = true),
            PrejoinPerson("noor", "Noor", deafened = true, serverMuted = true),
            PrejoinPerson("ivan", "Ivan"),
        )
        assertEquals(listOf(VoiceMarkText.DEAFENED), marksOf("Priya"))
        assertEquals(listOf(VoiceMarkText.SERVER_MUTED), marksOf("Sam"))
        assertEquals(listOf(VoiceMarkText.SERVER_MUTED, VoiceMarkText.DEAFENED), marksOf("Noor"))
        assertEquals(emptyList<String>(), marksOf("Ivan"))
        // Someone's own mute is not known from outside the call.
        rule.onNodeWithContentDescription(VoiceMarkText.MUTED, useUnmergedTree = true).assertDoesNotExist()
    }
}
