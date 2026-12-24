// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.telecom

import app.semaphorechat.android.AppLog
import app.semaphorechat.android.CallRoomRef
import app.semaphorechat.android.DmCallRef
import app.semaphorechat.android.Ring
import app.semaphorechat.android.voice.TelecomAudio
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Deferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.Job
import kotlinx.coroutines.async
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.collect
import kotlinx.coroutines.flow.drop
import kotlinx.coroutines.launch
import kotlinx.coroutines.plus
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull

/** A mute and deafen, as core holds them. */
data class MuteState(val muted: Boolean, val deafened: Boolean)

/** The DM call Telecom holds on hold, with what its hold took away once known. */
data class HeldCall(val dmGroupId: String, val before: MuteState?)

/**
 * What the controller asks the app and core to do. The app implements it over `VoiceStore`, core
 * and the call notification's decline path; the tests' fake records each call.
 */
interface CoreActions {
    /**
     * Answer pressed in the app: join the DM call from its screen (after the mic dialog, if any).
     * [held]: the system holds the call already, so the join starts muted.
     */
    suspend fun answer(dm: String, video: Boolean, held: Boolean)

    /** Decline: through core when it holds the ring, else with the push's [token]. */
    suspend fun decline(dm: String, token: String?)

    /** Telecom hung up an answered call: leave that DM's call, or give up joining it. Any other call stays. */
    suspend fun leave(dm: String)

    /** Hold: mute and deafen through core. Returns what they were, or null when there is no call. */
    suspend fun hold(): MuteState?

    /** Resume: back to [before], what [hold] returned. */
    suspend fun resume(before: MuteState)

    /** Telecom refused or never answered a Resume for [dm] ([shown]); a Resume that worked clears it. */
    fun resumeNotice(dm: String, shown: Boolean)

    /** Set core's mute, as Telecom's mute state changed (a car or watch mute). */
    suspend fun setMuted(muted: Boolean)

    /**
     * The system answered [ring] (headset, car, watch): [Answering] opens the call screen and
     * joins once it is resumed, since a headless join cannot open the microphone (the spike).
     * Returns at once; the outcome comes back through [TelecomCallController.answerEnded].
     */
    suspend fun systemAnswered(ring: Ring, video: Boolean)

    /**
     * Keeps the process running while Telecom holds [ring] (a frozen one never hears an answer, nor
     * the ring's end). [refused] is called when the system won't let it.
     */
    fun keepAlive(ring: Ring, refused: () -> Unit)

    /** That DM's ring no longer needs [keepAlive]. */
    fun release(dm: String)
}

/**
 * The app's state that decides what Telecom holds, pushed in by the incoming-call and voice
 * stores. [ring] is core's current incoming ring; [room] is the room the call is in or joining;
 * [connected] is whether that room is connected; [othersInRoom] counts the other participants;
 * [dmVideo] is whether the DM call is with video; [dmName] is the DM's name for an outgoing call;
 * [enabled] is the setting being on and Telecom's registration having succeeded; [answerable] is
 * whether an answer from the system could be joined at all (the microphone granted, the "Answering"
 * screen able to open); [outgoing] says whether a DM room we joined ourselves is added to Telecom
 * as an outgoing call. When a ring disappears, [ringEnd] says why, so the Telecom call ends with
 * the matching cause.
 */
data class TelecomInputs(
    val ring: Ring? = null,
    val room: CallRoomRef? = null,
    val connected: Boolean = false,
    val othersInRoom: Int = 0,
    val dmVideo: Boolean = false,
    val dmName: String = "",
    val enabled: Boolean = true,
    val answerable: Boolean = true,
    /** A DM room we joined ourselves is added to Telecom as an outgoing call. */
    val outgoing: Boolean = true,
    val ringEnd: EndCause = EndCause.MISSED,
)

/**
 * Reconciles what core holds (the ring, the DM room, the connection and the others in it) with
 * what Telecom holds, one call per DM. Like [app.semaphorechat.android.IncomingCallController],
 * every input is pushed in and every piece of work runs on one limited-parallelism dispatcher, one
 * at a time, so the JVM tests drive it with no Android Telecom and no real room.
 *
 * - An incoming ring adds one `INCOMING` call while it is up; the same ring again changes nothing.
 *   A new ring in a DM whose call is a leftover (core rings only for a call we are not in) ends
 *   the leftover and is added.
 * - Telecom never delays the app: a local answer or decline goes to core first, and what Telecom is
 *   told runs beside it, in order per call and each for at most [TELECOM_MS] ([tell]).
 * - An answer from Telecom goes to [CoreActions.systemAnswered] and returns true at once;
 *   [answerEnded] says how it ended.
 * - A ring that stops without an answer disconnects the call with the reason core gave; a
 *   Telecom disconnect while ringing declines through core, and after an answer leaves that call.
 * - Telecom drops a call whose answer took it too long to hear of, and tells nobody: once a system
 *   answer has joined, it is asked whether it still has the call ([checkStillHeld]). If not, the DM
 *   call goes on without Telecom, as one it refused does.
 * - A call whose room we were in and no longer are is over.
 * - An outgoing DM call adds an `OUTGOING` call before the room connects; it goes active only once
 *   someone else is in it.
 * - Hold and resume go through [CoreActions]; what a hold took away is kept with the call and goes
 *   with it. Telecom's mute flow sets core's mute, and never the other way (no setter).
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
    /** Told which Telecom calls hold the audio now: answered, dialing, active or held, with their handles. */
    private val onAudio: (List<TelecomAudio>) -> Unit = {},
) {
    private val work = scope + dispatcher

    private enum class Phase { RINGING, ANSWERING, DIALING, ACTIVE, HELD }

    private class Slot(val dmGroupId: String, val direction: Direction, var ring: Ring?, var phase: Phase) {
        /** Telecom's call once its add returned; null: refused, or never offered. */
        var handle: Deferred<TelecomCallHandle?>? = null

        /** The handle once [handle] returned it, for the audio routes. */
        var ready: TelecomCallHandle? = null

        /** Telecom holds the call now. */
        var held: Boolean = false

        /** The last thing Telecom was told about this call: the next one waits for it. */
        var told: Job? = null

        var muteJob: Job? = null

        /** The system answered it, and [Answering] is joining it: only [answerEnded] ends that. */
        var bySystem: Boolean = false

        /** The system answered it, and Telecom is still to be asked, once joined, whether it has the call. */
        var askIfHeld: Boolean = false

        /** Its room was ours at some point: once it no longer is, the call is over. */
        var entered: Boolean = false

        /** What a hold took away, until the resume; gone with the call. */
        var beforeHold: MuteState? = null

        /** Held before the answer has joined: there is no call to mute yet, so it joins muted. */
        var holdWhileAnswering: Boolean = false

        /** Its join started muted only because of [holdWhileAnswering]. */
        var joinMuted: Boolean = false

        /** Serializes a hold with a resume: a resume waits for the hold it undoes. */
        val holdLock = Mutex()
    }

    private val calls = LinkedHashMap<String, Slot>()

    /**
     * The DMs whose call Telecom holds now: [app.semaphorechat.android.CallService] reads it to take
     * the `phoneCall` foreground type, which the system allows only for a call Telecom tracks.
     * Written on the controller's dispatcher, read from anywhere.
     */
    private val _tracked = MutableStateFlow<Set<String>>(emptySet())
    val tracked: StateFlow<Set<String>> = _tracked.asStateFlow()

    /** The DM whose call is on hold in Telecom now, with what the hold took away; set and cleared with the phase. */
    private val _onHold = MutableStateFlow<HeldCall?>(null)
    val onHold: StateFlow<HeldCall?> = _onHold.asStateFlow()

    /** The calls Telecom holds answered, dialing, active or held now, with their handles, for audio routes. */
    @Volatile
    var audio: List<TelecomAudio> = emptyList()
        private set

    private fun publish() {
        _tracked.value = calls.values.filter { it.held }.map { it.dmGroupId }.toSet()
        _onHold.value = calls.values.firstOrNull { it.phase == Phase.HELD }
            ?.let { HeldCall(it.dmGroupId, it.beforeHold) }
        val next = calls.values.mapNotNull { slot ->
            val handle = slot.ready ?: return@mapNotNull null
            val owns = slot.phase == Phase.ANSWERING || slot.phase == Phase.DIALING ||
                slot.phase == Phase.ACTIVE || slot.phase == Phase.HELD
            if (slot.held && owns) TelecomAudio(slot.dmGroupId, handle) else null
        }
        if (next != audio) {
            audio = next
            onAudio(next)
        }
    }

    /** Runs [block] as the controller's next piece of work (not `launch`: inside a coroutine that is the coroutine's own). */
    private fun enqueue(block: suspend () -> Unit): Job = work.launch {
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

    /** DMs hung up from the system whose room core has not left yet: still that call, not a new one. */
    private val leaving = mutableSetOf<String>()

    private var currentRing: Ring? = null

    /** The last app state pushed in: applied again when a system answer ends. */
    private var lastInputs: TelecomInputs? = null

    /** The current app state, as the [TelecomInputs] description says. */
    fun update(inputs: TelecomInputs) {
        enqueue { apply(inputs) }
    }

    /** Answer pressed here (in-app prompt, notification, full-screen screen). */
    fun answer(dmGroupId: String, video: Boolean) {
        enqueue { answerNow(dmGroupId, video) }
    }

    /** Decline pressed here; [token] is the push's when the ring came by push. */
    fun decline(dmGroupId: String, token: String? = null): Job =
        enqueue { declineNow(dmGroupId, token) }

    /** Resume pressed in our UI: tell Telecom, then restore core's mute and deafen. */
    fun resume(dmGroupId: String) {
        enqueue { resumeNow(dmGroupId) }
    }

    /** The system's answer to [ring] is joined ([cause] null), or is over for [cause]. */
    fun answerEnded(ring: Ring, cause: EndCause?) {
        enqueue {
            // Not a later ring's call in the same DM.
            val slot = calls[ring.dmGroupId]?.takeIf { ring.sameRing(it.ring) } ?: return@enqueue
            if (cause != null) {
                rememberLeaving(slot.dmGroupId)
                end(slot, cause)
                return@enqueue
            }
            slot.bySystem = false
            // The room may have gone while the answer was still on its way: apply the inputs now
            // that the room-gone check is no longer skipped for a system answer.
            lastInputs?.let { apply(it) }
            if (!current(slot)) return@enqueue
            slot.entered = true
            if (slot.phase == Phase.ANSWERING) joined(slot)
        }
    }

    /** Signed out or the session ended: every call is disconnected. */
    fun signOut() {
        enqueue {
            (lastInputs?.room as? DmCallRef)?.let { leaving += it.dmGroupId }
            for (slot in calls.values.toList()) end(slot, EndCause.LOCAL)
            endedRings.clear()
            currentRing = null
        }
    }

    /** Keeps [dm] from being added as an outgoing call while the published room is still that DM. */
    private fun rememberLeaving(dm: String) {
        if ((lastInputs?.room as? DmCallRef)?.dmGroupId == dm) leaving += dm
    }

    private suspend fun apply(inputs: TelecomInputs) {
        lastInputs = inputs
        val ring = inputs.ring
        currentRing = ring
        endedRings.values.removeAll { !it.sameRing(ring) }
        val roomDm = (inputs.room as? DmCallRef)?.dmGroupId
        leaving.retainAll { it == roomDm }

        // A ring answered some other way than through the controller (a Join in the DM's header):
        // the room is that DM's, so it is an answer, not a ring that stopped.
        roomDm?.let(calls::get)?.let { slot ->
            slot.entered = true
            if (slot.phase == Phase.RINGING) {
                slot.phase = Phase.ANSWERING
                publish()
                tellAnswer(slot, inputs.dmVideo)
            }
        }

        // Core rings only for a call we are neither in nor joining: a call this DM still has here is
        // the same call ringing (with a newer start), or a leftover the new ring replaces.
        val known = ring?.let { calls[it.dmGroupId] }
        if (known != null && roomDm != known.dmGroupId && ring?.sameRing(known.ring) == false) {
            if (known.phase == Phase.RINGING) known.ring = ring else end(known, EndCause.LOCAL)
        }

        for (slot in calls.values.toList()) {
            when {
                // A ring that is gone stopped while still ringing: caller gave up, expiry, or answered
                // or declined elsewhere (the app says which in ringEnd). Answered-here slots are
                // ANSWERING, and declined ones are gone, so they are not touched.
                slot.phase == Phase.RINGING -> if (slot.dmGroupId != ring?.dmGroupId) end(slot, inputs.ringEnd)
                // The room was this DM's and is not any more: the call ended, or core moved us.
                slot.entered && slot.dmGroupId != roomDm && !slot.bySystem -> end(slot, EndCause.LOCAL)
            }
        }

        // A ring core stopped may ring again as the same call: a late message about the call before
        // can stop it. Only a call that ended while core still rings stays ended.
        endedRings.values.removeAll { !it.sameRing(ring) }

        if (ring != null && ring.dmGroupId !in calls && !ring.sameRing(endedRings[ring.dmGroupId])) {
            addIncoming(ring, inputs)
        }
        val outgoing = inputs.outgoing && roomDm != null && roomDm !in calls && roomDm !in leaving
        if (outgoing && endedRings[roomDm] == null && ring?.dmGroupId != roomDm) {
            addOutgoing(roomDm, inputs)
        }

        val slot = roomDm?.let(calls::get) ?: return
        if (slot.phase == Phase.ANSWERING && !slot.bySystem && inputs.connected) joined(slot)
        if (slot.phase == Phase.DIALING && inputs.othersInRoom > 0) {
            slot.phase = Phase.ACTIVE
            publish()
            // Refused or timed out: the next input asks again.
            tell(slot, onTimeout = { dialing(slot) }) { call ->
                if (!call.setActive()) dialing(slot)
            }
        }
    }

    /** Puts a current call that Telecom did not make active back to dialing. */
    private fun dialing(slot: Slot) {
        if (current(slot) && slot.phase == Phase.ACTIVE) slot.phase = Phase.DIALING
    }

    private fun active(slot: Slot) {
        slot.phase = Phase.ACTIVE
        core.release(slot.dmGroupId)
    }

    /** The answer joined: the call goes active, or held if the system held it meanwhile. */
    private suspend fun joined(slot: Slot) = slot.holdLock.withLock {
        if (!current(slot)) return@withLock
        if (!slot.holdWhileAnswering) {
            // The hold ended while the join was on its way: the mute our join added goes now.
            if (slot.joinMuted) {
                slot.joinMuted = false
                core.setMuted(false)
            }
            active(slot)
            // Whoever's press joined it: Answer in the app may have followed the system's.
            if (slot.askIfHeld) {
                slot.askIfHeld = false
                checkStillHeld(slot)
            }
            return@withLock
        }
        slot.holdWhileAnswering = false
        slot.phase = Phase.HELD
        val before = core.hold()
        // Keep what the user had, without the mute that only our held join added.
        slot.beforeHold = before?.let { if (slot.joinMuted) it.copy(muted = false) else it }
        slot.joinMuted = false
        core.release(slot.dmGroupId)
    }

    /** [ring]'s answer joins muted: the system held the call already. Asked on [dispatcher]. */
    fun joinsHeld(ring: Ring): Boolean {
        val slot = calls[ring.dmGroupId] ?: return false
        if (!ring.sameRing(slot.ring) || !slot.holdWhileAnswering) return false
        slot.joinMuted = true
        return true
    }

    private fun addIncoming(ring: Ring, inputs: TelecomInputs) {
        val slot = Slot(ring.dmGroupId, Direction.INCOMING, ring, Phase.RINGING)
        calls[ring.dmGroupId] = slot
        // Only when a system answer could be joined: without the microphone or a screen to open it
        // would have nowhere to go. The call stays on the old path, remembered here so no Telecom
        // call is made for it.
        if (!inputs.enabled || !inputs.answerable) return
        add(slot, TelecomCallSpec(ring.dmGroupId, ring.name, Direction.INCOMING, video = false))
    }

    private fun addOutgoing(dm: String, inputs: TelecomInputs) {
        val slot = Slot(dm, Direction.OUTGOING, null, Phase.DIALING)
        slot.entered = true
        calls[dm] = slot
        if (!inputs.enabled) return
        add(slot, TelecomCallSpec(dm, inputs.dmName.ifBlank { dm }, Direction.OUTGOING, inputs.dmVideo))
    }

    private fun current(slot: Slot): Boolean = calls[slot.dmGroupId] === slot

    /** Offers [slot] to Telecom, beside everything else: what it is told meanwhile waits for the call. */
    private fun add(slot: Slot, spec: TelecomCallSpec) {
        // For this slot only: a call Telecom ends late must not touch a newer one in the same DM.
        val callbacks = object : TelecomCallbacks {
            override suspend fun onAnswer(video: Boolean): Boolean = here(slot, false) { onSystemAnswer(slot, video) }

            override suspend fun onDisconnect(cause: EndCause) = here(slot, Unit) { onSystemDisconnect(slot) }

            override suspend fun onGone() = here(slot, Unit) { onSystemGone(slot) }

            override suspend fun onSetActive(): Boolean = here(slot, false) { onSystemSetActive(slot) }

            override suspend fun onSetInactive(): Boolean = here(slot, false) { onSystemSetInactive(slot) }
        }
        slot.handle = work.async {
            val handle = try {
                platform.add(spec, callbacks)
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (refused: Exception) {
                null // refused: the slot stays as this call's fallback
            }
            // slot.handle is null when onGone already reported the accepted call gone before add returned.
            if (handle != null && current(slot) && slot.handle != null) {
                slot.held = true
                slot.ready = handle
                watchSystemMuted(slot, handle)
                val ring = slot.ring
                if (ring != null && slot.phase == Phase.RINGING) core.keepAlive(ring) { enqueue { keepAliveRefused(slot) } }
            }
            publish()
            handle
        }
    }

    private suspend fun <T> here(slot: Slot, otherwise: T, block: suspend () -> T): T = withContext(dispatcher) {
        try {
            // No handle: we took the call out of Telecom ourselves, and the ring goes on without it.
            if (current(slot) && slot.handle != null) block() else otherwise
        } finally {
            publish()
        }
    }

    /**
     * Tells Telecom something about [slot]'s call, after what it was told before, once its add
     * returned, and for at most [TELECOM_MS]: nothing in the app waits for it. [onTimeout] runs
     * when the bound cut [block] short.
     */
    private fun tell(
        slot: Slot,
        onTimeout: () -> Unit = {},
        block: suspend (TelecomCallHandle) -> Unit,
    ) {
        val handle = slot.handle ?: return
        val before = slot.told
        slot.told = enqueue {
            before?.join()
            val call = handle.await() ?: return@enqueue
            val done = withTimeoutOrNull(TELECOM_MS) {
                block(call)
                true
            }
            if (done == null) onTimeout()
        }
    }

    /**
     * Tells Telecom that we answered this call. If it refuses or does not answer in time, its
     * call is ended and forgotten: LiveKit's handler takes the sound over, and the DM call goes on.
     */
    private fun tellAnswer(slot: Slot, video: Boolean) {
        val handle = slot.handle ?: return
        val before = slot.told
        slot.told = enqueue {
            before?.join()
            val call = handle.await() ?: return@enqueue
            val answered = withTimeoutOrNull(TELECOM_MS) { call.answer(video) }
            if (answered != true) letGo(slot, call)
        }
    }

    /** Whether Telecom still has the call the system answered; if it dropped it, we go on without it. */
    private fun checkStillHeld(slot: Slot) {
        val handle = slot.handle ?: return
        val before = slot.told
        slot.told = enqueue {
            before?.join()
            val call = handle.await() ?: return@enqueue
            // Held meanwhile: Telecom has it, and asking would resume it.
            if (!current(slot) || slot.phase != Phase.ACTIVE) return@enqueue
            // Twice the bound: Telecom may still be waiting for its answer, and replies only then.
            when (withTimeoutOrNull(2 * TELECOM_MS) { call.stillHeld() }) {
                false -> {
                    runCatching { AppLog.w(TAG, "telecom dropped the answered call; going on without it") }
                    letGo(slot, call)
                }
                // Asking makes the call active: a hold that came meanwhile is said again.
                true -> if (current(slot) && slot.phase == Phase.HELD) {
                    withTimeoutOrNull(TELECOM_MS) { call.setInactive() }
                }
                null -> Unit
            }
        }
    }

    /** Ends [call] in Telecom, if it is there at all; the DM call goes on without it. */
    private suspend fun letGo(slot: Slot, call: TelecomCallHandle) {
        if (!current(slot) || slot.handle == null) return
        work.launch {
            withTimeoutOrNull(TELECOM_MS) { call.disconnect(EndCause.ERROR) }
        }
        withoutTelecom(slot)
    }

    /** Telecom no longer has [slot]'s answered call, which goes on without it. */
    private suspend fun withoutTelecom(slot: Slot) {
        slot.muteJob?.cancel()
        slot.handle = null
        slot.held = false
        slot.ready = null
        publish()
        // Nobody is left to end a hold, so it ends here; the user would stay muted and deafened.
        slot.holdLock.withLock {
            if (!current(slot)) return@withLock
            when (slot.phase) {
                Phase.ANSWERING -> slot.holdWhileAnswering = false
                Phase.HELD -> endHold(slot)
                else -> Unit
            }
        }
    }

    /**
     * The process may be frozen from now on, and would then miss an answer and the ring's end. So
     * Telecom's call goes now, and the ring goes on as the notification alone.
     */
    private fun keepAliveRefused(slot: Slot) {
        if (!current(slot) || slot.phase != Phase.RINGING) return
        slot.muteJob?.cancel()
        tell(slot) { it.disconnect(EndCause.ERROR) }
        slot.handle = null
        slot.held = false
        slot.ready = null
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
        val ringing = slot?.phase == Phase.RINGING
        // Before core is asked, so an input saying the ring is gone isn't read as a missed call.
        if (ringing) {
            slot!!.phase = Phase.ANSWERING
            // The answered call owns audio before the room starts connecting.
            publish()
        }
        val held = slot != null && slot.phase == Phase.ANSWERING && slot.holdWhileAnswering
        if (held) slot!!.joinMuted = true
        // Whatever Telecom thinks of this call, the press joins it.
        core.answer(dm, video, held)
        if (slot == null || slot.phase != Phase.ANSWERING) return
        slot.bySystem = false
        if (ringing) tellAnswer(slot, video)
        // The join may never start (the app closed at the microphone's dialog).
        enqueue {
            delay(LOCAL_JOIN_MS)
            if (current(slot) && slot.phase == Phase.ANSWERING && !slot.bySystem) end(slot, EndCause.ERROR)
        }
    }

    private suspend fun declineNow(dm: String, token: String?) {
        val slot = calls[dm]
        val ring = slot?.ring ?: currentRing?.takeIf { it.dmGroupId == dm }
        if (ring != null) endedRings[dm] = ring
        if (slot != null) end(slot, EndCause.REJECTED)
        core.decline(dm, token ?: ring?.declineToken)
    }

    private suspend fun resumeNow(dm: String) {
        val slot = calls[dm] ?: return
        val handle = slot.handle?.await()
        if (handle != null) {
            val active = withTimeoutOrNull(TELECOM_MS) { handle.setActive() }
            if (active != true) {
                runCatching {
                    AppLog.w(TAG, if (active == null) "telecom resume timed out" else "telecom resume refused")
                }
                // The call stays held; the call screen says why.
                if (current(slot)) core.resumeNotice(dm, true)
                return
            }
        }
        core.resumeNotice(dm, false)
        if (current(slot)) unhold(slot)
    }

    private suspend fun unhold(slot: Slot) = slot.holdLock.withLock {
        // The call may have ended while this waited: the mute is another call's now.
        if (current(slot)) endHold(slot)
    }

    /** The call is active again, with the mute it had before the hold. Under the slot's hold lock. */
    private suspend fun endHold(slot: Slot) {
        slot.phase = Phase.ACTIVE
        val before = slot.beforeHold ?: return
        slot.beforeHold = null
        core.resume(before)
    }

    /** The call is over here: its slot goes now, and Telecom is told when it can be. */
    private fun end(slot: Slot, cause: EndCause) {
        drop(slot)
        tell(slot) { it.disconnect(cause) }
    }

    private fun drop(slot: Slot) {
        calls.remove(slot.dmGroupId)
        slot.muteJob?.cancel()
        slot.ring?.let { endedRings[slot.dmGroupId] = it }
        if (slot.direction == Direction.INCOMING) core.release(slot.dmGroupId)
    }

    private suspend fun onSystemAnswer(slot: Slot, video: Boolean): Boolean {
        if (slot.phase == Phase.ANSWERING) {
            slot.askIfHeld = true
            return true
        }
        val ring = slot.ring
        if (slot.phase != Phase.RINGING || ring == null) return false
        // Marked before the call, so an input saying the ring is gone isn't read as a missed call.
        slot.phase = Phase.ANSWERING
        slot.bySystem = true
        slot.askIfHeld = true
        publish()
        core.systemAnswered(ring, video)
        return true
    }

    private suspend fun onSystemDisconnect(slot: Slot) {
        val ringing = slot.phase == Phase.RINGING
        drop(slot)
        if (ringing) {
            // A headset long-press or the car's Decline: core's ring is declined, or the push's
            // token when there is no session holding it (CoreActions.decline decides).
            // Not awaited: it can take the server's time, and Telecom waits for us to return.
            work.launch(start = CoroutineStart.UNDISPATCHED) {
                core.decline(slot.dmGroupId, slot.ring?.declineToken)
            }
        } else {
            // A hang-up from the headset, car or dialer after the answer: leave it, or stop joining it.
            leaving += slot.dmGroupId
            core.leave(slot.dmGroupId)
        }
    }

    /** Telecom lost an accepted call without a disconnect: fall back, keeping the room and call. */
    private suspend fun onSystemGone(slot: Slot) {
        if (slot.phase == Phase.RINGING) core.release(slot.dmGroupId)
        withoutTelecom(slot)
    }

    private suspend fun onSystemSetActive(slot: Slot): Boolean {
        // Some surfaces answer a ringing call by making it active.
        if (slot.phase == Phase.RINGING) return onSystemAnswer(slot, video = false)
        return slot.holdLock.withLock {
            // The call may have ended while this waited: the mute is another call's now.
            if (!current(slot)) return@withLock false
            if (slot.phase == Phase.ANSWERING) slot.holdWhileAnswering = false else endHold(slot)
            true
        }
    }

    private suspend fun onSystemSetInactive(slot: Slot): Boolean = slot.holdLock.withLock {
        if (!current(slot)) return@withLock false
        if (slot.phase == Phase.ANSWERING) {
            slot.holdWhileAnswering = true
        } else {
            slot.phase = Phase.HELD
            // A second hold keeps what the first one took away.
            if (slot.beforeHold == null) slot.beforeHold = core.hold()
        }
        true
    }

    companion object {
        private const val TAG = "SemaphoreTelecom"

        /** How long one thing told to Telecom may take. */
        const val TELECOM_MS = 5_000L

        /** How long after a press on Answer the join must have connected, or Telecom's call ends. */
        const val LOCAL_JOIN_MS = 60_000L
    }
}
