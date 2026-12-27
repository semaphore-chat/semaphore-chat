// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import android.app.Application
import android.content.Context
import app.semaphorechat.android.voice.InputMode
import app.semaphorechat.android.voice.MediaSettings
import app.semaphorechat.android.voice.MicPreset
import app.semaphorechat.android.voice.MicState
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config

/**
 * Settings > Voice & video on the phone: what is stored where, the defaults, what a damaged or
 * newer file reads as, and the store applying every change once.
 */
@RunWith(NativeSharingTestRunner::class)
@Config(sdk = [34], application = Application::class)
class VoiceSettingsStoreRobolectricTest {
    private val context: Context = RuntimeEnvironment.getApplication()
    private val prefs = context.getSharedPreferences(PrefsVoiceSettingsStorage.FILE, Context.MODE_PRIVATE)

    private class MemoryStorage(var stored: MediaSettings = MediaSettings()) : VoiceSettingsStorage {
        var saves = 0

        override fun load() = stored

        override fun save(settings: MediaSettings) {
            saves++
            stored = settings
        }
    }

    @Test
    fun theEntranceSoundsSwitchIsOnUntilTurnedOffAndKeptOverARestart() {
        val handed = mutableListOf<Boolean>()
        val store = VoiceSettingsStore(PrefsVoiceSettingsStorage(context), apply = {})
        store.bindEntranceSounds { handed += it }
        store.setEntranceSounds(false)
        store.setEntranceSounds(false)
        assertEquals(listOf(true, false), handed)

        val again = VoiceSettingsStore(PrefsVoiceSettingsStorage(context), apply = {})
        assertEquals(false, again.settings.value.entranceSounds)
        again.bindEntranceSounds { handed += it }
        assertEquals(listOf(true, false, false), handed)
    }

    @Test
    fun nothingStoredReadsAsTheDefaults() {
        assertEquals(MediaSettings(), PrefsVoiceSettingsStorage(context).load())
        val defaults = MediaSettings()
        assertEquals(true, defaults.noiseSuppression && defaults.echoCancellation && defaults.autoGain)
        assertEquals(0, defaults.sensitivity)
        assertEquals(100, defaults.inputVolume)
        assertEquals(100, defaults.outputVolume)
        assertEquals(MicPreset.High, defaults.micPreset)
        assertEquals(false, defaults.dataSaver)
        assertEquals("voice activity until chosen", InputMode.VoiceActivity, defaults.inputMode)
    }

    @Test
    fun aSaveRoundTrips() {
        val changed = MediaSettings(
            noiseSuppression = false,
            echoCancellation = false,
            autoGain = false,
            sensitivity = 42,
            inputVolume = 180,
            outputVolume = 35,
            micPreset = MicPreset.Music,
            dataSaver = true,
            inputMode = InputMode.PushToTalk,
        )
        PrefsVoiceSettingsStorage(context).save(changed)
        assertEquals(changed, PrefsVoiceSettingsStorage(context).load())
        assertEquals("music", prefs.getString(PrefsVoiceSettingsStorage.MIC_QUALITY, null))
        assertEquals("pushtotalk", prefs.getString(PrefsVoiceSettingsStorage.INPUT_MODE, null))
        assertEquals(PrefsVoiceSettingsStorage.VERSION, prefs.getInt(PrefsVoiceSettingsStorage.VERSION_KEY, 0))
    }

    @Test
    fun wrongTypesAndUnknownValuesReadAsDefaults() {
        prefs.edit()
            .putString(PrefsVoiceSettingsStorage.NOISE_SUPPRESSION, "yes")
            .putString(PrefsVoiceSettingsStorage.SENSITIVITY, "loud")
            .putString(PrefsVoiceSettingsStorage.MIC_QUALITY, "lossless")
            .putString(PrefsVoiceSettingsStorage.INPUT_MODE, "shouting")
            .putInt(PrefsVoiceSettingsStorage.DATA_SAVER, 1)
            .putInt(PrefsVoiceSettingsStorage.OUTPUT_VOLUME, 60)
            .commit()
        assertEquals(MediaSettings(outputVolume = 60), PrefsVoiceSettingsStorage(context).load())
    }

    @Test
    fun outOfRangeNumbersAreClamped() {
        prefs.edit()
            .putInt(PrefsVoiceSettingsStorage.SENSITIVITY, 400)
            .putInt(PrefsVoiceSettingsStorage.INPUT_VOLUME, -5)
            .putInt(PrefsVoiceSettingsStorage.OUTPUT_VOLUME, 999)
            .commit()
        assertEquals(MediaSettings(sensitivity = 100, inputVolume = 0, outputVolume = 200), PrefsVoiceSettingsStorage(context).load())
    }

    @Test
    fun aNewerBuildsFileIsReadButNeverWrittenOver() {
        prefs.edit()
            .putInt(PrefsVoiceSettingsStorage.VERSION_KEY, PrefsVoiceSettingsStorage.VERSION + 1)
            .putInt(PrefsVoiceSettingsStorage.SENSITIVITY, 20)
            .commit()
        val storage = PrefsVoiceSettingsStorage(context)
        assertEquals(20, storage.load().sensitivity)
        storage.save(MediaSettings(sensitivity = 70))
        assertEquals(20, prefs.getInt(PrefsVoiceSettingsStorage.SENSITIVITY, 0))
        assertEquals(PrefsVoiceSettingsStorage.VERSION + 1, prefs.getInt(PrefsVoiceSettingsStorage.VERSION_KEY, 0))
    }

    @Test
    fun theStoreAppliesWhatWasStoredAtStart() {
        val applied = mutableListOf<MediaSettings>()
        VoiceSettingsStore(MemoryStorage(MediaSettings(sensitivity = 12)), { applied += it })
        assertEquals(listOf(MediaSettings(sensitivity = 12)), applied)
    }

    @Test
    fun everyChangeIsStoredAndAppliedOnce() {
        val storage = MemoryStorage()
        val applied = mutableListOf<MediaSettings>()
        val store = VoiceSettingsStore(storage, { applied += it })
        applied.clear()

        store.setNoiseSuppression(false)
        store.setEchoCancellation(false)
        store.setAutoGain(false)
        store.setSensitivity(33)
        store.setInputVolume(150)
        store.setOutputVolume(50)
        store.setMicPreset(MicPreset.Standard)
        store.setDataSaver(true)
        store.setInputMode(InputMode.PushToTalk)

        val expected = MediaSettings(
            false, false, false, 33, 150, 50, MicPreset.Standard, true,
            inputMode = InputMode.PushToTalk,
        )
        assertEquals(expected, store.settings.value)
        assertEquals(expected, storage.stored)
        assertEquals(9, storage.saves)
        assertEquals(9, applied.size)
        assertEquals(expected, applied.last())
    }

    @Test
    fun theInputModeRoundTripsAndDefaultsToVoiceActivity() {
        val storage = MemoryStorage()
        val applied = mutableListOf<MediaSettings>()
        val store = VoiceSettingsStore(storage, { applied += it })
        store.setInputMode(InputMode.PushToTalk)
        assertEquals(InputMode.PushToTalk, store.settings.value.inputMode)
        assertEquals(InputMode.PushToTalk, storage.stored.inputMode)
        assertEquals(InputMode.PushToTalk, PrefsVoiceSettingsStorage(context).also { it.save(storage.stored) }.load().inputMode)
        store.setInputMode(InputMode.VoiceActivity)
        assertEquals(InputMode.VoiceActivity, applied.last().inputMode)
    }

    @Test
    fun anUnchangedValueIsNeitherStoredNorApplied() {
        val storage = MemoryStorage()
        val applied = mutableListOf<MediaSettings>()
        val store = VoiceSettingsStore(storage, { applied += it })
        store.setSensitivity(0)
        store.setNoiseSuppression(true)
        assertEquals(0, storage.saves)
        assertEquals(1, applied.size)
    }

    @Test
    fun theStoreClampsWhatTheSlidersSend() {
        val store = VoiceSettingsStore(MemoryStorage(), {})
        store.setSensitivity(130)
        store.setInputVolume(250)
        store.setOutputVolume(-1)
        assertEquals(MediaSettings(sensitivity = 100, inputVolume = 200, outputVolume = 0), store.settings.value)
    }

    @Test
    fun theSoundboardVolumeIsKeptAndTheOldSwitchReadsAsOne() {
        val storage = PrefsVoiceSettingsStorage(context)
        prefs.edit().clear().putBoolean(PrefsVoiceSettingsStorage.SOUNDBOARD_SOUNDS, false).commit()
        assertEquals(0, storage.load().soundboardVolume)
        prefs.edit().clear().putBoolean(PrefsVoiceSettingsStorage.SOUNDBOARD_SOUNDS, true).commit()
        assertEquals(100, storage.load().soundboardVolume)
        storage.save(MediaSettings(soundboardVolume = 35))
        assertEquals("the slider wins over the old switch", 35, PrefsVoiceSettingsStorage(context).load().soundboardVolume)
    }

    @Test
    fun coreHearsTheSoundboardVolumeAtStartAndOnEveryChangeOfIt() {
        val store = VoiceSettingsStore(MemoryStorage(MediaSettings(soundboardVolume = 20)), {})
        val told = mutableListOf<Int>()
        store.bindSoundboard { told += it }
        store.setSoundboardVolume(60)
        store.setSensitivity(5)
        store.setSoundboardVolume(150)
        store.setSoundboardVolume(-1)
        assertEquals(listOf(20, 60, 100, 0), told)
        assertEquals(0, voiceSettingsModel(store.settings.value, null).soundboardVolume)
    }

    @Test
    fun theMicStateComesFromTheEngine() {
        var mic: MicState? = null
        val store = VoiceSettingsStore(MemoryStorage(), {}, { mic })
        assertEquals(null, store.micState())
        mic = MicState(37f, sending = true)
        assertEquals(MicState(37f, true), store.micState())
    }

    @Test
    fun theSectionShowsTheStoredSettings() {
        val model = voiceSettingsModel(MediaSettings(sensitivity = 9, micPreset = MicPreset.Music, dataSaver = true), MicState(4f, true))
        assertEquals(9, model.sensitivity)
        assertEquals(app.semaphorechat.android.screens.MicQualityChoice.Music, model.micQuality)
        assertEquals(true, model.dataSaver)
        assertEquals(app.semaphorechat.android.screens.InputModeChoice.VoiceActivity, model.inputMode)
        assertEquals(
            app.semaphorechat.android.screens.InputModeChoice.PushToTalk,
            voiceSettingsModel(MediaSettings(inputMode = InputMode.PushToTalk), null).inputMode,
        )
        assertEquals(4f, model.level)
        assertEquals("the meter follows the gate, not the level", true, model.sending)
        assertEquals(false, voiceSettingsModel(MediaSettings(), null).sending)
    }

    @Test
    fun theCallViewFilterSurvivesANewStore() {
        val context = androidx.test.core.app.ApplicationProvider.getApplicationContext<android.content.Context>()
        org.junit.Assert.assertFalse(PrefsCallView(context).onlySharing)
        PrefsCallView(context).onlySharing = true
        org.junit.Assert.assertTrue(PrefsCallView(context).onlySharing)
    }
}
