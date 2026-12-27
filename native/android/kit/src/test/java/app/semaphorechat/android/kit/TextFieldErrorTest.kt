// Semaphore Chat's Android kit. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.kit

import androidx.activity.ComponentActivity
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithText
import app.semaphorechat.android.kit.stories.STORY_THEMES
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** A field's error is a polite live region, so TalkBack says one that arrives on its own; the helper isn't. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class TextFieldErrorTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    @Test
    fun theErrorIsAPoliteLiveRegionAndTheHelperIsNot() {
        var error by mutableStateOf<String?>(null)
        rule.setContent {
            SemaphoreTheme(palette = STORY_THEMES.first().palette) {
                KitRoot { TextField("gaming", {}, "Name", helper = "Some help", error = error) }
            }
        }
        rule.onNodeWithText("Some help").assert(SemanticsMatcher.keyNotDefined(SemanticsProperties.LiveRegion))
        error = "That name is taken"
        rule.onNodeWithText("That name is taken")
            .assert(SemanticsMatcher.expectValue(SemanticsProperties.LiveRegion, LiveRegionMode.Polite))
    }
}
