// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.voice

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.nio.ByteBuffer
import java.nio.ByteOrder

/** The soundboard's mix (#1182): resampling to each hook's rate, the end, stop and replace, clipping. */
class SoundboardMixerTest {
    private fun clip(vararg samples: Float, rate: Int = 1_000) = SoundboardClip(samples, rate)

    @Test
    fun aClipAtTheHooksRateIsAddedSampleForSample() {
        val mixer = SoundboardMixer()
        mixer.play(clip(100f, 200f, 300f)) {}
        val frame = floatArrayOf(1f, 1f, 1f, 1f)
        assertTrue(mixer.mixCapture(frame, 4, 1_000))
        assertArrayEquals(floatArrayOf(101f, 201f, 301f, 1f), frame, 0f)
    }

    @Test
    fun aSlowerHookGetsEveryOtherSampleAndAFasterOneInterpolates() {
        val down = clip(0f, 100f, 200f, 300f, 400f)
        val half = FloatArray(3)
        SoundboardMixer.mixInto(down, SoundboardMixer.Cursor(), half, 3, 500)
        assertArrayEquals(floatArrayOf(0f, 200f, 400f), half, 0.001f)

        val up = FloatArray(4)
        SoundboardMixer.mixInto(clip(0f, 100f, 200f), SoundboardMixer.Cursor(), up, 4, 2_000)
        assertArrayEquals(floatArrayOf(0f, 50f, 100f, 150f), up, 0.001f)
    }

    @Test
    fun aRateChangeMidSoundKeepsItsPlaceInTime() {
        val place = SoundboardMixer.Cursor()
        val sound = clip(*FloatArray(10) { it * 10f })
        SoundboardMixer.mixInto(sound, place, FloatArray(4), 4, 1_000)
        // 4 ms in: at 2 kHz the next sample is the clip's fifth, then halfway to its sixth.
        val next = FloatArray(2)
        SoundboardMixer.mixInto(sound, place, next, 2, 2_000)
        assertArrayEquals(floatArrayOf(40f, 45f), next, 0.001f)
    }

    @Test
    fun theCaptureSideEndsTheSoundOnceAndThePlayoutSideNever() {
        val mixer = SoundboardMixer()
        var ends = 0
        mixer.play(clip(1f, 1f, 1f)) { ends++ }
        assertTrue(mixer.mixRender(FloatArray(10), 10, 1_000))
        assertTrue("the playout reaching the end does not end it", mixer.active)
        assertTrue(mixer.mixCapture(FloatArray(2), 2, 1_000))
        assertEquals(0, ends)
        assertTrue(mixer.mixCapture(FloatArray(2), 2, 1_000))
        assertEquals(1, ends)
        assertFalse(mixer.active)
        assertFalse(mixer.mixCapture(FloatArray(2), 2, 1_000))
        assertEquals(1, ends)
    }

    @Test
    fun stopSilencesItWithoutItsEndAndANewSoundReplacesTheOld() {
        val mixer = SoundboardMixer()
        var firstEnded = false
        mixer.play(clip(5f, 5f)) { firstEnded = true }
        mixer.play(clip(7f)) {}
        val frame = FloatArray(1)
        mixer.mixCapture(frame, 1, 1_000)
        assertEquals(7f, frame[0])
        assertFalse(firstEnded)

        mixer.play(clip(9f, 9f, 9f)) {}
        assertTrue(mixer.stop())
        val silent = FloatArray(2)
        assertFalse(mixer.mixCapture(silent, 2, 1_000))
        assertArrayEquals(FloatArray(2), silent, 0f)
        assertFalse("nothing left to stop", mixer.stop())
    }

    @Test
    fun theMixIsClippedTo16Bits() {
        val mixer = SoundboardMixer()
        mixer.play(clip(30_000f, -30_000f)) {}
        val frame = floatArrayOf(10_000f, -10_000f)
        mixer.mixCapture(frame, 2, 1_000)
        assertArrayEquals(floatArrayOf(32_767f, -32_768f), frame, 0f)
    }

    @Test
    fun thePlayoutHookWritesTheMixIntoTheSdksBufferAtTheRateItWasGiven() {
        val mixer = SoundboardMixer()
        mixer.play(clip(100f, 200f, 300f, 400f, rate = 32_000)) {}
        val processor = soundRenderProcessor(mixer, EventSounds())
        processor.initializeAudioProcessing(16_000, 1)
        val buffer = ByteBuffer.allocateDirect(4 * 4).order(ByteOrder.nativeOrder())
        processor.processAudio(1, 2, buffer)
        val floats = buffer.asFloatBuffer()
        assertEquals(100f, floats.get(0))
        assertEquals(300f, floats.get(1))
        assertEquals("only the frame's samples", 0f, floats.get(2))
    }

    @Test
    fun withNothingPlayingTheSdksBufferIsLeftAlone() {
        val processor = soundRenderProcessor(SoundboardMixer(), EventSounds())
        val buffer = ByteBuffer.allocateDirect(4 * 2).order(ByteOrder.nativeOrder())
        buffer.asFloatBuffer().put(floatArrayOf(3f, 4f))
        processor.processAudio(1, 2, buffer)
        assertEquals(3f, buffer.asFloatBuffer().get(0))
        assertEquals(4f, buffer.asFloatBuffer().get(1))
    }

    @Test
    fun theMicProcessorMixesTheSoundAfterItsGate() {
        val mixer = SoundboardMixer()
        // A gate at 100 closes on silence after its hangover, zeroing the mic: the sound still goes out.
        val mic = MicProcessor(nowMs = { 0L }, soundboard = mixer)
        mic.update(inputVolume = 100, sensitivity = 100)
        mixer.play(SoundboardClip(FloatArray(48_000) { 1_000f }, 48_000)) {}
        val samples = FloatArray(480)
        val frame = java.nio.FloatBuffer.wrap(samples)
        repeat(50) {
            // Each frame is fresh silence from the mic; the last one's mix must not count.
            samples.fill(0f)
            frame.position(0)
            mic.process(frame, 480)
        }
        assertEquals(1_000f, frame.get(0))
        assertTrue("the gate judged the mic, not the sound", (mic.state()?.level ?: 0f) < 1f)
    }

    @Test
    fun ourPlayoutFollowsTheOutputVolumeAndTheCallHearsItAsIs() {
        val mixer = SoundboardMixer()
        mixer.renderGain = 0.5f
        mixer.play(SoundboardClip(FloatArray(10) { 1_000f }, 48_000)) {}
        val heard = FloatArray(2)
        mixer.mixRender(heard, 2, 48_000)
        assertEquals(500f, heard[0])
        val sent = FloatArray(2)
        mixer.mixCapture(sent, 2, 48_000)
        assertEquals(1_000f, sent[0])
    }

    @Test
    fun onlySixteenBitAndFloatPcmAreRead() {
        val collector = PcmCollector()
        val bytes = java.nio.ByteBuffer.allocate(8).order(java.nio.ByteOrder.nativeOrder())
        for (other in listOf(android.media.AudioFormat.ENCODING_PCM_8BIT, android.media.AudioFormat.ENCODING_PCM_24BIT_PACKED, android.media.AudioFormat.ENCODING_PCM_32BIT)) {
            try {
                collector.add(bytes.duplicate(), 1, other)
                org.junit.Assert.fail("encoding $other should be refused")
            } catch (refused: IllegalArgumentException) {
                assertEquals(app.semaphorechat.android.screens.CallSoundboardText.UNREADABLE, refused.message)
            }
        }
        bytes.asShortBuffer().put(shortArrayOf(100, 200))
        collector.add(bytes.duplicate().limit(4) as java.nio.ByteBuffer, 1, android.media.AudioFormat.ENCODING_PCM_16BIT)
        assertEquals(2, collector.size)
    }

    @Test
    fun aDecodePastItsDeadlineIsRefused() {
        var now = 1_000L
        val deadline = DecodeDeadline({ now }, 5_000L)
        now += 5_000L
        deadline.check()
        now += 1
        try {
            deadline.check()
            org.junit.Assert.fail("past the deadline")
        } catch (refused: IllegalArgumentException) {
            assertEquals(app.semaphorechat.android.screens.CallSoundboardText.UNREADABLE, refused.message)
        }
    }
}
