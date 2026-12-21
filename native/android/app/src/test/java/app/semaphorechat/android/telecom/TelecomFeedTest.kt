// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.telecom

import app.semaphorechat.android.CallRoomRef
import app.semaphorechat.android.DmCallRef
import app.semaphorechat.android.Ring
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** What the app tells Telecom: the inputs built from core's ring and the room. */
class TelecomFeedTest {
    private class World {
        var room: CallRoomRef? = null
        var connected = false
        var others = 0
        var enabled = true
        var mic = true
        val sent = mutableListOf<TelecomInputs>()
        val feed = TelecomFeed(
            send = { sent += it },
            enabled = { enabled },
            answerable = { mic },
            room = { room },
            connected = { connected },
            others = { others },
        )
    }

    private fun ring(dm: String = "dm-1") = Ring(dm, "Priya", "u", "Priya", false, 0, 30_000)

    @Test
    fun theInputsCarryTheRingTheRoomAndWhetherTelecomMayBeUsed() {
        val w = World().apply { room = DmCallRef("dm-2"); connected = true; others = 2; mic = false }
        w.feed.push(ring("dm-1"))
        val input = w.sent.single()
        assertEquals("dm-1", input.ring?.dmGroupId)
        assertEquals(DmCallRef("dm-2"), input.room)
        assertTrue(input.connected)
        assertEquals(2, input.othersInRoom)
        assertTrue(input.enabled)
        assertFalse("no microphone: no Telecom ring", input.answerable)
    }

    @Test
    fun onlyIncomingCallsGoThroughTelecomForNow() {
        val w = World()
        w.feed.push(null)
        assertFalse(w.sent.single().outgoing)
    }

    @Test
    fun registrationOffMeansDisabled() {
        val w = World().apply { enabled = false }
        w.feed.push(ring())
        assertFalse(w.sent.single().enabled)
    }
}
