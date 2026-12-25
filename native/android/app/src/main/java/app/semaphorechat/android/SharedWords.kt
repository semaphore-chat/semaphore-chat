package app.semaphorechat.android

import app.semaphorechat.android.screens.DeviceWords
import uniffi.semaphore.deviceWords

/** Core's words, in the screens' own type. */
internal val DEVICE_WORDS: DeviceWords by lazy {
    deviceWords().let {
        DeviceWords(
            automaticUpdateChecks = it.automaticUpdateChecks,
            updateNotChecked = it.updateNotChecked,
            onlyShowSharing = it.onlyShowSharing,
            voiceAndVideoSettings = it.voiceAndVideoSettings,
        )
    }
}
