// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.telecom

import app.semaphorechat.android.voice.AudioOutput
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow

/**
 * The tests' [TelecomPlatform]: records every add, answer, setActive, setInactive and disconnect
 * into [log] (shared with a test's fake [CoreActions], so ordering across the two is visible), lets
 * a test refuse registration or the add, and fires the callbacks the system would.
 */
class FakeTelecomPlatform(
    val log: MutableList<String> = mutableListOf(),
) : TelecomPlatform {
    data class AddedCall(
        val spec: TelecomCallSpec,
        val callbacks: TelecomCallbacks,
        val handle: FakeTelecomHandle,
    )

    var refuseRegister: Boolean = false
    var refuseAdd: Boolean = false
    var throwOnAdd: Throwable? = null

    /** When set, [add] waits for it before answering, like a real Telecom add that takes a while. */
    var addGate: CompletableDeferred<Unit>? = null

    /** Every add asked for, refused or not. */
    val addCalls = mutableListOf<TelecomCallSpec>()

    /** Every call Telecom accepted. */
    val added = mutableListOf<AddedCall>()

    override fun register(): Boolean {
        val ok = !refuseRegister
        log += "register:$ok"
        return ok
    }

    override suspend fun add(call: TelecomCallSpec, callbacks: TelecomCallbacks): TelecomCallHandle? {
        addCalls += call
        log += "add:${call.dmGroupId}:${call.direction}"
        addGate?.await()
        throwOnAdd?.let { throw it }
        if (refuseAdd) return null
        val handle = FakeTelecomHandle(call.dmGroupId, log)
        added += AddedCall(call, callbacks, handle)
        return handle
    }

    fun call(dm: String): AddedCall? = added.lastOrNull { it.spec.dmGroupId == dm }

    fun handle(dm: String): FakeTelecomHandle? = call(dm)?.handle

    fun adds(dm: String): Int = addCalls.count { it.dmGroupId == dm }

    /** The system answered from a headset, car or watch. */
    suspend fun fireAnswer(dm: String, video: Boolean = false): Boolean =
        requireNotNull(call(dm)) { "no call for $dm" }.callbacks.onAnswer(video)

    /** Telecom disconnected the call itself. */
    suspend fun fireDisconnect(dm: String, cause: EndCause) {
        requireNotNull(call(dm)) { "no call for $dm" }.callbacks.onDisconnect(cause)
    }

    /** Telecom's accepted call ended without a disconnect (addCall returned or threw). */
    suspend fun fireGone(dm: String) {
        requireNotNull(call(dm)) { "no call for $dm" }.callbacks.onGone()
    }

    /** Telecom resumed the call (a cellular call ended). */
    suspend fun fireSetActive(dm: String): Boolean? = call(dm)?.callbacks?.onSetActive()

    /** Telecom put the call on hold (a cellular call was answered). */
    suspend fun fireSetInactive(dm: String): Boolean? = call(dm)?.callbacks?.onSetInactive()

    /** Telecom's mute state changed (a car or watch mute). */
    fun fireMuted(dm: String, muted: Boolean) {
        requireNotNull(handle(dm)) { "no call for $dm" }.mutedState.value = muted
    }
}

/** One call Telecom added, as the app sees it. Records what the controller tells it. */
class FakeTelecomHandle(
    val dmGroupId: String,
    private val log: MutableList<String>,
) : TelecomCallHandle {
    /** Telecom never answers what it is told. */
    var hang: Boolean = false

    /** Telecom never answers answer(), while still taking the other calls. */
    var hangAnswer: Boolean = false

    /** Telecom never answers setActive(). */
    var hangSetActive: Boolean = false

    /** Telecom has dropped the call without a word (its answer took too long to come back). */
    var dropped: Boolean = false

    /** How often it was asked whether it still has the call. */
    var stillHeldCount: Int = 0
        private set

    var answerResult: Boolean = true
    var setActiveResult: Boolean = true
    var setInactiveResult: Boolean = true
    var selectResult: Boolean = true

    val answered = mutableListOf<Boolean>()
    var setActiveCount: Int = 0
        private set
    var setInactiveCount: Int = 0
        private set
    val disconnects = mutableListOf<EndCause>()
    val selected = mutableListOf<AudioOutput>()

    internal val mutedState = MutableStateFlow(false)
    override val pickedUp = MutableStateFlow(false)

    private val endpointsState = MutableStateFlow<List<AudioOutput>>(emptyList())
    private val endpointState = MutableStateFlow<AudioOutput?>(null)

    override suspend fun answer(video: Boolean): Boolean {
        if (hang || hangAnswer) awaitCancellation()
        answered += video
        log += "answer:$dmGroupId:video=$video"
        if (answerResult) pickedUp.value = true
        return answerResult
    }

    override suspend fun setActive(): Boolean {
        setActiveCount++
        log += "setActive:$dmGroupId"
        if (hangSetActive) awaitCancellation()
        if (setActiveResult) pickedUp.value = true
        return setActiveResult
    }

    override suspend fun setInactive(): Boolean {
        setInactiveCount++
        log += "setInactive:$dmGroupId"
        return setInactiveResult
    }

    /** Telecom replies to [stillHeld] only once this completes. */
    var stillHeldGate: CompletableDeferred<Unit>? = null

    override suspend fun stillHeld(): Boolean {
        stillHeldCount++
        stillHeldGate?.await()
        return !dropped
    }

    override suspend fun disconnect(cause: EndCause) {
        if (hang) awaitCancellation()
        disconnects += cause
        log += "disconnect:$dmGroupId:$cause"
    }

    override val endpoints: StateFlow<List<AudioOutput>> = endpointsState

    override val endpoint: StateFlow<AudioOutput?> = endpointState

    override suspend fun selectEndpoint(output: AudioOutput): Boolean {
        selected += output
        log += "selectEndpoint:$dmGroupId:${output.kind}"
        return selectResult
    }

    override val systemMuted: Flow<Boolean> = mutedState
}
