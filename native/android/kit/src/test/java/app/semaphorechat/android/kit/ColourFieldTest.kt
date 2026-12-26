// Semaphore Chat's Android kit. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.kit

import androidx.activity.ComponentActivity
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.focus.FocusManager
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performImeAction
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
    private var formDraft = false
    private var echoes = true
    private var noneLabel: String? = "No colour"

    private lateinit var focus: FocusManager

    @Composable
    private fun Field() {
        focus = LocalFocusManager.current
        SemaphoreTheme(STORY_THEMES.first().palette) {
            KitRoot {
                ColourField(
                    "Name colour",
                    value,
                    { sent += it; if (echoes) value = it },
                    listOf(ColourSwatch("#ff8fb8", "Pink")),
                    noneLabel = noneLabel,
                    formDraft = formDraft,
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

    private fun type(text: String) {
        hex().performTextReplacement(text)
        rule.waitForIdle()
    }

    private fun done() {
        hex().performImeAction()
        rule.waitForIdle()
    }

    @Test
    fun sixDigitsAreSentAtOnceAndTheShortFormOnDone() {
        rule.setContent { Field() }
        for (part in listOf("#a", "#aa", "#aab", "#aabb", "#aabbc", "#aabbcc")) type(part)
        assertEquals(listOf<String?>("#aabbcc"), sent)
        type("#DEF")
        assertEquals(listOf<String?>("#aabbcc"), sent)
        done()
        assertEquals(listOf<String?>("#aabbcc", "#ddeeff"), sent)
        assertEquals("#DEF", typed())
    }

    @Test
    fun theShortFormIsSentWhenFocusLeaves() {
        rule.setContent { Field() }
        hex().performClick()
        type("#abc")
        assertEquals(emptyList<String?>(), sent)
        rule.runOnUiThread { focus.clearFocus() }
        rule.waitForIdle()
        assertEquals(listOf<String?>("#aabbcc"), sent)
    }

    @Test
    fun anEmptiedFieldMeansNoColourOnDone() {
        rule.setContent { Field() }
        type("")
        assertEquals(emptyList<String?>(), sent)
        done()
        assertEquals(listOf<String?>(null), sent)
        assertEquals(false, invalid)
    }

    @Test
    fun anEmptiedFieldWithNoSuchChoiceGetsTheColourBack() {
        noneLabel = null
        rule.setContent { Field() }
        type("")
        done()
        assertEquals("#ff8fb8", typed())
        assertEquals(emptyList<String?>(), sent)
    }

    @Test
    fun aFormsDraftTakesWhatIsTyped() {
        formDraft = true
        rule.setContent { Field() }
        type("#ABC")
        assertEquals(listOf<String?>("#aabbcc"), sent)
        assertEquals("#ABC", typed())
        type("")
        assertEquals(listOf<String?>("#aabbcc", null), sent)
    }

    @Test
    fun aSentValueComingBackLateKeepsWhatIsTyped() {
        echoes = false
        rule.setContent { Field() }
        type("#aaaaaa")
        type("#bbbbbb")
        type("#bbbb")
        value = "#aaaaaa"
        assertEquals("#bbbb", typed())
        value = "#bbbbbb"
        assertEquals("#bbbb", typed())
        // The same colour from elsewhere, once its echo has passed, shows.
        value = "#aaaaaa"
        assertEquals("#aaaaaa", typed())
    }

    @Test
    fun aValueFromElsewhereOrASwatchReplacesTheText() {
        rule.setContent { Field() }
        type("#12")
        value = "#000000"
        assertEquals("#000000", typed())
        type("#12")
        rule.onNodeWithContentDescription("Pink").performClick()
        assertEquals("#ff8fb8", typed())
        assertEquals(listOf<String?>("#ff8fb8"), sent)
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
