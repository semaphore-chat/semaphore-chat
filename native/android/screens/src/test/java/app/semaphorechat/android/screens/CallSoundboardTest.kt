// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import androidx.activity.ComponentActivity
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.kit.stories.STORY_THEMES
import app.semaphorechat.android.kit.voice.SoundTileState
import app.semaphorechat.android.kit.voice.VoiceParticipant
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** The call's soundboard (#1182): the header's button, and what the sheet's tiles do in each state. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class CallSoundboardTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private val none: () -> Unit = {}
    private val sounds = listOf(CallSound("s1", "Airhorn", "📯"), CallSound("s2", "Rimshot"))
    private val log = mutableListOf<String>()
    private var model by mutableStateOf(CallSoundboardModel(Load.Ready(sounds)))

    private fun sheet() = rule.setContent {
        SemaphoreTheme(palette = STORY_THEMES.first().palette) {
            KitRoot {
                CallSoundboardSheet(
                    open = true,
                    model = model,
                    onPlay = { log += "play $it" },
                    onStop = { log += "stop" },
                    onRetry = { log += "retry" },
                    onClose = none,
                )
            }
        }
    }

    @Test
    fun aPressPlaysAndAPlayingTileStops() {
        sheet()
        rule.onNodeWithContentDescription("Play Airhorn").performClick()
        model = model.copy(playing = "s1")
        rule.onNodeWithContentDescription("Stop Airhorn").performClick()
        assertEquals(listOf("play s1", "stop"), log)
    }

    @Test
    fun aDeletedSoundThatStillPlaysCanBeStopped() {
        model = model.copy(playing = "gone")
        sheet()
        rule.onNodeWithText(CallSoundboardText.STOP).performClick()
        assertEquals(listOf("stop"), log)
        model = model.copy(playing = "s1")
        rule.onNodeWithText(CallSoundboardText.STOP).assertDoesNotExist()
        model = model.copy(playing = null)
        rule.onNodeWithText(CallSoundboardText.STOP).assertDoesNotExist()
    }

    @Test
    fun theGridWaitsWhileAPressIsOnItsWayAndWhileTheMicIsOff() {
        model = model.copy(starting = "s1")
        sheet()
        rule.onNodeWithContentDescription("Play Rimshot").assertIsNotEnabled()
        model = CallSoundboardModel(Load.Ready(sounds), playing = "s2", blocked = CallSoundboardText.MUTED)
        rule.onNodeWithText(CallSoundboardText.MUTED).assertExists()
        rule.onNodeWithContentDescription("Play Airhorn").assertIsNotEnabled()
        rule.onNodeWithContentDescription("Stop Rimshot").assertIsEnabled()
    }

    @Test
    fun emptyFailedAndFailedPressSayWhy() {
        model = CallSoundboardModel(Load.Ready(emptyList()), canAdd = true)
        sheet()
        rule.onNodeWithText(CallSoundboardText.EMPTY).assertExists()
        rule.onNodeWithText(CallSoundboardText.EMPTY_ADD).assertExists()
        model = CallSoundboardModel(Load.Ready(emptyList()))
        rule.onNodeWithText(CallSoundboardText.EMPTY_ADD).assertDoesNotExist()
        model = CallSoundboardModel(Load.Failed("Can't reach the server."))
        rule.onNodeWithText(CallSoundboardText.RETRY).performClick()
        assertEquals(listOf("retry"), log)
        model = CallSoundboardModel(Load.Ready(sounds), error = "The call refused the soundboard.")
        rule.onNodeWithText("The call refused the soundboard.").assertExists()
    }

    @Test
    fun theTileStateFollowsTheModel() {
        val sound = sounds[0]
        assertEquals(SoundTileState.Idle, soundTileState(CallSoundboardModel(), sound))
        assertEquals(SoundTileState.Starting, soundTileState(CallSoundboardModel(starting = "s1", playing = "s1"), sound))
        assertEquals(SoundTileState.Playing, soundTileState(CallSoundboardModel(playing = "s1"), sound))
    }

    @Test
    fun theCallHeaderHasTheButtonOnlyWhenTheSoundboardIsThere() {
        var opened = 0
        var withButton by mutableStateOf(true)
        rule.setContent {
            SemaphoreTheme(palette = STORY_THEMES.first().palette) {
                KitRoot {
                    VoiceCallScreen(
                        VoiceCallModel("Lounge", CallStatus.Connected, listOf(VoiceParticipant("me", "Me", self = true))),
                        none, none, none, none, none,
                        onSoundboard = if (withButton) ({ opened++ }) else null,
                        onResume = none,
                    )
                }
            }
        }
        rule.onNodeWithContentDescription(CallSoundboardText.OPEN).performClick()
        assertEquals(1, opened)
        withButton = false
        rule.onNodeWithContentDescription(CallSoundboardText.OPEN).assertDoesNotExist()
    }
}
