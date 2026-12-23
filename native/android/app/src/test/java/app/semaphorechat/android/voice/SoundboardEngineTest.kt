// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.voice

import app.semaphorechat.android.screens.CallSoundboardText
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.async
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test
import uniffi.semaphore.MediaException

/** The engine's soundboard (#1182): decode once, play, end, and the mute, deafen and leave that stop it. */
@OptIn(ExperimentalCoroutinesApi::class)
class SoundboardEngineTest {
    private class CountingDecoder : SoundboardDecoder {
        var decodes = 0
        var failure: Exception? = null

        override fun decode(bytes: ByteArray): SoundboardClip {
            failure?.let { throw it }
            decodes++
            return SoundboardClip(FloatArray(bytes.size) { 1f }, 48_000)
        }
    }

    private fun TestScope.engine(gateway: FakeRoomGateway, core: FakeCore, decoder: SoundboardDecoder) =
        LiveKitMediaEngine(
            gateway,
            core,
            backgroundScope,
            log = { _, _ -> },
            clock = { 0L },
            decoder = decoder,
            decoding = StandardTestDispatcher(testScheduler),
        )

    private suspend fun refused(block: suspend () -> Unit): String {
        try {
            block()
        } catch (refused: MediaException.Failed) {
            return refused.reason
        }
        fail("the sound should have been refused")
        error("unreachable")
    }

    @Test
    fun aSoundPlaysIsReportedUntilItEndsAndIsDecodedOnce() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        val decoder = CountingDecoder()
        val engine = engine(gateway, core, decoder)
        runCurrent()
        engine.connect("wss://livekit.example", "token", 1u)

        engine.playSoundboard("s1", ByteArray(3))
        assertEquals(1, gateway.soundboardPlays.size)
        assertEquals("s1", core.reports.last().second.local.soundboard)

        gateway.endSoundboard()
        runCurrent()
        assertNull("it played out", core.reports.last().second.local.soundboard)

        engine.playSoundboard("s1", ByteArray(3))
        assertEquals("kept, not decoded again", 1, decoder.decodes)
        assertEquals(2, gateway.soundboardPlays.size)
    }

    @Test
    fun aMuteOrADeafenStopsTheSound() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        val engine = engine(gateway, core, CountingDecoder())
        runCurrent()
        engine.connect("wss://livekit.example", "token", 1u)

        engine.playSoundboard("s1", ByteArray(2))
        engine.setMuted(true)
        runCurrent()
        assertEquals(1, gateway.soundboardStops)
        assertNull(core.reports.last().second.local.soundboard)
        engine.setMuted(false)
        runCurrent()

        engine.playSoundboard("s2", ByteArray(2))
        engine.setDeafened(true)
        runCurrent()
        assertEquals(2, gateway.soundboardStops)
        assertNull(core.reports.last().second.local.soundboard)
    }

    @Test
    fun aStopAndALeaveStopItAndALateEndDoesNothing() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        val engine = engine(gateway, core, CountingDecoder())
        runCurrent()
        engine.connect("wss://livekit.example", "token", 1u)
        engine.playSoundboard("s1", ByteArray(2))
        engine.stopSoundboard()
        runCurrent()
        assertEquals(1, gateway.soundboardStops)
        assertNull(core.reports.last().second.local.soundboard)

        engine.playSoundboard("s2", ByteArray(2))
        engine.disconnect()
        assertEquals(2, gateway.soundboardStops)
        val reports = core.reports.size
        gateway.endSoundboard()
        runCurrent()
        assertEquals("a stopped sound's end reports nothing", reports, core.reports.size)
    }

    @Test
    fun nothingPlaysWhenTheMicCantCarryIt() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        val engine = engine(gateway, core, CountingDecoder())
        runCurrent()
        assertEquals(CallSoundboardText.NOT_IN_CALL, refused { engine.playSoundboard("s1", ByteArray(1)) })
        engine.connect("wss://livekit.example", "token", 1u)

        engine.setMuted(true)
        runCurrent()
        assertEquals(CallSoundboardText.MUTED, refused { engine.playSoundboard("s1", ByteArray(1)) })
        engine.setDeafened(true)
        runCurrent()
        assertEquals(CallSoundboardText.DEAFENED, refused { engine.playSoundboard("s1", ByteArray(1)) })
        engine.setDeafened(false)
        engine.setMuted(false)
        runCurrent()

        gateway.canPublish = false
        assertEquals(CallSoundboardText.CANT_SPEAK, refused { engine.playSoundboard("s1", ByteArray(1)) })
        assertTrue(gateway.soundboardPlays.isEmpty())
    }

    @Test
    fun aFileThatWontDecodeIsRefusedInItsOwnWords() = runTest {
        val gateway = FakeRoomGateway()
        val decoder = CountingDecoder().apply { failure = IllegalArgumentException(CallSoundboardText.UNREADABLE) }
        val engine = engine(gateway, FakeCore(), decoder)
        runCurrent()
        engine.connect("wss://livekit.example", "token", 1u)
        assertEquals(CallSoundboardText.UNREADABLE, refused { engine.playSoundboard("s1", ByteArray(1)) })
        assertTrue(gateway.soundboardPlays.isEmpty())
    }

    @Test
    fun losingTheRightToSpeakStopsTheSound() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        val engine = engine(gateway, core, CountingDecoder())
        runCurrent()
        engine.connect("wss://livekit.example", "token", 1u)
        engine.playSoundboard("s1", ByteArray(2))
        gateway.canPublish = false
        gateway.emit(RoomGateway.Event.LocalPermissionsChanged(RoomGateway.Permissions(false)))
        runCurrent()
        assertEquals(1, gateway.soundboardStops)
        assertNull(core.reports.last().second.local.soundboard)
    }

    @Test
    fun aGrantsSourcesDecideTheMic() {
        assertTrue(RoomGateway.Permissions.of(true, null).canPublishMicrophone)
        assertTrue("no listed sources is every source", RoomGateway.Permissions.of(true, emptyList()).canPublishMicrophone)
        assertTrue(RoomGateway.Permissions.of(true, listOf("CAMERA", "MICROPHONE")).canPublishMicrophone)
        val serverMuted = RoomGateway.Permissions.of(true, listOf("CAMERA", "SCREEN_SHARE", "SCREEN_SHARE_AUDIO"))
        assertTrue("video still goes out", serverMuted.canPublish)
        assertFalse(serverMuted.canPublishMicrophone)
        assertFalse(RoomGateway.Permissions.of(false, emptyList()).canPublishMicrophone)
    }

    @Test
    fun aServerMuteThatKeepsVideoEndsTheSoundForGood() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        val engine = engine(gateway, core, CountingDecoder())
        runCurrent()
        engine.connect("wss://livekit.example", "token", 1u)
        engine.playSoundboard("s1", ByteArray(2))

        // The backend's server mute for a member who may share: canPublish stays, the mic's source goes.
        gateway.canPublishMicrophone = false
        gateway.emit(RoomGateway.Event.LocalPermissionsChanged(RoomGateway.Permissions.of(true, listOf("CAMERA", "SCREEN_SHARE"))))
        runCurrent()
        assertEquals(1, gateway.soundboardStops)
        assertNull(core.reports.last().second.local.soundboard)
        assertEquals(CallSoundboardText.CANT_SPEAK, refused { engine.playSoundboard("s2", ByteArray(1)) })

        // Lifted: nothing comes back on its own.
        gateway.canPublishMicrophone = null
        gateway.emit(RoomGateway.Event.LocalPermissionsChanged(RoomGateway.Permissions.of(true, emptyList())))
        runCurrent()
        assertEquals(1, gateway.soundboardPlays.size)
        assertNull(core.reports.last().second.local.soundboard)
    }

    @Test
    fun decodedSoundsAreKeptByTheirSizeAndForgottenWithTheCall() = runTest {
        val gateway = FakeRoomGateway()
        val decoder = CountingDecoder()
        val engine = engine(gateway, FakeCore(), decoder)
        runCurrent()
        engine.connect("wss://livekit.example", "token", 1u)
        val big = ByteArray(4_000_000)
        engine.playSoundboard("s1", big)
        engine.playSoundboard("s2", big)
        assertEquals(2, decoder.decodes)
        engine.playSoundboard("s2", big)
        assertEquals("the newest is kept", 2, decoder.decodes)
        engine.playSoundboard("s1", big)
        assertEquals("two of them don't fit: the older went", 3, decoder.decodes)

        engine.disconnect()
        engine.connect("wss://livekit.example", "token", 2u)
        engine.playSoundboard("s1", ByteArray(2))
        assertEquals("a new call decodes again", 4, decoder.decodes)
    }

    @Test
    fun ourOwnSoundFollowsTheOutputVolume() = runTest {
        val gateway = FakeRoomGateway()
        val engine = engine(gateway, FakeCore(), CountingDecoder())
        runCurrent()
        engine.connect("wss://livekit.example", "token", 1u)
        engine.setMediaSettings(MediaSettings(outputVolume = 50))
        runCurrent()
        assertEquals(0.5, gateway.playback.soundboardVolume, 1e-9)
    }

    @Test
    fun aSoundTappedInOneCallNeverPlaysIntoTheNext() = runTest {
        val gateway = FakeRoomGateway()
        val engine = engine(gateway, FakeCore(), CountingDecoder())
        runCurrent()
        engine.connect("wss://livekit.example", "token", 1u)
        // The decode waits its turn on its own dispatcher; the call ends and another starts meanwhile.
        val play = async { runCatching { engine.playSoundboard("s1", ByteArray(2)) } }
        launch {
            engine.disconnect()
            engine.connect("wss://livekit.example", "token", 2u)
        }
        runCurrent()
        val failure = play.await().exceptionOrNull()
        assertTrue("refused, not played: $failure", failure is MediaException.Failed)
        assertEquals(CallSoundboardText.NOT_IN_CALL, (failure as MediaException.Failed).reason)
        assertTrue(gateway.soundboardPlays.isEmpty())
    }

    private suspend fun TestScope.joined(gateway: FakeRoomGateway, decoder: SoundboardDecoder = CountingDecoder()): LiveKitMediaEngine {
        val engine = engine(gateway, FakeCore(), decoder)
        runCurrent()
        engine.connect("wss://livekit.example", "token", 1u)
        return engine
    }

    /** One second of a constant sample, so a frame shows the gain. */
    private val second = ByteArray(48_000)

    private suspend fun LiveKitMediaEngine.event(playId: String, who: String = "them", bytes: ByteArray = second) =
        playSoundEvent(playId, who, "file-$playId", bytes, 2_000u)

    @Test
    fun anEventSoundPlaysInThePlayoutOnlyAndEndsByItself() = runTest {
        val gateway = FakeRoomGateway()
        val engine = joined(gateway)
        assertEquals(1_000u, engine.event("p1"))
        assertEquals(1f, gateway.playout()[0])
        advanceTimeBy(500)
        assertTrue("the playout has it: no second copy", gateway.spoken.isEmpty())
        advanceTimeBy(800)
        assertEquals(0f, gateway.playout()[0])
        assertTrue("nothing went into the mic", gateway.soundboardPlays.isEmpty())
    }

    @Test
    fun withNoPlayoutItPlaysOnItsOwnOnceAndNeverInBoth() = runTest {
        val gateway = FakeRoomGateway()
        val engine = joined(gateway)
        engine.event("p1")
        advanceTimeBy(101)
        assertEquals(1, gateway.spoken.size)
        assertEquals("the playout starting late adds nothing", 0f, gateway.playout()[0])
        advanceTimeBy(1_500)
        assertEquals(1, gateway.spoken.size)
        assertFalse("its tail counts from its own start", gateway.spoken.single().stopped)
        advanceTimeBy(200)
        assertTrue(gateway.spoken.single().stopped)
    }

    @Test
    fun soundsOverlapAndOneStopLeavesTheOther() = runTest {
        val gateway = FakeRoomGateway()
        val engine = joined(gateway)
        engine.event("p1")
        engine.event("p2", "other")
        assertEquals(2f, gateway.playout()[0])
        engine.stopSoundEvent("p1")
        runCurrent()
        assertEquals(1f, gateway.playout()[0])
        engine.disconnect()
        assertEquals("leaving stops everything", 0f, gateway.playout()[0])
    }

    @Test
    fun deafenVolumeAndMuteApplyWhileItPlays() = runTest {
        val gateway = FakeRoomGateway()
        val engine = joined(gateway)
        engine.event("p1")
        engine.setDeafened(true)
        runCurrent()
        assertEquals(0f, gateway.playout()[0])
        engine.setDeafened(false)
        engine.setSoundboardVolume(50u)
        engine.setParticipantVolume("them", 50u)
        runCurrent()
        assertEquals(0.25f, gateway.playout()[0])
        engine.setSoundboardMuted("them", true)
        runCurrent()
        assertEquals(0f, gateway.playout()[0])
        engine.setSoundboardMuted("them", false)
        engine.setMediaSettings(MediaSettings(outputVolume = 200))
        runCurrent()
        assertEquals(0.5f, gateway.playout()[0])
    }

    @Test
    fun aStopOrALeaveDuringTheDecodeStartsNothing() = runTest {
        val gateway = FakeRoomGateway()
        var meanwhile: () -> Unit = {}
        // What happens while the decoder works is queued ahead of the engine's resumption.
        val engine = joined(gateway) {
            meanwhile()
            SoundboardClip(floatArrayOf(1f), 48_000)
        }
        meanwhile = { engine.stopSoundEvent("p1") }
        assertNull("stopped", engine.event("p1"))
        meanwhile = { launch(start = CoroutineStart.UNDISPATCHED) { engine.disconnect() } }
        assertNull("left", engine.event("p2"))
        assertEquals(0f, gateway.playout()[0])
        assertTrue(gateway.spoken.isEmpty())
    }

    @Test
    fun aSoundNotReadyInTimeIsDropped() = runTest {
        val gateway = FakeRoomGateway()
        var now = 0L
        val slow = SoundboardDecoder {
            now += 3_000
            SoundboardClip(floatArrayOf(1f), 48_000)
        }
        val engine = LiveKitMediaEngine(
            gateway,
            FakeCore(),
            backgroundScope,
            log = { _, _ -> },
            clock = { now },
            decoder = slow,
            decoding = StandardTestDispatcher(testScheduler),
        )
        runCurrent()
        engine.connect("wss://livekit.example", "token", 1u)
        assertNull(engine.event("p1"))
        assertEquals(0f, gateway.playout()[0])
    }

    @Test
    fun aMutedMicStillPlaysEventsButCantSendTheTrack() = runTest {
        val gateway = FakeRoomGateway()
        val engine = joined(gateway)
        assertTrue(engine.canSendSoundboardTrack())
        engine.setMuted(true)
        runCurrent()
        assertFalse(engine.canSendSoundboardTrack())
        assertEquals(1_000u, engine.event("p1"))
    }

    @Test
    fun theNinthSoundReplacesTheOldest() {
        val sounds = EventSounds(speaker = { _, _ -> error("no track of its own here") })
        repeat(EventSounds.MAX + 1) { sounds.play("p$it", SoundboardClip(floatArrayOf(1f, 1f), 48_000), 1f) }
        val frame = FloatArray(1)
        sounds.mix(frame, 1, 48_000)
        assertEquals(EventSounds.MAX.toFloat(), frame[0])
    }

    @Test
    fun theSoundboardVolumeReachesTheLegacyTracks() = runTest {
        val gateway = FakeRoomGateway()
        val engine = joined(gateway)
        engine.setSoundboardVolume(40u)
        engine.setSoundboardMuted("loud", true)
        runCurrent()
        assertEquals(0.4, gateway.playback.volume("them", screenShareAudio = false, soundboard = true), 1e-9)
        assertEquals(0.0, gateway.playback.volume("loud", screenShareAudio = false, soundboard = true), 1e-9)
        assertEquals(1.0, gateway.playback.volume("loud", screenShareAudio = false), 1e-9)
        assertEquals(0.4, gateway.playback.soundboardVolume, 1e-9)
    }

    @Test
    fun aSoundThePlayoutLeftResumesWhereItShouldBeOrHasEnded() {
        var now = 0L
        val sounds = EventSounds({ now }, speaker = { _, _ -> error("no track of its own here") })
        // Two seconds at 1 kHz, each sample its own place.
        sounds.play("p1", SoundboardClip(FloatArray(2_000) { it.toFloat() }, 1_000), 1f)
        fun frame() = FloatArray(10).also { sounds.mix(it, it.size, 1_000) }
        assertEquals(0f, frame()[0])
        // A burst of frames ahead of the clock, or a little behind it, plays on in order.
        now += 200
        assertEquals(10f, frame()[0])
        now += 800
        assertEquals("where it should be by now", 1_000f, frame()[0])
        now += 5_000
        assertEquals("over", 0f, frame()[5])
    }

    @Test
    fun aSoundboardTrackFollowsTheSoundboardsVolumeAndMute() = runTest {
        val gateway = FakeRoomGateway()
        val engine = joined(gateway)
        val board = gateway.subscribe("them", soundboard = true)
        val voice = gateway.subscribe("them")
        engine.setSoundboardVolume(40u)
        engine.setParticipantVolume("them", 50u)
        runCurrent()
        assertEquals(0.2, board.volume, 1e-9)
        assertEquals(0.5, voice.volume, 1e-9)
        engine.setSoundboardMuted("them", true)
        runCurrent()
        assertEquals(0.0, board.volume, 1e-9)
        assertEquals(0.5, voice.volume, 1e-9)
    }
}
