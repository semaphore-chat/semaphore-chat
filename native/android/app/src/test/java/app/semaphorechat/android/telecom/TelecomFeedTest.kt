// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.telecom

import app.semaphorechat.android.CallRoomRef
import app.semaphorechat.android.DmCallRef
import app.semaphorechat.android.Ring
import app.semaphorechat.android.VoiceRoomRef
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
        var name = ""
        var video = false
        val sent = mutableListOf<TelecomInputs>()
        val feed = TelecomFeed(
            send = { sent += it },
            enabled = { enabled },
            answerable = { mic },
            room = { room },
            connected = { connected },
            others = { others },
            dmName = { name },
            dmVideo = { video },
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
    fun aDmRoomWeJoinedCarriesItsNameVideoAndOutgoingFlag() {
        val w = World().apply {
            room = DmCallRef("dm-2")
            name = "Priya"
            video = true
        }
        w.feed.push(null)
        val input = w.sent.single()
        assertEquals(DmCallRef("dm-2"), input.room)
        assertTrue(input.outgoing)
        assertEquals("Priya", input.dmName)
        assertTrue(input.dmVideo)
    }

    @Test
    fun aChannelRoomIsSentAsAChannelAndNotAsADm() {
        val w = World().apply { room = VoiceRoomRef("c-couch", "vc-squad") }
        w.feed.push(null)
        val input = w.sent.single()
        assertEquals(VoiceRoomRef("c-couch", "vc-squad"), input.room)
        assertTrue(input.outgoing)
        assertFalse(input.dmVideo)
    }

    @Test
    fun aChangedNumberOfOthersIsPushedAgain() {
        val w = World()
        w.feed.push(null)
        w.others = 1
        w.feed.push(null)
        assertEquals(listOf(0, 1), w.sent.map { it.othersInRoom })
    }

    @Test
    fun registrationOffMeansDisabled() {
        val w = World().apply { enabled = false }
        w.feed.push(ring())
        assertFalse(w.sent.single().enabled)
    }
}
