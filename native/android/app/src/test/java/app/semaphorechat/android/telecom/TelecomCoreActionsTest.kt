// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.telecom

import app.semaphorechat.android.Ring
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** The decisions of [TelecomCoreActions]: where a system answer goes, what a hold remembers. */
class TelecomCoreActionsTest {
    @After
    fun clean() = AnsweringCalls.clear()

    private fun ring(dm: String = "dm-1") = Ring(dm, "Priya", "u", "Priya", false, 0, 30_000)

    @Test
    fun aVisibleAppJoinsInItAndAHiddenOneOpensTheAnsweringScreen() {
        assertEquals(AnsweringPlan.JoinInApp, answeringPlan(appVisible = true))
        assertEquals(AnsweringPlan.OpenScreen, answeringPlan(appVisible = false))
    }

    @Test
    fun anOpenRingScreenAnswersInItUnlessTheAppIsVisible() {
        assertEquals(AnsweringPlan.MoveRingScreen, answeringPlan(appVisible = false, ringScreenOpen = true))
        assertEquals(AnsweringPlan.JoinInApp, answeringPlan(appVisible = true, ringScreenOpen = true))
    }

    @Test
    fun aHoldGivesBackExactlyWhatItTook() {
        val memory = HoldMemory()
        memory.hold(muted = true, deafened = false)
        assertEquals(true to false, memory.release())
        assertNull("once", memory.release())
    }

    @Test
    fun aSecondHoldKeepsTheFirstState() {
        val memory = HoldMemory()
        memory.hold(muted = false, deafened = false)
        memory.hold(muted = true, deafened = true)
        assertEquals(false to false, memory.release())
    }

    @Test
    fun releasingWithoutAHoldRestoresNothing() {
        assertNull(HoldMemory().release())
    }

    @Test
    fun anAnswerRequestIsClaimedByOneScreenOnly() {
        AnsweringCalls.begin(ring(), video = false)
        assertTrue(AnsweringCalls.claim("dm-1"))
        assertFalse(AnsweringCalls.claim("dm-1"))
        assertFalse("no request, no claim", AnsweringCalls.claim("dm-2"))
    }

    @Test
    fun aSecondBeginKeepsTheClaim() {
        AnsweringCalls.begin(ring(), video = false)
        assertTrue(AnsweringCalls.claim("dm-1"))
        AnsweringCalls.begin(ring(), video = true)
        assertFalse(AnsweringCalls.claim("dm-1"))
        assertEquals(false, AnsweringCalls.requests.value["dm-1"]?.video)
    }

    @Test
    fun anEndedRequestIsGone() {
        AnsweringCalls.begin(ring(), video = false)
        AnsweringCalls.end("dm-1")
        assertTrue(AnsweringCalls.requests.value.isEmpty())
    }
}
