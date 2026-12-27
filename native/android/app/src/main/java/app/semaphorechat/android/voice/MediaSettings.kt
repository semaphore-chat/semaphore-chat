// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.voice

/**
 * The mic's encoding: the web's "Microphone quality" and the desktop engine's `MicPreset`, with
 * the same numbers. DTX stops sending during silence; Music never does.
 */
enum class MicPreset(val bitrate: Int, val dtx: Boolean) {
    Standard(48_000, true),
    High(96_000, true),
    Music(128_000, false),
}

/** How the mic decides when to send: voice activity, or only while the talk button is held. */
enum class InputMode {
    VoiceActivity,
    PushToTalk,
}

/**
 * Settings > Voice & video as the engine applies it. A device preference, as desktop's
 * `settings.json` keeps it: stored on this phone (`VoiceSettingsStore`) and kept across accounts.
 */
data class MediaSettings(
    val noiseSuppression: Boolean = true,
    val echoCancellation: Boolean = true,
    val autoGain: Boolean = true,
    /** The voice-activity threshold, 0..100, as on the web and desktop; 0 sends everything. */
    val sensitivity: Int = 0,
    /** The mic's gain in percent, 0..200. */
    val inputVolume: Int = 100,
    /** Every remote voice's volume in percent, 0..200, on top of each person's own. */
    val outputVolume: Int = 100,
    /** Applies at the next join, like the web setting. */
    val micPreset: MicPreset = MicPreset.High,
    /** On mobile data, our camera goes out at 360p and 15 fps, one layer. */
    val dataSaver: Boolean = false,
    /**
     * How loud soundboard sounds play here, 0 to 100 percent; 0 is off. Core keeps the engine told
     * (`setSoundboardVolume`), which is what applies it. A sound an old Android app plays is in
     * that person's mic and is not affected.
     */
    val soundboardVolume: Int = 100,
    /** "Play entrance sounds". Core keeps it (`setEntranceSoundsOn`); the engine doesn't read it. */
    val entranceSounds: Boolean = true,
    /** Push to talk closes the mic until the call bar's button is held. */
    val inputMode: InputMode = InputMode.VoiceActivity,
) {
    /** Every number in its range. */
    fun clamped(): MediaSettings = copy(
        sensitivity = sensitivity.coerceIn(0, MAX_SENSITIVITY),
        inputVolume = inputVolume.coerceIn(0, MAX_VOLUME),
        outputVolume = outputVolume.coerceIn(0, MAX_VOLUME),
        soundboardVolume = soundboardVolume.coerceIn(0, MAX_SOUNDBOARD_VOLUME),
    )

    companion object {
        const val MAX_SENSITIVITY = 100
        const val MAX_VOLUME = 200
        const val MAX_SOUNDBOARD_VOLUME = 100
    }
}

/** How the camera is captured and sent, when not the SDK's default (720p, simulcast). */
data class CameraProfile(val width: Int, val height: Int, val fps: Int, val bitrate: Int) {
    companion object {
        /** Data saver on mobile data: 360p at 15 fps, one layer of about 400 kbps. */
        val DATA_SAVER = CameraProfile(640, 360, 15, bitrate = 400_000)

        /** The override for these settings on this network; null for the SDK's default. */
        fun of(settings: MediaSettings, metered: Boolean): CameraProfile? =
            if (settings.dataSaver && metered) DATA_SAVER else null
    }
}

/** The mic as the meter shows it: its level (0..100) and whether the gate is sending. */
data class MicState(val level: Float, val sending: Boolean)
