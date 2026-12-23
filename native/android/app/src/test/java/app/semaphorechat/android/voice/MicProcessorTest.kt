// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.voice

import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.nio.FloatBuffer
import kotlin.math.PI
import kotlin.math.sin
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The mic's input volume, level and gate: the frames WebRTC hands the SDK's capture
 * post-processor, the clipping, the gate's hangover and the threshold's comparison.
 */
class MicProcessorTest {
    private var clock = 0L
    private val mic = MicProcessor(nowMs = { clock })

    /** A continuous sine, [count] samples at a time, at [rate]. */
    private class Tone(private val hz: Double, private val amplitude: Double, private val rate: Int = 48_000) {
        private var n = 0L

        fun next(count: Int): FloatArray = FloatArray(count) {
            (amplitude * sin(2 * PI * hz * (n++).toDouble() / rate)).toFloat()
        }
    }

    /** Runs [frame] through the processor as 10 ms of 48 kHz and returns what it left there. */
    private fun run(frame: FloatArray, processor: MicProcessor = mic): FloatArray {
        val buffer = FloatBuffer.wrap(frame.copyOf())
        processor.process(buffer, frame.size)
        clock += 10
        return buffer.array()
    }

    /** The level a steady tone settles at. */
    private fun settledLevel(hz: Double, amplitude: Double): Float {
        val probe = MicProcessor(nowMs = { 0L })
        val tone = Tone(hz, amplitude)
        repeat(20) { probe.process(FloatBuffer.wrap(tone.next(480)), 480) }
        return checkNotNull(probe.level())
    }

    // ----- input volume ----------------------------------------------------------------------------

    @Test
    fun atUnityAndNoGateAFrameIsUntouched() {
        val frame = Tone(440.0, 8_000.0).next(480)
        assertArrayEquals(frame, run(frame), 0f)
    }

    @Test
    fun inputVolumeScalesTheFrame() {
        mic.update(inputVolume = 150, sensitivity = 0)
        val frame = floatArrayOf(100f, -200f, 0f, 1_000.5f)
        assertArrayEquals(floatArrayOf(150f, -300f, 0f, 1_500.75f), run(frame), 0.001f)
    }

    @Test
    fun boostedSamplesClipAtSixteenBits() {
        mic.update(inputVolume = 200, sensitivity = 0)
        val out = run(floatArrayOf(20_000f, -20_000f, 16_383f, -16_384f, 32_767f, -32_768f))
        assertArrayEquals(floatArrayOf(32_767f, -32_768f, 32_766f, -32_768f, 32_767f, -32_768f), out, 0f)
    }

    @Test
    fun zeroInputVolumeSilences() {
        mic.update(inputVolume = 0, sensitivity = 0)
        assertTrue(run(Tone(440.0, 8_000.0).next(480)).all { it == 0f })
    }

    @Test
    fun outOfRangeSettingsAreClamped() {
        mic.update(inputVolume = 500, sensitivity = -3)
        assertArrayEquals("500% is 200%", floatArrayOf(200f), run(floatArrayOf(100f)), 0f)
        mic.update(inputVolume = -10, sensitivity = 0)
        assertArrayEquals("below 0% is 0%", floatArrayOf(0f), run(floatArrayOf(100f)), 0f)
    }

    @Test
    fun aVolumeChangeAppliesOnTheNextFrame() {
        assertArrayEquals(floatArrayOf(100f), run(floatArrayOf(100f)), 0f)
        mic.update(inputVolume = 50, sensitivity = 0)
        assertArrayEquals(floatArrayOf(50f), run(floatArrayOf(100f)), 0f)
    }

    // ----- frame edges -----------------------------------------------------------------------------

    @Test
    fun theSdksByteBufferIsReadInNativeOrderWhateverItsOrderFlag() {
        mic.update(inputVolume = 200, sensitivity = 0)
        val bytes = ByteBuffer.allocateDirect(4 * 4)
        bytes.duplicate().order(ByteOrder.nativeOrder()).asFloatBuffer().put(floatArrayOf(1f, -2f, 3f, 4f))
        // A direct buffer from JNI says big-endian while its bytes are the platform's.
        bytes.order(if (ByteOrder.nativeOrder() == ByteOrder.LITTLE_ENDIAN) ByteOrder.BIG_ENDIAN else ByteOrder.LITTLE_ENDIAN)
        mic.processAudio(1, 4, bytes)
        val out = FloatArray(4)
        bytes.duplicate().order(ByteOrder.nativeOrder()).asFloatBuffer().get(out)
        assertArrayEquals(floatArrayOf(2f, -4f, 6f, 8f), out, 0f)
        assertEquals("the buffer's position is left alone", 0, bytes.position())
    }

    @Test
    fun moreFramesThanTheBufferHoldsStopsAtItsEnd() {
        mic.update(inputVolume = 200, sensitivity = 0)
        val bytes = ByteBuffer.allocateDirect(3 * 4).order(ByteOrder.nativeOrder())
        bytes.asFloatBuffer().put(floatArrayOf(1f, 2f, 3f))
        mic.processAudio(3, 480, bytes)
        val out = FloatArray(3)
        bytes.asFloatBuffer().get(out)
        assertArrayEquals(floatArrayOf(2f, 4f, 6f), out, 0f)
    }

    @Test
    fun onlyTheFramesCountedAreTouched() {
        mic.update(inputVolume = 200, sensitivity = 0)
        val bytes = ByteBuffer.allocateDirect(4 * 4).order(ByteOrder.nativeOrder())
        bytes.asFloatBuffer().put(floatArrayOf(1f, 2f, 3f, 4f))
        mic.processAudio(1, 2, bytes)
        val out = FloatArray(4)
        bytes.asFloatBuffer().get(out)
        assertArrayEquals(floatArrayOf(2f, 4f, 3f, 4f), out, 0f)
    }

    @Test
    fun anEmptyFrameDoesNothing() {
        mic.update(inputVolume = 200, sensitivity = 50)
        mic.processAudio(1, 0, ByteBuffer.allocateDirect(0))
        assertNull("no frame, no level", mic.level())
    }

    @Test
    fun framesShorterAndLongerThanTheTransformAreMeasured() {
        mic.initializeAudioProcessing(16_000, 1)
        val short = Tone(1_000.0, 10_000.0, rate = 16_000)
        repeat(20) { mic.process(FloatBuffer.wrap(short.next(160)), 160) }
        val at16k = checkNotNull(mic.level())
        assertTrue("a 16 kHz tone has a level ($at16k)", at16k > 5f)

        val long = MicProcessor(nowMs = { 0L })
        long.initializeAudioProcessing(96_000, 1)
        val tone = Tone(1_000.0, 10_000.0, rate = 96_000)
        repeat(20) { long.process(FloatBuffer.wrap(tone.next(960)), 960) }
        assertTrue("a 960-sample frame has a level too", checkNotNull(long.level()) > 5f)
    }

    // ----- level -----------------------------------------------------------------------------------

    @Test
    fun silenceHasLevelZeroAndLouderIsHigher() {
        assertEquals(0f, settledLevel(1_000.0, 0.0), 0f)
        val quiet = settledLevel(1_000.0, 300.0)
        val loud = settledLevel(1_000.0, 10_000.0)
        assertTrue("quiet $quiet < loud $loud", quiet < loud)
        assertTrue("the level stays in 0..100 ($loud)", loud in 0f..100f)
    }

    @Test
    fun aToneOutsideTheVoiceBandBarelyCounts() {
        val voice = settledLevel(1_000.0, 10_000.0)
        val high = settledLevel(15_000.0, 10_000.0)
        assertTrue("15 kHz ($high) counts less than 1 kHz ($voice)", high < voice)
    }

    @Test
    fun theLevelGoesStaleWithoutFrames() {
        assertNull("before any frame", mic.level())
        run(Tone(1_000.0, 10_000.0).next(480))
        assertNotNull(mic.level())
        // run() moved the clock on 10 ms past the frame.
        clock += MicProcessor.STALE_MS - 10
        assertNotNull("still fresh at the limit", mic.level())
        clock += 1
        assertNull("stale after it", mic.level())
    }

    // ----- gate ------------------------------------------------------------------------------------

    @Test
    fun noGateAtThresholdZeroEvenForSilence() {
        mic.update(inputVolume = 100, sensitivity = 0)
        val quiet = Tone(1_000.0, 2.0)
        repeat(100) {
            val frame = quiet.next(480)
            assertArrayEquals(frame, run(frame), 0f)
        }
    }

    @Test
    fun theGateStartsOpenAndClosesAfterTheHangover() {
        val loud = settledLevel(1_000.0, 10_000.0)
        val threshold = (loud / 2).toInt()
        mic.update(inputVolume = 100, sensitivity = threshold)
        val quiet = Tone(1_000.0, 2.0)
        val frames = VadGate.HOLD_OPEN_MS / 10
        repeat(frames - 1) { i ->
            val frame = quiet.next(480)
            assertArrayEquals("frame ${i + 1} is inside the hangover", frame, run(frame), 0f)
        }
        assertTrue("frame $frames closes the gate", run(quiet.next(480)).all { it == 0f })
        assertTrue("and it stays closed", run(quiet.next(480)).all { it == 0f })
    }

    @Test
    fun theGateReopensOnlyAfterTheMinimumClosedTime() {
        val gate = VadGate()
        repeat(30) { gate.step(0f, 30) }
        assertFalse(gate.open)
        repeat(VadGate.MIN_CLOSED_MS / 10 - 1) {
            assertFalse("closed for ${(it + 1) * 10} ms: stays closed", gate.step(90f, 30))
        }
        assertTrue("at ${VadGate.MIN_CLOSED_MS} ms it opens", gate.step(90f, 30))
    }

    @Test
    fun speechReopensTheGateThroughTheProcessor() {
        val loud = settledLevel(1_000.0, 10_000.0)
        mic.update(inputVolume = 100, sensitivity = (loud / 2).toInt())
        val quiet = Tone(1_000.0, 2.0)
        repeat(40) { run(quiet.next(480)) }
        assertTrue(run(quiet.next(480)).all { it == 0f })
        val speech = Tone(1_000.0, 10_000.0)
        val opened = (1..20).firstOrNull { run(speech.next(480)).any { it != 0f } }
        assertNotNull("speech opens the gate", opened)
    }

    @Test
    fun hysteresisKeepsTheGateOpenJustUnderTheThreshold() {
        val gate = VadGate()
        repeat(100) { assertTrue("above threshold less 5", gate.step(25.5f, 30)) }
        repeat(29) { assertTrue("hangover", gate.step(25f, 30)) }
        assertFalse("at threshold less 5 exactly it counts as quiet", gate.step(25f, 30))
    }

    @Test
    fun theThresholdIsComparedUnrounded() {
        val gate = VadGate()
        repeat(30) { gate.step(0f, 30) }
        repeat(10) { gate.step(0f, 30) }
        assertFalse("a level equal to the threshold does not open it", gate.step(30f, 30))
        assertFalse("nor does 30.0 from rounding", gate.step(29.6f, 30))
        assertTrue("just above it does", gate.step(30.01f, 30))
    }

    @Test
    fun aLowThresholdsHysteresisFloorsAtZero() {
        val gate = VadGate()
        repeat(29) { assertTrue(gate.step(0f, 3)) }
        assertFalse("level 0 is not above max(0, 3 - 5)", gate.step(0f, 3))
        repeat(10) { gate.step(0f, 3) }
        assertTrue("any sound above 3 opens it", gate.step(3.5f, 3))
        assertTrue("and 0.1 keeps it open", gate.step(0.1f, 3))
    }

    @Test
    fun turningTheGateOffOpensItAtOnce() {
        mic.update(inputVolume = 100, sensitivity = 100)
        val quiet = Tone(1_000.0, 2.0)
        repeat(40) { run(quiet.next(480)) }
        assertTrue(run(quiet.next(480)).all { it == 0f })
        mic.update(inputVolume = 100, sensitivity = 0)
        val frame = quiet.next(480)
        assertArrayEquals(frame, run(frame), 0f)
    }

    // ----- push to talk ---------------------------------------------------------------------------

    @Test
    fun pushToTalkStartsClosedAndOpensOnlyWhileHeld() {
        mic.update(inputVolume = 100, sensitivity = 0, pushToTalk = true)
        val tone = Tone(1_000.0, 10_000.0)
        assertTrue("closed until the button is held", run(tone.next(480)).all { it == 0f })
        assertEquals(false, mic.state()?.sending)

        mic.setPushToTalkHeld(true)
        val held = tone.next(480)
        assertArrayEquals("held: the frame goes out as captured", held, run(held), 0f)
        assertEquals(true, mic.state()?.sending)

        mic.setPushToTalkHeld(false)
        assertTrue("released: closed again", run(tone.next(480)).all { it == 0f })
        assertEquals(false, mic.state()?.sending)
    }

    @Test
    fun pushToTalkSendsWhileHeldWhateverTheThreshold() {
        // The threshold is voice activity's: under push to talk it cannot close a held mic.
        mic.update(inputVolume = 100, sensitivity = 100, pushToTalk = true)
        mic.setPushToTalkHeld(true)
        val quiet = Tone(1_000.0, 2.0)
        val frame = quiet.next(480)
        assertArrayEquals(frame, run(frame), 0f)
    }

    @Test
    fun voiceActivityIgnoresTheHeldButton() {
        mic.update(inputVolume = 100, sensitivity = 0, pushToTalk = false)
        mic.setPushToTalkHeld(true)
        val tone = Tone(1_000.0, 10_000.0)
        val frame = tone.next(480)
        assertArrayEquals("voice activity sends as it did before", frame, run(frame), 0f)
        mic.setPushToTalkHeld(false)
        val after = tone.next(480)
        assertArrayEquals("and a release does not close it", after, run(after), 0f)
    }

    @Test
    fun aNewCallUnderPushToTalkNeedsTheButton() {
        // The hold is the button's, not the call's: a new call from the processor alone never
        // opens the gate, and the engine closes the button's hold in connect/disconnect.
        mic.update(inputVolume = 100, sensitivity = 0, pushToTalk = true)
        val tone = Tone(1_000.0, 10_000.0)
        assertTrue("no hold: silent", run(tone.next(480)).all { it == 0f })
        mic.newCall()
        assertTrue("a new call alone does not open it", run(tone.next(480)).all { it == 0f })

        mic.setPushToTalkHeld(true)
        assertTrue("held: it sends", run(tone.next(480)).any { it != 0f })
        mic.setPushToTalkHeld(false)
        assertTrue("released: silent again", run(tone.next(480)).all { it == 0f })
    }

    @Test
    fun theGateWorksOnTheBoostedSignal() {
        val gate = VadGate()
        assertTrue("open at the start, as the web", gate.open)
        // A tone too quiet at 100% passes a gate once boosted past it.
        val quiet = settledLevel(1_000.0, 300.0)
        val boosted = settledLevel(1_000.0, 600.0)
        assertTrue("$boosted > $quiet", boosted > quiet)
        mic.update(inputVolume = 200, sensitivity = Math.round((quiet + boosted) / 2))
        val tone = Tone(1_000.0, 300.0)
        repeat(60) { run(tone.next(480)) }
        assertTrue("still sending", run(tone.next(480)).any { it != 0f })
    }

    @Test
    fun theCountersDoNotOverflowInALongCall() {
        val gate = VadGate()
        repeat(200_000) { gate.step(0f, 30, frameMs = 20_000) }
        assertFalse(gate.open)
        assertTrue("it still opens", gate.step(90f, 30, frameMs = 20_000))
    }

    // ----- the meter's state, new calls, the cached view ------------------------------------------

    @Test
    fun theStateSaysSendingThroughTheHangoverAndNotAfter() {
        val loud = settledLevel(1_000.0, 10_000.0)
        mic.update(inputVolume = 100, sensitivity = (loud / 2).toInt())
        val speech = Tone(1_000.0, 10_000.0)
        repeat(20) { run(speech.next(480)) }
        assertEquals(true, mic.state()?.sending)
        val quiet = Tone(1_000.0, 2.0)
        // The level falls over a few frames (its smoothing); the hangover lasts 30.
        val held = (1 until VadGate.HOLD_OPEN_MS / 10).firstNotNullOfOrNull {
            run(quiet.next(480))
            mic.state()?.takeIf { state -> state.level < loud / 2 }
        }
        assertNotNull("the level drops under the threshold inside the hangover", held)
        assertTrue("and the gate is held open, and the meter says so", held!!.sending)
        repeat(40) { run(quiet.next(480)) }
        assertEquals(false, mic.state()?.sending)
    }

    @Test
    fun aNewCallOpensAGateTheLastCallClosed() {
        mic.update(inputVolume = 100, sensitivity = 40)
        val quiet = Tone(1_000.0, 2.0)
        repeat(40) { run(quiet.next(480)) }
        assertEquals(false, mic.state()?.sending)
        mic.newCall()
        val frame = quiet.next(480)
        assertArrayEquals("the first frame of the next call goes out", frame, run(frame), 0f)
        assertEquals(true, mic.state()?.sending)
    }

    @Test
    fun aClosedMicSendsOnlySilenceWhateverElseIsOpen() {
        val sounds = SoundboardMixer()
        val mic = MicProcessor(nowMs = { clock }, soundboard = sounds)
        mic.update(inputVolume = 100, sensitivity = 0, pushToTalk = true)
        mic.setPushToTalkHeld(true)
        sounds.play(SoundboardClip(FloatArray(48_000) { 5_000f }, 48_000)) {}
        val tone = Tone(1_000.0, 10_000.0)
        assertTrue(run(tone.next(480), mic).any { it != 0f })

        mic.setOpen(false)
        assertTrue("voice and sound", run(tone.next(480), mic).all { it == 0f })
        assertEquals(false, mic.state()?.sending)
        mic.setPushToTalkHeld(false)
        mic.setPushToTalkHeld(true)
        mic.newCall()
        assertTrue("neither the button nor a call opens it", run(tone.next(480), mic).all { it == 0f })

        mic.setOpen(true)
        assertTrue(run(tone.next(480), mic).any { it != 0f })
        mic.setPushToTalkHeld(false)
        sounds.stop()
        assertTrue("push to talk still rules an open mic", run(tone.next(480), mic).all { it == 0f })
    }

    @Test
    fun aMicOpenedAgainSendsItsFirstFrameWhole() {
        mic.update(inputVolume = 100, sensitivity = 40)
        val quiet = Tone(1_000.0, 2.0)
        mic.setOpen(false)
        repeat(40) { run(quiet.next(480)) }
        mic.setOpen(true)
        val first = quiet.next(480)
        assertArrayEquals("not cut off by a gate that closed meanwhile", first, run(first), 0f)

        repeat(40) { run(quiet.next(480)) }
        mic.setOpen(true)
        assertEquals("opening an open one changes nothing", false, mic.state()?.sending)
        assertTrue(run(quiet.next(480)).all { it == 0f })
    }

    @Test
    fun webrtcRestartingProcessingOpensTheGateAtTheSameRate() {
        mic.update(inputVolume = 100, sensitivity = 40)
        val quiet = Tone(1_000.0, 2.0)
        repeat(40) { run(quiet.next(480)) }
        assertEquals(false, mic.state()?.sending)
        mic.initializeAudioProcessing(48_000, 1)
        val frame = quiet.next(480)
        assertArrayEquals(frame, run(frame), 0f)
        repeat(40) { run(quiet.next(480)) }
        mic.resetAudioProcessing(48_000)
        assertArrayEquals(frame, run(frame), 0f)
    }

    @Test
    fun theSameBufferFrameAfterFrameIsReadAfreshEachTime() {
        mic.update(inputVolume = 200, sensitivity = 0)
        val bytes = ByteBuffer.allocateDirect(2 * 4).order(ByteOrder.nativeOrder())
        val floats = bytes.asFloatBuffer()
        for (value in listOf(1f, 7f, -3f)) {
            floats.put(0, value).put(1, value + 1)
            mic.processAudio(1, 2, bytes)
            assertEquals(value * 2, floats.get(0), 0f)
            assertEquals((value + 1) * 2, floats.get(1), 0f)
        }
    }
}
