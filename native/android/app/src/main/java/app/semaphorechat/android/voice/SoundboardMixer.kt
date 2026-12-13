// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.voice

import io.livekit.android.audio.AudioProcessorInterface
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.nio.FloatBuffer
import kotlin.math.min

/**
 * A decoded soundboard sound: mono samples in 16-bit range (as WebRTC's processors hand them) at
 * [rate] Hz.
 */
class SoundboardClip(val samples: FloatArray, val rate: Int) {
    init {
        require(rate > 0) { "a clip needs a sample rate" }
    }

    val durationMs: Long get() = samples.size * 1000L / rate
}

/**
 * Plays one soundboard sound into the call (#1182). The LiveKit SDK gives every local audio track
 * the same captured audio, so a sound cannot go out on a track of its own as on the web and
 * desktop: it is mixed into the mic's frames after [MicProcessor]'s gate (so noise suppression and
 * the gate leave it alone), and into what the phone plays (the SDK's render pre-processor, so we
 * hear it through the call's route and volume, and echo cancellation knows it is ours).
 *
 * Each side keeps its own place in the clip and resamples it to the rate its hook runs at, which
 * can differ (16 kHz playout and 48 kHz capture on the emulator) and change mid-call. The capture
 * side ends the sound: the mic stops capturing while muted, and the engine stops the sound on a
 * mute anyway. Frames come from WebRTC's audio threads; [play] and [stop] from the engine's.
 */
class SoundboardMixer {
    private class Playing(val clip: SoundboardClip, val turn: Int, val onEnd: () -> Unit) {
        val capture = Cursor()
        val render = Cursor()

        @Volatile var ended = false
    }

    /** A place in the clip, in the clip's own samples. */
    internal class Cursor {
        var position = 0.0
    }

    @Volatile private var playing: Playing? = null
    private var turns = 0

    /** How loud we hear our own sound: Settings > Output volume (0 to 2). The call hears it as is. */
    @Volatile var renderGain = 1f

    /** Starts [clip], replacing any sound playing. [onEnd] runs once, on an audio thread, when it plays out. */
    @Synchronized
    fun play(clip: SoundboardClip, onEnd: () -> Unit) {
        playing = Playing(clip, ++turns, onEnd)
    }

    /** Stops the sound playing, if any; its `onEnd` does not run. True if one was playing. */
    @Synchronized
    fun stop(): Boolean {
        val was = playing
        playing = null
        return was != null && !was.ended
    }

    /** Whether a sound is playing now. */
    val active: Boolean get() = playing?.ended == false

    /** Mixes the next [count] samples of the sound into [frame], at [rate] Hz. True if it changed it. */
    fun mixCapture(frame: FloatArray, count: Int, rate: Int): Boolean {
        val now = playing ?: return false
        if (now.ended) return false
        val more = mixInto(now.clip, now.capture, frame, count, rate)
        if (!more) finish(now)
        return true
    }

    /** The same for the playout; it never ends the sound. */
    fun mixRender(frame: FloatArray, count: Int, rate: Int): Boolean {
        val now = playing ?: return false
        if (now.ended) return false
        mixInto(now.clip, now.render, frame, count, rate, renderGain)
        return true
    }

    private fun finish(done: Playing) {
        synchronized(this) {
            if (playing !== done || done.ended) return
            done.ended = true
            playing = null
        }
        done.onEnd()
    }

    /** The playout's hook, for the SDK's `AudioProcessorOptions.renderPreProcessor`. */
    val renderProcessor: AudioProcessorInterface = FrameProcessor("semaphore-soundboard") { frame, count, rate ->
        mixRender(frame, count, rate)
    }

    companion object {
        /**
         * Adds [clip] from [place] into [frame][0 until count], resampled to [rate] by linear
         * interpolation, scaled by [gain], clipped to 16 bits. Returns whether any of the clip is
         * left after these samples.
         */
        internal fun mixInto(
            clip: SoundboardClip,
            place: Cursor,
            frame: FloatArray,
            count: Int,
            rate: Int,
            gain: Float = 1f,
        ): Boolean {
            val samples = clip.samples
            if (rate <= 0 || samples.isEmpty()) return false
            val step = clip.rate.toDouble() / rate
            var position = place.position
            val last = samples.size - 1
            var i = 0
            while (i < count && position <= last) {
                val index = position.toInt()
                val fraction = (position - index).toFloat()
                val next = if (index < last) samples[index + 1] else samples[index]
                val sample = samples[index] + (next - samples[index]) * fraction
                frame[i] = (frame[i] + sample * gain).coerceIn(-32_768f, 32_767f)
                position += step
                i++
            }
            place.position = position
            return position <= last
        }
    }
}

/**
 * An [AudioProcessorInterface] over the SDK's frame: channel 0, full band, 32-bit floats in 16-bit
 * range (webrtc-sdk's `ExternalAudioProcessor::Process`), copied out, handed to [process] with the
 * rate WebRTC last gave, and written back if it changed.
 */
internal class FrameProcessor(
    private val name: String,
    private val process: (frame: FloatArray, count: Int, rate: Int) -> Boolean,
) : AudioProcessorInterface {
    @Volatile private var rate = 48_000
    private var scratch = FloatArray(0)
    private var source: ByteBuffer? = null
    private var view: FloatBuffer? = null

    override fun isEnabled(): Boolean = true

    override fun getName(): String = name

    override fun initializeAudioProcessing(sampleRateHz: Int, numChannels: Int) {
        if (sampleRateHz > 0) rate = sampleRateHz
    }

    override fun resetAudioProcessing(newRate: Int) {
        if (newRate > 0) rate = newRate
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
        val count = min(numFrames, floats.remaining())
        if (count <= 0) return
        if (scratch.size < count) scratch = FloatArray(count)
        val start = floats.position()
        floats.get(scratch, 0, count)
        floats.position(start)
        if (process(scratch, count, rate)) {
            floats.put(scratch, 0, count)
            floats.position(start)
        }
    }
}
