// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.telecom

import app.semaphorechat.android.AnsweredJoin
import app.semaphorechat.android.Ring
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

private fun ring(dm: String = "dm-1", startedAtMs: Long = 0, token: String? = null) =
    Ring(dm, "Priya", "u", "Priya", false, startedAtMs, startedAtMs + 30_000, token)

/** Every event in every state of an answer, and what [Answering] does with each end. */
@OptIn(ExperimentalCoroutinesApi::class)
class AnsweringTest {
    private val mine = ring()
    private val waiting = Answer(mine, video = false)
    private val joining = waiting.copy(step = AnswerStep.Joining())
    private val entered = waiting.copy(step = AnswerStep.Joining(entered = true))
    private val withCaller = waiting.copy(step = AnswerStep.Joining(entered = true, othersSeen = true))
    private val states = listOf(null, waiting, joining, entered, withCaller)

    private fun stays(answer: Answer?) = AnswerTurn(answer)
    private fun ends(answer: Answer, how: AnswerEnd) = AnswerTurn(null, ended = answer to how)

    /** One event against [states], in order. */
    private fun row(event: AnswerEvent, vararg expected: AnswerTurn) {
        assertEquals(states.size, expected.size)
        states.zip(expected).forEach { (state, turn) -> assertEquals("$event in $state", turn, answerTurn(state, event)) }
    }

    private fun core(ring: Ring?, inRoom: Boolean, others: Int = 0) = AnswerEvent.CoreChanged(ring, inRoom, others)

    @Test
    fun everyEventInEveryState() {
        val none = stays(null)
        fun all(how: AnswerEnd) = arrayOf(none, ends(waiting, how), ends(joining, how), ends(entered, how), ends(withCaller, how))
        val nothing = states.map(::stays).toTypedArray()
        val inRoom = stays(entered)
        val inRoomWithCaller = stays(withCaller)

        row(
            AnswerEvent.Answered(mine, false),
            AnswerTurn(waiting, openScreen = true), stays(waiting), stays(joining), stays(entered), stays(withCaller),
        )
        val next = ring("dm-2")
        val fresh = Answer(next, video = true)
        row(
            AnswerEvent.Answered(next, true),
            *states.map { old -> AnswerTurn(fresh, ended = old?.let { it to AnswerEnd.Replaced }, openScreen = true) }.toTypedArray(),
        )

        row(AnswerEvent.ScreenResumed, none, AnswerTurn(joining, join = true), stays(joining), stays(entered), stays(withCaller))
        row(AnswerEvent.ScreenGone, none, AnswerTurn(waiting, openScreen = true), stays(joining), stays(entered), stays(withCaller))
        row(AnswerEvent.NoScreen, none, ends(waiting, AnswerEnd.NoScreen), stays(joining), stays(entered), stays(withCaller))

        fun ended(how: AnswerEnd) = arrayOf(none, stays(waiting), ends(joining, how), ends(entered, how), ends(withCaller, how))
        row(AnswerEvent.JoinEnded(mine, AnsweredJoin.Joined), *ended(AnswerEnd.Joined))
        row(AnswerEvent.JoinEnded(mine, AnsweredJoin.Failed), *ended(AnswerEnd.Failed))
        val again = AnswerTurn(waiting.copy(retries = 1), openScreen = true)
        row(AnswerEvent.JoinEnded(mine, AnsweredJoin.NotVisible), none, stays(waiting), again, again, again)
        for (result in AnsweredJoin.values()) row(AnswerEvent.JoinEnded(ring(startedAtMs = 9), result), *nothing)

        // Core: the ring, whether we are in the room, how many others are.
        row(core(mine, false), *nothing)
        row(core(null, false), none, ends(waiting, AnswerEnd.CallerGone), ends(joining, AnswerEnd.CallerGone), stays(entered), stays(withCaller))
        row(core(ring("dm-2"), false), *nothing)
        row(core(ring(startedAtMs = 9), false), none, ends(waiting, AnswerEnd.Replaced), ends(joining, AnswerEnd.Replaced), stays(entered), stays(withCaller))
        row(core(null, true), none, ends(waiting, AnswerEnd.Joined), inRoom, inRoom, ends(withCaller, AnswerEnd.CallerGone))
        row(core(null, true, 1), none, ends(waiting, AnswerEnd.Joined), inRoomWithCaller, inRoomWithCaller, inRoomWithCaller)

        row(AnswerEvent.TimedOut, none, ends(waiting, AnswerEnd.NoScreen), ends(joining, AnswerEnd.Failed), ends(entered, AnswerEnd.Failed), ends(withCaller, AnswerEnd.Failed))
        row(AnswerEvent.HungUp("dm-1"), *all(AnswerEnd.HungUp))
        row(AnswerEvent.HungUp("dm-2"), *nothing)
        row(AnswerEvent.AnsweredHere("dm-1"), *all(AnswerEnd.AnsweredHere))
        row(AnswerEvent.AnsweredHere("dm-2"), *nothing)
        row(AnswerEvent.SessionOver, *all(AnswerEnd.SessionOver))
    }

    // ----- the driver -----------------------------------------------------------------------

    private class FakeActions : AnswerActions {
        val log = mutableListOf<String>()
        var canOpen = true

        /** The notification service answers only then, as one whose lock is taken. */
        var openGate: CompletableDeferred<Unit>? = null
        var joins = 0
        var result = CompletableDeferred<AnsweredJoin>()
        var now = AnswerEvent.CoreChanged(ring(), false, 1)

        override suspend fun openScreen(ring: Ring): Boolean {
            log += "open"
            openGate?.await()
            return canOpen
        }

        override fun closeScreen(ring: Ring) {
            log += "close"
        }

        override suspend fun join(ring: Ring, video: Boolean): AnsweredJoin {
            joins++
            return result.await()
        }

        override fun leave(dmGroupId: String) {
            log += "leave:$dmGroupId"
        }

        override fun core(dmGroupId: String) = now

        override fun stopRing(dmGroupId: String) {
            log += "stopRing:$dmGroupId"
        }

        override suspend fun decline(ring: Ring) {
            log += "decline:${ring.dmGroupId}"
        }

        override fun missed(ring: Ring) {
            log += "missed"
        }

        override fun ringChanged() = Unit

        override fun ended(ring: Ring, cause: EndCause?) {
            log += "ended:${cause ?: "joined"}"
        }
    }

    private class World(scope: TestScope) {
        val actions = FakeActions()
        val state = MutableStateFlow<Answer?>(null)
        var screen = false
        val answering = Answering(actions, scope.backgroundScope, StandardTestDispatcher(scope.testScheduler), state) { screen }
        val log get() = actions.log
    }

    private suspend fun TestScope.answered(screen: Boolean = false, act: World.() -> Unit = {}): World {
        val w = World(this)
        w.screen = screen
        w.act()
        w.answering.answer(mine, video = false)
        runCurrent()
        return w
    }

    private fun TestScope.send(w: World, event: AnswerEvent) {
        w.answering.send(event)
        runCurrent()
    }

    @Test
    fun anAnswerOpensTheScreenAndJoinsOnceWhenItIsResumed() = runTest {
        val w = answered()
        assertEquals(listOf("open"), w.log)
        assertTrue(w.answering.answered(mine))
        assertFalse("a later call from the same DM rings", w.answering.answered(ring(startedAtMs = 9)))
        assertEquals("nothing joins before a screen is resumed", 0, w.actions.joins)

        send(w, AnswerEvent.ScreenResumed)
        // The screen is recreated, and resumed again, while the join runs.
        send(w, AnswerEvent.ScreenGone)
        send(w, AnswerEvent.ScreenResumed)
        assertEquals("one join", 1, w.actions.joins)

        w.actions.result.complete(AnsweredJoin.Joined)
        runCurrent()
        assertNull(w.state.value)
        assertEquals(listOf("open", "close", "stopRing:dm-1", "ended:joined"), w.log)
    }

    @Test
    fun aScreenAlreadyResumedNeedsNoNotification() = runTest {
        assertTrue(answered(screen = true).log.isEmpty())
    }

    /** Telecom waits for the answer's return with its lock held, which the open may need (#1634). */
    @Test
    fun anAnswerReturnsWhileItsScreenIsStillBeingOpened() = runTest {
        val w = World(this)
        w.actions.openGate = CompletableDeferred()
        withTimeout(1_000) { w.answering.answer(mine, video = false) }
        assertEquals(listOf("open"), w.log)
        assertEquals(AnswerStep.WaitingForScreen, w.state.value?.step)

        // The line is free too: a screen that is there anyway joins.
        send(w, AnswerEvent.ScreenResumed)
        assertEquals(1, w.actions.joins)
    }

    @Test
    fun aScreenRefusedAfterItsAnswerEndedChangesNothing() = runTest {
        val gate = CompletableDeferred<Unit>()
        val w = answered { actions.canOpen = false; actions.openGate = gate }
        assertTrue(w.answering.hungUp("dm-1"))
        val next = ring(startedAtMs = 60_000)
        w.actions.canOpen = true
        w.actions.openGate = null
        w.actions.now = AnswerEvent.CoreChanged(next, false, 1)
        w.answering.answer(next, video = false)
        w.actions.canOpen = false
        gate.complete(Unit)
        runCurrent()
        assertEquals("the next answer waits on", next, w.state.value?.ring)
        assertFalse("missed" in w.log)
    }

    @Test
    fun aBlockedScreenEndsAsAMissedCall() = runTest {
        val w = answered { actions.canOpen = false }
        assertNull(w.state.value)
        assertEquals(listOf("open", "close", "stopRing:dm-1", "missed", "ended:MISSED"), w.log)
    }

    @Test
    fun aScreenThatNeverComesEndsAsAMissedCall() = runTest {
        val w = answered()
        advanceTimeBy(Answering.SCREEN_WAIT_MS + 1)
        assertNull(w.state.value)
        assertEquals(listOf("open", "close", "stopRing:dm-1", "missed", "ended:MISSED"), w.log)
    }

    @Test
    fun theCallerLeavingBeforeTheJoinJoinsNothing() = runTest {
        val w = answered()
        w.actions.now = AnswerEvent.CoreChanged(null, false, 0)
        w.answering.refresh()
        runCurrent()
        assertNull(w.state.value)
        send(w, AnswerEvent.ScreenResumed)
        assertEquals(0, w.actions.joins)
        assertEquals("ended:MISSED", w.log.last())
    }

    @Test
    fun aCallerGoneAsTheSystemAnswersIsNoticedAtOnce() = runTest {
        val w = answered { actions.now = AnswerEvent.CoreChanged(null, false, 0) }
        assertNull(w.state.value)
    }

    @Test
    fun aHangUpBeforeTheJoinDeclinesAndJoinsNothing() = runTest {
        val w = answered()
        assertTrue(w.answering.hungUp("dm-1"))
        send(w, AnswerEvent.ScreenResumed)
        assertEquals(listOf("open", "close", "decline:dm-1"), w.log)
        assertEquals(0, w.actions.joins)
        assertFalse("nothing of ours any more", w.answering.hungUp("dm-1"))
    }

    @Test
    fun aHangUpQueuedAfterTheJoinPreventsIt() = runTest {
        val w = answered()
        w.answering.send(AnswerEvent.ScreenResumed)
        w.answering.send(AnswerEvent.HungUp("dm-1"))
        runCurrent()
        assertEquals(0, w.actions.joins)
        assertNull(w.state.value)
    }

    @Test
    fun theCallerLeavingQueuedAfterTheJoinPreventsIt() = runTest {
        val w = answered()
        w.answering.send(AnswerEvent.ScreenResumed)
        w.answering.send(AnswerEvent.CoreChanged(null, false, 0))
        runCurrent()
        assertEquals(0, w.actions.joins)
        assertNull(w.state.value)
    }

    @Test
    fun aTimeoutQueuedAfterTheJoinPreventsIt() = runTest {
        val w = answered()
        w.answering.send(AnswerEvent.ScreenResumed)
        w.answering.send(AnswerEvent.TimedOut)
        runCurrent()
        assertEquals(0, w.actions.joins)
        assertNull(w.state.value)
    }

    @Test
    fun aHangUpDuringTheJoinLeavesThatDmAndIgnoresTheJoinsResult() = runTest {
        val w = answered()
        send(w, AnswerEvent.ScreenResumed)
        assertTrue(w.answering.hungUp("dm-1"))
        w.actions.result.complete(AnsweredJoin.Joined)
        runCurrent()
        assertEquals(listOf("open", "close", "leave:dm-1", "stopRing:dm-1"), w.log)
    }

    @Test
    fun aJoinThatHangsIsLeftAndFails() = runTest {
        val w = answered()
        send(w, AnswerEvent.ScreenResumed)
        advanceTimeBy(Answering.JOIN_WAIT_MS + 1)
        assertNull(w.state.value)
        assertEquals(listOf("open", "close", "leave:dm-1", "stopRing:dm-1", "ended:ERROR"), w.log)
    }

    @Test
    fun aScreenGoneBeforeTheServiceStartsWaitsForTheNextOne() = runTest {
        val w = answered()
        send(w, AnswerEvent.ScreenResumed)
        w.actions.result.complete(AnsweredJoin.NotVisible)
        runCurrent()
        assertEquals(AnswerStep.WaitingForScreen, w.state.value?.step)
        assertEquals("asked for again", listOf("open", "open"), w.log)
        w.actions.result = CompletableDeferred(AnsweredJoin.Joined)
        send(w, AnswerEvent.ScreenResumed)
        assertEquals(2, w.actions.joins)
        assertEquals("ended:joined", w.log.last())
    }

    @Test
    fun answerPressedInTheAppTakesOver() = runTest {
        val w = answered()
        assertTrue(w.answering.answeredHere("dm-1"))
        assertNull(w.state.value)
        advanceTimeBy(Answering.SCREEN_WAIT_MS + 1)
        assertEquals("no missed call later", listOf("open", "close", "stopRing:dm-1"), w.log)
    }

    @Test
    fun aNewerRingAnsweredReplacesAStuckAnswer() = runTest {
        val w = answered()
        val next = ring(startedAtMs = 60_000)
        w.actions.now = AnswerEvent.CoreChanged(next, false, 1)
        w.answering.answer(next, video = false)
        runCurrent()
        assertEquals(next, w.state.value?.ring)
        assertTrue("the new ring is not stopped", w.log.none { it.startsWith("stopRing") })
        send(w, AnswerEvent.ScreenResumed)
        assertEquals(1, w.actions.joins)
    }

    @Test
    fun signOutAndTheSessionsEndDropTheAnswer() = runTest {
        val out = answered()
        send(out, AnswerEvent.SessionOver)
        assertNull(out.state.value)
        val closed = answered()
        closed.answering.close()
        assertNull(closed.state.value)
        assertEquals("close", closed.log.last())
    }
}
