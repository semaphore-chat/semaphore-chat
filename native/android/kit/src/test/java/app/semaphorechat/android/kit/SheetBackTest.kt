// Semaphore Chat's Android Compose kit. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.kit

import androidx.activity.ComponentActivity
import androidx.activity.compose.BackHandler
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithText
import app.semaphorechat.android.kit.stories.StoryPalettes
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** A closed sheet leaves no Back callback behind for a later page to beat when it opens. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class SheetBackTest {
    @get:Rule
    val compose = createAndroidComposeRule<ComponentActivity>()

    private val palette = StoryPalettes.palette("#8E75FF", "dark", "minimal")

    @Test
    fun anOpenSheetTakesBackBeforeAPageComposedAfterItWhileItWasClosed() {
        var open by mutableStateOf(false)
        var closes = 0
        var pageBacks = 0
        compose.setContent {
            SemaphoreTheme(palette) {
                KitRoot {
                    Sheet(open = open, onClose = { closes++ }, title = "Message actions") {
                        Text("Sheet body")
                    }
                    BackHandler { pageBacks++ }
                }
            }
        }
        compose.runOnIdle { open = true }
        compose.waitForIdle()
        compose.onNodeWithText("Sheet body").assertExists()
        compose.runOnUiThread { compose.activity.onBackPressedDispatcher.onBackPressed() }
        compose.waitForIdle()
        assertEquals("the sheet closed", 1, closes)
        assertEquals("the page behind did not take Back", 0, pageBacks)
    }
}
