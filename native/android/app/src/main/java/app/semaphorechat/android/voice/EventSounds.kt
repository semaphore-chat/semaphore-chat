// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.voice

import android.media.AudioFormat
import android.media.AudioTrack
import android.util.Log
import io.livekit.android.AudioType
import io.livekit.android.audio.AudioProcessorInterface

/** A clip playing outside the call's playout, when that isn't running. */
interface ClipVoice {
    fun setGain(gain: Float)

    fun stop()
}

private const val TAG = "SemaphoreVoice"

/**
 * The soundboard sounds this phone plays for itself (#1309), up to [MAX] at once by play id. They
 * go into what WebRTC plays ([renderProcessor]), so they follow the call's route and volume and
 * echo cancellation knows them; nothing is ever captured. That hook runs only while WebRTC plays
 * audio, so a sound it has not touched in time ([fallBack]) plays through [speaker] instead, and
 * never through both. A sound's place follows [clock] (ms), so one the playout left and came back
 * to is where it would be by now, or over. Who ends a sound is the engine's timer.
 */
class EventSounds(
    private val clock: () -> Long = { System.nanoTime() / 1_000_000 },
    private val speaker: (SoundboardClip, Float) -> ClipVoice = ::TrackVoice,
) {
    private class Sound(val clip: SoundboardClip, @Volatile var gain: Float) {
        val place = SoundboardMixer.Cursor()
        /** When the playout first took it; null while it hasn't. */
        var mixedAt: Long? = null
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

    /** If the playout has not taken the sound yet, plays it on its own instead. True if it does now. */
    @Synchronized
    fun fallBack(playId: String): Boolean {
        val sound = sounds[playId] ?: return false
        if (sound.mixedAt != null || sound.voice != null) return false
        sound.voice = speaker(sound.clip, sound.gain)
        return true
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
        val now = clock()
        for (sound in sounds.values) {
            if (sound.voice != null) continue
            val since = now - (sound.mixedAt ?: now.also { sound.mixedAt = it })
            // The frames come in bursts, so only a real gap moves the place on.
            val due = since * sound.clip.rate / 1000.0
            if (due - sound.place.position > sound.clip.rate * GAP_MS / 1000) sound.place.position = due
            SoundboardMixer.mixInto(sound.clip, sound.place, frame, count, rate, sound.gain)
            changed = true
        }
        return changed
    }

    companion object {
        const val MAX = 8

        /** How far a sound may lag the clock before the playout is taken to have stopped. */
        const val GAP_MS = 250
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
 * A clip on an [AudioTrack] with the attributes the call's playout has ([AudioType.CallAudioType]),
 * so the phone routes it and cancels its echo alike, without asking for audio focus. A track the
 * phone refuses plays nothing, and says so in the log. A gain over 1 is heard as 1: a track can't
 * boost.
 */
private class TrackVoice(clip: SoundboardClip, gain: Float) : ClipVoice {
    private val track: AudioTrack? = open(clip, gain)

    private fun open(clip: SoundboardClip, gain: Float): AudioTrack? {
        var made: AudioTrack? = null
        return try {
            val pcm = ShortArray(clip.samples.size) { clip.samples[it].coerceIn(-32_768f, 32_767f).toInt().toShort() }
            val track = AudioTrack.Builder()
                .setAudioAttributes(AudioType.CallAudioType().audioAttributes)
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
            made = track
            val written = track.write(pcm, 0, pcm.size)
            check(written == pcm.size) { "write gave $written of ${pcm.size} samples" }
            track.setVolume(gain.coerceIn(0f, 1f))
            track.play()
            Log.i(TAG, "a soundboard sound plays on its own track")
            track
        } catch (failed: Exception) {
            // The class and the platform's own words about the track: nothing about who or what.
            Log.e(TAG, "a soundboard sound could not be played on its own track", failed)
            made?.release()
            null
        }
    }

    override fun setGain(gain: Float) {
        runCatching { track?.setVolume(gain.coerceIn(0f, 1f)) }
    }

    override fun stop() {
        runCatching { track?.stop() }
        runCatching { track?.release() }
    }
}
