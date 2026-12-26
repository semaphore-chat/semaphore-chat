// Semaphore Chat's Android Compose kit. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.kit

import android.graphics.Bitmap
import android.graphics.Canvas
import android.view.ViewGroup
import androidx.activity.ComponentActivity
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import app.semaphorechat.android.kit.stories.themePalette
import app.semaphorechat.android.kit.voice.IncomingCallBanner
import app.semaphorechat.android.kit.voice.IncomingCallScreen
import app.semaphorechat.android.kit.voice.IncomingCallText
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/** Answering a ring is filled with `positive`, also where the accent is red. */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [34], qualifiers = "w360dp-h800dp-xhdpi")
class AnswerColorTest {
    @get:Rule
    val compose = createAndroidComposeRule<ComponentActivity>()

    private val palette = themePalette("fire-truck")
    private val none: () -> Unit = {}

    @Test
    fun theFullScreenRingsAnswerIsPositive() =
        assertPositive(IncomingCallText.ANSWER) { IncomingCallScreen("Priya", isGroup = false, onAnswer = none, onDecline = none) }

    @Test
    fun theRingBannersJoinIsPositive() =
        assertPositive(IncomingCallText.JOIN) { IncomingCallBanner("Priya", isGroup = false, onJoin = none, onDecline = none) }

    private fun assertPositive(label: String, content: @Composable () -> Unit) {
        compose.setContent { SemaphoreTheme(palette) { content() } }
        assertTrue("$label is not filled with positive", share(label, palette.positive) > 0.5f)
        assertTrue("Decline is positive", share(IncomingCallText.DECLINE, palette.positive) == 0f)
    }

    /**
     * How much of the button labeled [label] is exactly [color]. The window is drawn into a
     * bitmap by hand: `captureToImage` waits for a frame Robolectric never sends.
     */
    private fun share(label: String, color: Color): Float {
        val bounds = compose.onNode(hasText(label) and hasClickAction()).fetchSemanticsNode().boundsInRoot
        val bitmap = compose.runOnIdle {
            val view = compose.activity.window.decorView
            val root = compose.activity.findViewById<ViewGroup>(android.R.id.content)
            Bitmap.createBitmap(root.width, root.height, Bitmap.Config.ARGB_8888).also {
                val canvas = Canvas(it)
                canvas.translate(-root.left.toFloat(), -root.top.toFloat())
                view.draw(canvas)
            }
        }
        val width = bounds.width.toInt()
        val height = bounds.height.toInt()
        val pixels = IntArray(width * height)
        bitmap.getPixels(pixels, 0, width, bounds.left.toInt(), bounds.top.toInt(), width, height)
        return pixels.count { it == color.toArgb() }.toFloat() / pixels.size
    }
}
