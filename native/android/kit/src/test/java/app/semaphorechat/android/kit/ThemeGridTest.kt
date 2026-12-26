// Semaphore Chat's Android Compose kit. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.kit

import androidx.activity.ComponentActivity
import androidx.compose.foundation.layout.width
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.assertHeightIsAtLeast
import androidx.compose.ui.test.assertIsNotSelected
import androidx.compose.ui.test.assertIsSelected
import androidx.compose.ui.test.assertWidthIsAtLeast
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import androidx.compose.ui.unit.dp
import app.semaphorechat.android.kit.stories.themeOptions
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h800dp-xhdpi")
class ThemeGridTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    @Test
    fun threeAcrossOnAPhoneMoreWhereThereIsRoomTwoWithALargeFont() {
        assertEquals(3, themeColumns(300.dp, 1f))
        assertEquals(3, themeColumns(364.dp, 1f))
        assertEquals(5, themeColumns(720.dp, 1f))
        assertEquals(2, themeColumns(320.dp, 2f))
        assertEquals(2, themeColumns(720.dp, 2f))
    }

    @Test
    fun eachTileIsARadioButtonWithItsNameAndALargeTarget() {
        val picked = mutableListOf<String>()
        val options = themeOptions(dark = true).take(4)
        rule.setContent {
            SemaphoreTheme(options.first().palette) {
                ThemeGrid("Dark themes", "midnight", { picked += it }, options, Modifier.width(320.dp))
            }
        }
        rule.onNodeWithContentDescription("Dark themes").assertExists()
        rule.onNodeWithContentDescription("Custom. Your own colors.")
            .assertIsNotSelected()
            .assert(SemanticsMatcher.expectValue(SemanticsProperties.Role, Role.RadioButton))
            .assertWidthIsAtLeast(48.dp)
            .assertHeightIsAtLeast(48.dp)
            .performClick()
        rule.onNodeWithContentDescription("Midnight. ${options[1].line}").assertIsSelected()
        assertEquals(listOf("custom"), picked)
        // The chosen tile, and only it, has a check on its drawing: never color alone.
        rule.onNodeWithTag(THEME_CHECK_TAG, useUnmergedTree = true).assertExists()
    }
}
