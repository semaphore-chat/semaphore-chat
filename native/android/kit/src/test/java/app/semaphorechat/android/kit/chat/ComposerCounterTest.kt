// Semaphore Chat's Android Compose kit. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.kit.chat

import androidx.activity.ComponentActivity
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.text.input.TextFieldValue
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.kit.stories.STORY_THEMES
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** The composer's counter near the server's limit: shown only when given, and spoken. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h800dp-xhdpi")
class ComposerCounterTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private fun field(counter: Int?, canSend: Boolean = true) = rule.setContent {
        SemaphoreTheme(STORY_THEMES.first().palette) {
            KitRoot { ComposerField(TextFieldValue("words"), {}, "Message", maxLines = 2, canSend = canSend, onSend = {}, counter = counter) }
        }
    }

    @Test
    fun overTheLimitItIsSpokenAndSendIsOff() {
        field(counter = -27, canSend = false)
        rule.onNodeWithTag(ComposerText.COUNTER_TAG, useUnmergedTree = true)
            .assert(SemanticsMatcher.expectValue(SemanticsProperties.ContentDescription, listOf("27 characters over the limit")))
        rule.onNodeWithContentDescription(ComposerText.SEND).assertIsNotEnabled()
    }

    @Test
    fun withoutACountThereIsNoCounter() {
        field(counter = null)
        rule.onNodeWithTag(ComposerText.COUNTER_TAG, useUnmergedTree = true).assertDoesNotExist()
    }

    @Test
    fun theWordsSayWhatIsLeftOrOver() {
        assertEquals("212 characters left", ComposerText.counterSpoken(212))
        assertEquals("1 character left", ComposerText.counterSpoken(1))
        assertEquals("0 characters left", ComposerText.counterSpoken(0))
        assertEquals("1 character over the limit", ComposerText.counterSpoken(-1))
        assertEquals("1204 characters over the limit", ComposerText.counterSpoken(-1204))
    }
}
