// Semaphore Chat's Android kit. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.kit

import androidx.activity.ComponentActivity
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.assertIsNotSelected
import androidx.compose.ui.test.assertIsSelected
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.performClick
import app.semaphorechat.android.kit.stories.STORY_THEMES
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/**
 * The reveal toggle: its name and pressed state, the text through a toggle, the handler, disabled. The dots themselves are
 * not in the semantics tree (Compose marks every password-keyboard field), so the stories' pictures
 * show them.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class PasswordFieldTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    @Test
    fun theToggleIsNamedAndPressedOnceShownAndTheTextStays() {
        var text by mutableStateOf("hunter2")
        rule.setContent {
            SemaphoreTheme(palette = STORY_THEMES.first().palette) {
                KitRoot { PasswordField(text, { text = it }, "Password") }
            }
        }
        rule.onNodeWithContentDescription("Show password").assertIsNotSelected()
        rule.onNodeWithContentDescription("Show password").performClick()
        // The name stays: the pressed state says the rest.
        rule.onNodeWithContentDescription("Show password").assertIsSelected()
        assertEquals("hunter2", text)
        rule.onNodeWithContentDescription("Show password").performClick()
        rule.onNodeWithContentDescription("Show password").assertIsNotSelected()
        assertEquals("hunter2", text)
    }

    @Test
    fun theHandlerGetsTheNewValueAndAControlledFieldFollowsTheCaller() {
        val heard = mutableListOf<Boolean>()
        var shown by mutableStateOf(false)
        rule.setContent {
            SemaphoreTheme(palette = STORY_THEMES.first().palette) {
                KitRoot {
                    PasswordField("hunter2", {}, "Password", visible = shown, onVisibleChange = { heard += it })
                }
            }
        }
        rule.onNodeWithContentDescription("Show password").performClick()
        // Controlled: the caller has not said yes, so the field stays hidden but has reported the ask.
        assertEquals(listOf(true), heard)
        rule.onNodeWithContentDescription("Show password").assertIsNotSelected()
        shown = true
        rule.waitForIdle()
        rule.onNodeWithContentDescription("Show password").assertIsSelected()
        rule.onNodeWithContentDescription("Show password").performClick()
        assertEquals(listOf(true, false), heard)
    }

    @Test
    fun aDisabledFieldDisablesTheToggle() {
        val heard = mutableListOf<Boolean>()
        rule.setContent {
            SemaphoreTheme(palette = STORY_THEMES.first().palette) {
                KitRoot {
                    PasswordField("hunter2", {}, "Password", enabled = false, onVisibleChange = { heard += it })
                }
            }
        }
        rule.onNodeWithContentDescription("Show password").assertIsNotEnabled()
        rule.onNodeWithContentDescription("Show password").performClick()
        assertTrue(heard.isEmpty())
    }
}
