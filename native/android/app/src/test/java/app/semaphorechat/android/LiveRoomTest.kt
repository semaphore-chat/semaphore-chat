// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import app.semaphorechat.android.screens.PersonItem
import app.semaphorechat.android.kit.voice.VoiceParticipant
import app.semaphorechat.android.screens.CallStatus
import app.semaphorechat.android.screens.CommunityChannels
import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.VoiceCallModel
import app.semaphorechat.android.screens.VoiceRoomItem
import org.junit.Assert.assertEquals
import org.junit.Assert.assertSame
import org.junit.Test

/** Who is live on the community home's card: only in the room you are in, only other people. */
class LiveRoomTest {
    private val channels: Load<CommunityChannels> =
        Load.Ready(CommunityChannels(emptyList(), listOf(VoiceRoomItem("lounge", "Lounge"), VoiceRoomItem("afk", "AFK"))))

    private fun call(vararg people: VoiceParticipant) = VoiceCallModel("Lounge", CallStatus.Connected, people.toList())

    private val me = VoiceParticipant("me", "Me", self = true, screenTrack = "s-me")
    private val sam = VoiceParticipant("sam", "Sam", screenTrack = "s-sam", picture = "p-sam")

    private fun live(result: Load<CommunityChannels>) =
        (result as Load.Ready).value.voice.associate { room -> room.id to room.live.map { it.id } }

    @Test
    fun theRoomYouAreInNamesWhoIsSharingAndNeverYou() {
        val result = withLive(channels, VoiceRoomRef("c", "lounge"), call(me, sam, VoiceParticipant("noor", "Noor")))
        assertEquals(mapOf("lounge" to listOf("sam"), "afk" to emptyList()), live(result))
        assertEquals("p-sam", (result as Load.Ready).value.voice.first().live.single().avatarFileId)
    }

    @Test
    fun noCallADmCallOrNoShareLeavesTheCardsAlone() {
        assertSame(channels, withLive(channels, null, null))
        assertSame(channels, withLive(channels, DmCallRef("lounge"), call(sam)))
        assertSame(channels, withLive(channels, VoiceRoomRef("c", "lounge"), call(me)))
        assertSame(Load.Loading, withLive(Load.Loading, VoiceRoomRef("c", "lounge"), call(sam)))
    }

    @Test
    fun theRoomYouAreInShowsWhoIsTalkingMutedAndDeafened() {
        val listed: Load<CommunityChannels> = Load.Ready(
            CommunityChannels(
                emptyList(),
                listOf(
                    VoiceRoomItem("lounge", "Lounge", listOf(PersonItem("me", "Me"), PersonItem("sam", "Sam"))),
                    VoiceRoomItem("afk", "AFK", listOf(PersonItem("noor", "Noor", serverMuted = true))),
                ),
            ),
        )
        val call = call(me.copy(screenTrack = null, muted = true, deafened = true), sam.copy(screenTrack = null, speaking = true))
        val rooms = (withLive(listed, VoiceRoomRef("c", "lounge"), call) as Load.Ready).value.voice
        assertEquals(
            listOf(PersonItem("me", "Me", muted = true, deafened = true), PersonItem("sam", "Sam", speaking = true)),
            rooms.first().people,
        )
        assertEquals("another room keeps what presence says", listOf(PersonItem("noor", "Noor", serverMuted = true)), rooms[1].people)
    }
}
