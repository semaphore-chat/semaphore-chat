// Semaphore Chat's Android screens. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens

import androidx.compose.ui.geometry.Offset
import androidx.compose.runtime.setValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.getValue
import androidx.activity.ComponentActivity
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTouchInput
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.kit.stories.STORY_THEMES
import org.junit.Assert.assertEquals
import app.semaphorechat.android.kit.voice.VoiceParticipant
import org.junit.Assert.assertTrue
import org.junit.Assert.assertNull
import org.junit.Assert.assertFalse
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** The call's push-to-talk button: holding when the mic can talk, and a tap to unmute or ask. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h800dp-xhdpi")
class VoiceCallControlsTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private fun show(model: VoiceCallModel, onMute: () -> Unit = {}, onPushToTalk: (Boolean) -> Unit = {}, onResume: () -> Unit = {}) =
        rule.setContent {
            SemaphoreTheme(STORY_THEMES.first().palette) {
                KitRoot {
                    VoiceCallScreen(
                        model,
                        onMute = onMute,
                        onDeafen = {},
                        onCamera = {},
                        onOutput = {},
                        onLeave = {},
                        onPushToTalk = onPushToTalk,
                        onResume = onResume,
                    )
                }
            }
        }

    private fun call(
        muted: Boolean = false,
        serverMuted: Boolean = false,
    ) = VoiceCallModel(
        "Lounge",
        CallStatus.Connected,
        emptyList(),
        muted = muted,
        serverMuted = serverMuted,
        pushToTalk = true,
    ).drawn()

    @Test
    fun aMutedTalkButtonUnmutesOnATap() {
        var unmutes = 0
        show(call(muted = true), onMute = { unmutes++ })

        rule.onNodeWithContentDescription("Unmute").assertIsEnabled().performClick()
        assertEquals("a tap unmutes", 1, unmutes)
        rule.onNodeWithContentDescription("Hold to talk").assertDoesNotExist()
    }

    @Test
    fun theTalkButtonAsksForTheMicPermission() {
        var asks = 0
        show(call().copy(muted = true, controls = CallControlsModel(mic = MicAsk)), onMute = { asks++ })

        rule.onNodeWithContentDescription(MicAsk.label).assertIsEnabled().performClick()
        assertEquals("a tap asks for the permission", 1, asks)
        rule.onNodeWithContentDescription("Hold to talk").assertDoesNotExist()
    }

    @Test
    fun aModeratorsMuteLeavesTheTalkButtonDisabled() {
        var taps = 0
        show(call(serverMuted = true), onMute = { taps++ })

        rule.onNodeWithContentDescription("Muted by a moderator").assertIsNotEnabled()
        assertEquals("a moderator's mute cannot be lifted here", 0, taps)
    }

    @Test
    fun theTalkButtonHoldsTheGateWhileTheMicCanTalk() {
        val holds = mutableListOf<Boolean>()
        show(call(), onPushToTalk = { holds += it })

        rule.onNodeWithContentDescription("Hold to talk").assertIsEnabled().performTouchInput {
            down(center)
            up()
        }
        assertEquals("a press opens the gate and the lift closes it", listOf(true, false), holds)
    }

    @Test
    fun aCallOnHoldSaysSoAndResumesWhereMuteIs() {
        var resumed = 0
        var unmutes = 0
        show(call().copy(pushToTalk = false, onHold = true, muted = true), onMute = { unmutes++ }, onResume = { resumed++ })

        rule.onNodeWithText("On hold").assertExists()
        rule.onNodeWithContentDescription("Unmute").assertDoesNotExist()
        rule.onNodeWithContentDescription("Mute").assertDoesNotExist()
        rule.onNodeWithContentDescription(VoiceCallText.RESUME).assertIsEnabled().performClick()
        assertEquals(1, resumed)
        assertEquals(0, unmutes)
    }

    private fun joining(muted: Boolean = false, people: Boolean = false) = call(muted = muted).copy(
        status = CallStatus.Connecting,
        pushToTalk = false,
        participants = if (people) listOf(VoiceParticipant("u", "Priya")) else emptyList(),
        controls = CallControlsModel(mic = ControlModel(ControlState.Blocked, ControlAction.None, "Mute", "Joining…")),
    )

    @Test
    fun whileJoiningOnlyARealMuteStrikesTheMic() {
        assertFalse(micLooksOff(joining()))
        assertTrue(micLooksOff(joining(muted = true)))
        // Once in, a mic that can't be used is off whatever the mute says.
        assertTrue(micLooksOff(joining().copy(status = CallStatus.Connected)))
    }

    @Test
    fun theJoiningLineIsLeftToTheBodyWhileTheBodySaysIt() {
        assertNull(callControlLine(joining(), null))
        assertEquals("Joining…", callControlLine(joining(people = true), null))
        assertEquals("said", callControlLine(joining(), "said"))
    }

    private var model by mutableStateOf(VoiceCallModel("Lounge", CallStatus.Connected, emptyList()))

    private fun showChanging(first: VoiceCallModel, onPushToTalk: (Boolean) -> Unit, onMute: () -> Unit = {}) {
        model = first
        rule.setContent {
            SemaphoreTheme(STORY_THEMES.first().palette) {
                KitRoot {
                    VoiceCallScreen(model, onMute, {}, {}, {}, {}, onPushToTalk = onPushToTalk, onResume = {})
                }
            }
        }
    }

    private fun talkButton() = rule.onNodeWithContentDescription("Hold to talk")

    /** A finger on the talk button, then [then]: what the gate was told. */
    private fun holdThen(then: () -> Unit): List<Boolean> {
        val holds = mutableListOf<Boolean>()
        showChanging(call(), onPushToTalk = { holds += it })
        talkButton().performTouchInput { down(center) }
        rule.waitForIdle()
        assertEquals(listOf(true), holds)
        then()
        rule.waitForIdle()
        return holds
    }

    @Test
    fun aFingerThatSlidesOffKeepsTheHoldUntilItLifts() {
        val holds = holdThen {
            talkButton().performTouchInput { moveBy(Offset(0f, -600f)) }
        }
        assertEquals("still held", listOf(true), holds)
        talkButton().performTouchInput { up() }
        rule.waitForIdle()
        assertEquals(listOf(true, false), holds.changes())
    }

    @Test
    fun aButtonThatChangesDuringAHoldReleasesIt() {
        var mutes = 0
        val holds = mutableListOf<Boolean>()
        showChanging(call(), onPushToTalk = { holds += it }, onMute = { mutes++ })
        talkButton().performTouchInput { down(center) }
        rule.waitForIdle()

        model = call(muted = true)
        rule.waitForIdle()

        assertEquals(listOf(true, false), holds.changes())
        rule.onNodeWithContentDescription("Unmute").performTouchInput { up() }
        rule.waitForIdle()
        assertEquals("the lift that follows is no tap", 0, mutes)
    }

    @Test
    fun aButtonThatLeavesDuringAHoldReleasesIt() {
        val holds = holdThen { model = call().copy(onHold = true) }
        assertEquals(listOf(true, false), holds.changes())
    }

    @Test
    fun theTalkButtonStaysTheSameButtonFromHoldToTalking() {
        val holds = holdThen { model = call().copy(pushToTalkHeld = true, controls = CallControlsModel(mic = MicTalking)) }
        assertEquals("a redraw is not a release", listOf(true), holds)
        rule.onNodeWithContentDescription("Talking").performTouchInput { up() }
        rule.waitForIdle()
        assertEquals(listOf(true, false), holds.changes())
    }

    @Test
    fun aDisabledButtonSaysWhyUntilTheButtonsChange() {
        val why = "You can't use video in this channel"
        val failed = "Camera failed: it couldn't be started"
        showChanging(call().copy(controls = CallControlsModel(mic = MicHold, camera = refused(why), failure = failed)), {})
        rule.onNodeWithText(failed).assertExists()

        rule.onNodeWithContentDescription(why).assertIsNotEnabled().performClick()
        rule.onNodeWithText(why).assertExists()
        rule.onNodeWithText(failed).assertDoesNotExist()

        model = call().copy(controls = CallControlsModel(mic = MicHold))
        rule.waitForIdle()
        rule.onNodeWithText(why).assertDoesNotExist()
    }

    @Test
    fun theLineUnderTheButtonsSaysWhyTheMicCannotBeUsed() {
        val why = "Timed out: you can listen until 14:30"
        showChanging(call().copy(muted = true, controls = CallControlsModel(mic = refused(why))), {})
        rule.onNodeWithText(why).assertExists()
    }

    @Test
    fun aCallOnHoldOnPushToTalkResumesToo() {
        show(call(muted = true).copy(onHold = true))
        rule.onNodeWithContentDescription(VoiceCallText.RESUME).assertExists()
        rule.onNodeWithContentDescription("Unmute").assertDoesNotExist()
    }
}

/** What the gate saw change: a release told twice (the gesture's end and the button's) is one. */
internal fun List<Boolean>.changes(): List<Boolean> = filterIndexed { i, held -> i == 0 || this[i - 1] != held }
