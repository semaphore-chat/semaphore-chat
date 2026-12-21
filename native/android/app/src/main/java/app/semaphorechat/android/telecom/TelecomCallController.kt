// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.telecom

import app.semaphorechat.android.CallRoomRef
import app.semaphorechat.android.DmCallRef
import app.semaphorechat.android.Ring
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.collect
import kotlinx.coroutines.flow.drop
import kotlinx.coroutines.launch
import kotlinx.coroutines.plus
import kotlinx.coroutines.withContext

/**
 * What the controller asks the app and core to do. The app implements it over `VoiceStore`, core
 * and the call notification's decline path; the tests' fake records each call.
 *
 * [openAnswering] is the answer from outside our UI (headset, car, watch): the spike showed a
 * headless join cannot open the microphone, so the app opens the full-screen call screen in an
 * "Answering" state and joins once it is visible. The action returns at once; [answerFailed] tells
 * the controller when that join failed.
 */
interface CoreActions {
    /** Join the DM call from our own Answer button (after the mic dialog, if any). */
    suspend fun answer(dm: String, video: Boolean)

    /** Decline: through core when it holds the ring, else with the push's [token]. */
    suspend fun decline(dm: String, token: String?)

    /** Leave the call (Telecom's hang-up while the call is active). */
    suspend fun leave()

    /** Hold: remember the current mute and deafen, then mute and deafen through core. */
    suspend fun hold()

    /** Resume: restore the mute and deafen remembered by [hold]. */
    suspend fun resume()

    /** Set core's mute, as Telecom's mute state changed (a car or watch mute). */
    suspend fun setMuted(muted: Boolean)

    /** Open the full-screen call screen in an "Answering" state for a Telecom answer. */
    suspend fun openAnswering(dm: String, video: Boolean)
}

/**
 * The app's state that decides what Telecom holds, pushed in by the incoming-call and voice
 * stores. [ring] is core's current incoming ring; [room] is the room the call is in or joining;
 * [connected] is whether that room is connected; [othersInRoom] counts the other participants;
 * [dmVideo] is whether the DM call is with video; [dmName] is the DM's name for an outgoing call;
 * [enabled] is the setting being on and Telecom's registration having succeeded; [micAllowed] is
 * whether `RECORD_AUDIO` is granted for an incoming call; [outgoing] says whether a DM room we
 * joined ourselves is added to Telecom as an outgoing call. When a ring disappears, [ringEnd] says
 * why, so the Telecom call ends with the matching cause.
 */
data class TelecomInputs(
    val ring: Ring? = null,
    val room: CallRoomRef? = null,
    val connected: Boolean = false,
    val othersInRoom: Int = 0,
    val dmVideo: Boolean = false,
    val dmName: String = "",
    val enabled: Boolean = true,
    val micAllowed: Boolean = true,
    /** False while only incoming calls go through Telecom: a DM room we joined is not added as outgoing. */
    val outgoing: Boolean = true,
    val ringEnd: EndCause = EndCause.MISSED,
)

/**
 * Reconciles what core holds (the ring, the DM room, the connection and the others in it) with
 * what Telecom holds, one call per DM. Like [IncomingCallController], every input is pushed in and
 * every piece of work runs on one limited-parallelism dispatcher, one at a time, so the JVM tests
 * drive it with no Android Telecom and no real room.
 *
 * - An incoming ring adds one `INCOMING` call while it is up; the same ring again changes nothing.
 * - A local answer tells Telecom first ([TelecomCallHandle.answer]) and then joins; an answer from
 *   Telecom ([TelecomCallbacks.onAnswer]) calls [CoreActions.openAnswering] and returns true at
 *   once, and a later [answerFailed] disconnects that call with [EndCause.ERROR].
 * - A ring that stops without an answer disconnects the call with the reason core gave; a
 *   Telecom disconnect while ringing declines through core, and while active leaves the call.
 * - An outgoing DM call adds an `OUTGOING` call before the room connects; it goes active only once
 *   someone else is in it.
 * - Hold and resume go through [CoreActions], and Telecom's mute flow sets core's mute. A
 *   `setMuted` call never pushes back into Telecom (core-telecom has no setter).
 * - A DM that Telecom refused (or that was not offered to Telecom) is remembered as a fallback:
 *   local answer and decline still work through [CoreActions], and no further Telecom call is made
 *   for it.
 */
@OptIn(ExperimentalCoroutinesApi::class)
class TelecomCallController(
    private val platform: TelecomPlatform,
    private val core: CoreActions,
    scope: CoroutineScope,
    private val dispatcher: CoroutineDispatcher = Dispatchers.Default.limitedParallelism(1),
) {
    private val work = scope + dispatcher

    private enum class Phase { RINGING, ANSWERING, DIALING, ACTIVE, HELD }

    private class Slot(
        val dmGroupId: String,
        val direction: Direction,
        val ring: Ring?,
        var handle: TelecomCallHandle?,
        var phase: Phase,
    ) {
        var muteJob: Job? = null

        /** True while `platform.add` is still running: the slot is reserved, the handle not here yet. */
        var pending: Boolean = false

        /** The video choice of a local answer made while [pending]; Telecom is told once the handle arrives. */
        var answeredWhilePending: Boolean? = null

        /** Why the slot ended while [pending]; the handle that arrives later is disconnected with it. */
        var endedWhilePending: EndCause? = null
    }

    /** Ends a slot that is already out of [calls]: Telecom is told now, or when a pending add returns. */
    private suspend fun finish(slot: Slot, cause: EndCause) {
        slot.muteJob?.cancel()
        val handle = slot.handle
        if (handle != null) {
            handle.disconnect(cause)
        } else if (slot.pending) {
            slot.endedWhilePending = cause
        }
    }

    private val calls = LinkedHashMap<String, Slot>()

    /**
     * The DMs whose call Telecom holds now (a handle exists): [app.semaphorechat.android.CallService]
     * reads it to take the `phoneCall` foreground type, which the system allows only for a call
     * Telecom tracks. Written on the controller's dispatcher, read from anywhere.
     */
    @Volatile
    var tracked: Set<String> = emptySet()
        private set

    private fun publish() {
        tracked = calls.values.filter { it.handle != null }.map { it.dmGroupId }.toSet()
    }

    private fun launch(block: suspend () -> Unit): Job = work.launch {
        try {
            block()
        } finally {
            publish()
        }
    }

    /**
     * Rings that ended locally (declined, answered here, or disconnected by Telecom) while core's
     * ring input still holds them: the same ring is not added again until it goes away.
     */
    private val endedRings = mutableMapOf<String, Ring>()

    private var currentRing: Ring? = null

    /** The current app state, as the [TelecomInputs] description says. */
    fun update(inputs: TelecomInputs) {
        launch { apply(inputs) }
    }

    /** Answer pressed here (in-app prompt, notification, full-screen screen). */
    fun answer(dmGroupId: String, video: Boolean) {
        launch { answerNow(dmGroupId, video) }
    }

    /** Decline pressed here; [token] is the push's when the ring came by push. */
    fun decline(dmGroupId: String, token: String? = null): Job =
        launch { declineNow(dmGroupId, token) }

    /** Left in the app or from the notification. */
    fun leave(dmGroupId: String) {
        launch { disconnectCall(dmGroupId, EndCause.LOCAL) }
    }

    /** Core says the call ended (on its own or because we left). */
    fun callEnded(dmGroupId: String) {
        launch { disconnectCall(dmGroupId, EndCause.LOCAL) }
    }

    /** Removed from the call by a moderator. */
    fun removedFromCall(dmGroupId: String) {
        launch { disconnectCall(dmGroupId, EndCause.REMOTE) }
    }

    /** A 1:1 outgoing call the callee declined (core's `w4_declined` ends our call). */
    fun callDeclined(dmGroupId: String) {
        launch { disconnectCall(dmGroupId, EndCause.REJECTED) }
    }

    /** Resume pressed in our UI: tell Telecom, then restore core's mute and deafen. */
    fun resume(dmGroupId: String) {
        launch { resumeNow(dmGroupId) }
    }

    /** The app could not join after [CoreActions.openAnswering]: disconnect that call with ERROR. */
    fun answerFailed(dmGroupId: String) {
        launch { answerFailedNow(dmGroupId) }
    }

    /** A rejoin after network loss was given up on (the final attempt failed). */
    fun rejoinFailed(dmGroupId: String) {
        launch { disconnectCall(dmGroupId, EndCause.ERROR) }
    }

    /** Signed out or the session ended: every call is disconnected. */
    fun signOut() {
        launch {
            val all = calls.values.toList()
            calls.clear()
            endedRings.clear()
            currentRing = null
            for (slot in all) finish(slot, EndCause.LOCAL)
        }
    }

    private suspend fun apply(inputs: TelecomInputs) {
        val ring = inputs.ring
        currentRing = ring
        endedRings.entries.removeAll { (dm, ended) -> ring?.dmGroupId != dm || ring != ended }

        // A ring answered some other way than through the controller (a Join in the DM's header):
        // the room is that DM's, so it is an answer, not a ring that stopped.
        val joinedDm = (inputs.room as? DmCallRef)?.dmGroupId
        if (joinedDm != null) {
            val slot = calls[joinedDm]
            if (slot != null && slot.phase == Phase.RINGING && slot.direction == Direction.INCOMING) {
                slot.phase = Phase.ANSWERING
                val handle = slot.handle
                if (handle != null) handle.answer(inputs.dmVideo) else if (slot.pending) slot.answeredWhilePending = inputs.dmVideo
            }
        }

        // A ring that is gone stopped while still ringing: caller gave up, expiry, or answered or
        // declined elsewhere (the app says which in ringEnd). Answered-here slots are ANSWERING,
        // and already-declined ones are gone, so they are not touched.
        val stopped = calls.values.filter {
            it.phase == Phase.RINGING && it.direction == Direction.INCOMING && it.dmGroupId != ring?.dmGroupId
        }
        for (slot in stopped) endRinging(slot, inputs.ringEnd)

        if (ring != null && ring.dmGroupId !in calls && endedRings[ring.dmGroupId] != ring) {
            addIncoming(ring, inputs)
        }

        val roomDm = (inputs.room as? DmCallRef)?.dmGroupId
        if (inputs.outgoing && roomDm != null && roomDm !in calls && endedRings[roomDm] == null && ring?.dmGroupId != roomDm) {
            addOutgoing(roomDm, inputs)
        }

        // Core moved us into another DM call: the call we were in leaves Telecom.
        if (roomDm != null) {
            val replaced = calls.values.filter {
                it.dmGroupId != roomDm &&
                    (it.phase == Phase.ANSWERING || it.phase == Phase.DIALING ||
                        it.phase == Phase.ACTIVE || it.phase == Phase.HELD)
            }
            for (slot in replaced) disconnectCall(slot.dmGroupId, EndCause.LOCAL)
        }

        for (slot in calls.values.toList()) {
            if (slot.pending) continue
            if (slot.phase == Phase.ANSWERING && roomDm == slot.dmGroupId && inputs.connected) {
                slot.phase = Phase.ACTIVE
            }
            if (slot.phase == Phase.DIALING && slot.direction == Direction.OUTGOING &&
                roomDm == slot.dmGroupId && inputs.othersInRoom > 0
            ) {
                val handle = slot.handle
                if (handle == null || handle.setActive()) slot.phase = Phase.ACTIVE
            }
        }
    }

    private suspend fun addIncoming(ring: Ring, inputs: TelecomInputs) {
        val dm = ring.dmGroupId
        // Incoming only when Telecom can ring and the microphone is already granted: without the
        // permission a Telecom answer would have nowhere to ask for it. The call stays on the old
        // path, remembered so no Telecom call is made for it.
        if (!inputs.enabled || !inputs.micAllowed) {
            calls[dm] = Slot(dm, Direction.INCOMING, ring, null, Phase.RINGING)
            return
        }
        addCall(TelecomCallSpec(dm, ring.name, Direction.INCOMING, inputs.dmVideo), ring, Phase.RINGING)
    }

    private suspend fun addOutgoing(dm: String, inputs: TelecomInputs) {
        if (!inputs.enabled) {
            calls[dm] = Slot(dm, Direction.OUTGOING, null, null, Phase.DIALING)
            return
        }
        val name = inputs.dmName.ifBlank { dm }
        addCall(TelecomCallSpec(dm, name, Direction.OUTGOING, inputs.dmVideo), null, Phase.DIALING)
    }

    private suspend fun addCall(spec: TelecomCallSpec, ring: Ring?, phase: Phase) {
        val dm = spec.dmGroupId
        val callbacks = object : TelecomCallbacks {
            override suspend fun onAnswer(video: Boolean): Boolean =
                withContext(dispatcher) { try { onSystemAnswer(dm, video) } finally { publish() } }

            override suspend fun onDisconnect(cause: EndCause) {
                withContext(dispatcher) { try { onSystemDisconnect(dm, cause) } finally { publish() } }
            }

            override suspend fun onSetActive(): Boolean =
                withContext(dispatcher) { try { onSystemSetActive(dm) } finally { publish() } }

            override suspend fun onSetInactive(): Boolean =
                withContext(dispatcher) { try { onSystemSetInactive(dm) } finally { publish() } }
        }
        // Reserve the slot before awaiting the add: inputs keep arriving while Telecom answers, and
        // each would otherwise see no call for this DM and add a second one.
        val slot = Slot(dm, spec.direction, ring, null, phase).also { it.pending = true }
        calls[dm] = slot
        val handle = try {
            platform.add(spec, callbacks)
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (refused: Exception) {
            null
        }
        slot.pending = false
        if (handle == null) return // refused: the slot stays as this call's fallback
        val ended = slot.endedWhilePending
        if (ended != null || calls[dm] !== slot) {
            // Declined, answered elsewhere or ended while Telecom was adding it.
            handle.disconnect(ended ?: EndCause.LOCAL)
            return
        }
        slot.handle = handle
        slot.answeredWhilePending?.let { video -> handle.answer(video) }
        watchSystemMuted(slot, handle)
    }

    private fun watchSystemMuted(slot: Slot, handle: TelecomCallHandle) {
        slot.muteJob = work.launch {
            val flow = handle.systemMuted
            // The initial value is the state before Telecom was told anything; calling setMuted
            // with it would overwrite core's mute. Only changes after it are Telecom's mute.
            if (flow is StateFlow<Boolean>) {
                flow.drop(1).collect { muted -> core.setMuted(muted) }
            } else {
                flow.collect { muted -> core.setMuted(muted) }
            }
        }
    }

    private suspend fun answerNow(dm: String, video: Boolean) {
        val slot = calls[dm]
        if (slot != null && slot.phase != Phase.RINGING) return
        if (slot != null) {
            slot.phase = Phase.ANSWERING
            if (slot.pending) slot.answeredWhilePending = video else slot.handle?.answer(video)
        }
        core.answer(dm, video)
    }

    private suspend fun declineNow(dm: String, token: String?) {
        val slot = calls.remove(dm)
        val ring = slot?.ring ?: currentRing?.takeIf { it.dmGroupId == dm }
        if (ring != null) endedRings[dm] = ring
        if (slot != null) finish(slot, EndCause.REJECTED)
        core.decline(dm, token ?: ring?.declineToken)
    }

    private suspend fun resumeNow(dm: String) {
        val slot = calls[dm] ?: return
        val handle = slot.handle
        if (handle != null && !handle.setActive()) return
        slot.phase = Phase.ACTIVE
        core.resume()
    }

    private suspend fun answerFailedNow(dm: String) {
        val slot = calls.remove(dm) ?: return
        slot.ring?.let { endedRings[dm] = it }
        finish(slot, EndCause.ERROR)
    }

    private suspend fun endRinging(slot: Slot, cause: EndCause) {
        calls.remove(slot.dmGroupId)
        slot.ring?.let { endedRings[slot.dmGroupId] = it }
        finish(slot, cause)
    }

    private suspend fun disconnectCall(dm: String, cause: EndCause) {
        val slot = calls.remove(dm) ?: return
        slot.ring?.let { endedRings[dm] = it }
        finish(slot, cause)
    }

    private suspend fun onSystemAnswer(dm: String, video: Boolean): Boolean {
        val slot = calls[dm] ?: return false
        if (slot.phase == Phase.ANSWERING) return true
        if (slot.phase != Phase.RINGING) return false
        // Marked before the call: opening the screen stops core's ring, and an input saying the ring
        // is gone must not read that as a ring that stopped by itself.
        slot.phase = Phase.ANSWERING
        return try {
            core.openAnswering(dm, video)
            true
        } catch (cancelled: CancellationException) {
            slot.phase = Phase.RINGING
            throw cancelled
        } catch (failed: Exception) {
            slot.phase = Phase.RINGING
            false
        }
    }

    private suspend fun onSystemDisconnect(dm: String, cause: EndCause) {
        val slot = calls.remove(dm) ?: return
        slot.muteJob?.cancel()
        slot.ring?.let { endedRings[dm] = it }
        if (slot.phase == Phase.RINGING && slot.direction == Direction.INCOMING) {
            // A headset long-press or the car's Decline: core's ring is declined, or the push's
            // token when there is no session holding it (CoreActions.decline decides).
            core.decline(dm, slot.ring?.declineToken)
        } else {
            // A hang-up from the headset, car or dialer while the call was up: leave it.
            core.leave()
        }
    }

    private suspend fun onSystemSetActive(dm: String): Boolean {
        val slot = calls[dm] ?: return false
        slot.phase = Phase.ACTIVE
        core.resume()
        return true
    }

    private suspend fun onSystemSetInactive(dm: String): Boolean {
        val slot = calls[dm] ?: return false
        slot.phase = Phase.HELD
        core.hold()
        return true
    }
}
