// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import android.content.Context
import android.content.SharedPreferences
import app.semaphorechat.android.voice.InputMode
import app.semaphorechat.android.voice.MediaSettings
import app.semaphorechat.android.voice.MicState
import app.semaphorechat.android.voice.MicPreset
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow

/** Where Settings > Voice & video is kept between runs. */
interface VoiceSettingsStorage {
    fun load(): MediaSettings

    fun save(settings: MediaSettings)
}

/**
 * Settings > Voice & video on this phone, in its own preferences file. A device preference, like
 * desktop's `settings.json`: kept across sign-outs and accounts, never sent to the server.
 *
 * - Nothing stored, or a value of the wrong type, reads as the default.
 * - A file written by a newer build ([VERSION_KEY] above [VERSION]) is never written over: the
 *   app runs on what it can read, and [save] leaves the file alone.
 */
class PrefsVoiceSettingsStorage(private val prefs: SharedPreferences) : VoiceSettingsStorage {
    constructor(context: Context) : this(context.getSharedPreferences(FILE, Context.MODE_PRIVATE))

    override fun load(): MediaSettings {
        val defaults = MediaSettings()
        return MediaSettings(
            noiseSuppression = bool(NOISE_SUPPRESSION, defaults.noiseSuppression),
            echoCancellation = bool(ECHO_CANCELLATION, defaults.echoCancellation),
            autoGain = bool(AUTO_GAIN, defaults.autoGain),
            sensitivity = int(SENSITIVITY, defaults.sensitivity),
            inputVolume = int(INPUT_VOLUME, defaults.inputVolume),
            outputVolume = int(OUTPUT_VOLUME, defaults.outputVolume),
            micPreset = string(MIC_QUALITY)?.let { name -> MicPreset.entries.firstOrNull { it.name.equals(name, ignoreCase = true) } }
                ?: defaults.micPreset,
            dataSaver = bool(DATA_SAVER, defaults.dataSaver),
            // Before the slider there was only a switch: off is volume 0.
            soundboardVolume = int(SOUNDBOARD_VOLUME, if (bool(SOUNDBOARD_SOUNDS, true)) 100 else 0),
            entranceSounds = bool(ENTRANCE_SOUNDS, defaults.entranceSounds),
            inputMode = string(INPUT_MODE)?.let { name ->
                InputMode.entries.firstOrNull { it.name.equals(name, ignoreCase = true) }
            } ?: defaults.inputMode,
        ).clamped()
    }

    override fun save(settings: MediaSettings) {
        if (int(VERSION_KEY, VERSION) > VERSION) return
        prefs.edit()
            .putInt(VERSION_KEY, VERSION)
            .putBoolean(NOISE_SUPPRESSION, settings.noiseSuppression)
            .putBoolean(ECHO_CANCELLATION, settings.echoCancellation)
            .putBoolean(AUTO_GAIN, settings.autoGain)
            .putInt(SENSITIVITY, settings.sensitivity)
            .putInt(INPUT_VOLUME, settings.inputVolume)
            .putInt(OUTPUT_VOLUME, settings.outputVolume)
            .putString(MIC_QUALITY, settings.micPreset.name.lowercase())
            .putBoolean(DATA_SAVER, settings.dataSaver)
            .putInt(SOUNDBOARD_VOLUME, settings.soundboardVolume)
            .putBoolean(ENTRANCE_SOUNDS, settings.entranceSounds)
            .putString(INPUT_MODE, settings.inputMode.name.lowercase())
            .apply()
    }

    private fun bool(key: String, default: Boolean): Boolean =
        runCatching { prefs.getBoolean(key, default) }.getOrDefault(default)

    private fun int(key: String, default: Int): Int =
        runCatching { prefs.getInt(key, default) }.getOrDefault(default)

    private fun string(key: String): String? = runCatching { prefs.getString(key, null) }.getOrNull()

    companion object {
        const val FILE = "voice_settings"
        const val VERSION = 1
        const val VERSION_KEY = "version"
        const val NOISE_SUPPRESSION = "noise_suppression"
        const val ECHO_CANCELLATION = "echo_cancellation"
        const val AUTO_GAIN = "auto_gain"
        const val SENSITIVITY = "input_sensitivity"
        const val INPUT_VOLUME = "input_volume"
        const val OUTPUT_VOLUME = "output_volume"
        const val MIC_QUALITY = "mic_quality"
        const val DATA_SAVER = "data_saver"
        const val SOUNDBOARD_SOUNDS = "soundboard_sounds"
        const val SOUNDBOARD_VOLUME = "soundboard_volume"
        const val INPUT_MODE = "input_mode"
        const val ENTRANCE_SOUNDS = "entrance_sounds"
    }
}

/**
 * Settings > Voice & video: what is stored, applied at start and after every change. There is no
 * draft and no Save (the web's section, and Discord's): each change is kept and applied at once.
 */
class VoiceSettingsStore(
    private val storage: VoiceSettingsStorage,
    /** Hands the settings to the engine (`LiveKitMediaEngine.setMediaSettings`). */
    private val apply: (MediaSettings) -> Unit,
    /** The mic's level and gate now, or null with no audio captured (no call). */
    private val micState: () -> MicState? = { null },
) {
    private val state = MutableStateFlow(storage.load())

    val settings: StateFlow<MediaSettings> = state

    init {
        apply(state.value)
    }

    fun micState(): MicState? = micState.invoke()

    fun setNoiseSuppression(on: Boolean) = update { it.copy(noiseSuppression = on) }

    fun setEchoCancellation(on: Boolean) = update { it.copy(echoCancellation = on) }

    fun setAutoGain(on: Boolean) = update { it.copy(autoGain = on) }

    fun setSensitivity(value: Int) = update { it.copy(sensitivity = value) }

    fun setInputVolume(percent: Int) = update { it.copy(inputVolume = percent) }

    fun setOutputVolume(percent: Int) = update { it.copy(outputVolume = percent) }

    fun setMicPreset(preset: MicPreset) = update { it.copy(micPreset = preset) }

    fun setDataSaver(on: Boolean) = update { it.copy(dataSaver = on) }

    fun setSoundboardVolume(percent: Int) = update { it.copy(soundboardVolume = percent) }

    @Volatile private var soundboard: ((Int) -> Unit)? = null

    /**
     * Hands the soundboard volume to core ([apply] sets it there, which passes it to the engine):
     * now, and after every change. Separate from the constructor's `apply` because core starts
     * after this store.
     */
    fun bindSoundboard(apply: (Int) -> Unit) {
        soundboard = apply
        apply(state.value.soundboardVolume)
    }

    fun setEntranceSounds(on: Boolean) = update { it.copy(entranceSounds = on) }

    @Volatile private var entrances: ((Boolean) -> Unit)? = null

    /** As [bindSoundboard], for "Play entrance sounds". */
    fun bindEntranceSounds(apply: (Boolean) -> Unit) {
        entrances = apply
        apply(state.value.entranceSounds)
    }

    fun setInputMode(mode: InputMode) = update { it.copy(inputMode = mode) }

    private fun update(change: (MediaSettings) -> MediaSettings) {
        while (true) {
            val before = state.value
            val after = change(before).clamped()
            if (after == before) return
            if (state.compareAndSet(before, after)) {
                storage.save(after)
                apply(after)
                if (after.soundboardVolume != before.soundboardVolume) soundboard?.invoke(after.soundboardVolume)
                if (after.entranceSounds != before.entranceSounds) entrances?.invoke(after.entranceSounds)
                return
            }
        }
    }
}
