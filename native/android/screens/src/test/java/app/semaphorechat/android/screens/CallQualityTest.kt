// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import app.semaphorechat.android.kit.voice.CallQuality
import app.semaphorechat.android.kit.voice.VoiceParticipant
import app.semaphorechat.android.kit.voice.bars
import app.semaphorechat.android.kit.voice.description
import app.semaphorechat.android.kit.voice.isTrouble
import app.semaphorechat.android.kit.voice.label
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** The connection-quality indicator's rules (#1183), as desktop's `QualityLevel`. */
class CallQualityTest {
    @Test
    fun barsAndLabelsFollowDesktop() {
        assertEquals(
            listOf(0, 3, 2, 1, 1, 1),
            listOf(CallQuality.Unknown, CallQuality.Excellent, CallQuality.Good, CallQuality.Poor, CallQuality.Lost, CallQuality.Reconnecting).map { it.bars() },
        )
        assertEquals("Good connection", CallQuality.Excellent.label())
        assertEquals("Poor connection", CallQuality.Poor.label())
        assertEquals("Bad connection", CallQuality.Lost.label())
        assertEquals("Checking connection", CallQuality.Unknown.label())
    }

    @Test
    fun onlyPoorAndLostAreTroubleOnATile() {
        assertEquals(setOf(CallQuality.Poor, CallQuality.Lost), CallQuality.entries.filter { it.isTrouble() }.toSet())
    }

    @Test
    fun aTileSaysATroubledConnectionAndNothingForAHealthyOne() {
        val sam = VoiceParticipant("u-sam", "Sam", muted = true)
        assertEquals("Sam, muted", sam.copy(quality = CallQuality.Good).description())
        assertEquals("Sam, muted", sam.description())
        assertEquals("Sam, muted, poor connection", sam.copy(quality = CallQuality.Poor).description())
        assertEquals("Sam, muted, bad connection", sam.copy(quality = CallQuality.Lost).description())
    }

    @Test
    fun yourQualityIsYourParticipantsOrReconnecting() {
        val me = VoiceParticipant("u-me", "Me", self = true, quality = CallQuality.Poor)
        val sam = VoiceParticipant("u-sam", "Sam", quality = CallQuality.Excellent)
        assertEquals(CallQuality.Poor, VoiceCallModel("Lounge", CallStatus.Connected, listOf(sam, me)).selfQuality())
        assertEquals(CallQuality.Reconnecting, VoiceCallModel("Lounge", CallStatus.Reconnecting, listOf(sam, me)).selfQuality())
        assertEquals(CallQuality.Unknown, VoiceCallModel("Lounge", CallStatus.Connected, listOf(sam)).selfQuality())
    }

    @Test
    fun callSoundsPlayOnlyWithTheSwitchAndTheirRowOn() {
        val all = CallSoundsModel()
        assertTrue(CallSoundRow.entries.all { all.plays(it) })
        val some = CallSoundsModel(off = setOf(CallSoundRow.JoinLeave))
        assertFalse(some.plays(CallSoundRow.JoinLeave))
        assertTrue(some.plays(CallSoundRow.MicMuted))
        assertTrue(CallSoundRow.entries.none { CallSoundsModel(enabled = false).plays(it) })
        assertEquals(CallSoundRow.entries.toList(), CallSoundRow.entries.map { CallSoundRow.fromKey(it.key) })
    }
}
