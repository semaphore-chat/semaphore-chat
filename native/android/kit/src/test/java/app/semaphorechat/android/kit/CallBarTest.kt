// Semaphore Chat's Android Compose kit. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.kit

import androidx.activity.ComponentActivity
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import app.semaphorechat.android.kit.stories.StoryPalettes
import app.semaphorechat.android.kit.voice.CallBar
import app.semaphorechat.android.kit.voice.CallBarText
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** A call the phone put on hold: "On hold", and Resume where the mic button is. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h800dp-xhdpi")
class CallBarTest {
    @get:Rule
    val compose = createAndroidComposeRule<ComponentActivity>()

    private val palette = StoryPalettes.palette("#8E75FF", "dark", "minimal")

    private fun show(onHold: Boolean, onMute: () -> Unit = {}, onResume: () -> Unit = {}, onLeave: () -> Unit = {}, pushToTalk: Boolean = false) =
        compose.setContent {
            SemaphoreTheme(palette) {
                KitRoot {
                    CallBar(
                        "Priya Raman", "Connected", muted = false, deafened = false,
                        onMute = onMute, onDeafen = {}, onLeave = onLeave,
                        onPushToTalk = if (pushToTalk) ({ _: Boolean -> }) else null,
                        onHold = onHold, onResume = onResume,
                    )
                }
            }
        }

    @Test
    fun onHoldTheBarSaysSoAndResumesInPlaceOfMute() {
        var resumed = 0
        var muted = 0
        var left = 0
        show(onHold = true, onMute = { muted++ }, onResume = { resumed++ }, onLeave = { left++ })
        compose.onNodeWithText(CallBarText.ON_HOLD).assertExists()
        compose.onNodeWithText("Connected").assertDoesNotExist()
        compose.onNodeWithContentDescription(CallBarText.MUTE).assertDoesNotExist()
        compose.onNodeWithContentDescription(CallBarText.RESUME).performClick()
        assertEquals(1, resumed)
        assertEquals(0, muted)
        compose.onNodeWithContentDescription(CallBarText.LEAVE).performClick()
        assertEquals(1, left)
    }

    @Test
    fun onHoldThePushToTalkButtonGivesWayToResumeToo() {
        show(onHold = true, pushToTalk = true)
        compose.onNodeWithContentDescription(CallBarText.RESUME).assertExists()
        compose.onNodeWithContentDescription("Hold to talk").assertDoesNotExist()
    }

    @Test
    fun aRefusedMicIsNamedByWhyAndDoesNothing() {
        var muted = 0
        compose.setContent {
            SemaphoreTheme(palette) {
                KitRoot {
                    CallBar(
                        "Priya Raman", "Connected", muted = false, deafened = false,
                        onMute = { muted++ }, onDeafen = {}, onLeave = {},
                        micLabel = "You can't speak in this channel", micEnabled = false, onResume = {},
                    )
                }
            }
        }
        compose.onNodeWithContentDescription(CallBarText.MUTE).assertDoesNotExist()
        compose.onNodeWithContentDescription("You can't speak in this channel").assertIsNotEnabled().performClick()
        assertEquals(0, muted)
    }

    @Test
    fun aTapOnARefusedMicSaysWhyUntilTheStatusChanges() {
        var status by mutableStateOf("Connected")
        var muted = 0
        val why = "You can't speak in this channel"
        compose.setContent {
            SemaphoreTheme(palette) {
                KitRoot {
                    CallBar(
                        "Priya Raman", status, muted = false, deafened = false,
                        onMute = { muted++ }, onDeafen = {}, onLeave = {},
                        micLabel = why, micEnabled = false, micSays = why, onResume = {},
                    )
                }
            }
        }
        compose.onNodeWithText(why).assertDoesNotExist()
        compose.onNodeWithContentDescription(why).performClick()
        compose.onNodeWithText(why).assertExists()
        assertEquals(0, muted)

        status = "Reconnecting voice (1)…"
        compose.waitForIdle()
        compose.onNodeWithText(why).assertDoesNotExist()
        compose.onNodeWithText("Reconnecting voice (1)…").assertExists()
    }

    @Test
    fun notOnHoldTheBarIsAsItWas() {
        show(onHold = false)
        compose.onNodeWithText("Connected").assertExists()
        compose.onNodeWithText(CallBarText.ON_HOLD).assertDoesNotExist()
        compose.onNodeWithContentDescription(CallBarText.MUTE).assertExists()
        compose.onNodeWithContentDescription(CallBarText.RESUME).assertDoesNotExist()
    }
}
