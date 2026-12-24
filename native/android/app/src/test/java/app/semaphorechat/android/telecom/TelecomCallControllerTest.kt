// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.telecom

import app.semaphorechat.android.DmCallRef
import app.semaphorechat.android.Ring
import app.semaphorechat.android.VoiceRoomRef
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.flow.collect
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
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
        /** The rings the process is kept running for. */
        val keeping = LinkedHashMap<String, () -> Unit>()

        /** The system won't let the process keep running for a ring. */
        var refuseKeepAlive = false

        /** When set, hold() waits for it before muting, as a slow core call does. */
        var holdGate: CompletableDeferred<Unit>? = null

        override suspend fun answer(dm: String, video: Boolean, held: Boolean) {
            log += "join:$dm:video=$video"
            if (held) log += "joinHeld:$dm"
            joined(held)
        }

        /** A join that started with VoiceJoinOptions.muted = [held], which sets core's mute. */
        fun joined(held: Boolean) {
            muted = held
            deafened = false
        }

        /** The server hears of a decline only then. */
        var declineGate: CompletableDeferred<Unit>? = null

        override suspend fun decline(dm: String, token: String?) {
            log += "decline:$dm:token=$token"
            declineGate?.await()
        }

        override suspend fun leave(dm: String) {
            log += "leave:$dm"
        }

        override suspend fun hold(): MuteState {
            log += "hold"
            val before = MuteState(muted, deafened)
            holdGate?.await()
            holdGate = null
            muted = true
            deafened = true
            return before
        }

        override suspend fun resume(before: MuteState) {
            log += "resume"
            muted = before.muted
            deafened = before.deafened
        }

        override fun resumeNotice(dm: String, shown: Boolean) {
            log += "resumeNotice:$dm:$shown"
        }

        override suspend fun setMuted(muted: Boolean) {
            log += "setMuted:$muted"
            this.muted = muted
        }

        override suspend fun systemAnswered(ring: Ring, video: Boolean) {
            log += "systemAnswered:${ring.dmGroupId}:video=$video"
        }

        override fun keepAlive(ring: Ring, refused: () -> Unit) {
            if (refuseKeepAlive) refused() else keeping[ring.dmGroupId] = refused
        }

        override fun release(dm: String) {
            keeping.remove(dm)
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

    private fun ring(dm: String = "dm-1", name: String = "Priya", token: String? = null, startedAtMs: Long = 0) = Ring(
        dmGroupId = dm,
        name = name,
        callerId = "u-priya",
        callerName = name,
        isGroup = false,
        startedAtMs = startedAtMs,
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
    fun anIncomingCallIsNeverVideoEvenWhenTheLastCallWas() = runTest {
        val h = harness()
        input(h, TelecomInputs(ring = ring("dm-1"), dmVideo = true))
        val added = h.platform.call("dm-1")
        assertNotNull(added)
        assertFalse(added!!.spec.video)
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
    fun aLocalAnswerJoinsFirstAndTellsTelecom() = runTest {
        val h = harness()
        h.controller.update(TelecomInputs(ring = ring("dm-1")))
        runCurrent()

        h.controller.answer("dm-1", video = true)
        runCurrent()

        assertEquals(listOf(true), h.platform.handle("dm-1")!!.answered)
        val answerAt = h.log.indexOf("answer:dm-1:video=true")
        val joinAt = h.log.indexOf("join:dm-1:video=true")
        assertTrue("join ($joinAt) before answer ($answerAt)", joinAt >= 0 && answerAt > joinAt)
    }

    @Test
    fun aLocalDeclineDeclinesCoreFirstAndDisconnectsRejected() = runTest {
        val h = harness()
        h.controller.update(TelecomInputs(ring = ring("dm-1", token = "tok-1")))
        runCurrent()

        h.controller.decline("dm-1", token = "tok-1")
        runCurrent()

        assertEquals(listOf(EndCause.REJECTED), h.platform.handle("dm-1")!!.disconnects)
        val disconnectAt = h.log.indexOf("disconnect:dm-1:REJECTED")
        val declineAt = h.log.indexOf("decline:dm-1:token=tok-1")
        assertTrue("core first", declineAt >= 0 && disconnectAt > declineAt)

        // With no token given, the ring's own decline token is used.
        h.controller.update(TelecomInputs(ring = ring("dm-2", token = "tok-2")))
        runCurrent()
        h.controller.decline("dm-2")
        runCurrent()
        assertTrue("the ring's token reaches core", "decline:dm-2:token=tok-2" in h.log)
    }

    @Test
    fun aTelecomAnswerIsHandedOverAndReturnsTrueAtOnce() = runTest {
        val h = harness()
        h.controller.update(TelecomInputs(ring = ring("dm-1")))
        runCurrent()

        val ok = h.platform.fireAnswer("dm-1", video = true)
        runCurrent()

        assertTrue(ok)
        assertTrue("systemAnswered:dm-1:video=true" in h.log)
        assertTrue("no handle.answer: the system already answered", h.platform.handle("dm-1")!!.answered.isEmpty())
    }

    @Test
    fun answerFailedDisconnectsTheCallWithError() = runTest {
        val h = harness()
        h.controller.update(TelecomInputs(ring = ring("dm-1")))
        runCurrent()
        assertTrue(h.platform.fireAnswer("dm-1"))
        runCurrent()

        h.controller.answerEnded(ring("dm-1"), EndCause.ERROR)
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
        assertTrue("no leave while ringing", h.log.none { it.startsWith("leave") })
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

        assertTrue("leave:dm-1" in h.log)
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
        assertTrue("dialing already owns the sound", h.controller.audio.isNotEmpty())
        assertTrue("and Telecom tracks it", "dm-1" in h.controller.tracked.value)

        h.controller.update(TelecomInputs(room = null))
        runCurrent()
        assertEquals(listOf(EndCause.LOCAL), call.handle.disconnects)
        assertTrue(h.controller.audio.isEmpty())
        assertTrue(h.controller.tracked.value.isEmpty())
    }

    @Test
    fun theSwitchChangingMidCallLeavesTheCallInTelecomAndCountsFromTheNextOne() = runTest {
        val h = harness()
        val on = TelecomInputs(room = DmCallRef("dm-1"), dmName = "Priya", connected = true, othersInRoom = 1)
        h.controller.update(on)
        runCurrent()
        val first = h.platform.call("dm-1")!!
        assertEquals(1, first.handle.setActiveCount)

        // Switched off in Settings during the call: it goes on in Telecom, untouched.
        h.controller.update(on.copy(enabled = false, othersInRoom = 2))
        runCurrent()
        assertTrue("dm-1" in h.controller.tracked.value)
        assertTrue("no end", first.handle.disconnects.isEmpty())

        h.controller.update(TelecomInputs(room = null, enabled = false))
        runCurrent()
        assertEquals(listOf(EndCause.LOCAL), first.handle.disconnects)

        // The next call, with the switch off, takes the old path.
        h.controller.update(TelecomInputs(room = DmCallRef("dm-2"), dmName = "Sam", enabled = false))
        runCurrent()
        assertNull(h.platform.call("dm-2"))
        h.controller.update(TelecomInputs(room = null, enabled = false))
        runCurrent()

        // Switched back on: the one after that is added.
        h.controller.update(TelecomInputs(room = DmCallRef("dm-3"), dmName = "Noor", enabled = true))
        runCurrent()
        assertNotNull(h.platform.call("dm-3"))
    }

    @Test
    fun aGroupDmWithVideoGoesActiveOnTheFirstOtherAndEndsLocal() = runTest {
        val h = harness()
        input(
            h,
            TelecomInputs(
                room = DmCallRef("group-1"),
                dmName = "Launch crew",
                dmVideo = true,
                connected = true,
                othersInRoom = 2,
            ),
        )
        val call = h.platform.call("group-1")!!
        assertEquals(Direction.OUTGOING, call.spec.direction)
        assertEquals("Launch crew", call.spec.displayName)
        assertTrue(call.spec.video)
        assertEquals(1, call.handle.setActiveCount)

        input(
            h,
            TelecomInputs(
                room = DmCallRef("group-1"),
                dmName = "Launch crew",
                dmVideo = true,
                connected = true,
                othersInRoom = 3,
            ),
        )
        assertEquals("a group DM goes active once", 1, call.handle.setActiveCount)

        input(h, TelecomInputs(room = null))
        assertEquals(listOf(EndCause.LOCAL), call.handle.disconnects)
    }

    @Test
    fun aChannelRoomIsNeverAddedToTelecom() = runTest {
        val h = harness()
        input(h, TelecomInputs(room = VoiceRoomRef("c-couch", "vc-squad"), dmName = "Squad Up"))
        assertTrue(h.platform.addCalls.isEmpty())
        assertTrue(h.controller.audio.isEmpty())
        assertTrue(h.controller.tracked.value.isEmpty())
    }

    @Test
    fun aRefusedOutgoingAddKeepsTheOldPath() = runTest {
        val h = harness()
        h.platform.refuseAdd = true
        input(h, TelecomInputs(room = DmCallRef("dm-1"), dmName = "Priya"))
        assertEquals(1, h.platform.adds("dm-1"))
        assertNull(h.platform.handle("dm-1"))
        assertTrue("no Telecom owner", h.controller.audio.isEmpty())
        assertTrue("not tracked", h.controller.tracked.value.isEmpty())

        input(h, TelecomInputs(room = null))
        assertTrue("the old path leaves without Telecom", h.log.none { it.startsWith("disconnect:") })
    }

    @Test
    fun aRoomThatGoesAwayEndsTheCallLocal() = runTest {
        val h = harness()
        input(
            h,
            TelecomInputs(room = DmCallRef("dm-1"), dmName = "Priya", connected = true, othersInRoom = 1),
        )
        val handle = h.platform.handle("dm-1")!!
        input(h, TelecomInputs(room = null))
        assertEquals(listOf(EndCause.LOCAL), handle.disconnects)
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
        h.core.muted = true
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
    fun aRefusedSetActiveWhileDialingAsksAgainOnTheNextInput() = runTest {
        val h = harness()
        input(h, TelecomInputs(room = DmCallRef("dm-1"), dmName = "Priya"))
        val handle = h.platform.handle("dm-1")!!
        handle.setActiveResult = false
        input(h, TelecomInputs(room = DmCallRef("dm-1"), dmName = "Priya", connected = true, othersInRoom = 1))
        assertEquals(1, handle.setActiveCount)

        input(h, TelecomInputs(room = DmCallRef("dm-1"), dmName = "Priya", connected = true, othersInRoom = 2))
        assertEquals("refused: the next input asks again", 2, handle.setActiveCount)
    }

    @Test
    fun aSetActiveThatTimesOutWhileDialingAsksAgainOnTheNextInput() = runTest {
        val h = harness()
        input(h, TelecomInputs(room = DmCallRef("dm-1"), dmName = "Priya"))
        val handle = h.platform.handle("dm-1")!!
        handle.hangSetActive = true
        input(h, TelecomInputs(room = DmCallRef("dm-1"), dmName = "Priya", connected = true, othersInRoom = 1))
        assertEquals(1, handle.setActiveCount)
        advanceTimeBy(TelecomCallController.TELECOM_MS + 1)
        runCurrent()
        handle.hangSetActive = false

        input(h, TelecomInputs(room = DmCallRef("dm-1"), dmName = "Priya", connected = true, othersInRoom = 2))
        assertEquals("timed out: the next input asks again", 2, handle.setActiveCount)
    }

    @Test
    fun aRefusedSetActiveOnResumeLeavesTheCallHeld() = runTest {
        val h = harness()
        input(h, TelecomInputs(room = DmCallRef("dm-1"), dmName = "Priya", connected = true, othersInRoom = 1))
        assertTrue(h.platform.fireSetInactive("dm-1") == true)
        runCurrent()
        h.platform.handle("dm-1")!!.setActiveResult = false

        h.controller.resume("dm-1")
        runCurrent()

        assertEquals("dm-1", h.controller.onHold.value?.dmGroupId)
        assertTrue(h.core.muted && h.core.deafened)
        assertTrue("not resumed", "resume" !in h.core.log)
        assertEquals("the screen is told", listOf("resumeNotice:dm-1:true"), h.log.filter { it.startsWith("resumeNotice") })
    }

    @Test
    fun aLaterResumeThatWorksClearsTheRefusedNotice() = runTest {
        val h = harness()
        input(h, TelecomInputs(room = DmCallRef("dm-1"), dmName = "Priya", connected = true, othersInRoom = 1))
        assertTrue(h.platform.fireSetInactive("dm-1") == true)
        runCurrent()
        val handle = h.platform.handle("dm-1")!!
        handle.setActiveResult = false
        h.controller.resume("dm-1")
        runCurrent()

        handle.setActiveResult = true
        h.controller.resume("dm-1")
        runCurrent()

        assertEquals(
            listOf("resumeNotice:dm-1:true", "resumeNotice:dm-1:false"),
            h.log.filter { it.startsWith("resumeNotice") },
        )
        assertNull(h.controller.onHold.value)
    }

    @Test
    fun aSetActiveThatTimesOutOnResumeLeavesTheCallHeld() = runTest {
        val h = harness()
        input(h, TelecomInputs(room = DmCallRef("dm-1"), dmName = "Priya", connected = true, othersInRoom = 1))
        assertTrue(h.platform.fireSetInactive("dm-1") == true)
        runCurrent()
        val handle = h.platform.handle("dm-1")!!
        val activeBefore = handle.setActiveCount
        handle.hangSetActive = true

        h.controller.resume("dm-1")
        runCurrent()
        advanceTimeBy(TelecomCallController.TELECOM_MS + 1)
        runCurrent()

        assertEquals("dm-1", h.controller.onHold.value?.dmGroupId)
        assertTrue(h.core.muted && h.core.deafened)
        assertTrue("not resumed", "resume" !in h.core.log)
        assertEquals(activeBefore + 1, handle.setActiveCount)
        assertEquals("the screen is told", listOf("resumeNotice:dm-1:true"), h.log.filter { it.startsWith("resumeNotice") })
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
        input(h, TelecomInputs(room = DmCallRef("dm-1"), connected = false))
        input(h, TelecomInputs(room = null))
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

        h.controller.update(TelecomInputs(ring = ring("dm-2"), answerable = false))
        runCurrent()
        assertTrue(h.platform.addCalls.isEmpty())
    }

    /** The feed over the controller, with the switch as a flag the test flips between pushes. */
    private fun feedOver(h: Harness, on: () -> Boolean) = TelecomFeed(
        send = h.controller::update,
        enabled = on,
        answerable = { true },
        room = { null },
        connected = { false },
        others = { 0 },
    )

    @Test
    fun theSwitchGoingOnDuringARingLeavesThatRingOutOfTelecom() = runTest {
        val h = harness()
        var on = false
        val feed = feedOver(h) { on }
        feed.push(ring("dm-1"))
        runCurrent()
        assertTrue(h.platform.addCalls.isEmpty())

        on = true
        feed.push(ring("dm-1"))
        runCurrent()
        assertTrue("the ring in progress is not added", h.platform.addCalls.isEmpty())

        // It rings on the old path, and answers there.
        h.controller.answer("dm-1", video = false)
        runCurrent()
        assertTrue("join:dm-1:video=false" in h.log)
        assertTrue(h.platform.addCalls.isEmpty())
    }

    @Test
    fun theSwitchGoingOffDuringARingLeavesItInTelecomAndAnswersThroughIt() = runTest {
        val h = harness()
        var on = true
        val feed = feedOver(h) { on }
        feed.push(ring("dm-1"))
        runCurrent()
        assertEquals(1, h.platform.adds("dm-1"))

        on = false
        feed.push(ring("dm-1"))
        runCurrent()
        assertEquals("not added again", 1, h.platform.adds("dm-1"))
        assertTrue("not ended", h.platform.handle("dm-1")!!.disconnects.isEmpty())

        h.controller.answer("dm-1", video = false)
        runCurrent()
        assertTrue("join:dm-1:video=false" in h.log)
        assertEquals("Telecom is told of the answer", listOf(false), h.platform.handle("dm-1")!!.answered)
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
    fun anIntermediateRejoinKeepsTheCallAndAFinalFailureEndsItLocal() = runTest {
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
        assertFalse("no leave on an intermediate rejoin", h.core.log.any { it.startsWith("leave") })

        // The rejoin was given up: core's room goes away.
        h.controller.update(TelecomInputs(room = null))
        runCurrent()
        assertEquals(listOf(EndCause.LOCAL), handle.disconnects)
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
        assertTrue(h.controller.tracked.value.isEmpty())
        h.controller.update(TelecomInputs(ring = ring("dm-1")))
        runCurrent()
        assertEquals(setOf("dm-1"), h.controller.tracked.value)
        h.controller.decline("dm-1")
        runCurrent()
        assertTrue(h.controller.tracked.value.isEmpty())
    }

    @Test
    fun aRefusedAddIsNotTracked() = runTest {
        val h = harness()
        h.platform.refuseAdd = true
        h.controller.update(TelecomInputs(ring = ring("dm-1")))
        runCurrent()
        assertTrue(h.controller.tracked.value.isEmpty())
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

    private fun TestScope.input(h: Harness, inputs: TelecomInputs) {
        h.controller.update(inputs)
        runCurrent()
    }

    @Test
    fun aLocalAnswerJoinsWhileTelecomNeverReturns() = runTest {
        val h = harness()
        input(h, TelecomInputs(ring = ring()))
        h.platform.handle("dm-1")!!.hang = true
        h.controller.answer("dm-1", video = false)
        runCurrent()
        assertTrue("joined at once", "join:dm-1:video=false" in h.log)

        // The next thing to tell waits only for the bound.
        input(h, TelecomInputs(room = DmCallRef("dm-1"), connected = true, outgoing = false))
        h.platform.handle("dm-1")!!.hang = false
        input(h, TelecomInputs(room = null, outgoing = false))
        assertTrue(h.platform.handle("dm-1")!!.disconnects.isEmpty())
        advanceTimeBy(TelecomCallController.TELECOM_MS + 1)
        assertEquals(listOf(EndCause.LOCAL), h.platform.handle("dm-1")!!.disconnects)
    }

    @Test
    fun aLocalDeclineReachesCoreWhileTelecomNeverReturns() = runTest {
        val h = harness()
        input(h, TelecomInputs(ring = ring(token = "t")))
        h.platform.handle("dm-1")!!.hang = true
        val job = h.controller.decline("dm-1")
        runCurrent()
        assertTrue("decline:dm-1:token=t" in h.log)
        assertTrue("the notification's Decline waits for core only", job.isCompleted)
        assertTrue(h.controller.tracked.value.isEmpty())
    }

    @Test
    fun aLocalAnswerAfterASystemAnswerIsNeverSwallowed() = runTest {
        val h = harness()
        input(h, TelecomInputs(ring = ring()))
        h.platform.fireAnswer("dm-1")
        h.controller.answer("dm-1", video = false)
        runCurrent()
        assertTrue("join:dm-1:video=false" in h.log)
        // And it is ended by itself when that join never comes.
        advanceTimeBy(TelecomCallController.LOCAL_JOIN_MS + 1)
        assertEquals(listOf(EndCause.ERROR), h.platform.handle("dm-1")!!.disconnects)
    }

    @Test
    fun aLocalAnswerWithNoCallHereStillJoins() = runTest {
        val h = harness()
        h.controller.answer("dm-7", video = false)
        runCurrent()
        assertEquals(listOf("join:dm-7:video=false"), h.log)
    }

    @Test
    fun aSystemAnswerThatJoinedIsActiveAndEndsWithItsRoom() = runTest {
        val h = harness()
        input(h, TelecomInputs(ring = ring()))
        h.platform.fireAnswer("dm-1")
        input(h, TelecomInputs(room = DmCallRef("dm-1"), connected = false, outgoing = false))
        input(h, TelecomInputs(room = DmCallRef("dm-1"), connected = true, outgoing = false))
        assertTrue("kept running until joined", "dm-1" in h.core.keeping)
        h.controller.answerEnded(ring(), null)
        runCurrent()
        assertTrue(h.core.keeping.isEmpty())
        assertTrue(h.platform.handle("dm-1")!!.disconnects.isEmpty())
        input(h, TelecomInputs(outgoing = false))
        assertEquals(listOf(EndCause.LOCAL), h.platform.handle("dm-1")!!.disconnects)
    }

    @Test
    fun theOutcomeOfAnOldAnswerDoesNotTouchANewerRing() = runTest {
        val h = harness()
        input(h, TelecomInputs(ring = ring()))
        h.platform.fireAnswer("dm-1")
        // The caller hung up and called again: the old call is a leftover.
        input(h, TelecomInputs(ring = ring(startedAtMs = 60_000)))
        assertEquals(2, h.platform.adds("dm-1"))
        assertEquals(listOf(EndCause.LOCAL), h.platform.added[0].handle.disconnects)
        h.controller.answerEnded(ring(), EndCause.ERROR)
        runCurrent()
        assertTrue(h.platform.added[1].handle.disconnects.isEmpty())
        // And the old call's own disconnect, late, declines nothing.
        h.platform.added[0].callbacks.onDisconnect(EndCause.LOCAL)
        runCurrent()
        assertTrue(h.log.none { it.startsWith("decline") || it.startsWith("leave") })
        assertTrue("the new ring can be answered", h.platform.added[1].callbacks.onAnswer(false))
    }

    @Test
    fun aRingWithALaterStartIsTheSameCallWhileItRings() = runTest {
        val h = harness()
        input(h, TelecomInputs(ring = ring()))
        input(h, TelecomInputs(ring = ring(startedAtMs = 40)))
        assertEquals("the push and the socket of one call", 1, h.platform.adds("dm-1"))
        assertTrue(h.platform.handle("dm-1")!!.disconnects.isEmpty())
    }

    @Test
    fun aDeclinedRingIsNotAddedAgainWhenOnlyItsNameChanges() = runTest {
        val h = harness()
        input(h, TelecomInputs(ring = ring()))
        h.controller.decline("dm-1")
        runCurrent()
        input(h, TelecomInputs(ring = ring(name = "Priya S.", token = "late")))
        assertEquals(1, h.platform.adds("dm-1"))
        input(h, TelecomInputs(ring = ring(startedAtMs = 60_000)))
        assertEquals("a new call is", 2, h.platform.adds("dm-1"))
    }

    @Test
    fun answeringADmWhileInAnotherKeepsTheAnsweredCall() = runTest {
        val h = harness()
        input(h, TelecomInputs(ring = ring("dm-1")))
        h.controller.answer("dm-1", video = false)
        input(h, TelecomInputs(room = DmCallRef("dm-1"), connected = true, outgoing = false))
        input(h, TelecomInputs(ring = ring("dm-2"), room = DmCallRef("dm-1"), connected = true, outgoing = false))
        h.platform.fireAnswer("dm-2")
        // Still in the first while the second waits for its screen.
        input(h, TelecomInputs(ring = ring("dm-2"), room = DmCallRef("dm-1"), connected = true, outgoing = false))
        assertTrue(h.platform.handle("dm-2")!!.disconnects.isEmpty())
        assertTrue(h.platform.handle("dm-1")!!.disconnects.isEmpty())
        input(h, TelecomInputs(room = DmCallRef("dm-2"), outgoing = false))
        assertEquals("we moved", listOf(EndCause.LOCAL), h.platform.handle("dm-1")!!.disconnects)
        assertTrue(h.platform.handle("dm-2")!!.disconnects.isEmpty())
    }

    @Test
    fun aHangUpAfterAnAnswerLeavesOnlyThatDm() = runTest {
        val h = harness()
        input(h, TelecomInputs(ring = ring("dm-2"), room = DmCallRef("dm-1"), connected = true, outgoing = false))
        h.platform.fireAnswer("dm-2")
        h.platform.fireDisconnect("dm-2", EndCause.LOCAL)
        runCurrent()
        assertEquals(listOf("leave:dm-2"), h.log.filter { it.startsWith("leave") })
    }

    @Test
    fun aHoldThatOutlivesItsCallUnmutesNobodyLater() = runTest {
        val h = harness(muted = false)
        input(h, TelecomInputs(room = DmCallRef("dm-1"), connected = true, othersInRoom = 1))
        h.platform.fireSetInactive("dm-1")
        input(h, TelecomInputs())
        // The next call: they mute themselves, and Telecom makes it active.
        h.core.muted = true
        h.core.deafened = false
        input(h, TelecomInputs(room = DmCallRef("dm-2"), connected = true, othersInRoom = 1))
        h.platform.fireSetActive("dm-2")
        runCurrent()
        assertTrue("still muted", h.core.muted)
        assertFalse("resume" in h.log)
    }

    @Test
    fun aRingThatCannotKeepTheProcessRunningLeavesTelecomAndRingsOn() = runTest {
        val h = harness()
        h.core.refuseKeepAlive = true
        input(h, TelecomInputs(ring = ring()))
        assertEquals(listOf(EndCause.ERROR), h.platform.handle("dm-1")!!.disconnects)
        assertTrue(h.controller.tracked.value.isEmpty())
        h.platform.call("dm-1")!!.callbacks.onDisconnect(EndCause.ERROR)
        runCurrent()
        assertTrue("the ring itself is not declined", h.log.none { it.startsWith("decline") })
        input(h, TelecomInputs(ring = ring()))
        assertEquals("not offered again", 1, h.platform.adds("dm-1"))
        h.controller.answer("dm-1", video = false)
        runCurrent()
        assertTrue("and still answers here", "join:dm-1:video=false" in h.log)
    }

    @Test
    fun aKeepAliveRefusedLaterAlsoEndsTheTelecomCall() = runTest {
        val h = harness()
        input(h, TelecomInputs(ring = ring()))
        h.core.keeping.getValue("dm-1")()
        runCurrent()
        assertEquals(listOf(EndCause.ERROR), h.platform.handle("dm-1")!!.disconnects)
    }

    @Test
    fun aRingThatEndsNoLongerKeepsTheProcessRunning() = runTest {
        val h = harness()
        input(h, TelecomInputs(ring = ring()))
        assertTrue("dm-1" in h.core.keeping)
        input(h, TelecomInputs())
        assertTrue(h.core.keeping.isEmpty())
        assertEquals(listOf(EndCause.MISSED), h.platform.handle("dm-1")!!.disconnects)
    }

    @Test
    fun aRingMadeActiveByTheSystemIsAnAnswer() = runTest {
        val h = harness()
        input(h, TelecomInputs(ring = ring()))
        assertTrue(h.platform.fireSetActive("dm-1") == true)
        assertTrue("systemAnswered:dm-1:video=false" in h.log)
        assertTrue("again, on its way", h.platform.fireSetActive("dm-1") == true)
        assertEquals(1, h.log.count { it.startsWith("systemAnswered") })
    }

    @Test
    fun aHoldWhileAnsweringJoinsMutedThenEndsHeldAndReleased() = runTest {
        val h = harness()
        input(h, TelecomInputs(ring = ring()))
        assertTrue(h.platform.fireAnswer("dm-1"))
        runCurrent()
        assertTrue(h.platform.fireSetInactive("dm-1") == true)
        runCurrent()
        val held = h.controller.joinsHeld(ring())
        assertTrue("it joins muted", held)
        h.core.joined(held)
        assertTrue("the join's mute is our hold's", h.core.muted)
        assertTrue("its ring still keeps the process", "dm-1" in h.core.keeping)

        h.controller.answerEnded(ring(), null)
        runCurrent()
        assertTrue("held", h.core.muted)
        assertTrue("held", h.core.deafened)
        assertTrue("released", h.core.keeping.isEmpty())
        assertEquals(emptyList<EndCause>(), h.platform.handle("dm-1")!!.disconnects)

        h.controller.resume("dm-1")
        runCurrent()
        assertFalse("resume restores the user's unmuted state", h.core.muted)
        assertFalse(h.core.deafened)
    }

    @Test
    fun aHoldWhileAnsweringFailedForgetsTheHoldAndReleases() = runTest {
        val h = harness()
        input(h, TelecomInputs(ring = ring()))
        assertTrue(h.platform.fireAnswer("dm-1"))
        runCurrent()
        assertTrue(h.platform.fireSetInactive("dm-1") == true)
        runCurrent()
        assertTrue(h.controller.joinsHeld(ring()))

        h.controller.answerEnded(ring(), EndCause.ERROR)
        runCurrent()
        assertEquals(listOf(EndCause.ERROR), h.platform.handle("dm-1")!!.disconnects)
        assertTrue("released", h.core.keeping.isEmpty())
        assertFalse("the hold is forgotten", h.controller.joinsHeld(ring()))
        assertFalse(h.core.muted)
    }

    @Test
    fun aSetActiveBeforeTheJoinEndsClearsTheRememberedHold() = runTest {
        val h = harness()
        input(h, TelecomInputs(ring = ring()))
        assertTrue(h.platform.fireAnswer("dm-1"))
        runCurrent()
        assertTrue(h.platform.fireSetInactive("dm-1") == true)
        runCurrent()
        h.core.joined(h.controller.joinsHeld(ring()))
        assertTrue(h.platform.fireSetActive("dm-1") == true)
        runCurrent()
        assertFalse("resumed before joining", h.controller.joinsHeld(ring()))

        h.controller.answerEnded(ring(), null)
        runCurrent()
        assertFalse("joined unmuted", h.core.muted)
        assertFalse(h.core.deafened)
        assertTrue("released", h.core.keeping.isEmpty())
        assertEquals(emptyList<EndCause>(), h.platform.handle("dm-1")!!.disconnects)
    }

    @Test
    fun aRoomGoneBeforeTheAnswerEndsStillEndsTheCall() = runTest {
        val h = harness()
        input(h, TelecomInputs(ring = ring()))
        assertTrue(h.platform.fireAnswer("dm-1"))
        runCurrent()
        input(h, TelecomInputs(room = DmCallRef("dm-1"), connected = true, outgoing = false))
        input(h, TelecomInputs(room = null, outgoing = false))
        assertTrue("not ended while the answer is still on its way", h.platform.handle("dm-1")!!.disconnects.isEmpty())

        h.controller.answerEnded(ring(), null)
        runCurrent()
        assertEquals("the Telecom call is disconnected once", listOf(EndCause.LOCAL), h.platform.handle("dm-1")!!.disconnects)
    }

    @Test
    fun aLocalAnswerTelecomRefusesEndsItsCallAndLeavesTheDmCallOnLiveKit() = runTest {
        val h = harness()
        input(h, TelecomInputs(ring = ring("dm-1")))
        h.platform.handle("dm-1")!!.answerResult = false

        h.controller.answer("dm-1", video = false)
        runCurrent()

        val handle = h.platform.handle("dm-1")!!
        assertEquals(listOf(false), handle.answered)
        assertEquals(listOf(EndCause.ERROR), handle.disconnects)
        assertTrue("Telecom no longer owns the sound", h.controller.audio.isEmpty())
        assertTrue("nor the call type", h.controller.tracked.value.isEmpty())
        assertTrue("the DM join still started", "join:dm-1:video=false" in h.log)

        input(h, TelecomInputs(room = DmCallRef("dm-1"), connected = false, outgoing = false))
        input(h, TelecomInputs(room = null, outgoing = false))
        assertEquals("a later room-gone does not need Telecom", listOf(EndCause.ERROR), handle.disconnects)
    }

    @Test
    fun anAnswerTelecomNeverAnswersTimesOutAndEndsItsCall() = runTest {
        val h = harness()
        input(h, TelecomInputs(ring = ring("dm-1")))
        val handle = h.platform.handle("dm-1")!!
        handle.hangAnswer = true

        h.controller.answer("dm-1", video = false)
        runCurrent()
        assertTrue("not answered yet", handle.disconnects.isEmpty())
        assertEquals(1, h.controller.audio.size)

        advanceTimeBy(TelecomCallController.TELECOM_MS + 1)
        runCurrent()

        assertEquals(listOf(EndCause.ERROR), handle.disconnects)
        assertTrue("Telecom no longer owns the sound", h.controller.audio.isEmpty())
        assertTrue("nor the call type", h.controller.tracked.value.isEmpty())
        assertTrue("the DM join still started", "join:dm-1:video=false" in h.log)

        input(h, TelecomInputs(room = DmCallRef("dm-1"), connected = false, outgoing = false))
        input(h, TelecomInputs(room = null, outgoing = false))
        assertEquals("a later room-gone does not need Telecom", listOf(EndCause.ERROR), handle.disconnects)
    }

    @Test
    fun aJoinFromTheDmHeaderFallsBackWhenTelecomRefusesTheAnswer() = runTest {
        val h = harness()
        input(h, TelecomInputs(ring = ring("dm-1")))
        h.platform.handle("dm-1")!!.answerResult = false

        input(h, TelecomInputs(ring = null, room = DmCallRef("dm-1"), connected = false, outgoing = false))
        runCurrent()

        val handle = h.platform.handle("dm-1")!!
        assertEquals(listOf(false), handle.answered)
        assertEquals(listOf(EndCause.ERROR), handle.disconnects)
        assertTrue("Telecom no longer owns the sound", h.controller.audio.isEmpty())

        input(h, TelecomInputs(ring = null, room = DmCallRef("dm-1"), connected = true, outgoing = false))
        assertTrue("the room still joins", "dm-1" !in h.core.keeping)
        assertEquals("no second disconnect", listOf(EndCause.ERROR), handle.disconnects)
    }

    @Test
    fun aHoldThatEndsBeforeTheJoinFinishedUndoesOurOwnMute() = runTest {
        val h = harness()
        input(h, TelecomInputs(ring = ring()))
        assertTrue(h.platform.fireAnswer("dm-1"))
        runCurrent()
        assertTrue(h.platform.fireSetInactive("dm-1") == true)
        runCurrent()
        val held = h.controller.joinsHeld(ring())
        assertTrue(held)
        h.core.joined(held)
        assertTrue("the join started muted by our hold", h.core.muted)

        assertTrue(h.platform.fireSetActive("dm-1") == true)
        runCurrent()
        h.controller.answerEnded(ring(), null)
        runCurrent()

        assertFalse("our mute is undone when the join has joined", h.core.muted)
        assertFalse(h.core.deafened)
        assertEquals(emptyList<EndCause>(), h.platform.handle("dm-1")!!.disconnects)
    }

    @Test
    fun aMuteTheUserMadeWhileConnectingSurvivesHoldAndResume() = runTest {
        val h = harness()
        input(h, TelecomInputs(ring = ring()))
        h.controller.answer("dm-1", video = false)
        runCurrent()
        assertFalse("the join did not start muted", h.core.muted)
        assertTrue(h.platform.fireSetInactive("dm-1") == true)
        runCurrent()
        h.core.muted = true

        input(h, TelecomInputs(room = DmCallRef("dm-1"), connected = true, outgoing = false))
        assertTrue("held", h.core.muted)
        assertTrue("held", h.core.deafened)

        assertTrue(h.platform.fireSetActive("dm-1") == true)
        runCurrent()
        assertTrue("the user's own mute survives the hold and resume", h.core.muted)
        assertFalse("only the hold's deafen goes", h.core.deafened)
    }

    @Test
    fun anInAppAnswerWhileTheSystemHoldsTheCallJoinsMuted() = runTest {
        val h = harness()
        input(h, TelecomInputs(ring = ring()))
        assertTrue(h.platform.fireAnswer("dm-1"))
        runCurrent()
        assertTrue(h.platform.fireSetInactive("dm-1") == true)
        runCurrent()

        h.controller.answer("dm-1", video = false)
        runCurrent()

        assertTrue("held was passed along the in-app answer", "joinHeld:dm-1" in h.log)
        assertTrue("and the join started muted", h.core.muted)
    }

    @Test
    fun aResumeWhileHoldIsSuspendedLeavesTheCallActiveWithTheUsersMute() = runTest {
        val h = harness()
        input(h, TelecomInputs(room = DmCallRef("dm-1"), dmName = "Priya", connected = true, othersInRoom = 1))
        h.core.muted = true
        val gate = CompletableDeferred<Unit>()
        h.core.holdGate = gate

        val hold = backgroundScope.launch { assertTrue(h.platform.fireSetInactive("dm-1") == true) }
        runCurrent()
        assertTrue("the hold is suspended", "hold" in h.core.log)
        val resume = backgroundScope.launch { assertTrue(h.platform.fireSetActive("dm-1") == true) }
        runCurrent()
        gate.complete(Unit)
        runCurrent()

        assertTrue(hold.isCompleted)
        assertTrue(resume.isCompleted)
        assertTrue("resumed", "resume" in h.core.log)
        assertTrue("the user's own mute survives", h.core.muted)
        assertFalse("not left held", h.core.deafened)
    }

    /** A headset answer that joined, with the room up. */
    private suspend fun TestScope.answeredBySystem(h: Harness, dropped: Boolean): FakeTelecomHandle {
        input(h, TelecomInputs(ring = ring()))
        val handle = h.platform.handle("dm-1")!!
        assertTrue(h.platform.fireAnswer("dm-1"))
        runCurrent()
        handle.dropped = dropped
        input(h, TelecomInputs(room = DmCallRef("dm-1"), connected = true, othersInRoom = 1))
        h.controller.answerEnded(ring(), null)
        runCurrent()
        return handle
    }

    /** Android 14 drops a call whose answer came back too late, and says nothing (#1634). */
    @Test
    fun anAnsweredCallTelecomDroppedGoesOnWithoutIt() = runTest {
        val h = harness()
        val handle = answeredBySystem(h, dropped = true)

        assertTrue("LiveKit has the sound", h.controller.audio.isEmpty())
        assertTrue("no phoneCall type for it", h.controller.tracked.value.isEmpty())
        assertTrue("the call goes on", h.log.none { it.startsWith("leave") })
        assertTrue("the ring's service is let go", h.core.keeping.isEmpty())
        assertEquals("what we held of it is freed", listOf(EndCause.ERROR), handle.disconnects)

        // Nothing more is added or told while the call goes on, nor at the hang-up.
        input(h, TelecomInputs(room = DmCallRef("dm-1"), connected = true, othersInRoom = 2))
        input(h, TelecomInputs(room = null))
        assertEquals(1, h.platform.adds("dm-1"))
        assertEquals(listOf(EndCause.ERROR), handle.disconnects)

        // The next ring is Telecom's again.
        input(h, TelecomInputs(ring = ring(startedAtMs = 60_000)))
        assertEquals(2, h.platform.adds("dm-1"))
    }

    /** The join takes longer than Telecom waits: the drop alone ends nothing, and the join still comes. */
    @Test
    fun anAnswerTelecomDropsBeforeItsJoinIsStillJoined() = runTest {
        val h = harness()
        input(h, TelecomInputs(ring = ring()))
        val handle = h.platform.handle("dm-1")!!
        assertTrue(h.platform.fireAnswer("dm-1"))
        handle.dropped = true
        advanceTimeBy(3 * TelecomCallController.TELECOM_MS)
        runCurrent()
        // Joining: the room is ours, and the ring is over.
        input(h, TelecomInputs(room = DmCallRef("dm-1")))
        assertEquals("not asked before the join is through", 0, handle.stillHeldCount)
        assertTrue("the answer goes on", h.log.none { it.startsWith("leave") || it.startsWith("decline") })
        assertTrue(handle.disconnects.isEmpty())

        input(h, TelecomInputs(room = DmCallRef("dm-1"), connected = true, othersInRoom = 1))
        h.controller.answerEnded(ring(), null)
        runCurrent()
        assertEquals(1, handle.stillHeldCount)
        assertTrue("LiveKit has the sound", h.controller.audio.isEmpty())
        assertTrue("the call goes on", h.log.none { it.startsWith("leave") })
    }

    /** Joined while Telecom still waits for its answer: it replies, that the call is gone, only after the drop. */
    @Test
    fun aCallTelecomDropsRightAfterItsJoinGoesOnWithoutIt() = runTest {
        val h = harness()
        input(h, TelecomInputs(ring = ring()))
        val handle = h.platform.handle("dm-1")!!
        handle.stillHeldGate = CompletableDeferred()
        assertTrue(h.platform.fireAnswer("dm-1"))
        input(h, TelecomInputs(room = DmCallRef("dm-1"), connected = true, othersInRoom = 1))
        h.controller.answerEnded(ring(), null)
        advanceTimeBy(TelecomCallController.TELECOM_MS)
        runCurrent()
        assertEquals(setOf("dm-1"), h.controller.tracked.value)
        handle.dropped = true
        handle.stillHeldGate!!.complete(Unit)
        runCurrent()
        assertTrue("LiveKit has the sound", h.controller.audio.isEmpty())
        assertTrue(h.controller.tracked.value.isEmpty())
        assertTrue("the call goes on", h.log.none { it.startsWith("leave") })
    }

    @Test
    fun anAnsweredCallTelecomStillHasStaysWithIt() = runTest {
        val h = harness()
        val handle = answeredBySystem(h, dropped = false)
        assertEquals(1, handle.stillHeldCount)
        assertEquals(setOf("dm-1"), h.controller.tracked.value)
        assertEquals(1, h.controller.audio.size)
        assertTrue(handle.disconnects.isEmpty())
    }

    /** The headset answers, then Answer in the app is tapped too: that press's join is the one that lands. */
    @Test
    fun aSystemAnswerThatAnAppPressTookOverIsStillChecked() = runTest {
        val h = harness()
        input(h, TelecomInputs(ring = ring()))
        val handle = h.platform.handle("dm-1")!!
        assertTrue(h.platform.fireAnswer("dm-1"))
        runCurrent()
        handle.dropped = true
        h.controller.answer("dm-1", video = false)
        runCurrent()
        input(h, TelecomInputs(room = DmCallRef("dm-1"), connected = true, othersInRoom = 1))
        input(h, TelecomInputs(room = DmCallRef("dm-1"), connected = true, othersInRoom = 2))
        assertEquals(1, handle.stillHeldCount)
        assertTrue("LiveKit has the sound", h.controller.audio.isEmpty())
        assertEquals(listOf(EndCause.ERROR), handle.disconnects)
    }

    @Test
    fun anAnswerOnlyInTheAppIsNotChecked() = runTest {
        val h = harness()
        input(h, TelecomInputs(ring = ring()))
        h.controller.answer("dm-1", video = false)
        runCurrent()
        input(h, TelecomInputs(room = DmCallRef("dm-1"), connected = true, othersInRoom = 1))
        assertEquals(0, h.platform.handle("dm-1")!!.stillHeldCount)
    }

    /** Asking is a setActive, so it can undo a hold Telecom was putting on just then. */
    @Test
    fun aHoldWhileTelecomIsAskedIsSaidAgain() = runTest {
        val h = harness()
        input(h, TelecomInputs(ring = ring()))
        val handle = h.platform.handle("dm-1")!!
        handle.stillHeldGate = CompletableDeferred()
        assertTrue(h.platform.fireAnswer("dm-1"))
        runCurrent()
        input(h, TelecomInputs(room = DmCallRef("dm-1"), connected = true, othersInRoom = 1))
        h.controller.answerEnded(ring(), null)
        runCurrent()
        assertEquals(1, handle.stillHeldCount)
        assertTrue(h.platform.fireSetInactive("dm-1") == true)
        handle.stillHeldGate!!.complete(Unit)
        runCurrent()
        assertEquals(1, handle.setInactiveCount)
        assertNotNull("still held", h.controller.onHold.value)
    }

    @Test
    fun anAnswerJoinedOnHoldIsNotAskedToBeActive() = runTest {
        val h = harness()
        input(h, TelecomInputs(ring = ring()))
        assertTrue(h.platform.fireAnswer("dm-1"))
        assertTrue(h.platform.fireSetInactive("dm-1") == true)
        h.core.joined(h.controller.joinsHeld(ring()))
        h.controller.answerEnded(ring(), null)
        runCurrent()
        assertNotNull("still held", h.controller.onHold.value)
        assertEquals("asking would resume it", 0, h.platform.handle("dm-1")!!.stillHeldCount)
    }

    /** Telecom waits for this return as it does for an answer's. */
    @Test
    fun aTelecomDeclineReturnsWhileTheServerIsStillBeingTold() = runTest {
        val h = harness()
        h.core.declineGate = CompletableDeferred()
        input(h, TelecomInputs(ring = ring(token = "tok-1")))
        withTimeout(1_000) { h.platform.fireDisconnect("dm-1", EndCause.REJECTED) }
        assertTrue("decline:dm-1:token=tok-1" in h.log)
    }

    @Test
    fun telecomLosingAnAcceptedCallDropsItsHandleAndLeavesTheRoomUp() = runTest {
        val h = harness()
        input(h, TelecomInputs(room = DmCallRef("dm-1"), dmName = "Priya", connected = true, othersInRoom = 1))
        val handle = h.platform.handle("dm-1")!!
        assertTrue("Telecom owns the call", h.controller.audio.isNotEmpty())

        h.platform.fireGone("dm-1")
        runCurrent()

        assertTrue("Telecom no longer owns the sound", h.controller.audio.isEmpty())
        assertTrue("nor the call type", h.controller.tracked.value.isEmpty())
        assertTrue("the room stays up", h.log.none { it.startsWith("leave") })
        assertTrue("Telecom already lost it", handle.disconnects.isEmpty())

        input(h, TelecomInputs(room = null))
        runCurrent()
        assertTrue("a later room-gone does not need Telecom", handle.disconnects.isEmpty())
    }

    @Test
    fun telecomLosingAHeldCallEndsTheHold() = runTest {
        val h = harness()
        input(h, TelecomInputs(room = DmCallRef("dm-1"), dmName = "Priya", connected = true, othersInRoom = 1))
        assertTrue(h.platform.fireSetInactive("dm-1") == true)
        runCurrent()
        assertTrue("held", h.core.muted && h.core.deafened)

        h.platform.fireGone("dm-1")
        runCurrent()

        assertFalse("nobody else could end the hold", h.core.muted)
        assertFalse(h.core.deafened)
        assertTrue("the room stays up", h.log.none { it.startsWith("leave") })
    }

    @Test
    fun telecomLosingACallHeldDuringItsAnswerLeavesItUnheldOnceJoined() = runTest {
        val h = harness()
        input(h, TelecomInputs(ring = ring()))
        assertTrue(h.platform.fireAnswer("dm-1"))
        runCurrent()
        assertTrue(h.platform.fireSetInactive("dm-1") == true)
        runCurrent()
        h.core.joined(h.controller.joinsHeld(ring()))
        assertTrue(h.core.muted)

        h.platform.fireGone("dm-1")
        runCurrent()
        h.controller.answerEnded(ring(), null)
        runCurrent()

        assertFalse("joined and talking", h.core.muted)
        assertFalse(h.core.deafened)
    }

    @Test
    fun aResumeThatWaitedPastTheCallsEndLeavesTheNextCallsMuteAlone() = runTest {
        val h = harness()
        input(h, TelecomInputs(room = DmCallRef("dm-1"), dmName = "Priya", connected = true, othersInRoom = 1))
        val gate = CompletableDeferred<Unit>()
        h.core.holdGate = gate
        backgroundScope.launch { h.platform.fireSetInactive("dm-1") }
        runCurrent()
        backgroundScope.launch { h.platform.fireSetActive("dm-1") }
        runCurrent()

        input(h, TelecomInputs(room = null))
        runCurrent()
        gate.complete(Unit)
        runCurrent()

        assertTrue("no resume for a call that is over", "resume" !in h.core.log)
    }

    @Test
    fun onHoldNamesTheHeldDmAndClearsOnResumeAndOnCallEnd() = runTest {
        val h = harness()
        input(h, TelecomInputs(room = DmCallRef("dm-1"), connected = true, othersInRoom = 1))
        assertNull(h.controller.onHold.value)

        assertTrue(h.platform.fireSetInactive("dm-1") == true)
        runCurrent()
        assertEquals("dm-1", h.controller.onHold.value?.dmGroupId)

        assertTrue(h.platform.fireSetActive("dm-1") == true)
        runCurrent()
        assertNull(h.controller.onHold.value)

        assertTrue(h.platform.fireSetInactive("dm-1") == true)
        runCurrent()
        assertEquals("dm-1", h.controller.onHold.value?.dmGroupId)
        val resumes = h.core.log.count { it == "resume" }
        input(h, TelecomInputs(room = null))
        assertNull("a call ended while held stops being held", h.controller.onHold.value)
        assertEquals("no resume on a call that is over", resumes, h.core.log.count { it == "resume" })
    }

    @Test
    fun aHoldEmitsItsBeforeMuteStateOnceCoreReturnsIt() = runTest {
        val h = harness()
        input(h, TelecomInputs(room = DmCallRef("dm-1"), connected = true, othersInRoom = 1))
        val gate = CompletableDeferred<Unit>()
        h.core.holdGate = gate
        val seen = mutableListOf<HeldCall?>()
        val collect = backgroundScope.launch { h.controller.onHold.collect { seen += it } }
        runCurrent()

        backgroundScope.launch { assertTrue(h.platform.fireSetInactive("dm-1") == true) }
        runCurrent()
        input(h, TelecomInputs(room = DmCallRef("dm-1"), connected = true, othersInRoom = 1))
        assertEquals(HeldCall("dm-1", null), seen.last())

        gate.complete(Unit)
        runCurrent()
        assertEquals(HeldCall("dm-1", MuteState(false, false)), seen.last())
        collect.cancel()
    }

    @Test
    fun anAnswerEndedWithACauseAddsNoSecondCallWhileTheRoomIsStillThere() = runTest {
        val h = harness()
        val incoming = ring("dm-1")
        input(h, TelecomInputs(ring = incoming))
        assertTrue(h.platform.fireAnswer("dm-1"))
        runCurrent()
        val inCall = TelecomInputs(room = DmCallRef("dm-1"), connected = true, othersInRoom = 1)
        input(h, inCall)
        assertEquals(1, h.platform.adds("dm-1"))

        h.controller.answerEnded(incoming, EndCause.REMOTE)
        runCurrent()
        input(h, inCall.copy(othersInRoom = 2))
        assertEquals("the room is still there: not a new outgoing call", 1, h.platform.adds("dm-1"))

        input(h, TelecomInputs(room = null))
        input(h, inCall)
        assertEquals("calling again is a new call", 2, h.platform.adds("dm-1"))
    }

    @Test
    fun signOutAddsNoSecondCallWhileTheRoomIsStillThere() = runTest {
        val h = harness()
        val inCall = TelecomInputs(room = DmCallRef("dm-1"), dmName = "Priya", connected = true, othersInRoom = 1)
        input(h, inCall)
        assertEquals(1, h.platform.adds("dm-1"))

        h.controller.signOut()
        runCurrent()
        input(h, inCall.copy(othersInRoom = 2))
        assertEquals("the room is still there: not a new outgoing call", 1, h.platform.adds("dm-1"))

        input(h, TelecomInputs(room = null))
        input(h, inCall)
        assertEquals("calling again is a new call", 2, h.platform.adds("dm-1"))
    }

    @Test
    fun aHangUpFromTheHeadsetAddsNoSecondCallWhileTheRoomIsStillThere() = runTest {
        for (incoming in listOf(true, false)) {
            val h = harness()
            val inCall = TelecomInputs(room = DmCallRef("dm-1"), connected = true, othersInRoom = 1)
            if (incoming) {
                input(h, TelecomInputs(ring = ring("dm-1")))
                h.controller.answer("dm-1", video = false)
                runCurrent()
            }
            input(h, inCall)
            assertEquals(1, h.platform.adds("dm-1"))

            h.platform.fireDisconnect("dm-1", EndCause.LOCAL)
            runCurrent()
            // Core is still leaving: someone else's coming or going is not a new call of ours.
            input(h, inCall.copy(othersInRoom = 2))
            assertEquals("incoming=$incoming", 1, h.platform.adds("dm-1"))

            input(h, TelecomInputs(room = null))
            input(h, inCall)
            assertEquals("calling again is a new call", 2, h.platform.adds("dm-1"))
        }
    }

    @Test
    fun theSameCallRingingAgainAfterCoreStoppedItIsAddedAgain() = runTest {
        val h = harness()
        val again = ring("dm-1", startedAtMs = 20_000)
        input(h, TelecomInputs(ring = again))
        input(h, TelecomInputs(ring = null))
        assertEquals(1, h.platform.adds("dm-1"))
        input(h, TelecomInputs(ring = again))
        assertEquals(2, h.platform.adds("dm-1"))

        // Declined here: core's ring is still in the input for a moment, and stays ended.
        h.controller.decline("dm-1")
        runCurrent()
        input(h, TelecomInputs(ring = again))
        assertEquals(2, h.platform.adds("dm-1"))
    }
}
