// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.voice

import app.semaphorechat.android.AppLog
import com.twilio.audioswitch.AudioDevice
import io.livekit.android.audio.AudioSwitchHandler
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableSharedFlow

private const val TAG = "SemaphoreAudio"

/** An output the call can play through. */
enum class AudioOutputKind { BLUETOOTH, WIRED, SPEAKER, EARPIECE }

/**
 * One selectable output device: where the call's sound goes. [id] is what tells two devices of
 * the same kind apart (two Bluetooth headsets, say); [kind] is only for the icon and preference.
 */
data class AudioOutput(val id: String, val kind: AudioOutputKind, val label: String)

/**
 * The call's output devices, over the SDK's [AudioSwitchHandler].
 *
 * The preference is the phone-call one: a Bluetooth headset first, then a wired one, then the
 * speaker, then the earpiece. With neither headset plugged in, that leaves the speaker: the app is
 * used while looking at the screen, not held to the ear.
 */
class AudioOutputs internal constructor(private val handler: AudioSwitchHandler) : CallAudioRoutes {
    @Volatile private var lastKind: AudioOutputKind? = null
    private val changeEvents = MutableSharedFlow<Unit>(extraBufferCapacity = 1)
    override val changes: Flow<Unit> = changeEvents

    init {
        handler.preferredDeviceList = PREFERRED
        handler.registerAudioDeviceChangeListener { _, _ -> changeEvents.tryEmit(Unit) }
    }

    /** The devices to offer now, in preference order. Empty until the room's audio handler starts. */
    override fun available(): List<AudioOutput> =
        handler.availableAudioDevices.map(::audioOutput).sortedBy { it.kind.ordinal }

    /** The device the sound is going to, if the handler has started. */
    override fun selected(): AudioOutput? {
        val current = handler.selectedAudioDevice?.let(::audioOutput)
        val kind = current?.kind
        if (kind != null && kind != lastKind) {
            lastKind = kind
            AppLog.d(TAG, "audio route changed to=${kind.name.lowercase()}")
        }
        return current
    }

    /** Sends the sound to [output], if the device is still plugged in. */
    override fun select(output: AudioOutput) {
        val device = handler.availableAudioDevices.firstOrNull { audioOutput(it).id == output.id }
            ?: return
        handler.selectDevice(device)
        changeEvents.tryEmit(Unit)
        if (output.kind != lastKind) {
            lastKind = output.kind
            AppLog.d(TAG, "audio route changed to=${output.kind.name.lowercase()}")
        }
    }

    private companion object {
        val PREFERRED = listOf(
            AudioDevice.BluetoothHeadset::class.java,
            AudioDevice.WiredHeadset::class.java,
            AudioDevice.Speakerphone::class.java,
            AudioDevice.Earpiece::class.java,
        )
    }
}

/** One AudioSwitchHandler device as an output: its name and kind tell same-kind devices apart. */
internal fun audioOutput(device: AudioDevice): AudioOutput {
    val kind = when (device) {
        is AudioDevice.BluetoothHeadset -> AudioOutputKind.BLUETOOTH
        is AudioDevice.WiredHeadset -> AudioOutputKind.WIRED
        is AudioDevice.Speakerphone -> AudioOutputKind.SPEAKER
        is AudioDevice.Earpiece -> AudioOutputKind.EARPIECE
    }
    return AudioOutput("${kind.name.lowercase()}:${device.name}", kind, device.name)
}
