// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.voice

import com.twilio.audioswitch.AudioDevice
import io.livekit.android.audio.AudioSwitchHandler

/** An output the call can play through. */
enum class AudioOutputKind { BLUETOOTH, WIRED, SPEAKER, EARPIECE }

/** One selectable output device: where the call's sound goes. */
data class AudioOutput(val kind: AudioOutputKind, val label: String)

/**
 * The call's output devices, over the SDK's [AudioSwitchHandler].
 *
 * The preference is the phone-call one: a Bluetooth headset first, then a wired one, then the
 * speaker, then the earpiece. With neither headset plugged in, that leaves the speaker: the app is
 * used while looking at the screen, not held to the ear.
 */
class AudioOutputs internal constructor(private val handler: AudioSwitchHandler) {
    init {
        handler.preferredDeviceList = PREFERRED
    }

    /** The devices to offer now, in preference order. Empty until the room's audio handler starts. */
    fun available(): List<AudioOutput> =
        handler.availableAudioDevices.mapNotNull(::output).sortedBy { it.kind.ordinal }

    /** The device the sound is going to, if the handler has started. */
    fun selected(): AudioOutput? = handler.selectedAudioDevice?.let(::output)

    /** Sends the sound to [output], if the device is still plugged in. */
    fun select(output: AudioOutput) {
        val device = handler.availableAudioDevices.firstOrNull { this.output(it)?.kind == output.kind }
            ?: return
        handler.selectDevice(device)
    }

    private fun output(device: AudioDevice): AudioOutput? = when (device) {
        is AudioDevice.BluetoothHeadset -> AudioOutput(AudioOutputKind.BLUETOOTH, device.name)
        is AudioDevice.WiredHeadset -> AudioOutput(AudioOutputKind.WIRED, device.name)
        is AudioDevice.Speakerphone -> AudioOutput(AudioOutputKind.SPEAKER, device.name)
        is AudioDevice.Earpiece -> AudioOutput(AudioOutputKind.EARPIECE, device.name)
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
