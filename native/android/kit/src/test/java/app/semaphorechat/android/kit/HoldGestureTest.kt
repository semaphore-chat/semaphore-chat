// Semaphore Chat's Android Compose kit. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.kit

import android.view.accessibility.AccessibilityManager
import androidx.activity.ComponentActivity
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.hapticfeedback.HapticFeedback
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.unit.dp
import app.semaphorechat.android.design.Icons
import app.semaphorechat.android.kit.stories.StoryPalettes
import app.semaphorechat.android.kit.voice.CallControlButton
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config

/** Push to talk's press-and-hold, on both buttons that have it: the call page's and the call bar's. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h800dp-xhdpi")
class HoldGestureTest {
    @get:Rule
    val compose = createAndroidComposeRule<ComponentActivity>()

    private val palette = StoryPalettes.palette("#8E75FF", "dark", "minimal")

    private val holds = mutableListOf<Boolean>()
    private var buzzes = 0
    private var shown by mutableStateOf(true)
    private var enabled by mutableStateOf(true)
    /** Whether a press is taken, and what the button then shows. */
    private var accepts = true
    private var held by mutableStateOf(false)
    private val scroll = androidx.compose.foundation.ScrollState(0)

    private val haptics = object : HapticFeedback {
        override fun performHapticFeedback(hapticFeedbackType: HapticFeedbackType) {
            buzzes++
        }
    }

    private enum class Kind { Page, Bar }

    private fun show(kind: Kind) = compose.setContent {
        SemaphoreTheme(palette) {
            KitRoot {
                CompositionLocalProvider(LocalHapticFeedback provides haptics) {
                    // A scroll behind the button, as a call page has: it must not take the finger.
                    Column(Modifier.verticalScroll(scroll)) {
                        if (shown) Button(kind)
                        Spacer(Modifier.height(2000.dp))
                    }
                }
            }
        }
    }

    @Composable
    private fun Button(kind: Kind) {
        val onHold = { down: Boolean -> holds += down; held = down && accepts }
        when (kind) {
            Kind.Page -> CallControlButton(Icons.Mic, "Talk", onClick = {}, enabled = enabled, onHold = onHold, held = held)
            Kind.Bar -> IconButton(Icons.Mic, "Talk", onClick = {}, enabled = enabled, onHold = onHold, held = held)
        }
    }

    private fun button() = compose.onNodeWithContentDescription("Talk")

    /** The releases a disposal adds on top of the gesture's are the same "closed" again. */
    private fun edges() = holds.fold(emptyList<Boolean>()) { seen, held -> if (seen.lastOrNull() == held) seen else seen + held }

    private fun slidingOffKeepsTheHold(kind: Kind) {
        show(kind)
        button().performTouchInput { down(center) }
        compose.runOnIdle { assertEquals(listOf(true), holds) }
        button().performTouchInput {
            moveBy(Offset(300f, 0f))
            moveBy(Offset(0f, -300f))
        }
        compose.runOnIdle {
            assertEquals("still held away from the button", listOf(true), holds)
            assertEquals("the scroll behind it did not move", 0, scroll.value)
            assertEquals(1, buzzes)
        }
        button().performTouchInput { up() }
        compose.runOnIdle {
            assertEquals(listOf(true, false), holds)
            assertEquals(2, buzzes)
        }
    }

    @Test fun pageButtonSlidingOffKeepsTheHold() = slidingOffKeepsTheHold(Kind.Page)

    @Test fun barButtonSlidingOffKeepsTheHold() = slidingOffKeepsTheHold(Kind.Bar)

    private fun cancelDisableAndRemovalRelease(kind: Kind) {
        show(kind)
        button().performTouchInput { down(center) }
        button().performTouchInput { cancel() }
        compose.runOnIdle { assertEquals("a cancel releases", listOf(true, false), edges()) }
        holds.clear()
        button().performTouchInput { down(center) }
        compose.runOnIdle { enabled = false }
        compose.runOnIdle { assertEquals("disabling releases", listOf(true, false), edges()) }
        button().performTouchInput { up() }
        compose.runOnIdle { enabled = true }
        holds.clear()
        button().performTouchInput { down(center) }
        compose.runOnIdle { shown = false }
        compose.runOnIdle { assertEquals("leaving the screen releases", listOf(true, false), edges()) }
    }

    @Test fun pageButtonCancelDisableAndRemovalRelease() = cancelDisableAndRemovalRelease(Kind.Page)

    @Test fun barButtonCancelDisableAndRemovalRelease() = cancelDisableAndRemovalRelease(Kind.Bar)

    private fun aSecondFingerChangesNothing(kind: Kind) {
        show(kind)
        button().performTouchInput {
            down(0, center)
            down(1, center + Offset(4f, 4f))
            up(1)
        }
        compose.runOnIdle { assertEquals(listOf(true), holds) }
        button().performTouchInput {
            down(1, center)
            up(0)
        }
        compose.runOnIdle { assertEquals("the first finger's lift releases", listOf(true, false), holds) }
        button().performTouchInput { up(1) }
        compose.runOnIdle {
            assertEquals(listOf(true, false), holds)
            assertEquals(2, buzzes)
        }
    }

    @Test fun pageButtonSecondFingerChangesNothing() = aSecondFingerChangesNothing(Kind.Page)

    @Test fun barButtonSecondFingerChangesNothing() = aSecondFingerChangesNothing(Kind.Bar)

    private fun screenReaderTogglesWithoutVibration(kind: Kind) {
        show(kind)
        button().assert(SemanticsMatcher("says start talking") { it.config.getOrNull(SemanticsActions.OnClick)?.label == KitText.START_TALKING })
        button().assert(SemanticsMatcher.expectValue(SemanticsProperties.Role, androidx.compose.ui.semantics.Role.Button))
        button().performSemanticsAction(SemanticsActions.OnClick)
        compose.runOnIdle {
            assertEquals(listOf(true), holds)
            assertEquals("the click path vibrates as any hold that opens", 1, buzzes)
        }
        // Double tap and hold passes a real press through: still no vibration while it explores by touch.
        val accessibility = RuntimeEnvironment.getApplication().getSystemService(AccessibilityManager::class.java)
        shadowOf(accessibility).setTouchExplorationEnabled(true)
        button().performTouchInput { down(center) }
        button().performTouchInput { up() }
        compose.runOnIdle {
            assertEquals(listOf(true, true, false), holds)
            assertEquals(1, buzzes)
        }
        compose.runOnIdle { enabled = false }
        button().assertIsNotEnabled()
    }

    private fun aHoldThatIsNotTakenIsSilent(kind: Kind) {
        accepts = false
        show(kind)
        button().performTouchInput { down(center) }
        compose.runOnIdle { assertEquals(listOf(true), holds) }
        button().performTouchInput { up() }
        compose.runOnIdle { assertEquals("nothing opened, nothing closed", 0, buzzes) }
    }

    @Test fun pageButtonHoldThatIsNotTakenIsSilent() = aHoldThatIsNotTakenIsSilent(Kind.Page)

    @Test fun barButtonHoldThatIsNotTakenIsSilent() = aHoldThatIsNotTakenIsSilent(Kind.Bar)

    @Test fun pageButtonScreenReaderTogglesWithoutVibration() = screenReaderTogglesWithoutVibration(Kind.Page)

    @Test fun barButtonScreenReaderTogglesWithoutVibration() = screenReaderTogglesWithoutVibration(Kind.Bar)
}
