// Semaphore Chat's Android Compose kit. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.kit.chat

import androidx.compose.foundation.layout.Box
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.test.assertHeightIsAtLeast
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import app.semaphorechat.android.kit.KitDensity
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.kit.stories.StoryPalettes
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** The reaction chip's press area: finger-sized even though the drawn chip is the small control. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class ReactionChipRobolectricTest {
    @get:Rule
    val compose = createComposeRule()

    @Test
    fun theChipTakesTheHitArea() {
        val palette = StoryPalettes.palette("#8E75FF", "dark", "minimal")
        compose.setContent {
            SemaphoreTheme(palette) {
                Box(Modifier.testTag("wrap")) {
                    ReactionChip("\uD83D\uDC4D", "thumbs up", 3, onToggle = {})
                }
            }
        }
        // The layout reserves the 48 dp hit area; the drawn chip inside it stays 32 dp.
        compose.onNodeWithTag("wrap").assertHeightIsAtLeast(KitDensity.Touch.hitArea)
        val node = compose.onNodeWithContentDescription("thumbs up reaction, 3").fetchSemanticsNode()
        val hit = with(node.layoutInfo.density) { KitDensity.Touch.hitArea.toPx() }
        assertTrue("touch height ${node.touchBoundsInRoot.height} < $hit", node.touchBoundsInRoot.height >= hit)
        assertTrue("touch width ${node.touchBoundsInRoot.width} < $hit", node.touchBoundsInRoot.width >= hit)
    }
}
