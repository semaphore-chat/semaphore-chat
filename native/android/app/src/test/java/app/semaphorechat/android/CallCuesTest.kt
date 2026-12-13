// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import app.semaphorechat.android.screens.CallSoundRow
import app.semaphorechat.android.screens.CallSoundsModel
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.test.UnconfinedTestDispatcher
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import uniffi.semaphore.CoreEvent
import uniffi.semaphore.SoundCue
import uniffi.semaphore.ViewKey

/** Which of core's cues the phone plays, and when (#1183). */
class CallCuesTest {
    private val on = CallSoundsModel()

    @Test
    fun eachCueHasTheWebAndDesktopFileAndTheRingHasNone() {
        val expected = mapOf(
            SoundCue.USER_JOINED to R.raw.cue_user_joined,
            SoundCue.USER_LEFT to R.raw.cue_user_left,
            SoundCue.CONNECTED to R.raw.cue_connected,
            SoundCue.DISCONNECTED to R.raw.cue_disconnected,
            SoundCue.CALL_ENDED to R.raw.cue_call_ended,
            SoundCue.MIC_MUTED to R.raw.cue_mic_muted,
            SoundCue.MIC_UNMUTED to R.raw.cue_mic_unmuted,
            SoundCue.SCREEN_SHARE_STARTED to R.raw.cue_share_started,
            SoundCue.SCREEN_SHARE_STOPPED to R.raw.cue_share_stopped,
            SoundCue.SCREEN_SHARE_FAILED to R.raw.cue_share_failed,
        )
        SoundCue.entries.forEach { cue -> assertEquals(cue.name, expected[cue], cueToPlay(cue, on, inCallAudio = true)) }
        // The phone's own ringtone rings; core's ring is never played here.
        assertNull(cueToPlay(SoundCue.INCOMING_RING_START, on, inCallAudio = true))
        assertNull(cueToPlay(SoundCue.INCOMING_RING_STOP, on, inCallAudio = true))
    }

    @Test
    fun eachCueBelongsToDesktopsRow() {
        assertEquals(CallSoundRow.JoinLeave, cueRow(SoundCue.USER_JOINED))
        assertEquals(CallSoundRow.JoinLeave, cueRow(SoundCue.USER_LEFT))
        assertEquals(CallSoundRow.Connection, cueRow(SoundCue.CONNECTED))
        assertEquals(CallSoundRow.Connection, cueRow(SoundCue.DISCONNECTED))
        assertEquals(CallSoundRow.Connection, cueRow(SoundCue.CALL_ENDED))
        assertEquals(CallSoundRow.MicMuted, cueRow(SoundCue.MIC_MUTED))
        assertEquals(CallSoundRow.MicUnmuted, cueRow(SoundCue.MIC_UNMUTED))
        assertEquals(CallSoundRow.ShareStarted, cueRow(SoundCue.SCREEN_SHARE_STARTED))
        assertEquals(CallSoundRow.ShareStopped, cueRow(SoundCue.SCREEN_SHARE_STOPPED))
        assertEquals(CallSoundRow.ShareFailed, cueRow(SoundCue.SCREEN_SHARE_FAILED))
    }

    @Test
    fun aRowSwitchedOffOrTheSwitchOffPlaysNothing() {
        val joinOff = CallSoundsModel(off = setOf(CallSoundRow.JoinLeave))
        assertNull(cueToPlay(SoundCue.USER_JOINED, joinOff, inCallAudio = true))
        assertNull(cueToPlay(SoundCue.USER_LEFT, joinOff, inCallAudio = true))
        assertEquals(R.raw.cue_mic_muted, cueToPlay(SoundCue.MIC_MUTED, joinOff, inCallAudio = true))
        val allOff = CallSoundsModel(enabled = false)
        SoundCue.entries.forEach { assertNull(it.name, cueToPlay(it, allOff, inCallAudio = true)) }
    }

    @Test
    fun afterTheCallOnlyWhileTheCallsAudioIsStillUp() {
        // Never a surprise sound on the loudspeaker once the call's audio has gone.
        assertNull(cueToPlay(SoundCue.DISCONNECTED, on, inCallAudio = false))
        assertNull(cueToPlay(SoundCue.CALL_ENDED, on, inCallAudio = false))
        assertEquals(R.raw.cue_disconnected, cueToPlay(SoundCue.DISCONNECTED, on, inCallAudio = true))
        assertEquals(R.raw.cue_call_ended, cueToPlay(SoundCue.CALL_ENDED, on, inCallAudio = true))
        // In-call cues don't wait on the mode (the join's cue may come as the call's audio starts).
        assertEquals(R.raw.cue_connected, cueToPlay(SoundCue.CONNECTED, on, inCallAudio = false))
        assertEquals(R.raw.cue_user_joined, cueToPlay(SoundCue.USER_JOINED, on, inCallAudio = false))
    }

    @OptIn(ExperimentalCoroutinesApi::class)
    @Test
    fun corePlaysThroughThePlayerAsTheSettingsSayAndLoadsAsACallStarts() = runTest(UnconfinedTestDispatcher()) {
        val events = MutableSharedFlow<CoreEvent>()
        val call = MutableStateFlow<String?>(null)
        var settings = CallSoundsModel()
        var audio = true
        val player = FakeCuePlayer()
        val scope = backgroundScope
        CallCues(events, calling(call), scope, { settings }, { audio }, player)

        assertEquals(0, player.preloads)
        call.value = "lounge"
        assertEquals(1, player.preloads)
        call.value = "lounge again"
        assertEquals("one load per call", 1, player.preloads)

        events.emit(CoreEvent.Sound(SoundCue.CONNECTED))
        events.emit(CoreEvent.ViewChanged(ViewKey.Voice))
        events.emit(CoreEvent.Sound(SoundCue.INCOMING_RING_START))
        settings = CallSoundsModel(off = setOf(CallSoundRow.MicMuted))
        events.emit(CoreEvent.Sound(SoundCue.MIC_MUTED))
        events.emit(CoreEvent.Sound(SoundCue.MIC_UNMUTED))
        audio = false
        events.emit(CoreEvent.Sound(SoundCue.DISCONNECTED))
        assertEquals(listOf(R.raw.cue_connected, R.raw.cue_mic_unmuted), player.played)
    }

    private class FakeCuePlayer : CuePlayer {
        var preloads = 0
        val played = mutableListOf<Int>()

        override fun preload() {
            preloads++
        }

        override fun play(sound: Int) {
            played += sound
        }
    }
}
