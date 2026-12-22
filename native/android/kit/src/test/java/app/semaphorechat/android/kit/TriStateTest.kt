// Semaphore Chat's Android Compose kit. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.kit

import androidx.activity.ComponentActivity
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.assertHeightIsAtLeast
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.assertIsNotSelected
import androidx.compose.ui.test.assertIsSelected
import androidx.compose.ui.test.assertWidthIsAtLeast
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.unit.dp
import app.semaphorechat.android.kit.stories.StoryPalettes
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

private const val WHY = "You need Speak to change this."

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class TriStateTest {
    @get:Rule
    val compose = createAndroidComposeRule<ComponentActivity>()

    private val palette = StoryPalettes.palette("#8E75FF", "dark", "minimal")
    private val chosen = mutableListOf<TriStateValue>()

    private fun show(enabled: Boolean = true, blocked: Set<TriStateValue> = emptySet(), reason: String? = null) {
        var value by mutableStateOf(TriStateValue.Inherit)
        compose.setContent {
            SemaphoreTheme(palette) {
                KitRoot {
                    TriState(
                        "Speak",
                        value,
                        { value = it; chosen.add(it) },
                        hint = "Inherit: allowed",
                        enabled = enabled,
                        blocked = blocked,
                        reason = reason,
                    )
                }
            }
        }
    }

    private fun segment(name: String) = compose.onNodeWithContentDescription(name)

    private fun says(state: String) = SemanticsMatcher.expectValue(SemanticsProperties.StateDescription, state)

    @Test
    fun eachSegmentIsANamedRadioAFingerWide() {
        show()
        for (name in listOf("Deny", "Inherit", "Allow")) {
            segment(name)
                .assert(SemanticsMatcher.expectValue(SemanticsProperties.Role, Role.RadioButton))
                .assertWidthIsAtLeast(48.dp)
                .assertHeightIsAtLeast(48.dp)
        }
        segment("Inherit").assertIsSelected().assert(says("Inherit: allowed"))
        segment("Deny").assertIsNotSelected().performClick()
        segment("Deny").assertIsSelected().performClick()
        assertEquals(listOf(TriStateValue.Deny), chosen)
    }

    @Test
    fun aBlockedSegmentCannotBeChosenAndSaysWhyOnATap() {
        show(blocked = setOf(TriStateValue.Allow), reason = WHY)
        compose.onNodeWithText(WHY).assertDoesNotExist()
        segment("Allow").assert(says("Unavailable: $WHY")).performClick()
        compose.onNodeWithText(WHY).assertIsDisplayed()
        segment("Allow").assertIsNotSelected()
        assertEquals(emptyList<TriStateValue>(), chosen)
        segment("Deny").performClick()
        compose.onNodeWithText(WHY).assertDoesNotExist()
    }

    @Test
    fun disabledAsAWholeTakesNoTapAndAlwaysSaysWhy() {
        show(enabled = false, reason = WHY)
        compose.onNodeWithText(WHY).assertIsDisplayed()
        segment("Deny").assertIsNotEnabled().performClick()
        assertEquals(emptyList<TriStateValue>(), chosen)
    }
}
