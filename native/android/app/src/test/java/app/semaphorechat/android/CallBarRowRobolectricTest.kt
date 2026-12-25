// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import android.app.Application
import androidx.activity.ComponentActivity
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.assertIsSelected
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.performClick
import app.semaphorechat.android.kit.KitPalette
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.SemaphoreTheme
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.annotation.Config
import uniffi.semaphore.LocalMediaView
import uniffi.semaphore.LocalShare
import uniffi.semaphore.ReplayState
import uniffi.semaphore.ShareVideoCodec
import uniffi.semaphore.VoiceRoom
import uniffi.semaphore.VoiceStatus
import uniffi.semaphore.VoiceView

/** The call bar's mic while a call connects, with core's own buttons: only Leave works on the call page. */
@RunWith(NativeSharingTestRunner::class)
@Config(sdk = [34], application = Application::class, qualifiers = "w411dp-h891dp-xhdpi")
class CallBarRowRobolectricTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private var mutes = 0

    private fun show(pushToTalk: Boolean = false, serverMuted: Boolean = false, failed: Boolean = false) {
        val view = VoiceView(
            status = VoiceStatus.CONNECTING,
            channelId = "vc",
            room = VoiceRoom.Channel("vc", "c"),
            muted = serverMuted,
            micOff = false,
            rightsKnown = false,
            deafened = false,
            participants = emptyList(),
            reconnectAttempt = null,
            error = null,
            local = LocalMediaView(
                    camera = LocalShare.Off,
                    screen = LocalShare.Off,
                    screenCodec = ShareVideoCodec.H264,
                    screenVp8Reason = null,
                    screenAudio = LocalShare.Off,
                    mayCamera = true,
                    mayShare = false,
                    maySpeak = true,
                    screenTracks = null,
                    soundboard = null,
                ),
            serverMuted = serverMuted,
            replay = ReplayState.Off,
            replayAudioWaitUntilMs = null,
            replayRetryAtMs = null,
            ended = null,
        )
        val shown = if (failed) view.copy(status = VoiceStatus.CONNECTED, rightsKnown = true, local = view.local.copy(maySpeak = true)) else view
        val host = callHost(talkHeld = false.takeIf { pushToTalk }, micFailed = failed, onlyLeave = !failed)
        val model = voiceCallModel(shown, "Squad", host = host)!!.copy(pushToTalk = pushToTalk)
        rule.setContent {
            SemaphoreTheme(KitPalette.fromPacked(List(16) { 0x808080FFL }, dark = true)) {
                KitRoot {
                    CallBarRow(model, onMute = { mutes++ }, onOpen = {}, onDeafen = {}, onLeave = {}, onPushToTalk = {}, onFlipCamera = {}, onResume = {})
                }
            }
        }
    }

    @Test
    fun onVoiceActivityTheBarCanMuteTheCallAboutToStart() {
        show()
        rule.onNodeWithContentDescription("Mute").assertIsEnabled().performClick()
        assertEquals(1, mutes)
    }

    @Test
    fun onPushToTalkThereIsNothingToMuteYet() {
        show(pushToTalk = true)
        rule.onNodeWithContentDescription("Mute").assertIsNotEnabled().performClick()
        assertEquals(0, mutes)
    }

    @Test
    fun aMicThatFailedIsDrawnOffAsOnTheCallPage() {
        show(failed = true)
        rule.onNodeWithContentDescription("Mute").assertIsSelected()
    }

    @Test
    fun aModeratorsMuteStaysWhileConnecting() {
        show(serverMuted = true)
        rule.onNodeWithContentDescription("Mute").assertIsNotEnabled().performClick()
        assertEquals(0, mutes)
    }
}
