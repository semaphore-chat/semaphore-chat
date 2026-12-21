// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.voice

import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.launch

/** How long a room may outlive its Telecom call before LiveKit's handler takes the sound over. */
internal const val AUDIO_FALLBACK_MS = 700L

/**
 * Keeps [handler]'s mode in step with who owns the call's audio now: LiveKit's switch handler or
 * Telecom ([owner]). Reading the owner, choosing the mode and starting or stopping happen under
 * one lock, and every change re-reads the current owner, so a connect cannot overwrite a newer
 * owner and a room that is gone never leaves a handler started.
 */
class AudioOwnerFollower(
    private val handler: SwitchableAudioHandler,
    private val owner: StateFlow<TelecomAudio?>,
    scope: CoroutineScope,
    /** True while Room.connect runs. */
    private val connecting: () -> Boolean,
    /** True while the room is not disconnected. */
    private val roomLive: () -> Boolean,
) {
    private val lock = Any()

    init {
        scope.launch {
            owner.collectLatest {
                // A hang-up ends Telecom's call a moment before the room: wait for the room to
                // close, or the last words would jump to the speaker. A newer owner cancels this.
                if (owner.value == null) delay(AUDIO_FALLBACK_MS)
                followCurrentOwner()
            }
        }
    }

    /** Before Room.connect: its CONNECTING state calls start(), so the mode must be right first. */
    fun beforeConnect() = synchronized(lock) {
        if (owner.value != null) {
            handler.setMode(SwitchableAudioHandler.Mode.TELECOM)
            handler.stop()
        } else {
            handler.setMode(SwitchableAudioHandler.Mode.SWITCH)
        }
    }

    /** A connect that ended in failure: take back a handler LiveKit left started in a dead room. */
    fun connectFailed() = synchronized(lock) {
        stopIfRoomGone()
    }

    private fun followCurrentOwner() = synchronized(lock) {
        val telecom = owner.value != null
        val wasTelecom = handler.mode == SwitchableAudioHandler.Mode.TELECOM
        handler.setMode(if (telecom) SwitchableAudioHandler.Mode.TELECOM else SwitchableAudioHandler.Mode.SWITCH)
        when {
            // Telecom takes the call over after the connect began: stop LiveKit's handler.
            telecom -> handler.stop()
            // Telecom gave the call back while the room goes on: start LiveKit's handler now.
            wasTelecom && (connecting() || roomLive()) -> {
                handler.start()
                // The room may have closed between the check and the start.
                stopIfRoomGone()
            }
        }
    }

    private fun stopIfRoomGone() {
        if (!connecting() && !roomLive()) handler.stop()
    }
}
