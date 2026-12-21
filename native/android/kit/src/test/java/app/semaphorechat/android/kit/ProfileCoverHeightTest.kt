// Semaphore Chat's Android Compose kit. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.kit

import androidx.activity.ComponentActivity
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.test.getUnclippedBoundsInRoot
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.stories.StoryPalettes
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** The cover's banner is 3:1 until it is as tall as one a small dialog wide, and never covers its neighbours. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w1280dp-h800dp-xhdpi")
class ProfileCoverHeightTest {
    @get:Rule
    val compose = createAndroidComposeRule<ComponentActivity>()

    private val palette = StoryPalettes.palette("#8E75FF", "dark", "minimal")

    private fun show(width: Dp) {
        compose.setContent {
            SemaphoreTheme(palette) {
                KitRoot {
                    Column(Modifier.width(width)) {
                        Box(Modifier.size(20.dp).testTag("above"))
                        ProfileCover("Lumen Studio")
                        Box(Modifier.size(20.dp).testTag("below"))
                    }
                }
            }
        }
        compose.waitForIdle()
    }

    private fun banner() = compose.onNodeWithTag(ProfileCoverText.BANNER_TAG, useUnmergedTree = true).getUnclippedBoundsInRoot()

    @Test
    fun aNarrowBannerIsThreeToOne() {
        show(300.dp)
        val bounds = banner()
        assertEquals(300f, (bounds.right - bounds.left).value, 1f)
        assertEquals(100f, (bounds.bottom - bounds.top).value, 1f)
    }

    @Test
    fun aWideBannerKeepsTheFullWidthAndStopsAtTheTallestHeight() {
        show(900.dp)
        val bounds = banner()
        assertEquals(900f, (bounds.right - bounds.left).value, 1f)
        assertEquals((Tokens.Layout.DialogSm / 3).value, (bounds.bottom - bounds.top).value, 1f)
        assertTrue("clear of what is above", bounds.top >= compose.onNodeWithTag("above").getUnclippedBoundsInRoot().bottom)
        assertTrue("clear of what is below", bounds.bottom <= compose.onNodeWithTag("below").getUnclippedBoundsInRoot().top)
    }
}
