// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.telecom

import app.semaphorechat.android.voice.AudioOutput
import app.semaphorechat.android.voice.AudioOutputKind
import app.semaphorechat.android.voice.CallAudioRoutes
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch

/**
 * [CallAudioRoutes] over Telecom's call handle. Telecom chooses the endpoint and the system keeps
 * a headset connected later; the app only asks for the speaker once, when the call becomes active
 * on the earpiece with no Bluetooth or wired headset. A pick by the user wins from then on.
 */
class TelecomAudioRoutes(
    private val handle: TelecomCallHandle,
    private val scope: CoroutineScope,
) : CallAudioRoutes {
    private val changeEvents = MutableSharedFlow<Unit>(extraBufferCapacity = 1)
    override val changes: Flow<Unit> = changeEvents

    private var userPicked = false
    private var speakerRequested = false

    init {
        scope.launch {
            combine(handle.endpoints, handle.endpoint) { endpoints, endpoint -> endpoints to endpoint }
                .collect { (endpoints, endpoint) -> onChanged(endpoints, endpoint) }
        }
    }

    override fun available(): List<AudioOutput> = handle.endpoints.value.sortedBy { it.kind.ordinal }

    override fun selected(): AudioOutput? = handle.endpoint.value

    override fun select(output: AudioOutput) {
        synchronized(this) { userPicked = true }
        scope.launch { handle.selectEndpoint(output) }
    }

    private suspend fun onChanged(endpoints: List<AudioOutput>, endpoint: AudioOutput?) {
        changeEvents.tryEmit(Unit)
        val speaker: AudioOutput? = synchronized(this) {
            when {
                userPicked || speakerRequested -> null
                endpoint?.kind != AudioOutputKind.EARPIECE -> null
                endpoints.any { it.kind == AudioOutputKind.BLUETOOTH || it.kind == AudioOutputKind.WIRED } -> null
                else -> endpoints.firstOrNull { it.kind == AudioOutputKind.SPEAKER }?.also { speakerRequested = true }
            }
        }
        if (speaker != null) scope.launch { askForSpeaker(speaker) }
    }

    /**
     * Telecom refuses an endpoint change until it has the call answered, which can take as long as
     * the call rings: a few tries now, a few more once it is answered, then its own choice stands.
     */
    private suspend fun askForSpeaker(speaker: AudioOutput) {
        val wasPickedUp = handle.pickedUp.value
        if (trySpeaker(speaker) || wasPickedUp) return
        handle.pickedUp.first { it }
        trySpeaker(speaker)
    }

    /** True when there is nothing left to ask for. */
    private suspend fun trySpeaker(speaker: AudioOutput): Boolean {
        repeat(SPEAKER_TRIES) {
            if (synchronized(this) { userPicked } || handle.endpoint.value?.kind != AudioOutputKind.EARPIECE) return true
            if (handle.selectEndpoint(speaker)) return true
            delay(SPEAKER_RETRY_MS)
        }
        return false
    }

    private companion object {
        const val SPEAKER_TRIES = 6
        const val SPEAKER_RETRY_MS = 500L
    }
}
