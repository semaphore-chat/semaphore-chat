// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.telecom

import app.semaphorechat.android.CallRoomRef
import app.semaphorechat.android.DmCallRef
import app.semaphorechat.android.Ring
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** What the app tells Telecom: the inputs built from core's ring and the room, and a call's end. */
class TelecomFeedTest {
    private class World {
        var room: CallRoomRef? = null
        var connected = false
        var others = 0
        var enabled = true
        var mic = true
        val sent = mutableListOf<TelecomInputs>()
        val ended = mutableListOf<String>()
        val feed = TelecomFeed(
            send = { sent += it },
            ended = { ended += it },
            enabled = { enabled },
            micAllowed = { mic },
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
        assertFalse("no microphone: no Telecom ring", input.micAllowed)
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

    @Test
    fun aDmCallThatEndsIsReportedOnceAfterTheInputThatShowsIt() {
        val w = World()
        w.room = DmCallRef("dm-1")
        w.feed.push(null)
        assertTrue(w.ended.isEmpty())
        w.room = null
        w.feed.push(null)
        assertEquals(listOf("dm-1"), w.ended)
        w.feed.push(null)
        assertEquals("not again", listOf("dm-1"), w.ended)
    }

    @Test
    fun movingToAnotherDmEndsTheFirst() {
        val w = World()
        w.room = DmCallRef("dm-1")
        w.feed.push(null)
        w.room = DmCallRef("dm-2")
        w.feed.push(null)
        assertEquals(listOf("dm-1"), w.ended)
    }

    @Test
    fun aVoiceChannelRoomIsNeverAnEndedDmCall() {
        val w = World()
        w.room = app.semaphorechat.android.VoiceRoomRef("c1", "ch1")
        w.feed.push(null)
        w.room = null
        w.feed.push(null)
        assertTrue(w.ended.isEmpty())
        assertNull(w.sent.last().room)
    }
}
