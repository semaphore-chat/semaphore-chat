// Semaphore Chat's Android Compose kit. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.kit

import android.graphics.BitmapFactory
import androidx.activity.ComponentActivity
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RectangleShape
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.unit.dp
import app.semaphorechat.android.kit.stories.STORY_THEMES
import com.github.takahirom.roborazzi.captureRoboImage
import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/** A theme's frame and outline, on the drawn pixels. */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [34], qualifiers = "w360dp-h800dp-xhdpi")
class ThemeDrawingTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    @Test
    fun theFrameRunsBetweenItsColoursAndTheOutlineIsDrawn() {
        val palette = STORY_THEMES.first().palette.copy(
            ground = Color.Black,
            surface = Color.Black,
            frame = Color.Red,
            frameEnd = Color.Blue,
            edge = Color.Green,
        )
        rule.setContent {
            Box(Modifier.size(100.dp).testTag("frame").frameBackground(palette)) {
                Box(Modifier.size(40.dp).islandEdge(palette, RectangleShape))
            }
        }
        val file = File("build/outputs/theme-drawing/frame.png").apply { parentFile?.mkdirs() }
        rule.onNodeWithTag("frame").captureRoboImage(file.path)
        val image = BitmapFactory.decodeFile(file.path)
        val top = Color(image.getPixel(image.width - 1, 0))
        val bottom = Color(image.getPixel(image.width - 1, image.height - 1))
        assertEquals("the top is the frame: $top", true, top.red > 0.9f && top.blue < 0.1f)
        assertEquals("the bottom is its end: $bottom", true, bottom.blue > 0.9f && bottom.red < 0.1f)
        assertEquals("the outline", Color.Green.toArgb(), image.getPixel(0, 0))
    }
}
