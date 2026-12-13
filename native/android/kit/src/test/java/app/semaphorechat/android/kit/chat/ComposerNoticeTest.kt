// Semaphore Chat's Android Compose kit. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.kit.chat

import androidx.activity.ComponentActivity
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import app.semaphorechat.android.design.Icons
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.kit.stories.STORY_THEMES
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** The notice in place of the composer: its words read as one, and its optional action (#1259). */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h800dp-xhdpi")
class ComposerNoticeTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private fun notice(action: ComposerNoticeAction?) = rule.setContent {
        SemaphoreTheme(STORY_THEMES.first().palette) {
            KitRoot { ComposerNotice("You can't send messages to a user you blocked.", Icons.Lock, action = action) }
        }
    }

    @Test
    fun theActionIsItsOwnButtonAndTapsThrough() {
        var taps = 0
        notice(ComposerNoticeAction("Unblock", { taps++ }, icon = Icons.LockOpen))
        // The words are one polite announcement; the button is a separate stop.
        rule.onNodeWithContentDescription("You can't send messages to a user you blocked.")
            .assert(SemanticsMatcher.keyIsDefined(SemanticsProperties.LiveRegion))
        rule.onNodeWithText("Unblock").assertIsEnabled().performClick()
        assertEquals(1, taps)
    }

    @Test
    fun aBusyActionCannotBePressedAgain() {
        var taps = 0
        notice(ComposerNoticeAction("Unblock", { taps++ }, busy = true))
        rule.onNodeWithTag(ComposerText.NOTICE_TAG).assertExists()
        rule.onNodeWithText("Unblock")
            .assert(SemanticsMatcher.expectValue(SemanticsProperties.StateDescription, "Busy"))
            .assertIsNotEnabled()
            .performClick()
        assertEquals(0, taps)
    }

    @Test
    fun withoutAnActionThereIsNoButton() {
        notice(null)
        rule.onNodeWithText("Unblock").assertDoesNotExist()
        rule.onNodeWithContentDescription("You can't send messages to a user you blocked.").assertExists()
    }
}
