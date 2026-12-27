package app.semaphorechat.android

import app.semaphorechat.android.screens.DeviceWords
import app.semaphorechat.android.screens.EntranceWords
import uniffi.semaphore.deviceWords
import uniffi.semaphore.entranceSoundWords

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

/** Core's entrance sound words, in the screens' own type. */
internal val ENTRANCE_WORDS: EntranceWords by lazy {
    entranceSoundWords().let {
        EntranceWords(
            title = it.title,
            none = it.none,
            preview = it.preview,
            stop = it.stop,
            yourSound = it.yourSound,
            empty = it.empty,
            deleted = it.deleted,
            noRight = it.noRight,
            loadFailed = it.loadFailed,
            tryAgain = it.tryAgain,
            saveFailed = it.saveFailed,
            oldServer = it.oldServer,
            switch = it.switch,
            switchHelp = it.switchHelp,
        )
    }
}
