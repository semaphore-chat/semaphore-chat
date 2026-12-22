// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import androidx.activity.ComponentActivity
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.LocalSheetWatch
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.kit.Sheet
import app.semaphorechat.android.kit.SheetWatch
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.stories.STORY_THEMES
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** Any open sheet says so, so the chat under it marks nothing read (#1415). */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h800dp-xhdpi")
class SheetWatchTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    @Test
    fun everyOpenSheetCountsAndAClosedOneDoesNot() {
        val watch = SheetWatch()
        var first by mutableStateOf(false)
        var second by mutableStateOf(false)
        rule.setContent {
            SemaphoreTheme(STORY_THEMES.first().palette) {
                KitRoot {
                    CompositionLocalProvider(LocalSheetWatch provides watch) {
                        Sheet(open = first, onClose = {}, title = "Add a reaction") { Text("a") }
                        Sheet(open = second, onClose = {}, title = "Share") { Text("b") }
                    }
                }
            }
        }
        fun count(): Int {
            rule.waitForIdle()
            return watch.open
        }
        assertEquals(0, count())
        first = true
        assertEquals(1, count())
        second = true
        assertEquals(2, count())
        first = false
        assertEquals(1, count())
        second = false
        assertEquals(0, count())
    }
}
