// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.telecom

import app.semaphorechat.android.AnsweredJoin
import app.semaphorechat.android.AppLog
import app.semaphorechat.android.RING_MS
import app.semaphorechat.android.Ring
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.plus
import kotlinx.coroutines.withContext

/** Two reads of one ring: the DM and when it started. Its name, picture and token may arrive later. */
fun Ring.sameRing(other: Ring?): Boolean =
    other != null && dmGroupId == other.dmGroupId && startedAtMs == other.startedAtMs

/** Where an answer from the system (headset, car, watch) stands. */
sealed interface AnswerStep {
    /** Answered, and no screen of ours is resumed yet: the microphone can't be opened, so nothing is joined. */
    data object WaitingForScreen : AnswerStep

    /**
     * The join runs. [entered]: core is in (or joining) the DM's room, which is what stops core's
     * ring. [othersSeen]: someone else was seen in it, so an empty room means they left.
     */
    data class Joining(val entered: Boolean = false, val othersSeen: Boolean = false) : AnswerStep
}

/** One answer to one ring. */
data class Answer(
    val ring: Ring,
    val video: Boolean,
    val step: AnswerStep = AnswerStep.WaitingForScreen,
    /** Joins that found no visible screen: each new wait is a new value, so a resumed screen hears of it. */
    val retries: Int = 0,
)

/** What can happen to an answer. */
sealed interface AnswerEvent {
    /** The system answered [ring]. */
    data class Answered(val ring: Ring, val video: Boolean) : AnswerEvent

    /** A screen of ours is resumed: the microphone may start. */
    data object ScreenResumed : AnswerEvent

    /** The last resumed screen of ours went away. */
    data object ScreenGone : AnswerEvent

    /** The screen can't be opened (notifications blocked). */
    data object NoScreen : AnswerEvent

    /** The join of [ring] came back. */
    data class JoinEnded(val ring: Ring, val result: AnsweredJoin) : AnswerEvent

    /** Core as it is now: its [ring], whether it is in the answered DM's room, and how many others are. */
    data class CoreChanged(val ring: Ring?, val inRoom: Boolean, val others: Int) : AnswerEvent

    /** The current step's time is up. */
    data object TimedOut : AnswerEvent

    /** Telecom disconnected the DM's call: hung up on the headset, in the car, by the system. */
    data class HungUp(val dmGroupId: String) : AnswerEvent

    /** Answer pressed in the app for the same DM: that press does the join. */
    data class AnsweredHere(val dmGroupId: String) : AnswerEvent

    /** Signed out. */
    data object SessionOver : AnswerEvent
}

/** How an answer ended. */
enum class AnswerEnd { Joined, AnsweredHere, HungUp, CallerGone, NoScreen, Failed, Replaced, SessionOver }

/** The machine's reply to an event: the answer now (null: none), the one that [ended], and what to do. */
data class AnswerTurn(
    val answer: Answer?,
    val ended: Pair<Answer, AnswerEnd>? = null,
    val openScreen: Boolean = false,
    val join: Boolean = false,
)

/**
 * The whole life of an answer from the system: waiting for a resumed screen, joining, then ended
 * one way or another. Pure: [Answering] keeps the state and does what each turn says, so an
 * activity recreated, closed or stopped mid-join changes nothing here.
 *
 * Core keeps ringing (silently) while the answer waits, which is how a caller who gives up is
 * noticed: nobody joins a DM call that is empty, since that would ring the caller back.
 */
fun answerTurn(current: Answer?, event: AnswerEvent): AnswerTurn {
    if (event is AnswerEvent.Answered) {
        val same = current?.takeIf { it.ring.sameRing(event.ring) }
        if (same != null) return AnswerTurn(same)
        return AnswerTurn(
            Answer(event.ring, event.video),
            ended = current?.let { it to AnswerEnd.Replaced },
            openScreen = true,
        )
    }
    if (current == null) return AnswerTurn(null)
    val step = current.step
    val dm = current.ring.dmGroupId
    fun end(how: AnswerEnd) = AnswerTurn(null, ended = current to how)
    val same = AnswerTurn(current)
    return when (event) {
        is AnswerEvent.Answered -> same
        AnswerEvent.ScreenResumed ->
            if (step == AnswerStep.WaitingForScreen) AnswerTurn(current.copy(step = AnswerStep.Joining()), join = true) else same
        // A join that has begun goes on: its call service started while the screen was there.
        AnswerEvent.ScreenGone -> if (step == AnswerStep.WaitingForScreen) same.copy(openScreen = true) else same
        AnswerEvent.NoScreen -> if (step == AnswerStep.WaitingForScreen) end(AnswerEnd.NoScreen) else same
        is AnswerEvent.JoinEnded -> when {
            step !is AnswerStep.Joining || !current.ring.sameRing(event.ring) -> same
            event.result == AnsweredJoin.Joined -> end(AnswerEnd.Joined)
            // The screen went before the join could start the call service: wait for the next one.
            event.result == AnsweredJoin.NotVisible ->
                AnswerTurn(current.copy(step = AnswerStep.WaitingForScreen, retries = current.retries + 1), openScreen = true)
            else -> end(AnswerEnd.Failed)
        }
        is AnswerEvent.CoreChanged -> when {
            step is AnswerStep.Joining && event.inRoom -> when {
                event.others > 0 -> AnswerTurn(current.copy(step = AnswerStep.Joining(entered = true, othersSeen = true)))
                step.othersSeen -> end(AnswerEnd.CallerGone)
                else -> AnswerTurn(current.copy(step = AnswerStep.Joining(entered = true)))
            }
            // In the room and out again: the join's own result says how it ended.
            step is AnswerStep.Joining && step.entered -> same
            // Joined some other way while the answer waited (the DM header's button).
            event.inRoom -> end(AnswerEnd.Joined)
            event.ring == null -> end(AnswerEnd.CallerGone)
            // Another DM rings: core keeps only the newest ring, so this one's says nothing.
            event.ring.dmGroupId != dm || event.ring.sameRing(current.ring) -> same
            // The caller hung up and called again: the answer was to the earlier call.
            else -> end(AnswerEnd.Replaced)
        }
        AnswerEvent.TimedOut -> end(if (step == AnswerStep.WaitingForScreen) AnswerEnd.NoScreen else AnswerEnd.Failed)
        is AnswerEvent.HungUp -> if (event.dmGroupId == dm) end(AnswerEnd.HungUp) else same
        is AnswerEvent.AnsweredHere -> if (event.dmGroupId == dm) end(AnswerEnd.AnsweredHere) else same
        AnswerEvent.SessionOver -> end(AnswerEnd.SessionOver)
    }
}

/** What [Answering] asks of the app. */
interface AnswerActions {
    /**
     * Opens the "Answering" screen (a full-screen intent). False when the system won't show it.
     * Asks the notification service, so it must suspend rather than block: see [Answering.answer].
     */
    suspend fun openScreen(ring: Ring): Boolean

    /** The answer needs no screen any more: its notification goes, after any [openScreen] asked for before. */
    fun closeScreen(ring: Ring)

    /** Joins the DM's call, with the microphone, while a screen of ours is visible. */
    suspend fun join(ring: Ring, video: Boolean): AnsweredJoin

    /** Leaves that DM's call, or gives up its join; any other call stays. */
    fun leave(dmGroupId: String)

    /** Core as it is now, for [dmGroupId]. */
    fun core(dmGroupId: String): AnswerEvent.CoreChanged

    /** Core's ring for that DM stops, and nobody is told. */
    fun stopRing(dmGroupId: String)

    /** Declines [ring]: the caller hears of it. */
    suspend fun decline(ring: Ring)

    /** "Missed call from ..." for [ring]. */
    fun missed(ring: Ring)

    /** The answer changed: what shows for core's ring is decided again (an answered ring is silent). */
    fun ringChanged()

    /** Tells Telecom's controller: joined ([cause] null), or that the answered call is over. */
    fun ended(ring: Ring, cause: EndCause?)
}

/**
 * The answers of the process, for its screens: [answer] is what the "Answering" screen draws, and
 * being resumed is all a screen says. [driver] is the running session's.
 */
object Answers {
    internal val state = MutableStateFlow<Answer?>(null)
    val answer: StateFlow<Answer?> = state.asStateFlow()

    private val resumed = HashSet<Any>()

    @Volatile
    var driver: Answering? = null

    /** Whether a screen of ours is resumed now. */
    val screenUp: Boolean get() = synchronized(resumed) { resumed.isNotEmpty() }

    fun screenResumed(screen: Any) {
        synchronized(resumed) { resumed.add(screen) }
    }

    /** The answer that waits may join now: the caller's screen is resumed, and counts as the app on screen. */
    fun joinNow() {
        driver?.send(AnswerEvent.ScreenResumed)
    }

    fun screenPaused(screen: Any) {
        val last = synchronized(resumed) { resumed.remove(screen) && resumed.isEmpty() }
        if (last && answer.value != null) driver?.send(AnswerEvent.ScreenGone)
    }
}

/**
 * Owns the answer from the system for the session: keeps [answerTurn]'s state, runs its timers and
 * does what it says. Every event runs on [dispatcher], one at a time, so the join belongs to no
 * activity: a rotation or Back mid-join neither cancels nor repeats it.
 */
class Answering(
    private val actions: AnswerActions,
    scope: CoroutineScope,
    private val dispatcher: CoroutineDispatcher,
    private val state: MutableStateFlow<Answer?> = Answers.state,
    private val screenUp: () -> Boolean = { Answers.screenUp },
) {
    private val work = scope + dispatcher
    private var timer: Job? = null

    /** Whether [ring] is answered and on its way: it no longer rings anywhere. */
    fun answered(ring: Ring): Boolean = ring.sameRing(state.value?.ring)

    fun send(event: AnswerEvent) {
        work.launch { turn(event) }
    }

    /**
     * The system answered [ring]. Returns once the answer is recorded; its screen opens meanwhile.
     *
     * Telecom (Android 14) holds its global lock until we return, for at most 5 seconds, and then
     * drops the call. A ring being posted can hold the notification service's lock while it waits,
     * through the audio service, for Telecom's: a call to the notification service from here would
     * then wait for us to return (#1634). So nothing here waits for a system service.
     */
    suspend fun answer(ring: Ring, video: Boolean) = withContext(dispatcher) {
        turn(AnswerEvent.Answered(ring, video))
        // The caller may have gone while the system was answering.
        coreChanged()
    }

    /** Core's ring or room changed. */
    fun refresh() {
        if (state.value == null) return
        work.launch { coreChanged() }
    }

    /** Telecom disconnected [dmGroupId]'s call. False when no answer of ours is on its way for it. */
    suspend fun hungUp(dmGroupId: String): Boolean = endFor(dmGroupId, AnswerEvent.HungUp(dmGroupId))

    /** Answer was pressed in the app for [dmGroupId]: that press joins, not this. */
    suspend fun answeredHere(dmGroupId: String): Boolean = endFor(dmGroupId, AnswerEvent.AnsweredHere(dmGroupId))

    private suspend fun endFor(dmGroupId: String, event: AnswerEvent): Boolean = withContext(dispatcher) {
        val ours = state.value?.ring?.dmGroupId == dmGroupId
        if (ours) turn(event)
        ours
    }

    /** Not through in a plain JVM test, where `android.util.Log` is not there. */
    private fun log(line: String) {
        runCatching { AppLog.i(TAG, line) }
    }

    /** The session's scope is about to go, and its events with it: the answer goes now. */
    fun close() {
        state.value?.let { actions.closeScreen(it.ring) }
        state.value = null
        timer?.cancel()
    }

    private fun coreChanged() {
        val dm = state.value?.ring?.dmGroupId ?: return
        turn(actions.core(dm))
    }

    private fun turn(event: AnswerEvent) {
        val before = state.value
        val turn = answerTurn(before, event)
        // Before the state goes, so an ended answer's ring doesn't sound again meanwhile.
        turn.ended?.let { (answer, how) -> finish(answer, how) }
        val now = turn.answer
        // Before ringChanged(), which withdraws the ring: the ring screen relies on this order (#1539).
        state.value = now
        if (now == null || before?.step?.javaClass != now.step.javaClass || turn.ended != null) restartTimer(now)
        if ((before == null) != (now == null) || turn.ended != null) actions.ringChanged()
        if (now == null) return
        if (turn.openScreen) {
            log("answering: waiting for a screen")
            if (!screenUp()) openScreen(now)
        }
        if (turn.join) {
            log("answering: joining from a resumed screen")
            work.launch {
                // A hang-up, caller gone or timeout processed meanwhile has ended this answer:
                // don't enter the call with the microphone after all.
                val current = state.value
                if (current == null || !current.ring.sameRing(now.ring) || current.step !is AnswerStep.Joining) {
                    return@launch
                }
                val result = try {
                    actions.join(now.ring, now.video)
                } catch (cancelled: CancellationException) {
                    throw cancelled
                } catch (failed: Exception) {
                    log("answering: the join failed (${failed.javaClass.simpleName})")
                    AnsweredJoin.Failed
                }
                turn(AnswerEvent.JoinEnded(now.ring, result))
            }
        }
    }

    /** Undispatched: asked for here and now, so a [AnswerActions.closeScreen] after it comes after it. */
    private fun openScreen(waiting: Answer) {
        work.launch(start = CoroutineStart.UNDISPATCHED) {
            val opened = actions.openScreen(waiting.ring)
            // The same wait still: not another answer's, nor a later try of this one.
            if (!opened && state.value == waiting) turn(AnswerEvent.NoScreen)
        }
    }

    private fun restartTimer(now: Answer?) {
        timer?.cancel()
        timer = now?.let {
            work.launch {
                delay(if (it.step == AnswerStep.WaitingForScreen) SCREEN_WAIT_MS else JOIN_WAIT_MS)
                turn(AnswerEvent.TimedOut)
            }
        }
    }

    private fun finish(answer: Answer, how: AnswerEnd) {
        val ring = answer.ring
        val dm = ring.dmGroupId
        log("answering: ended ($how)")
        actions.closeScreen(ring)
        val joining = answer.step is AnswerStep.Joining
        when (how) {
            AnswerEnd.Joined, AnswerEnd.AnsweredHere, AnswerEnd.SessionOver -> Unit
            else -> if (joining) actions.leave(dm)
        }
        when (how) {
            // Hung up before the join: as a decline, so the caller isn't left waiting. Its first
            // steps (core's ring stopping) run here and now.
            AnswerEnd.HungUp -> if (joining) actions.stopRing(dm) else work.launch(start = CoroutineStart.UNDISPATCHED) { actions.decline(ring) }
            // The newer ring for this DM rings on.
            AnswerEnd.Replaced, AnswerEnd.SessionOver -> Unit
            else -> actions.stopRing(dm)
        }
        if (how == AnswerEnd.NoScreen) actions.missed(ring)
        when (how) {
            AnswerEnd.Joined -> actions.ended(ring, null)
            AnswerEnd.CallerGone -> actions.ended(ring, if (joining) EndCause.REMOTE else EndCause.MISSED)
            AnswerEnd.NoScreen -> actions.ended(ring, EndCause.MISSED)
            AnswerEnd.Failed -> actions.ended(ring, EndCause.ERROR)
            AnswerEnd.Replaced -> actions.ended(ring, EndCause.LOCAL)
            // Telecom ended it, the press in the app goes on with it, or sign-out ends every call.
            AnswerEnd.HungUp, AnswerEnd.AnsweredHere, AnswerEnd.SessionOver -> Unit
        }
    }

    companion object {
        private const val TAG = "SemaphoreTelecom"

        /** How long an answer waits for a screen of ours: as long as a ring. */
        const val SCREEN_WAIT_MS = RING_MS

        /** How long its join may take. */
        const val JOIN_WAIT_MS = 20_000L
    }
}
