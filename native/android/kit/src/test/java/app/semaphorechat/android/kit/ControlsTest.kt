// Semaphore Chat's Android Compose kit. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.kit

import androidx.activity.ComponentActivity
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.assertHeightIsAtLeast
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.assertIsOff
import androidx.compose.ui.test.assertIsOn
import androidx.compose.ui.test.assertIsSelected
import androidx.compose.ui.test.assertIsNotSelected
import androidx.compose.ui.test.hasStateDescription
import androidx.compose.ui.test.isToggleable
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.click
import androidx.compose.ui.test.isSelectable
import androidx.compose.ui.unit.dp
import app.semaphorechat.android.kit.stories.StoryPalettes
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class ControlsTest {
    @get:Rule
    val compose = createAndroidComposeRule<ComponentActivity>()

    private val palette = StoryPalettes.palette("#8E75FF", "dark", "minimal")

    private val options = listOf(
        RadioOption("all", "All messages", "Every message."),
        RadioOption("mentions", "Only @mentions"),
        RadioOption("none", "Nothing", enabled = false),
    )

    @Test
    fun aSwitchTogglesFromItsWholeRow() {
        var on by mutableStateOf(false)
        compose.setContent {
            SemaphoreTheme(palette) {
                KitRoot { Switch(on, { on = it }, "Notifications", description = "Show notifications.") }
            }
        }
        compose.onNode(isToggleable()).assertIsOff()
        // The description is part of the row: pressing it toggles too.
        compose.onNodeWithText("Show notifications.").performClick()
        assertTrue(on)
        compose.onNode(isToggleable()).assertIsOn()
        compose.onNodeWithText("Notifications").performClick()
        assertFalse(on)
    }

    @Test
    fun aSwitchIsAtLeastAFingerTall() {
        compose.setContent {
            SemaphoreTheme(palette) { KitRoot { Switch(true, {}, "Notification sounds") } }
        }
        compose.onNode(isToggleable()).assertHeightIsAtLeast(48.dp)
    }

    @Test
    fun aDisabledSwitchIgnoresPresses() {
        var calls = 0
        compose.setContent {
            SemaphoreTheme(palette) { KitRoot { Switch(false, { calls++ }, "Match system", enabled = false) } }
        }
        compose.onNode(isToggleable()).assertIsNotEnabled()
        compose.onNodeWithText("Match system").performClick()
        assertEquals(0, calls)
    }

    @Test
    fun aHiddenLabelStillNamesTheSwitch() {
        compose.setContent {
            SemaphoreTheme(palette) { KitRoot { Switch(true, {}, "Mute", labelHidden = true) } }
        }
        compose.onNodeWithContentDescription("Mute").assertExists()
        compose.onNodeWithText("Mute").assertDoesNotExist()
    }

    @Test
    fun aRadioGroupChoosesOneAndEachRowIsAFingerTall() {
        var chosen by mutableStateOf("all")
        compose.setContent {
            SemaphoreTheme(palette) { KitRoot { RadioGroup("Default for channels", chosen, { chosen = it }, options) } }
        }
        compose.onNodeWithText("All messages").assertIsSelected()
        compose.onNodeWithText("Only @mentions").assertIsNotSelected()
        compose.onNodeWithText("Only @mentions").performClick()
        assertEquals("mentions", chosen)
        compose.onNodeWithText("Only @mentions").assertIsSelected()
        compose.onNodeWithText("All messages").assertIsNotSelected()
        compose.onAllNodes(isSelectable()).fetchSemanticsNodes().forEachIndexed { index, _ ->
            compose.onAllNodes(isSelectable())[index].assertHeightIsAtLeast(48.dp)
        }
    }

    @Test
    fun aDisabledOptionAndADisabledGroupIgnorePresses() {
        var chosen by mutableStateOf("all")
        var groupEnabled by mutableStateOf(true)
        compose.setContent {
            SemaphoreTheme(palette) {
                KitRoot { RadioGroup("Level", chosen, { chosen = it }, options, enabled = groupEnabled) }
            }
        }
        compose.onNodeWithText("Nothing").assertIsNotEnabled()
        compose.onNodeWithText("Nothing").performClick()
        assertEquals("all", chosen)
        groupEnabled = false
        compose.waitForIdle()
        compose.onNodeWithText("Only @mentions").assertIsNotEnabled()
        compose.onNodeWithText("Only @mentions").performClick()
        assertEquals("all", chosen)
    }

    @Test
    fun theGroupLabelShowsUnlessHiddenAndAlwaysNamesTheGroup() {
        compose.setContent {
            SemaphoreTheme(palette) {
                KitRoot { RadioGroup("Mode", "dark", {}, listOf(RadioOption("dark", "Dark")), labelHidden = true, horizontal = true) }
            }
        }
        compose.onNodeWithText("Mode").assertDoesNotExist()
        compose.onNodeWithContentDescription("Mode").assertExists()
    }

    @Test
    fun aSliderTakesATapAndSnapsToItsStep() {
        var volume by mutableFloatStateOf(0f)
        compose.setContent {
            SemaphoreTheme(palette) {
                KitRoot { Slider("Volume", volume, { volume = it }, step = 10f, formatValue = { "${it.toInt()}%" }) }
            }
        }
        compose.onNodeWithContentDescription("Volume").performTouchInput { click(Offset(centerX, centerY)) }
        // The middle of the rail: 50, a step of 10.
        assertEquals(50f, volume, 0.001f)
        compose.onNodeWithContentDescription("Volume").performTouchInput { click(Offset(width - 1f, centerY)) }
        assertEquals(100f, volume, 0.001f)
        compose.onNodeWithContentDescription("Volume").performTouchInput { click(Offset(0f, centerY)) }
        assertEquals(0f, volume, 0.001f)
    }

    @Test
    fun aSliderIsAFingerTallAndSpeaksItsFormattedValue() {
        compose.setContent {
            SemaphoreTheme(palette) { KitRoot { Slider("Volume", 40f, {}, formatValue = { "${it.toInt()}%" }) } }
        }
        compose.onNodeWithContentDescription("Volume").assertHeightIsAtLeast(48.dp)
        compose.onNode(hasStateDescription("40%")).assertExists()
    }

    @Test
    fun aSliderMovesByAccessibilityProgressAndStaysInRange() {
        var volume by mutableFloatStateOf(20f)
        compose.setContent {
            SemaphoreTheme(palette) { KitRoot { Slider("Volume", volume, { volume = it }, step = 5f) } }
        }
        compose.onNodeWithContentDescription("Volume").performSemanticsAction(SemanticsActions.SetProgress) { it(37f) }
        assertEquals(35f, volume, 0.001f)
        compose.onNodeWithContentDescription("Volume").performSemanticsAction(SemanticsActions.SetProgress) { it(500f) }
        assertEquals(100f, volume, 0.001f)
        val range = compose.onNodeWithContentDescription("Volume").fetchSemanticsNode().config[SemanticsProperties.ProgressBarRangeInfo]
        assertEquals(0f..100f, range.range)
    }

    @Test
    fun aDisabledSliderIgnoresTouchAndProgress() {
        var calls = 0
        compose.setContent {
            SemaphoreTheme(palette) { KitRoot { Slider("Volume", 20f, { calls++ }, enabled = false) } }
        }
        compose.onNodeWithContentDescription("Volume").performTouchInput { click(Offset(centerX, centerY)) }
        assertEquals(0, calls)
        val node = compose.onNodeWithContentDescription("Volume").fetchSemanticsNode()
        assertTrue(SemanticsProperties.Disabled in node.config)
    }

    @Test
    fun snapMovesOntoTheStepGridWithoutFloatNoise() {
        assertEquals(0.3f, sliderSnap(0.31f, 0f, 1f, 0.1f), 0f)
        assertEquals(30f, sliderSnap(33f, 0f, 100f, 10f), 0f)
        assertEquals(35f, sliderSnap(33f, 5f, 100f, 10f), 0f)
        assertEquals(100f, sliderSnap(400f, 0f, 100f, 10f), 0f)
        assertEquals(0f, sliderSnap(-4f, 0f, 100f, 10f), 0f)
        // No step: only the range applies.
        assertEquals(12.5f, sliderSnap(12.5f, 0f, 100f, 0f), 0f)
    }
}
