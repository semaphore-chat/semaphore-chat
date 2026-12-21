// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.telecom

import app.semaphorechat.android.DmCallRef
import app.semaphorechat.android.Ring
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The Telecom reconciler: each input adds, answers, declines or ends the right Telecom call, in
 * the right order, and falls back quietly when Telecom refuses a call.
 */
@OptIn(ExperimentalCoroutinesApi::class)
class TelecomCallControllerTest {
    private class FakeCoreActions(
        val log: MutableList<String> = mutableListOf(),
        var muted: Boolean = false,
        var deafened: Boolean = false,
    ) : CoreActions {
        private var held: Pair<Boolean, Boolean>? = null

        override suspend fun answer(dm: String, video: Boolean) {
            log += "join:$dm:video=$video"
        }

        override suspend fun decline(dm: String, token: String?) {
            log += "decline:$dm:token=$token"
        }

        override suspend fun leave() {
            log += "leave"
        }

        override suspend fun hold() {
            log += "hold"
            held = muted to deafened
            muted = true
            deafened = true
        }

        override suspend fun resume() {
            log += "resume"
            val previous = held ?: return
            muted = previous.first
            deafened = previous.second
            held = null
        }

        override suspend fun setMuted(muted: Boolean) {
            log += "setMuted:$muted"
            this.muted = muted
        }

        override suspend fun openAnswering(dm: String, video: Boolean) {
            log += "openAnswering:$dm:video=$video"
        }
    }

    private class Harness(
        val log: MutableList<String>,
        val platform: FakeTelecomPlatform,
        val core: FakeCoreActions,
        val controller: TelecomCallController,
    )

    private fun TestScope.harness(muted: Boolean = false, deafened: Boolean = false): Harness {
        val log = mutableListOf<String>()
        val platform = FakeTelecomPlatform(log)
        val core = FakeCoreActions(log, muted, deafened)
        val controller = TelecomCallController(
            platform = platform,
            core = core,
            scope = backgroundScope,
            dispatcher = StandardTestDispatcher(testScheduler),
        )
        return Harness(log, platform, core, controller)
    }

    private fun ring(dm: String = "dm-1", name: String = "Priya", token: String? = null) = Ring(
        dmGroupId = dm,
        name = name,
        callerId = "u-priya",
        callerName = name,
        isGroup = false,
        startedAtMs = 0,
        expiresAtMs = 30_000,
        declineToken = token,
    )

    @Test
    fun aRingAddsOneIncomingCallAndTheSameRingAgainAddsNothing() = runTest {
        val h = harness()
        val incoming = ring("dm-1", name = "Priya")
        h.controller.update(TelecomInputs(ring = incoming))
        runCurrent()
        assertEquals(1, h.platform.adds("dm-1"))
        val added = h.platform.call("dm-1")
        assertNotNull(added)
        assertEquals(Direction.INCOMING, added!!.spec.direction)
        assertEquals("Priya", added.spec.displayName)
        assertEquals("dm-1", added.spec.dmGroupId)
        assertFalse(added.spec.video)

        h.controller.update(TelecomInputs(ring = incoming))
        runCurrent()
        assertEquals(1, h.platform.adds("dm-1"))
    }

    @Test
    fun inputsThatArriveWhileTelecomIsStillAddingTheCallAddNoSecondCall() = runTest {
        val h = harness()
        val gate = CompletableDeferred<Unit>()
        h.platform.addGate = gate
        val incoming = ring("dm-1")
        h.controller.update(TelecomInputs(ring = incoming))
        runCurrent()
        h.controller.update(TelecomInputs(ring = incoming, connected = true))
        h.controller.update(TelecomInputs(ring = incoming))
        runCurrent()
        assertEquals(1, h.platform.adds("dm-1"))

        gate.complete(Unit)
        runCurrent()
        h.controller.update(TelecomInputs(ring = incoming))
        runCurrent()
        assertEquals(1, h.platform.adds("dm-1"))
        assertEquals(emptyList<EndCause>(), h.platform.handle("dm-1")!!.disconnects)
    }

    @Test
    fun aDeclineWhileTelecomIsStillAddingDisconnectsTheCallWhenItArrives() = runTest {
        val h = harness()
        val gate = CompletableDeferred<Unit>()
        h.platform.addGate = gate
        h.controller.update(TelecomInputs(ring = ring("dm-1", token = "tok-1")))
        runCurrent()

        h.controller.decline("dm-1")
        runCurrent()
        assertTrue("core declines at once", "decline:dm-1:token=tok-1" in h.log)

        gate.complete(Unit)
        runCurrent()
        assertEquals(listOf(EndCause.REJECTED), h.platform.handle("dm-1")!!.disconnects)
    }

    @Test
    fun aLocalAnswerWhileTelecomIsStillAddingAnswersTheCallWhenItArrives() = runTest {
        val h = harness()
        val gate = CompletableDeferred<Unit>()
        h.platform.addGate = gate
        h.controller.update(TelecomInputs(ring = ring("dm-1")))
        runCurrent()

        h.controller.answer("dm-1", video = true)
        runCurrent()
        assertTrue("core joins at once", "join:dm-1:video=true" in h.log)

        gate.complete(Unit)
        runCurrent()
        assertEquals(listOf(true), h.platform.handle("dm-1")!!.answered)
        assertEquals(emptyList<EndCause>(), h.platform.handle("dm-1")!!.disconnects)
    }

    @Test
    fun aRingThatStopsDisconnectsWithTheReasonCoreGave() = runTest {
        val h = harness()
        for ((index, cause) in listOf(
            EndCause.MISSED,
            EndCause.ANSWERED_ELSEWHERE,
            EndCause.REJECTED,
        ).withIndex()) {
            val dm = "dm-$index"
            h.controller.update(TelecomInputs(ring = ring(dm)))
            runCurrent()
            h.controller.update(TelecomInputs(ring = null, ringEnd = cause))
            runCurrent()
            assertEquals(listOf(cause), h.platform.handle(dm)!!.disconnects)
        }
    }

    @Test
    fun aLocalAnswerTellsTelecomBeforeJoining() = runTest {
        val h = harness()
        h.controller.update(TelecomInputs(ring = ring("dm-1")))
        runCurrent()

        h.controller.answer("dm-1", video = true)
        runCurrent()

        assertEquals(listOf(true), h.platform.handle("dm-1")!!.answered)
        val answerAt = h.log.indexOf("answer:dm-1:video=true")
        val joinAt = h.log.indexOf("join:dm-1:video=true")
        assertTrue("answer ($answerAt) before join ($joinAt)", answerAt >= 0 && joinAt > answerAt)
    }

    @Test
    fun aLocalDeclineDisconnectsRejectedThenDeclinesCore() = runTest {
        val h = harness()
        h.controller.update(TelecomInputs(ring = ring("dm-1", token = "tok-1")))
        runCurrent()

        h.controller.decline("dm-1", token = "tok-1")
        runCurrent()

        assertEquals(listOf(EndCause.REJECTED), h.platform.handle("dm-1")!!.disconnects)
        val disconnectAt = h.log.indexOf("disconnect:dm-1:REJECTED")
        val declineAt = h.log.indexOf("decline:dm-1:token=tok-1")
        assertTrue("disconnect before core decline", disconnectAt >= 0 && declineAt > disconnectAt)

        // With no token given, the ring's own decline token is used.
        h.controller.update(TelecomInputs(ring = ring("dm-2", token = "tok-2")))
        runCurrent()
        h.controller.decline("dm-2")
        runCurrent()
        assertTrue("the ring's token reaches core", "decline:dm-2:token=tok-2" in h.log)
    }

    @Test
    fun aTelecomAnswerOpensAnsweringAndReturnsTrueAtOnce() = runTest {
        val h = harness()
        h.controller.update(TelecomInputs(ring = ring("dm-1")))
        runCurrent()

        val ok = h.platform.fireAnswer("dm-1", video = true)
        runCurrent()

        assertTrue(ok)
        assertTrue("openAnswering:dm-1:video=true" in h.log)
        assertTrue("no handle.answer: the system already answered", h.platform.handle("dm-1")!!.answered.isEmpty())
    }

    @Test
    fun answerFailedDisconnectsTheCallWithError() = runTest {
        val h = harness()
        h.controller.update(TelecomInputs(ring = ring("dm-1")))
        runCurrent()
        assertTrue(h.platform.fireAnswer("dm-1"))
        runCurrent()

        h.controller.answerFailed("dm-1")
        runCurrent()

        assertEquals(listOf(EndCause.ERROR), h.platform.handle("dm-1")!!.disconnects)
    }

    @Test
    fun aTelecomDisconnectWhileRingingDeclinesThroughCoreWithOrWithoutAToken() = runTest {
        val h = harness()
        h.controller.update(TelecomInputs(ring = ring("dm-1", token = "tok-1")))
        runCurrent()
        h.platform.fireDisconnect("dm-1", EndCause.LOCAL)
        runCurrent()
        assertTrue("decline:dm-1:token=tok-1" in h.log)
        assertTrue("Telecom already disconnected it", h.platform.handle("dm-1")!!.disconnects.isEmpty())

        // A ring with no push token (a socket ring): core holds it and declines with the session.
        h.controller.update(TelecomInputs(ring = ring("dm-2", token = null)))
        runCurrent()
        h.platform.fireDisconnect("dm-2", EndCause.LOCAL)
        runCurrent()
        assertTrue("decline:dm-2:token=null" in h.log)
        assertFalse("no leave while ringing", "leave" in h.log)
    }

    @Test
    fun aTelecomDisconnectWhileActiveLeavesTheCall() = runTest {
        val h = harness()
        h.controller.update(TelecomInputs(ring = ring("dm-1")))
        runCurrent()
        h.controller.answer("dm-1", video = false)
        runCurrent()
        h.controller.update(TelecomInputs(room = DmCallRef("dm-1"), connected = true))
        runCurrent()

        h.platform.fireDisconnect("dm-1", EndCause.LOCAL)
        runCurrent()

        assertTrue("leave" in h.log)
        assertTrue("Telecom already disconnected it", h.platform.handle("dm-1")!!.disconnects.isEmpty())
    }

    @Test
    fun outgoingAddsBeforeJoiningAndSetsActiveOnlyWhenOthersAreInTheRoom() = runTest {
        val h = harness()
        // The room appears before the join completes: the outgoing call is added then.
        h.controller.update(TelecomInputs(room = DmCallRef("dm-1"), dmName = "Priya"))
        runCurrent()
        val call = h.platform.call("dm-1")
        assertNotNull(call)
        assertEquals(Direction.OUTGOING, call!!.spec.direction)
        assertEquals("Priya", call.spec.displayName)
        assertEquals(0, call.handle.setActiveCount)
        assertTrue("add:dm-1:OUTGOING" in h.log)
        assertFalse("no setActive before anyone is in the room", "setActive:dm-1" in h.log)

        h.controller.update(
            TelecomInputs(room = DmCallRef("dm-1"), dmName = "Priya", connected = true, othersInRoom = 0),
        )
        runCurrent()
        assertEquals("a 1:1 call with nobody else stays dialing", 0, call.handle.setActiveCount)

        h.controller.update(
            TelecomInputs(room = DmCallRef("dm-1"), dmName = "Priya", connected = true, othersInRoom = 1),
        )
        runCurrent()
        assertEquals(1, call.handle.setActiveCount)
        assertTrue(h.log.indexOf("add:dm-1:OUTGOING") < h.log.indexOf("setActive:dm-1"))

        h.controller.update(
            TelecomInputs(room = DmCallRef("dm-1"), dmName = "Priya", connected = true, othersInRoom = 2),
        )
        runCurrent()
        assertEquals("active only once", 1, call.handle.setActiveCount)
    }

    @Test
    fun aOneToOneDeclineEndsTheOutgoingCallRejected() = runTest {
        val h = harness()
        h.controller.update(
            TelecomInputs(room = DmCallRef("dm-1"), dmName = "Priya", connected = true, othersInRoom = 1),
        )
        runCurrent()

        h.controller.callDeclined("dm-1")
        runCurrent()

        assertEquals(listOf(EndCause.REJECTED), h.platform.handle("dm-1")!!.disconnects)
    }

    @Test
    fun leaveRemovalAndCallEndedDisconnectWithTheirCauses() = runTest {
        suspend fun active(h: Harness): FakeTelecomHandle {
            h.controller.update(
                TelecomInputs(room = DmCallRef("dm-1"), dmName = "Priya", connected = true, othersInRoom = 1),
            )
            runCurrent()
            return h.platform.handle("dm-1")!!
        }

        val leaving = harness()
        val left = active(leaving)
        leaving.controller.leave("dm-1")
        runCurrent()
        assertEquals(listOf(EndCause.LOCAL), left.disconnects)

        val removed = harness()
        val removal = active(removed)
        removed.controller.removedFromCall("dm-1")
        runCurrent()
        assertEquals(listOf(EndCause.REMOTE), removal.disconnects)

        val ended = harness()
        val callEnded = active(ended)
        ended.controller.callEnded("dm-1")
        runCurrent()
        assertEquals(listOf(EndCause.LOCAL), callEnded.disconnects)
    }

    @Test
    fun holdAndResumeRestoreTheEarlierMuteAndDeafenExactly() = runTest {
        for ((mutedBefore, deafenedBefore) in listOf(
            true to false,
            false to true,
            true to true,
            false to false,
        )) {
            val h = harness(muted = mutedBefore, deafened = deafenedBefore)
            h.controller.update(
                TelecomInputs(room = DmCallRef("dm-1"), dmName = "Priya", connected = true, othersInRoom = 1),
            )
            runCurrent()

            assertTrue(h.platform.fireSetInactive("dm-1") == true)
            runCurrent()
            assertTrue("held calls are muted", h.core.muted)
            assertTrue("held calls are deafened", h.core.deafened)
            assertTrue("hold reached core", "hold" in h.core.log)

            assertTrue(h.platform.fireSetActive("dm-1") == true)
            runCurrent()
            assertEquals("muted-before restored", mutedBefore, h.core.muted)
            assertEquals("deafened-before restored", deafenedBefore, h.core.deafened)
            assertTrue("resume reached core", "resume" in h.core.log)
        }
    }

    @Test
    fun resumingFromTheUiSetsActiveThenRestoresTheMuteAndDeafen() = runTest {
        val h = harness(muted = true, deafened = false)
        h.controller.update(TelecomInputs(ring = ring("dm-1")))
        runCurrent()
        h.controller.answer("dm-1", video = false)
        runCurrent()
        h.controller.update(TelecomInputs(room = DmCallRef("dm-1"), connected = true))
        runCurrent()
        assertTrue(h.platform.fireSetInactive("dm-1") == true)
        runCurrent()
        assertTrue(h.core.muted)
        assertTrue(h.core.deafened)

        h.controller.resume("dm-1")
        runCurrent()

        assertEquals(1, h.platform.handle("dm-1")!!.setActiveCount)
        assertTrue(h.core.muted)
        assertFalse(h.core.deafened)
        val setActiveAt = h.log.lastIndexOf("setActive:dm-1")
        val resumeAt = h.log.lastIndexOf("resume")
        assertTrue("setActive before resume", setActiveAt >= 0 && resumeAt > setActiveAt)
    }

    @Test
    fun systemMutedSetsCoreMuteAndIgnoresTheInitialValue() = runTest {
        val h = harness()
        h.controller.update(
            TelecomInputs(room = DmCallRef("dm-1"), dmName = "Priya", connected = true, othersInRoom = 1),
        )
        runCurrent()
        assertTrue("the initial value does not call setMuted", h.log.none { it.startsWith("setMuted:") })

        h.platform.fireMuted("dm-1", true)
        runCurrent()
        assertTrue("setMuted:true" in h.log)

        h.platform.fireMuted("dm-1", false)
        runCurrent()
        assertTrue("setMuted:false" in h.log)
        assertTrue(h.log.indexOf("setMuted:true") < h.log.indexOf("setMuted:false"))
    }

    @Test
    fun aRefusedAddFallsBackForThatCallWithNoFurtherTelecomCalls() = runTest {
        val h = harness()
        h.platform.refuseAdd = true
        val incoming = ring("dm-1")
        h.controller.update(TelecomInputs(ring = incoming))
        runCurrent()
        assertEquals(1, h.platform.addCalls.size)
        assertEquals(null, h.platform.handle("dm-1"))

        // The same ring does not try Telecom again.
        h.controller.update(TelecomInputs(ring = incoming))
        runCurrent()
        assertEquals(1, h.platform.addCalls.size)

        // The call still answers and leaves on the old path.
        h.controller.answer("dm-1", video = false)
        runCurrent()
        assertTrue("join:dm-1:video=false" in h.log)
        h.controller.leave("dm-1")
        runCurrent()
        assertEquals(1, h.platform.addCalls.size)
        assertTrue(h.log.none { it.startsWith("disconnect:") })
    }

    @Test
    fun anAddThatThrowsAlsoFallsBack() = runTest {
        val h = harness()
        h.platform.throwOnAdd = IllegalStateException("refused")
        h.controller.update(TelecomInputs(ring = ring("dm-1")))
        runCurrent()
        assertEquals(1, h.platform.addCalls.size)
        assertEquals(null, h.platform.handle("dm-1"))
        h.controller.answer("dm-1", video = false)
        runCurrent()
        assertTrue("join:dm-1:video=false" in h.log)
    }

    @Test
    fun settingOffOrNoMicPermissionNeverAddsAnIncomingCall() = runTest {
        val h = harness()
        h.controller.update(TelecomInputs(ring = ring("dm-1"), enabled = false))
        runCurrent()
        assertTrue(h.platform.addCalls.isEmpty())

        // The old path still answers and joins.
        h.controller.answer("dm-1", video = false)
        runCurrent()
        assertTrue("join:dm-1:video=false" in h.log)

        h.controller.update(TelecomInputs(ring = ring("dm-2"), micAllowed = false))
        runCurrent()
        assertTrue(h.platform.addCalls.isEmpty())
    }

    @Test
    fun signOutDisconnectsEveryCall() = runTest {
        val h = harness()
        h.controller.update(
            TelecomInputs(room = DmCallRef("dm-1"), dmName = "Priya", connected = true, othersInRoom = 1),
        )
        runCurrent()
        h.controller.update(
            TelecomInputs(
                ring = ring("dm-2"),
                room = DmCallRef("dm-1"),
                connected = true,
                othersInRoom = 1,
            ),
        )
        runCurrent()
        assertEquals(2, h.platform.added.size)

        h.controller.signOut()
        runCurrent()

        assertEquals(listOf(EndCause.LOCAL), h.platform.handle("dm-1")!!.disconnects)
        assertEquals(listOf(EndCause.LOCAL), h.platform.handle("dm-2")!!.disconnects)
    }

    @Test
    fun aSecondDmRingDuringADmCallIsASecondAdd() = runTest {
        val h = harness()
        h.controller.update(
            TelecomInputs(room = DmCallRef("dm-1"), dmName = "Priya", connected = true, othersInRoom = 1),
        )
        runCurrent()

        h.controller.update(
            TelecomInputs(
                ring = ring("dm-2", name = "Sam"),
                room = DmCallRef("dm-1"),
                connected = true,
                othersInRoom = 1,
            ),
        )
        runCurrent()

        assertEquals(2, h.platform.added.size)
        assertEquals(Direction.OUTGOING, h.platform.call("dm-1")!!.spec.direction)
        assertEquals(Direction.INCOMING, h.platform.call("dm-2")!!.spec.direction)
        assertEquals(1, h.platform.adds("dm-2"))
    }

    @Test
    fun answeringASecondDmRingLeavesTheFirstCall() = runTest {
        val h = harness()
        h.controller.update(
            TelecomInputs(room = DmCallRef("dm-1"), dmName = "Priya", connected = true, othersInRoom = 1),
        )
        runCurrent()
        h.controller.update(
            TelecomInputs(
                ring = ring("dm-2", name = "Sam"),
                room = DmCallRef("dm-1"),
                connected = true,
                othersInRoom = 1,
            ),
        )
        runCurrent()

        h.controller.answer("dm-2", video = false)
        runCurrent()
        // Core moves us into dm-2's room.
        h.controller.update(
            TelecomInputs(ring = null, room = DmCallRef("dm-2"), connected = true, othersInRoom = 0),
        )
        runCurrent()

        assertEquals(listOf(EndCause.LOCAL), h.platform.handle("dm-1")!!.disconnects)
        assertTrue(h.platform.handle("dm-2")!!.disconnects.isEmpty())
        assertTrue("join:dm-2:video=false" in h.log)
    }

    @Test
    fun aFinalFailedRejoinIsAnErrorAndAnIntermediateOneChangesNothing() = runTest {
        val h = harness()
        h.controller.update(
            TelecomInputs(room = DmCallRef("dm-1"), dmName = "Priya", connected = true, othersInRoom = 1),
        )
        runCurrent()
        val handle = h.platform.handle("dm-1")!!

        // Network loss: the room reconnects; Telecom's call stays active.
        h.controller.update(
            TelecomInputs(room = DmCallRef("dm-1"), dmName = "Priya", connected = false, othersInRoom = 0),
        )
        runCurrent()
        assertTrue("no disconnect on an intermediate rejoin", handle.disconnects.isEmpty())
        assertFalse("no leave on an intermediate rejoin", "leave" in h.core.log)

        h.controller.rejoinFailed("dm-1")
        runCurrent()
        assertEquals(listOf(EndCause.ERROR), handle.disconnects)
    }

    @Test
    fun aRoomJoinedForARingingDmAnswersThatCallInsteadOfEndingIt() = runTest {
        val h = harness()
        h.controller.update(TelecomInputs(ring = ring("dm-1")))
        runCurrent()
        // The DM header's Join: core stops the ring as it joins, and the room is that DM's.
        h.controller.update(TelecomInputs(ring = null, room = DmCallRef("dm-1"), connected = false, ringEnd = EndCause.MISSED))
        runCurrent()
        val handle = h.platform.handle("dm-1")!!
        assertEquals(listOf(false), handle.answered)
        assertTrue(handle.disconnects.isEmpty())
    }

    @Test
    fun withoutOutgoingARoomWeJoinedIsNotAddedToTelecom() = runTest {
        val h = harness()
        h.controller.update(TelecomInputs(room = DmCallRef("dm-9"), connected = true, outgoing = false))
        runCurrent()
        assertEquals(0, h.platform.adds("dm-9"))
        h.controller.update(TelecomInputs(room = DmCallRef("dm-9"), connected = true, outgoing = true))
        runCurrent()
        assertEquals(1, h.platform.adds("dm-9"))
    }

    @Test
    fun trackedListsTheDmsTelecomHoldsAndDropsThemWhenTheyEnd() = runTest {
        val h = harness()
        assertTrue(h.controller.tracked.isEmpty())
        h.controller.update(TelecomInputs(ring = ring("dm-1")))
        runCurrent()
        assertEquals(setOf("dm-1"), h.controller.tracked)
        h.controller.decline("dm-1")
        runCurrent()
        assertTrue(h.controller.tracked.isEmpty())
    }

    @Test
    fun aRefusedAddIsNotTracked() = runTest {
        val h = harness()
        h.platform.refuseAdd = true
        h.controller.update(TelecomInputs(ring = ring("dm-1")))
        runCurrent()
        assertTrue(h.controller.tracked.isEmpty())
    }

    @Test
    fun theDeclineJobCompletesAfterCoreWasAsked() = runTest {
        val h = harness()
        h.controller.update(TelecomInputs(ring = ring("dm-1", token = "t")))
        runCurrent()
        val job = h.controller.decline("dm-1")
        runCurrent()
        assertTrue(job.isCompleted)
        assertTrue(h.log.any { it == "decline:dm-1:token=t" })
    }

    @Test
    fun aSystemAnswerMarksTheCallAnsweringBeforeTheScreenOpens() = runTest {
        val h = harness()
        h.controller.update(TelecomInputs(ring = ring("dm-1")))
        runCurrent()
        // Opening the screen stops core's ring: the ring input goes null while the open runs.
        val answer = CompletableDeferred<Boolean>()
        launchAnswer(h, answer)
        h.controller.update(TelecomInputs(ring = null))
        runCurrent()
        assertTrue(answer.await())
        assertTrue("not ended as a missed ring", h.platform.handle("dm-1")!!.disconnects.isEmpty())
    }

    private fun TestScope.launchAnswer(h: Harness, result: CompletableDeferred<Boolean>) {
        backgroundScope.launch { result.complete(h.platform.fireAnswer("dm-1")) }
        runCurrent()
    }
}
