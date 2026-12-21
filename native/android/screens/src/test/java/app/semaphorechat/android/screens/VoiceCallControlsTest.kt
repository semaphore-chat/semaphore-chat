// Semaphore Chat's Android screens. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens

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
        micAllowed: Boolean = true,
    ) = VoiceCallModel(
        "Lounge",
        CallStatus.Connected,
        emptyList(),
        muted = muted,
        serverMuted = serverMuted,
        micAllowed = micAllowed,
        pushToTalk = true,
    )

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
        show(call(micAllowed = false), onMute = { asks++ })

        rule.onNodeWithContentDescription(MIC_PERMISSION_LABEL).assertIsEnabled().performClick()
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

    @Test
    fun aCallOnHoldOnPushToTalkResumesToo() {
        show(call(muted = true).copy(onHold = true))
        rule.onNodeWithContentDescription(VoiceCallText.RESUME).assertExists()
        rule.onNodeWithContentDescription("Unmute").assertDoesNotExist()
    }
}
