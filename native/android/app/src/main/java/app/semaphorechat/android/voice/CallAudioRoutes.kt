// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.voice

import app.semaphorechat.android.CallRoomRef
import app.semaphorechat.android.DmCallRef
import app.semaphorechat.android.telecom.TelecomCallHandle
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

/** Where a call's sound can go now, over LiveKit's audio handler or Telecom's call endpoints. */
interface CallAudioRoutes {
    /** The devices to offer now, in preference order. */
    fun available(): List<AudioOutput>

    /** The device the sound is going to, if known. */
    fun selected(): AudioOutput?

    /** Sends the sound to [output], when the phone still offers it. */
    fun select(output: AudioOutput)

    /** Emits when the available outputs or the selected one may have changed. */
    val changes: Flow<Unit>
}

/** A Telecom call that owns the call's audio: its DM and its handle while answered, dialing, active or held. */
data class TelecomAudio(val dmGroupId: String, val handle: TelecomCallHandle)

/**
 * The one state that decides which side owns the call's audio: Telecom only when the room we are
 * in is the DM whose Telecom call is answered, dialing, active or held; every other call belongs
 * to LiveKit's switch handler. Updated by the voice store (the room) and Telecom's controller (its
 * calls), so both the gateway's audio mode and the output routes read the same answer.
 */
class CallAudioOwnership {
    private val lock = Any()
    private var room: CallRoomRef? = null
    private var calls: List<TelecomAudio> = emptyList()
    private val _owner = MutableStateFlow<TelecomAudio?>(null)

    /** The Telecom call owning the audio now, or null for the switch handler. */
    val owner: StateFlow<TelecomAudio?> = _owner.asStateFlow()

    /** The room the call is in or joining, as the voice store knows it. */
    fun room(room: CallRoomRef?) = synchronized(lock) {
        this.room = room
        update()
    }

    /** Telecom's calls that are answered, dialing, active or held now. */
    fun telecom(calls: List<TelecomAudio>) = synchronized(lock) {
        this.calls = calls
        update()
    }

    private fun update() {
        val dm = (room as? DmCallRef)?.dmGroupId
        _owner.value = dm?.let { id -> calls.firstOrNull { it.dmGroupId == id } }
    }
}
