// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import app.semaphorechat.android.screens.CallSoundRow
import app.semaphorechat.android.screens.CallSoundsModel
import app.semaphorechat.android.screens.CallStatus
import app.semaphorechat.android.screens.VoiceCallModel
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.test.UnconfinedTestDispatcher
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.semaphore.CoreEvent
import uniffi.semaphore.SoundCue
import uniffi.semaphore.ViewKey

/** Which of core's cues the phone plays, and when (#1183). */
class CallCuesTest {
    private val on = CallSoundsModel()

    @Test
    fun eachCueHasTheWebAndDesktopFileAndThePhoneSkipsTheRingAndTheEnd() {
        val expected = mapOf(
            SoundCue.USER_JOINED to R.raw.cue_user_joined,
            SoundCue.USER_LEFT to R.raw.cue_user_left,
            SoundCue.CONNECTED to R.raw.cue_connected,
            SoundCue.MIC_MUTED to R.raw.cue_mic_muted,
            SoundCue.MIC_UNMUTED to R.raw.cue_mic_unmuted,
            SoundCue.UNDEAFENED to R.raw.cue_mic_unmuted,
            SoundCue.CAMERA_ON to R.raw.cue_mic_unmuted,
            SoundCue.CAMERA_OFF to R.raw.cue_mic_muted,
            SoundCue.ERROR to R.raw.cue_error,
        )
        SoundCue.entries.forEach { cue -> assertEquals(cue.name, expected[cue], cueToPlay(cue, on, inCall = true)) }
        // The phone's own ringtone rings; and nothing plays once a call is over (its audio goes
        // mid-sound, and the tail could reach the loudspeaker).
        listOf(SoundCue.INCOMING_RING_START, SoundCue.INCOMING_RING_STOP, SoundCue.DISCONNECTED, SoundCue.CALL_ENDED).forEach {
            assertNull(it.name, cueSound(it))
            assertNull(it.name, cueRow(it))
        }
    }

    @Test
    fun eachCueBelongsToDesktopsRow() {
        assertEquals(CallSoundRow.JoinLeave, cueRow(SoundCue.USER_JOINED))
        assertEquals(CallSoundRow.JoinLeave, cueRow(SoundCue.USER_LEFT))
        assertEquals(CallSoundRow.Connected, cueRow(SoundCue.CONNECTED))
        assertEquals(CallSoundRow.MicMuted, cueRow(SoundCue.MIC_MUTED))
        assertEquals(CallSoundRow.MicUnmuted, cueRow(SoundCue.MIC_UNMUTED))
        assertNull(cueRow(SoundCue.SCREEN_SHARE_STARTED))
        assertNull(cueRow(SoundCue.SCREEN_SHARE_STOPPED))
        assertNull(cueRow(SoundCue.SCREEN_SHARE_FAILED))
        assertEquals(CallSoundRow.Undeafened, cueRow(SoundCue.UNDEAFENED))
        assertEquals(CallSoundRow.Camera, cueRow(SoundCue.CAMERA_ON))
        assertEquals(CallSoundRow.Camera, cueRow(SoundCue.CAMERA_OFF))
        assertEquals(CallSoundRow.Errors, cueRow(SoundCue.ERROR))
        assertEquals("connection", CallSoundRow.Connected.key)
        // Desktop's stored keys.
        assertEquals(listOf("undeafened", "camera", "errors"), CallSoundRow.entries.takeLast(3).map { it.key })
        // Each row's play button plays a sound of that row.
        CallSoundRow.entries.forEach { assertEquals(it, cueRow(previewCue(it))) }
    }

    @Test
    fun aRowSwitchedOffTheSwitchOffOrNoCallPlaysNothing() {
        val joinOff = CallSoundsModel(off = setOf(CallSoundRow.JoinLeave))
        assertNull(cueToPlay(SoundCue.USER_JOINED, joinOff, inCall = true))
        assertNull(cueToPlay(SoundCue.USER_LEFT, joinOff, inCall = true))
        assertEquals(R.raw.cue_mic_muted, cueToPlay(SoundCue.MIC_MUTED, joinOff, inCall = true))
        SoundCue.entries.forEach {
            assertNull(it.name, cueToPlay(it, CallSoundsModel(enabled = false), inCall = true))
            assertNull(it.name, cueToPlay(it, on, inCall = false))
        }
    }

    @OptIn(ExperimentalCoroutinesApi::class)
    @Test
    fun corePlaysThroughThePlayerWhileACallIsUpAndThePlayerGoesWithIt() = runTest(UnconfinedTestDispatcher()) {
        val events = MutableSharedFlow<CoreEvent>()
        val call = MutableStateFlow<String?>(null)
        var settings = CallSoundsModel()
        val player = FakeCuePlayer()
        val cues = CallCues(events, calling(call), backgroundScope, { settings }, player)

        events.emit(CoreEvent.Sound(SoundCue.MIC_MUTED))
        assertEquals("no call, no sound", emptyList<Int>(), player.played)
        assertEquals(0, player.preloads)
        assertEquals("nothing to let go before a call", 0, player.releases)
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
        events.emit(CoreEvent.Sound(SoundCue.DISCONNECTED))
        assertEquals(listOf(R.raw.cue_connected, R.raw.cue_mic_unmuted), player.played)

        // A cue still loading is asked again: switched off meanwhile, or the call over, it's dropped.
        assertTrue(player.wanted.last()())
        settings = CallSoundsModel(off = setOf(CallSoundRow.MicUnmuted))
        assertFalse(player.wanted.last()())
        settings = CallSoundsModel()
        call.value = null
        assertFalse(player.wanted.last()())
        assertEquals("the call over, the player let go", 1, player.releases)

        call.value = "next"
        assertEquals("made again for the next call", 2, player.preloads)
        cues.close()
        assertEquals(2, player.releases)
    }

    @OptIn(ExperimentalCoroutinesApi::class)
    @Test
    fun cuesAndPreviewsPlayAtTheVolumeAndAPreviewGoesWhereTheCallIs() = runTest(UnconfinedTestDispatcher()) {
        val events = MutableSharedFlow<CoreEvent>()
        val call = MutableStateFlow<String?>(null)
        var settings = CallSoundsModel(volume = 40, off = setOf(CallSoundRow.Camera))
        val player = FakeCuePlayer()
        val cues = CallCues(events, calling(call), backgroundScope, { settings }, player)

        // No call: the preview is the phone's to silence; a row switched off still previews.
        assertTrue(cues.preview(CallSoundRow.Camera))
        assertEquals(listOf(R.raw.cue_mic_unmuted to 40), player.previewed)
        assertEquals(emptyList<Int>(), player.played)
        player.silenced = true
        assertFalse(cues.preview(CallSoundRow.Errors))

        call.value = "lounge"
        assertTrue(cues.preview(CallSoundRow.Errors))
        events.emit(CoreEvent.Sound(SoundCue.UNDEAFENED))
        assertEquals(listOf(R.raw.cue_error, R.raw.cue_mic_unmuted), player.played)
        assertEquals(listOf(40, 40), player.volumes)
        assertEquals("nothing out of the call's audio", 1, player.previewed.size)
    }

    /** Core plays its error cue for a failed join too, while the call still shows as connecting. */
    @OptIn(ExperimentalCoroutinesApi::class)
    @Test
    fun aFailedJoinIsSilentAndAModeratorsMuteIsNot() = runTest(UnconfinedTestDispatcher()) {
        val player = FakeCuePlayer()
        val call = MutableStateFlow<VoiceCallModel?>(null)
        val cues = CallCues(MutableSharedFlow(), calling(call), backgroundScope, { CallSoundsModel() }, player, { joined(call.value) })
        call.value = VoiceCallModel("Lounge", CallStatus.Connecting, emptyList())
        cues.onCue(SoundCue.ERROR)
        assertEquals(emptyList<Int>(), player.played)
        for (status in listOf(CallStatus.Connected, CallStatus.Reconnecting)) {
            call.value = VoiceCallModel("Lounge", status, emptyList())
            cues.onCue(SoundCue.ERROR)
        }
        assertEquals(listOf(R.raw.cue_error, R.raw.cue_error), player.played)
    }

    @OptIn(ExperimentalCoroutinesApi::class)
    @Test
    fun aPlayerThatThrowsIsLoggedNotFatal() = runTest(UnconfinedTestDispatcher()) {
        val events = MutableSharedFlow<CoreEvent>()
        val call = MutableStateFlow<String?>("lounge")
        val player = object : CuePlayer {
            var asked = 0
            override fun preload() = throw IllegalStateException("no audio")
            override fun preview(sound: Int, volume: Int) = throw IllegalStateException("no audio")
            override fun play(sound: Int, volume: Int, stillWanted: () -> Boolean) {
                asked++
                throw IllegalStateException("no audio")
            }
            override fun release() = throw IllegalStateException("no audio")
        }
        val cues = CallCues(events, calling(call), backgroundScope, { CallSoundsModel() }, player)
        events.emit(CoreEvent.Sound(SoundCue.USER_JOINED))
        events.emit(CoreEvent.Sound(SoundCue.USER_LEFT))
        assertEquals("the collector survives a throw", 2, player.asked)
        call.value = null
        cues.close()
    }

    private class FakeCuePlayer : CuePlayer {
        var preloads = 0
        var releases = 0
        val played = mutableListOf<Int>()
        val wanted = mutableListOf<() -> Boolean>()

        override fun preload() {
            preloads++
        }

        val volumes = mutableListOf<Int>()
        val previewed = mutableListOf<Pair<Int, Int>>()
        var silenced = false

        override fun play(sound: Int, volume: Int, stillWanted: () -> Boolean) {
            played += sound
            volumes += volume
            wanted += stillWanted
        }

        override fun preview(sound: Int, volume: Int): Boolean {
            if (silenced) return false
            previewed += sound to volume
            return true
        }

        override fun release() {
            releases++
        }
    }
}
