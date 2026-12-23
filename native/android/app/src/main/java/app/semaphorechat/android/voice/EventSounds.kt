// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.voice

import android.media.AudioAttributes
import android.media.AudioFormat
import android.media.AudioTrack
import io.livekit.android.audio.AudioProcessorInterface

/** A clip playing outside the call's playout, when that isn't running. */
interface ClipVoice {
    fun setGain(gain: Float)

    fun stop()
}

/**
 * The soundboard sounds this phone plays for itself (#1309), up to [MAX] at once by play id. They
 * go into what WebRTC plays ([renderProcessor]), so they follow the call's route and volume and
 * echo cancellation knows them; nothing is ever captured. That hook runs only while WebRTC plays
 * audio, so a sound it has not touched in time ([fallBack]) plays through [speaker] instead, and
 * never through both. Who ends a sound is the engine's timer.
 */
class EventSounds(private val speaker: (SoundboardClip, Float) -> ClipVoice = ::TrackVoice) {
    private class Sound(val clip: SoundboardClip, @Volatile var gain: Float) {
        val place = SoundboardMixer.Cursor()
        var mixed = false
        var voice: ClipVoice? = null
    }

    private val sounds = LinkedHashMap<String, Sound>()

    @Synchronized
    fun play(playId: String, clip: SoundboardClip, gain: Float) {
        stop(playId)
        while (sounds.size >= MAX) stop(sounds.keys.first())
        sounds[playId] = Sound(clip, gain)
    }

    /** Applies to a playing sound at once. */
    @Synchronized
    fun setGain(playId: String, gain: Float) {
        val sound = sounds[playId] ?: return
        sound.gain = gain
        sound.voice?.setGain(gain)
    }

    /** If the playout has not taken the sound yet, plays it on its own instead. */
    @Synchronized
    fun fallBack(playId: String) {
        val sound = sounds[playId] ?: return
        if (!sound.mixed && sound.voice == null) sound.voice = speaker(sound.clip, sound.gain)
    }

    @Synchronized
    fun stop(playId: String) {
        sounds.remove(playId)?.voice?.stop()
    }

    @Synchronized
    fun stopAll() {
        sounds.keys.toList().forEach(::stop)
    }

    /** Adds every sound the playout carries into [frame]. True if it changed it. */
    @Synchronized
    fun mix(frame: FloatArray, count: Int, rate: Int): Boolean {
        var changed = false
        for (sound in sounds.values) {
            if (sound.voice != null) continue
            sound.mixed = true
            SoundboardMixer.mixInto(sound.clip, sound.place, frame, count, rate, sound.gain)
            changed = true
        }
        return changed
    }

    companion object {
        const val MAX = 8
    }
}

/**
 * The playout's hook (the SDK's `AudioProcessorOptions.renderPreProcessor`): our own sound from
 * [soundboard], and the events' sounds.
 */
internal fun soundRenderProcessor(soundboard: SoundboardMixer, events: EventSounds): AudioProcessorInterface =
    FrameProcessor("semaphore-soundboard") { frame, count, rate ->
        val own = soundboard.mixRender(frame, count, rate)
        events.mix(frame, count, rate) || own
    }

/**
 * A clip on an [AudioTrack] with the call's attributes, so it takes the call's route (as
 * `CallCues` does) without asking for audio focus. A track that can't be made plays nothing.
 * A gain over 1 is heard as 1: a track can't boost.
 */
private class TrackVoice(clip: SoundboardClip, gain: Float) : ClipVoice {
    private val track: AudioTrack? = runCatching {
        val pcm = ShortArray(clip.samples.size) { clip.samples[it].coerceIn(-32_768f, 32_767f).toInt().toShort() }
        AudioTrack.Builder()
            .setAudioAttributes(
                AudioAttributes.Builder()
                    .setUsage(AudioAttributes.USAGE_VOICE_COMMUNICATION)
                    .setContentType(AudioAttributes.CONTENT_TYPE_SONIFICATION)
                    .build(),
            )
            .setAudioFormat(
                AudioFormat.Builder()
                    .setEncoding(AudioFormat.ENCODING_PCM_16BIT)
                    .setSampleRate(clip.rate)
                    .setChannelMask(AudioFormat.CHANNEL_OUT_MONO)
                    .build(),
            )
            .setTransferMode(AudioTrack.MODE_STATIC)
            .setBufferSizeInBytes(pcm.size * 2)
            .build()
            .apply {
                write(pcm, 0, pcm.size)
                setVolume(gain.coerceIn(0f, 1f))
                play()
            }
    }.getOrNull()

    override fun setGain(gain: Float) {
        runCatching { track?.setVolume(gain.coerceIn(0f, 1f)) }
    }

    override fun stop() {
        runCatching { track?.stop() }
        runCatching { track?.release() }
    }
}
