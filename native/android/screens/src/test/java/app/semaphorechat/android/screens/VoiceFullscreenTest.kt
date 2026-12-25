// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import androidx.activity.ComponentActivity
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.kit.stories.STORY_THEMES
import app.semaphorechat.android.kit.voice.FocusedShareText
import app.semaphorechat.android.kit.voice.StreamKind
import app.semaphorechat.android.kit.voice.VoiceParticipant
import app.semaphorechat.android.kit.voice.WatchText
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/**
 * A share's fullscreen view (#994): the focused view's button opens it, a tap toggles its overlay,
 * and Back, the share ending and the call ending all leave it. The window it asks for is a fake, so
 * these are the screen's side of the contract (the app's controller has its own JVM test).
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class VoiceFullscreenTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private val none: () -> Unit = {}
    private val window = FakeWindow()

    private val me = VoiceParticipant("me", "Me", self = true)
    private val bobSharing = VoiceParticipant("bob", "Bob", screenTrack = "screen-bob", screenWatched = true)
    private val watches = mutableListOf<Triple<String, StreamKind, Boolean>>()
    private val bob = VoiceParticipant("bob", "Bob")

    private fun call(people: List<VoiceParticipant>, status: CallStatus = CallStatus.Connected) =
        VoiceCallModel("Lounge", status, people)

    /** The call with Bob's share focused; [model] can change under it. */
    private fun show(people: () -> List<VoiceParticipant>, status: () -> CallStatus = { CallStatus.Connected }) {
        var peopleNow by mutableStateOf(people())
        var statusNow by mutableStateOf(status())
        rule.setContent {
            SemaphoreTheme(STORY_THEMES.first().palette) {
                KitRoot {
                    VoiceCallScreen(
                        call(peopleNow, statusNow),
                        none, none, none, none, none,
                        focusedShare = "bob",
                        fullscreenWindow = window,
                        participants = ParticipantActions(watch = { id, kind, on -> watches += Triple(id, kind, on) }),
                        onResume = none,
                    )
                }
            }
        }
        // Re-expose the mutable state through a holder the test can write.
        state = { newPeople, newStatus ->
            peopleNow = newPeople
            statusNow = newStatus
        }
    }

    private var state: (List<VoiceParticipant>, CallStatus) -> Unit = { _, _ -> }

    private fun enterFullscreen() {
        rule.onNodeWithContentDescription(FocusedShareText.FULLSCREEN).performClick()
        rule.waitForIdle()
        rule.onNodeWithContentDescription(VoiceCallText.EXIT_FULLSCREEN).assertExists()
        assertEquals("the share asked the window once", 1, window.enters)
    }

    @Test
    fun theFullscreenButtonOpensTheShareAloneAndExitReturnsToTheFocusedView() {
        show({ listOf(me, bobSharing) })
        enterFullscreen()
        // The call's chrome is gone; the sharer's name is in the overlay.
        rule.onNodeWithContentDescription(VoiceCallText.AUDIO_OUTPUT).assertDoesNotExist()
        rule.onNodeWithText("Bob").assertExists()

        rule.onNodeWithContentDescription(VoiceCallText.EXIT_FULLSCREEN).performClick()
        rule.waitForIdle()
        rule.onNodeWithContentDescription(VoiceCallText.EXIT_FULLSCREEN).assertDoesNotExist()
        rule.onNodeWithContentDescription(FocusedShareText.FULLSCREEN).assertExists()
        assertEquals("the window was restored on leaving", 1, window.exits)
    }

    @Test
    fun bothCornerButtonsExistAndEachDoesItsOwnThing() {
        show({ listOf(me, bobSharing) })
        val back = rule.onNodeWithContentDescription("Back to all tiles")
        back.assertExists()
        rule.onNodeWithContentDescription(FocusedShareText.FULLSCREEN).assertExists()

        // Back returns to the grid, which has no fullscreen button.
        back.performClick()
        rule.waitForIdle()
        rule.onNodeWithContentDescription(FocusedShareText.FULLSCREEN).assertDoesNotExist()

        // The fullscreen button opens the share alone.
        rule.onNodeWithContentDescription("Bob's screen").performClick()
        rule.waitForIdle()
        rule.onNodeWithContentDescription(FocusedShareText.FULLSCREEN).performClick()
        rule.waitForIdle()
        rule.onNodeWithContentDescription(VoiceCallText.EXIT_FULLSCREEN).assertExists()
        assertEquals("the window asked once", 1, window.enters)
    }

    @Test
    fun aTapTogglesTheOverlay() {
        show({ listOf(me, bobSharing) })
        enterFullscreen()

        rule.onNodeWithContentDescription("Bob's screen").performClick()
        rule.waitForIdle()
        rule.onNodeWithContentDescription(VoiceCallText.EXIT_FULLSCREEN).assertDoesNotExist()

        rule.onNodeWithContentDescription("Bob's screen").performClick()
        rule.waitForIdle()
        rule.onNodeWithContentDescription(VoiceCallText.EXIT_FULLSCREEN).assertExists()
    }

    @Test
    fun theOverlayHidesItselfWithoutATouch() {
        show({ listOf(me, bobSharing) })
        enterFullscreen()

        rule.mainClock.advanceTimeBy(FULLSCREEN_CONTROLS_MS + 1_000)
        rule.waitForIdle()
        rule.onNodeWithContentDescription(VoiceCallText.EXIT_FULLSCREEN).assertDoesNotExist()
    }

    @Test
    fun aShareThatEndsLeavesFullscreen() {
        show({ listOf(me, bobSharing) })
        enterFullscreen()

        rule.runOnUiThread { state(listOf(me, bob), CallStatus.Connected) }
        rule.waitForIdle()
        rule.onNodeWithContentDescription(VoiceCallText.EXIT_FULLSCREEN).assertDoesNotExist()
        rule.onNodeWithContentDescription(VoiceCallText.AUDIO_OUTPUT).assertExists()
        assertEquals("the window was restored", 1, window.exits)
    }

    @Test
    fun stopWatchingInFullscreenLeavesItForTheGrid() {
        show({ listOf(me, bobSharing) })
        enterFullscreen()

        rule.onNodeWithContentDescription(WatchText.STOP_WATCHING_STREAM).performClick()
        rule.waitForIdle()
        assertEquals(listOf(Triple("bob", StreamKind.Screen, false)), watches)
        rule.onNodeWithContentDescription(VoiceCallText.EXIT_FULLSCREEN).assertDoesNotExist()
        rule.onNodeWithContentDescription(FocusedShareText.FULLSCREEN).assertDoesNotExist()
        rule.onNodeWithContentDescription(VoiceCallText.AUDIO_OUTPUT).assertExists()
        assertEquals("the window was restored", 1, window.exits)
    }

    @Test
    fun aCallThatEndsLeavesFullscreen() {
        show({ listOf(me, bobSharing) })
        enterFullscreen()

        rule.runOnUiThread { state(listOf(me, bobSharing), CallStatus.Disconnected) }
        rule.waitForIdle()
        rule.onNodeWithContentDescription(VoiceCallText.EXIT_FULLSCREEN).assertDoesNotExist()
        assertEquals("the window was restored", 1, window.exits)
    }

    @Test
    fun backLeavesFullscreenForTheFocusedView() {
        show({ listOf(me, bobSharing) })
        enterFullscreen()

        rule.runOnUiThread { rule.activity.onBackPressedDispatcher.onBackPressed() }
        rule.waitForIdle()
        rule.onNodeWithContentDescription(VoiceCallText.EXIT_FULLSCREEN).assertDoesNotExist()
        rule.onNodeWithContentDescription(FocusedShareText.FULLSCREEN).assertExists()
        assertEquals("the window was restored", 1, window.exits)
    }

    /** The share alone, as the story shows it: [model] decides hold, mute and push to talk. */
    private fun showAlone(model: VoiceCallModel, onMute: () -> Unit = {}, onResume: () -> Unit = {}) =
        rule.setContent {
            SemaphoreTheme(STORY_THEMES.first().palette) {
                KitRoot {
                    FullscreenShare(
                        model, bobSharing, onExit = none, onMute = onMute, onDeafen = none, onLeave = none, onResume = onResume,
                    )
                }
            }
        }

    /** Push to talk on the share alone; [holds] is what the gate was told. */
    private fun showTalking(holds: MutableList<Boolean>, exits: () -> Unit = {}, model: () -> VoiceCallModel = {
        call(listOf(me, bobSharing)).copy(pushToTalk = true).drawn()
    }) = rule.setContent {
        SemaphoreTheme(STORY_THEMES.first().palette) {
            KitRoot {
                FullscreenShare(
                    model(), bobSharing, onExit = exits, onMute = none, onDeafen = none, onLeave = none, onResume = none,
                    onPushToTalk = { holds += it },
                )
            }
        }
    }

    @Test
    fun aHeldTalkButtonKeepsTheControlsUpAndTheLiftClosesTheMic() {
        val holds = mutableListOf<Boolean>()
        showTalking(holds)
        rule.onNodeWithContentDescription("Hold to talk").performTouchInput { down(center) }
        rule.waitForIdle()

        rule.mainClock.advanceTimeBy(FULLSCREEN_CONTROLS_MS * 3)
        rule.waitForIdle()

        assertEquals("still held", listOf(true), holds)
        rule.onNodeWithContentDescription("Hold to talk").performTouchInput { up() }
        rule.waitForIdle()
        assertEquals(listOf(true, false), holds.changes())
        rule.mainClock.advanceTimeBy(FULLSCREEN_CONTROLS_MS * 2)
        rule.waitForIdle()
        rule.onNodeWithContentDescription("Hold to talk").assertDoesNotExist()
    }

    @Test
    fun leavingFullscreenDuringAHoldClosesTheMic() {
        val holds = mutableListOf<Boolean>()
        var open by mutableStateOf(true)
        rule.setContent {
            SemaphoreTheme(STORY_THEMES.first().palette) {
                KitRoot {
                    if (open) {
                        FullscreenShare(
                            call(listOf(me, bobSharing)).copy(pushToTalk = true).drawn(), bobSharing,
                            onExit = none, onMute = none, onDeafen = none, onLeave = none, onResume = none,
                            onPushToTalk = { holds += it },
                        )
                    }
                }
            }
        }
        rule.onNodeWithContentDescription("Hold to talk").performTouchInput { down(center) }
        rule.waitForIdle()

        open = false
        rule.waitForIdle()

        assertEquals(listOf(true, false), holds.changes())
    }

    @Test
    fun aCallOnHoldSaysSoAndResumesWhereMuteIs() {
        var resumed = 0
        var mutes = 0
        showAlone(call(listOf(me, bobSharing)).copy(onHold = true, muted = true).drawn(), onMute = { mutes++ }, onResume = { resumed++ })

        rule.onNodeWithText("On hold").assertExists()
        rule.onNodeWithContentDescription("Unmute").assertDoesNotExist()
        rule.onNodeWithContentDescription("Mute").assertDoesNotExist()
        rule.onNodeWithContentDescription(VoiceCallText.RESUME).performClick()
        assertEquals(1, resumed)
        assertEquals(0, mutes)
    }

    @Test
    fun resumeWinsOverPushToTalkListenOnlyAndAModeratorsMute() {
        showAlone(call(listOf(me, bobSharing)).copy(onHold = true, pushToTalk = true, serverMuted = true))
        rule.onNodeWithContentDescription(VoiceCallText.RESUME).assertExists()
        rule.onNodeWithContentDescription("Muted by a moderator").assertDoesNotExist()
    }

    @Test
    fun aCallNotOnHoldKeepsMuteAndSaysNothingOfIt() {
        showAlone(call(listOf(me, bobSharing)))
        rule.onNodeWithText("On hold").assertDoesNotExist()
        rule.onNodeWithContentDescription(VoiceCallText.RESUME).assertDoesNotExist()
        rule.onNodeWithContentDescription("Mute").assertExists()
    }

    private class FakeWindow : FullscreenWindow {
        var enters = 0
        var exits = 0

        override fun enter() {
            enters++
        }

        override fun exit() {
            exits++
        }
    }
}
