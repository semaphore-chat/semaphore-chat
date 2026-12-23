// Semaphore Chat's Android kit. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.kit

import androidx.activity.ComponentActivity
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.junit4.StateRestorationTester
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performTextReplacement
import app.semaphorechat.android.kit.stories.STORY_THEMES
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** The colour field's hex text: what it sends, what it reports, what it keeps. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h800dp-xhdpi")
class ColourFieldTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private var value by mutableStateOf<String?>("#ff8fb8")
    private val sent = mutableListOf<String?>()
    private var invalid = false

    @Composable
    private fun Field() {
        SemaphoreTheme(STORY_THEMES.first().palette) {
            KitRoot {
                ColourField(
                    "Name colour",
                    value,
                    { sent += it; value = it },
                    listOf(ColourSwatch("#ff8fb8", "Pink")),
                    noneLabel = "No colour",
                    onInvalidChange = { invalid = it },
                )
            }
        }
    }

    private fun hex() = rule.onNodeWithContentDescription("Name colour (hex)")

    private fun typed(): String {
        rule.waitForIdle()
        return hex().fetchSemanticsNode().config[SemanticsProperties.EditableText].text
    }

    @Test
    fun aShortHexIsSentInFullAndAnEmptyFieldMeansNoColour() {
        rule.setContent { Field() }
        hex().performTextReplacement("#ABC")
        assertEquals(listOf<String?>("#aabbcc"), sent)
        assertEquals("#ABC", typed())
        hex().performTextReplacement("")
        assertEquals(listOf<String?>("#aabbcc", null), sent)
        assertEquals(false, invalid)
    }

    @Test
    fun aHalfTypedHexIsReportedAndSendsNothing() {
        rule.setContent { Field() }
        hex().performTextReplacement("#12")
        rule.waitForIdle()
        assertEquals(true, invalid)
        rule.onNodeWithText(COLOUR_INVALID, useUnmergedTree = true).assertExists()
        assertEquals(emptyList<String?>(), sent)
        hex().performTextReplacement("#123456")
        rule.waitForIdle()
        assertEquals(false, invalid)
    }

    @Test
    fun aHalfTypedHexOutlivesARebuildOfThePage() {
        val restoration = StateRestorationTester(rule)
        restoration.setContent { Field() }
        hex().performTextReplacement("#12")
        restoration.emulateSavedInstanceStateRestore()
        assertEquals("#12", typed())
        assertEquals(true, invalid)
    }
}
