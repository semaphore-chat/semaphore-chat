// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.voice

import io.livekit.android.audio.AudioProcessorInterface
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.nio.FloatBuffer
import kotlin.math.ceil
import kotlin.math.cos
import kotlin.math.floor
import kotlin.math.log10
import kotlin.math.max
import kotlin.math.min
import kotlin.math.sin
import kotlin.math.sqrt

/**
 * The mic's input volume and voice-activity gate, as the SDK's capture post-processor
 * (`AudioProcessingController.setCapturePostProcessing`). WebRTC calls it after its own noise
 * suppression, echo cancellation and gain control, every 10 ms, with channel 0 of the capture as
 * full-band 32-bit floats in 16-bit sample range (webrtc-sdk's `ExternalAudioProcessor::Process`).
 *
 * Each frame: the input volume scales it (clipped to 16 bits), the web's voice level is measured
 * on the result, the gate silences it while closed, and the soundboard's sound is added last. A mic
 * that is not [setOpen] sends only silence, sound and all. Settings are read from volatiles, so a
 * change applies on the next frame.
 */
class MicProcessor(
    private val nowMs: () -> Long = { System.nanoTime() / 1_000_000 },
    /** The soundboard's sound, mixed in after the gate and the level, so neither judges it. */
    private val soundboard: SoundboardMixer? = null,
) : AudioProcessorInterface {
    @Volatile private var gain = 1f
    @Volatile private var threshold = 0

    /** Push to talk: the mic sends only while [held] (the call bar's button is down). */
    @Volatile private var pushToTalk = false
    @Volatile private var held = false

    /** Whether anything may go out at all; see [setOpen]. */
    @Volatile private var live = true

    @Volatile private var lastLevel = 0f
    @Volatile private var lastOpen = true
    @Volatile private var lastFrameAtMs = Long.MIN_VALUE

    /** Set by [newCall]; the audio thread starts the gate and the level afresh on its next frame. */
    @Volatile private var fresh = false

    // Touched only on the audio thread.
    private var sampleRate = 48_000
    private var level = VoiceLevel(sampleRate)
    private var gate = VadGate()
    private var scratch = FloatArray(0)

    /** The float view of the SDK's buffer, made once: webrtc-sdk hands the same buffer every frame. */
    private var source: ByteBuffer? = null
    private var view: FloatBuffer? = null

    /**
     * Input volume in percent (0..200), the gate's threshold (0..100; 0 = no gate), and whether
     * the mic is on push to talk (the threshold then only decides the ring).
     */
    fun update(inputVolume: Int, sensitivity: Int, pushToTalk: Boolean = false) {
        gain = inputVolume.coerceIn(0, MediaSettings.MAX_VOLUME) / 100f
        threshold = sensitivity.coerceIn(0, MediaSettings.MAX_SENSITIVITY)
        this.pushToTalk = pushToTalk
    }

    /**
     * The push-to-talk button's state: the mic sends only while it is held. A release, a pointer
     * cancel or the bar leaving the screen all arrive here as `false`.
     */
    fun setPushToTalkHeld(held: Boolean) {
        this.held = held
    }

    /**
     * Closed, every frame goes out silent from the next one on. Opened again,
     * the gate starts afresh, so the first word is not cut off.
     */
    fun setOpen(open: Boolean) {
        // In this order: a frame that sees it open also sees that it starts afresh.
        if (open && !live) fresh = true
        live = open
    }

    /**
     * The mic's level now (0..100) and whether the gate is sending, or null when no frame has
     * come for a while (no call, no mic). The meter shows the gate's own state, hangover and all.
     */
    fun state(): MicState? {
        val at = lastFrameAtMs
        if (at == Long.MIN_VALUE || nowMs() - at > STALE_MS) return null
        return MicState(lastLevel, lastOpen)
    }

    /** The mic's level now, or null; see [state]. */
    fun level(): Float? = state()?.level

    /**
     * A call starts: the gate opens again, as at the web's start, so the first words go out even
     * if the last call ended with it closed; the level's history goes too.
     */
    fun newCall() {
        fresh = true
    }

    override fun isEnabled(): Boolean = true

    override fun getName(): String = "semaphore-mic"

    override fun initializeAudioProcessing(sampleRateHz: Int, numChannels: Int) {
        reset(sampleRateHz)
    }

    override fun resetAudioProcessing(newRate: Int) {
        reset(newRate)
    }

    /** WebRTC (re)starts processing: the gate and the level start afresh, at the new rate. */
    private fun reset(rate: Int) {
        if (rate > 0) sampleRate = rate
        level = VoiceLevel(sampleRate)
        gate = VadGate()
        fresh = false
    }

    override fun processAudio(numBands: Int, numFrames: Int, buffer: ByteBuffer) {
        val floats = if (buffer === source) {
            view!!
        } else {
            buffer.duplicate().order(ByteOrder.nativeOrder()).asFloatBuffer().also {
                source = buffer
                view = it
            }
        }
        process(floats, min(numFrames, floats.remaining()))
    }

    /** One frame of [count] samples at the start of [samples], changed in place. */
    internal fun process(samples: FloatBuffer, count: Int) {
        if (count <= 0) return
        val wasLive = live
        if (fresh) reset(sampleRate)
        if (scratch.size < count) scratch = FloatArray(count)
        val frame = scratch
        val start = samples.position()
        samples.get(frame, 0, count)
        val g = gain
        if (g != 1f) {
            for (i in 0 until count) frame[i] = (frame[i] * g).coerceIn(-32_768f, 32_767f)
        }
        val now = level.push(frame, count)
        val frameMs = max(1, count * 1000 / sampleRate)
        // Voice activity's gate keeps running under push to talk, so a switch back to it is live.
        val voiceActive = gate.step(now, threshold, frameMs)
        val open = if (pushToTalk) held else voiceActive
        if (!open) frame.fill(0f, 0, count)
        val mixed = soundboard?.mixCapture(frame, count, sampleRate) == true
        // Last, and read again: it may have closed during this frame.
        val silent = !wasLive || !live
        if (silent) frame.fill(0f, 0, count)
        if (g != 1f || !open || mixed || silent) {
            samples.position(start)
            samples.put(frame, 0, count)
        }
        samples.position(start)
        lastLevel = now
        lastOpen = open && !silent
        lastFrameAtMs = nowMs()
    }

    companion object {
        /** After this long with no frame, there is no level to show. */
        const val STALE_MS = 500L
    }
}

/**
 * The web client's 0..100 voice level (`computeVoiceLevel` over an `AnalyserNode` with
 * `fftSize = 256`, `smoothingTimeConstant = 0.5`), as desktop's `audio/vad.rs` computes it: a
 * Blackman-windowed 256-point DFT of the latest samples over the 80 Hz to 4 kHz bins, each bin
 * smoothed over time, in dB, mapped from -100..-30 dB onto 0..255, averaged and scaled to 0..100.
 */
internal class VoiceLevel(sampleRate: Int) {
    private val history = FloatArray(FFT)
    private val window = DoubleArray(FFT) { n ->
        val x = 2.0 * Math.PI * n / FFT
        0.42 - 0.5 * cos(x) + 0.08 * cos(2.0 * x)
    }
    private val cosines = DoubleArray(FFT) { k -> cos(-2.0 * Math.PI * k / FFT) }
    private val sines = DoubleArray(FFT) { k -> sin(-2.0 * Math.PI * k / FFT) }
    private val firstBin: Int
    private val smoothed: DoubleArray

    init {
        val binHz = sampleRate.toDouble() / FFT
        firstBin = max(1, floor(80.0 / binHz).toInt())
        val endBin = min(FFT / 2, ceil(4000.0 / binHz).toInt())
        smoothed = DoubleArray(max(1, endBin - firstBin))
    }

    /** Takes the next [count] samples of [frame] (16-bit range) and returns the level now. */
    fun push(frame: FloatArray, count: Int): Float {
        val take = min(count, FFT)
        System.arraycopy(history, take, history, 0, FFT - take)
        for (i in 0 until take) history[FFT - take + i] = frame[count - take + i] / 32_768f
        var sum = 0.0
        for (offset in smoothed.indices) {
            val bin = firstBin + offset
            var re = 0.0
            var im = 0.0
            for (n in 0 until FFT) {
                val value = history[n] * window[n]
                val k = (bin * n) % FFT
                re += value * cosines[k]
                im += value * sines[k]
            }
            val magnitude = sqrt(re * re + im * im) / FFT
            smoothed[offset] = SMOOTHING * smoothed[offset] + (1.0 - SMOOTHING) * magnitude
            val db = 20.0 * log10(max(smoothed[offset], 1e-12))
            sum += floor((255.0 / (MAX_DB - MIN_DB) * (db - MIN_DB)).coerceIn(0.0, 255.0))
        }
        return (sum / smoothed.size / 255.0 * 100.0).coerceIn(0.0, 100.0).toFloat()
    }

    private companion object {
        const val FFT = 256
        const val SMOOTHING = 0.5
        const val MIN_DB = -100.0
        const val MAX_DB = -30.0
    }
}

/**
 * Whether the mic may send, frame by frame: the web's `useSpeakingDetection`, as desktop's
 * `VadGate`. It starts open, so the first words after a join go out; opens above the threshold
 * after at least 100 ms closed; stays open while the level is above the threshold less 5; and
 * closes 300 ms after it last was. The level is compared unrounded. A threshold of 0 is no gate.
 */
internal class VadGate {
    var open = true
        private set
    private var sinceAboveMs = 0
    private var sinceClosedMs = 0

    fun step(level: Float, threshold: Int, frameMs: Int = 10): Boolean {
        if (threshold <= 0) {
            open = true
            sinceAboveMs = 0
            return true
        }
        if (open) {
            if (level > max(0, threshold - HYSTERESIS)) {
                sinceAboveMs = 0
            } else {
                sinceAboveMs = (sinceAboveMs + frameMs).coerceAtMost(CAP_MS)
                if (sinceAboveMs >= HOLD_OPEN_MS) {
                    open = false
                    sinceClosedMs = 0
                }
            }
        } else {
            sinceClosedMs = (sinceClosedMs + frameMs).coerceAtMost(CAP_MS)
            if (level > threshold && sinceClosedMs >= MIN_CLOSED_MS) {
                open = true
                sinceAboveMs = 0
            }
        }
        return open
    }

    companion object {
        const val HOLD_OPEN_MS = 300
        const val MIN_CLOSED_MS = 100
        const val HYSTERESIS = 5

        /** The counters stop here rather than overflow in a call of weeks. */
        private const val CAP_MS = 1_000_000
    }
}
