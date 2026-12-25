// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import app.semaphorechat.android.kit.voice.AudioOutputKind
import app.semaphorechat.android.kit.voice.AudioOutputOption
import app.semaphorechat.android.kit.voice.GridBucket
import app.semaphorechat.android.kit.voice.VoiceBadge
import app.semaphorechat.android.kit.voice.VoiceParticipant
import app.semaphorechat.android.kit.voice.badges
import app.semaphorechat.android.kit.voice.callTiles
import app.semaphorechat.android.kit.voice.description
import app.semaphorechat.android.kit.voice.gridBucket
import app.semaphorechat.android.kit.voice.label
import app.semaphorechat.android.kit.voice.shownName
import app.semaphorechat.android.kit.voice.CallTile
import app.semaphorechat.android.kit.voice.VideoTileRequest
import app.semaphorechat.android.kit.voice.callTiles
import app.semaphorechat.android.kit.voice.screenName
import app.semaphorechat.android.kit.voice.shareTileAction
import app.semaphorechat.android.kit.voice.tileDemand
import app.semaphorechat.android.kit.voice.offersCameraWatch
import app.semaphorechat.android.kit.voice.offersScreenWatch
import org.junit.Test
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.assertFalse

class VoiceModelsTest {
    private val me = VoiceParticipant("u-me", "Me", self = true, screenTrack = "s-me")
    private val sam = VoiceParticipant("u-sam", "Sam", cameraTrack = "c-sam", screenTrack = "s-sam")
    private val noor = VoiceParticipant("u-noor", "Noor")

    @Test
    fun sharesComeFirstAndNeverYourOwn() {
        assertEquals(
            listOf("screen:u-sam", "person:u-me", "person:u-sam", "person:u-noor"),
            callTiles(listOf(me, sam, noor)).map { it.key },
        )
        assertEquals("the bucket counts the share tiles too", GridBucket.Few, gridBucket(callTiles(listOf(me, sam, noor)).size))
    }

    @Test
    fun onlySomeoneElsesWatchedStreamsAreDemanded() {
        val watched = sam.copy(cameraWatched = true, screenWatched = true)
        assertEquals(VideoTileRequest("s-sam", 100, 50, focused = true), tileDemand(CallTile.Screen(watched), 100, 50, focused = true))
        assertEquals(VideoTileRequest("c-sam", 10, 10), tileDemand(CallTile.Person(watched), 10, 10))
        assertNull("an avatar demands nothing", tileDemand(CallTile.Person(noor), 10, 10))
        assertNull("a share not watched is not demanded", tileDemand(CallTile.Screen(sam), 100, 50, focused = true))
        assertNull("a camera not watched is not demanded", tileDemand(CallTile.Person(sam), 10, 10))
        val myCamera = VoiceParticipant("u-me", "Me", self = true, cameraTrack = "c-me")
        assertEquals("our own camera needs no Watch", VideoTileRequest("c-me", 10, 10), tileDemand(CallTile.Person(myCamera), 10, 10))
    }

    @Test
    fun onlySomeoneElsesUnwatchedStreamsOfferWatch() {
        assertTrue(sam.offersCameraWatch())
        assertTrue(sam.offersScreenWatch())
        assertFalse(sam.copy(cameraWatched = true).offersCameraWatch())
        assertFalse(sam.copy(screenWatched = true).offersScreenWatch())
        assertFalse("nothing to watch", noor.offersCameraWatch() || noor.offersScreenWatch())
        assertFalse("never your own", me.offersScreenWatch())
    }

    @Test
    fun shareTilesSayWhoseScreenItIs() {
        assertEquals("Sam's screen", sam.screenName())
        assertEquals("View large", shareTileAction(focused = false))
        assertEquals("Back to all tiles", shareTileAction(focused = true))
    }

    @Test
    fun theStatusLineSaysWhoIsLive() {
        val call = VoiceCallModel("Lounge", CallStatus.Connected, listOf(me, noor))
        assertEquals("our own share is not news", "Connected", callBarStatus(call))
        val one = call.copy(participants = listOf(me, sam, noor))
        assertEquals("Live: Sam", callBarStatus(one))
        assertEquals("Live: Sam", voiceStatusLine(one))
        val two = call.copy(participants = listOf(sam, sam.copy(id = "u-amy", name = "Amy")))
        assertEquals("Live: 2 people", callBarStatus(two))
        // A call in trouble says that instead.
        assertEquals("Reconnecting voice (2)…", callBarStatus(one.copy(status = CallStatus.Reconnecting, reconnectAttempt = 2)))
        assertEquals("Deafened · your mic is on", voiceStatusLine(one.copy(deafened = true)))
        assertEquals("On hold", voiceStatusLine(one.copy(onHold = true)))
        assertEquals("Sam, live", sam.description())
    }

    @Test
    fun statusText() {
        assertEquals("Connecting…", callStatusLine(CallStatus.Connecting, null))
        assertEquals("Connected", callStatusLine(CallStatus.Connected, null))
        assertEquals("Disconnected", callStatusLine(CallStatus.Disconnected, null))
    }

    @Test
    fun reconnectingCountsTheAttempt() {
        assertEquals("Reconnecting voice (3)…", callStatusLine(CallStatus.Reconnecting, 3))
        assertEquals("Reconnecting voice (1)…", callStatusLine(CallStatus.Reconnecting, null))
        assertEquals("Reconnecting voice (1)…", callStatusLine(CallStatus.Reconnecting, 0))
        // The attempt only matters while reconnecting.
        assertEquals("Connected", callStatusLine(CallStatus.Connected, 5))
    }

    @Test
    fun busyWhileConnectingOrReconnecting() {
        assertEquals(
            listOf(false, true, false, true),
            listOf(CallStatus.Disconnected, CallStatus.Connecting, CallStatus.Connected, CallStatus.Reconnecting).map { it.busy() },
        )
    }

    @Test
    fun speakingNamesInRoomOrderWithYouForYourself() {
        val people = listOf(
            VoiceParticipant("a", "Priya", speaking = true),
            VoiceParticipant("b", "Sam"),
            VoiceParticipant("c", "Noor", self = true, speaking = true),
        )
        assertEquals(listOf("Priya", "You"), speakingNames(people))
        assertEquals(emptyList<String>(), speakingNames(emptyList()))
    }

    @Test
    fun mutingSomeoneForYourselfIsItsOwnMarkAndComesLast() {
        val person = VoiceParticipant("x", "X", serverMuted = true, deafened = true, volumePercent = 0)
        assertEquals(listOf(VoiceBadge.ServerMuted, VoiceBadge.Deafened, VoiceBadge.MutedForYou), person.badges())
        assertEquals("X, muted by a moderator, deafened, muted for you", person.description())
        assertEquals(listOf(VoiceBadge.Muted, VoiceBadge.MutedForYou), VoiceParticipant("x", "X", muted = true, volumePercent = 0).badges())
        // Quiet is not muted, and nobody mutes themselves for themselves.
        assertEquals(emptyList<VoiceBadge>(), VoiceParticipant("x", "X", volumePercent = 1).badges())
        assertEquals(emptyList<VoiceBadge>(), VoiceParticipant("x", "X", self = true, volumePercent = 0).badges())
    }

    @Test
    fun onlySharingLeavesOutTheAvatarsUnlessThatLeavesNothing() {
        fun keys(vararg people: VoiceParticipant) = callTiles(people.toList(), onlySharing = true).map { it.key }
        val me = VoiceParticipant("me", "Me", self = true)
        val avatar = VoiceParticipant("a", "A")
        val camera = VoiceParticipant("c", "C", cameraTrack = "cam")
        val watched = camera.copy(id = "w", cameraWatched = true)
        val sharer = VoiceParticipant("s", "S", screenTrack = "screen")
        // A camera or share not watched yet counts, as desktop's placeholder tiles do.
        assertEquals(listOf("screen:s", "person:c", "person:w"), keys(me, avatar, camera, watched, sharer))
        assertEquals(listOf("person:me"), keys(me.copy(cameraTrack = "cam-me"), avatar))
        // Nobody sends video: everyone shows.
        assertEquals(listOf("person:me", "person:a"), keys(me, avatar))
        assertEquals(5, callTiles(listOf(me, avatar, camera, sharer)).size)
    }

    @Test
    fun badgesMostImportantFirst() {
        fun badges(server: Boolean = false, deaf: Boolean = false, muted: Boolean = false) =
            VoiceParticipant("x", "X", muted = muted, deafened = deaf, serverMuted = server).badges()
        assertEquals(emptyList<VoiceBadge>(), badges())
        assertEquals(listOf(VoiceBadge.Muted), badges(muted = true))
        assertEquals(listOf(VoiceBadge.Deafened), badges(deaf = true))
        // Deafened replaces muted.
        assertEquals(listOf(VoiceBadge.Deafened), badges(deaf = true, muted = true))
        assertEquals(listOf(VoiceBadge.ServerMuted), badges(server = true))
        // A server mute is the mic-off mark already: no second badge.
        assertEquals(listOf(VoiceBadge.ServerMuted), badges(server = true, muted = true))
        assertEquals(listOf(VoiceBadge.ServerMuted, VoiceBadge.Deafened), badges(server = true, deaf = true, muted = true))
    }

    @Test
    fun micIsOffForYourMuteOrAModeratorsNotForDeafening() {
        fun call(muted: Boolean = false, deafened: Boolean = false, serverMuted: Boolean = false) =
            VoiceCallModel("Lounge", CallStatus.Connected, emptyList(), muted = muted, deafened = deafened, serverMuted = serverMuted)

        assertEquals(false, micOff(call()))
        assertEquals(false, micOff(call(deafened = true)))
        assertEquals(true, micOff(call(muted = true)))
        assertEquals(true, micOff(call(serverMuted = true)))
        assertEquals(true, micOff(call(deafened = true, muted = true)))

        assertEquals("Mute", micButtonLabel(call()))
        assertEquals("Mute", micButtonLabel(call(deafened = true)))
        assertEquals("Unmute", micButtonLabel(call(muted = true)))
        assertEquals("Unmute", micButtonLabel(call(deafened = true, muted = true)))
        assertEquals("Muted by a moderator", micButtonLabel(call(serverMuted = true)))

        assertEquals("Deafened · your mic is on", voiceStatusLine(call(deafened = true)))
        assertEquals("Connected", voiceStatusLine(call(deafened = true, muted = true)))
        assertEquals("Connected", voiceStatusLine(call(deafened = true, serverMuted = true)))
        assertEquals("Connected", voiceStatusLine(call()))
        assertEquals("Connecting…", voiceStatusLine(call(deafened = true).copy(status = CallStatus.Connecting)))
    }

    @Test
    fun aCallWithoutTheMicPermissionOffersToAllowIt() {
        val listening = VoiceCallModel("Lounge", CallStatus.Connected, emptyList(), muted = true, micAllowed = false)
        assertEquals("Allow the microphone to speak", micButtonLabel(listening))
        assertEquals("a moderator's mute still wins", "Muted by a moderator", micButtonLabel(listening.copy(serverMuted = true)))
        assertEquals("Unmute", micButtonLabel(listening.copy(micAllowed = true)))
    }

    @Test
    fun theTalkButtonSaysWhatTheMicIsDoing() {
        fun call(
            held: Boolean = false,
            muted: Boolean = false,
            serverMuted: Boolean = false,
            micAllowed: Boolean = true,
            status: CallStatus = CallStatus.Connected,
        ) = VoiceCallModel(
            "Lounge",
            status,
            emptyList(),
            muted = muted,
            serverMuted = serverMuted,
            micAllowed = micAllowed,
            pushToTalk = true,
            pushToTalkHeld = held,
        )

        assertEquals("Hold to talk", pushToTalkButtonLabel(call()))
        assertEquals("Hold", pushToTalkCaption(call()))
        assertEquals("Not talking", pushToTalkButtonState(call()))
        assertEquals(true, pushToTalkButtonEnabled(call()))
        assertEquals(true, pushToTalkCanHold(call()))

        assertEquals("Talking", pushToTalkButtonLabel(call(held = true)))
        assertEquals("Talking", pushToTalkCaption(call(held = true)))
        assertEquals("Talking", pushToTalkButtonState(call(held = true)))

        // Muted stays muted, but a tap can unmute: the talk button becomes the mute button.
        assertEquals("Unmute", pushToTalkButtonLabel(call(held = true, muted = true)))
        assertEquals("Muted", pushToTalkCaption(call(held = true, muted = true)))
        assertEquals("Muted", pushToTalkButtonState(call(held = true, muted = true)))
        assertEquals(false, pushToTalkCanHold(call(muted = true)))
        assertEquals("a muted button can still be tapped", true, pushToTalkButtonEnabled(call(muted = true)))

        // Without the mic permission a tap asks for it.
        assertEquals(MIC_PERMISSION_LABEL, pushToTalkButtonLabel(call(micAllowed = false)))
        assertEquals(false, pushToTalkCanHold(call(micAllowed = false)))
        assertEquals(true, pushToTalkButtonEnabled(call(micAllowed = false)))

        // A moderator's mute cannot be lifted from here: the button stays disabled.
        assertEquals("Muted by a moderator", pushToTalkButtonLabel(call(serverMuted = true)))
        assertEquals("Muted by a moderator", pushToTalkButtonState(call(serverMuted = true)))
        assertEquals(false, pushToTalkButtonEnabled(call(serverMuted = true)))

        assertEquals(false, pushToTalkButtonEnabled(call(status = CallStatus.Connecting)))
    }

    @Test
    fun descriptionSaysEverythingTrue() {
        assertEquals("Priya", VoiceParticipant("a", "Priya").description())
        assertEquals("You, speaking", VoiceParticipant("a", "Priya", self = true, speaking = true).description())
        assertEquals(
            "Sam, muted by a moderator, deafened",
            VoiceParticipant("b", "Sam", deafened = true, muted = true, serverMuted = true).description(),
        )
        assertEquals("You", VoiceParticipant("a", "Priya", self = true).shownName())
    }

    @Test
    fun gridBuckets() {
        assertEquals(GridBucket.Solo, gridBucket(0))
        assertEquals(GridBucket.Solo, gridBucket(1))
        assertEquals(GridBucket.Duo, gridBucket(2))
        assertEquals(GridBucket.Few, gridBucket(3))
        assertEquals(GridBucket.Few, gridBucket(4))
        assertEquals(GridBucket.Many, gridBucket(5))
        assertEquals(GridBucket.Many, gridBucket(8))
        assertEquals(GridBucket.Crowd, gridBucket(9))
        assertEquals(GridBucket.Crowd, gridBucket(12))
        assertEquals(GridBucket.Crowd, gridBucket(50))
        assertEquals(listOf(1, 1, 2, 2, 3), GridBucket.entries.map { it.columns })
    }

    @Test
    fun hereLines() {
        assertEquals("Nobody's here yet", hereLine(0))
        assertEquals("1 here", hereLine(1))
        assertEquals("12 here", hereLine(12))
        assertNull(prejoinCountLine(null))
        assertEquals("Nobody's here yet", prejoinCountLine(emptyList()))
        assertEquals("1 person here", prejoinCountLine(listOf(PrejoinPerson("a", "A"))))
        assertEquals("2 people here", prejoinCountLine(listOf(PrejoinPerson("a", "A"), PrejoinPerson("b", "B"))))
    }

    @Test
    fun joinButtonsFollowTheModeAndTheMic() {
        assertEquals(
            listOf("Join voice" to false, "Join muted" to true),
            joinActions(JoinMode.Full, micDenied = false).map { it.label to it.muted },
        )
        assertEquals(listOf("Join to listen" to true), joinActions(JoinMode.Full, micDenied = true).map { it.label to it.muted })
        assertEquals(listOf("Join to listen" to true), joinActions(JoinMode.ListenOnly, micDenied = false).map { it.label to it.muted })
        assertEquals(emptyList<JoinAction>(), joinActions(JoinMode.None, micDenied = false))
        assertEquals(emptyList<JoinAction>(), joinActions(JoinMode.None, micDenied = true))
    }

    @Test
    fun prejoinNotes() {
        val base = PrejoinModel("Lounge", emptyList(), JoinMode.Full)
        assertNull(prejoinNote(base))
        assertEquals(
            "You can listen, but you can't speak until 6:12 PM",
            prejoinNote(base.copy(mode = JoinMode.ListenOnly, timedOutUntil = "6:12 PM")),
        )
        assertEquals("You can listen but not speak here", prejoinNote(base.copy(mode = JoinMode.ListenOnly)))
        assertNull("the mic-off line is an alert with an action now", prejoinNote(base.copy(micDenied = true)))
        assertNull(prejoinNote(base.copy(mode = JoinMode.None, micDenied = true)))
        assertEquals(true, showMicSettingsAlert(base.copy(micDenied = true)))
        assertEquals(false, showMicSettingsAlert(base))
        assertEquals("a room that only listens has nothing to allow", false, showMicSettingsAlert(base.copy(mode = JoinMode.ListenOnly, micDenied = true)))
        assertEquals(false, showMicSettingsAlert(base.copy(mode = JoinMode.None, micDenied = true)))
        assertEquals("You're in “Gaming”. Joining moves you here.", elsewhereNote("Gaming"))
    }

    @Test
    fun outputLabels() {
        assertEquals("Speaker", AudioOutputOption("s", AudioOutputKind.Speaker).label())
        assertEquals("Earpiece", AudioOutputOption("e", AudioOutputKind.Earpiece).label())
        assertEquals("Wired headset", AudioOutputOption("w", AudioOutputKind.Wired).label())
        assertEquals("Bluetooth", AudioOutputOption("b", AudioOutputKind.Bluetooth, " ").label())
        assertEquals("Galaxy Buds", AudioOutputOption("b", AudioOutputKind.Bluetooth, "Galaxy Buds").label())
    }
}
