// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.voice

import kotlinx.coroutines.withContext
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test
import io.livekit.android.room.track.TrackException
import uniffi.semaphore.MediaException
import uniffi.semaphore.MediaStatus
import uniffi.semaphore.ScreenShareRequest
import uniffi.semaphore.ShareResolution
import uniffi.semaphore.ShareStarted
import uniffi.semaphore.ShareTracks
import uniffi.semaphore.VideoDemand
import uniffi.semaphore.WatchKind
import uniffi.semaphore.WatchedStream

/**
 * The engine's rules, over [FakeRoomGateway]: what it publishes, what deafen does, the volumes
 * that arrive late, the reports core gets, and the rejoin of a dropped call.
 */
@OptIn(ExperimentalCoroutinesApi::class)
class LiveKitMediaEngineTest {
    /** [VoiceLog] that keeps what the engine reported, so a test can assert it. */
    private class RecordingLog : VoiceLog {
        val messages = mutableListOf<String>()
        val errors = mutableListOf<Throwable>()

        override fun error(message: String, error: Throwable) {
            messages += message
            errors += error
        }
    }

    private fun kotlinx.coroutines.test.TestScope.newEngine(
        gateway: FakeRoomGateway,
        core: FakeCore,
        log: VoiceLog = RecordingLog(),
    ) = LiveKitMediaEngine(gateway, core, backgroundScope, log)

    @Test
    fun connectPublishesMicUnlessMuted() = runTest {
        val gateway = FakeRoomGateway()
        val engine = newEngine(gateway, FakeCore())
        runCurrent()
        engine.connect("wss://livekit.example", "token", 1u)
        assertEquals(listOf(true), gateway.mic)
        assertEquals("wss://livekit.example", gateway.connects.single().first)

        val muted = FakeRoomGateway()
        val quiet = newEngine(muted, FakeCore())
        runCurrent()
        quiet.setMuted(true)
        runCurrent()
        quiet.connect("wss://livekit.example", "token", 2u)
        assertEquals("muted before the call: never published", listOf(false), muted.mic)

        val forbidden = FakeRoomGateway().apply { canPublish = false }
        val blocked = newEngine(forbidden, FakeCore())
        runCurrent()
        blocked.connect("wss://livekit.example", "token", 3u)
        assertEquals("no SPEAK permission: never published", listOf(false), forbidden.mic)
    }

    @Test
    fun connectFailsBeforeConnectedIsAnError() = runTest {
        val gateway = FakeRoomGateway().apply { failConnects = 1 }
        val core = FakeCore()
        val engine = newEngine(gateway, core)
        runCurrent()
        try {
            engine.connect("wss://livekit.example", "token", 1u)
            fail("connect should have failed")
        } catch (error: MediaException.Failed) {
            assertEquals("the room refused", error.reason)
        }
        assertTrue(core.reports.none { it.second.status == MediaStatus.Connected })
        assertEquals("the half-open room is left", 1, gateway.disconnects)
    }

    @Test
    fun deafenMutesMicAndRemoteAudio() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        val engine = newEngine(gateway, core)
        runCurrent()
        engine.connect("wss://livekit.example", "token", 1u)
        val track = gateway.subscribe("bob")
        runCurrent()

        engine.setDeafened(true)
        runCurrent()

        assertEquals(listOf(true, false), gateway.mic)
        assertFalse(track.enabled)
        val report = core.reports.last().second
        assertEquals(true, report.muted)
        assertEquals(true, report.deafened)
    }

    @Test
    fun undeafenRestoresMic() = runTest {
        val gateway = FakeRoomGateway()
        val engine = newEngine(gateway, FakeCore())
        runCurrent()
        engine.connect("wss://livekit.example", "token", 1u)
        val track = gateway.subscribe("bob")
        runCurrent()

        engine.setDeafened(true)
        runCurrent()
        engine.setDeafened(false)
        runCurrent()

        assertEquals(listOf(true, false, true), gateway.mic)
        assertTrue(track.enabled)
    }

    @Test
    fun deafenAppliesToLateTracks() = runTest {
        val gateway = FakeRoomGateway()
        val engine = newEngine(gateway, FakeCore())
        runCurrent()
        engine.connect("wss://livekit.example", "token", 1u)
        engine.setDeafened(true)
        runCurrent()

        val late = gateway.subscribe("bob")
        runCurrent()

        assertFalse(late.enabled)
    }

    @Test
    fun aSignOutClearsTheVolumesTheAccountSet() = runTest {
        val gateway = FakeRoomGateway()
        val engine = newEngine(gateway, FakeCore())
        runCurrent()
        engine.connect("wss://livekit.example", "token", 1u)
        engine.setParticipantVolume("bob", 0u)
        engine.setScreenShareVolume("bob", 0u)
        runCurrent()
        val before = gateway.subscribe("bob")
        val beforeShare = gateway.subscribe("bob", screenShareAudio = true)
        runCurrent()
        assertEquals(0.0, before.volume, 0.0001)

        engine.sessionEnded()
        runCurrent()
        assertEquals("a track already playing goes back to full", 1.0, before.volume, 0.0001)
        assertEquals(1.0, beforeShare.volume, 0.0001)

        val late = gateway.subscribe("bob")
        val lateShare = gateway.subscribe("bob", screenShareAudio = true)
        runCurrent()
        assertEquals("the next account hears bob at the default", 1.0, late.volume, 0.0001)
        assertEquals(1.0, lateShare.volume, 0.0001)
    }

    @Test
    fun volumeAppliesToLateTracks() = runTest {
        val gateway = FakeRoomGateway()
        val engine = newEngine(gateway, FakeCore())
        runCurrent()
        engine.connect("wss://livekit.example", "token", 1u)
        engine.setParticipantVolume("bob", 25u)
        engine.setScreenShareVolume("bob", 50u)
        runCurrent()

        val mic = gateway.subscribe("bob")
        val share = gateway.subscribe("bob", screenShareAudio = true)
        runCurrent()

        assertEquals(0.25, mic.volume, 0.0001)
        assertEquals(0.5, share.volume, 0.0001)

        engine.setParticipantVolume("bob", 200u)
        runCurrent()
        assertEquals(2.0, mic.volume, 0.0001)
        assertEquals("screen-share volume is its own", 0.5, share.volume, 0.0001)
    }

    @Test
    fun outputVolumeScalesEveryVoiceOnTopOfItsOwn() = runTest {
        val gateway = FakeRoomGateway()
        val engine = newEngine(gateway, FakeCore())
        runCurrent()
        engine.connect("wss://livekit.example", "token", 1u)
        engine.setParticipantVolume("bob", 200u)
        runCurrent()
        val mic = gateway.subscribe("bob")
        val share = gateway.subscribe("bob", screenShareAudio = true)
        val carol = gateway.subscribe("carol")
        runCurrent()

        engine.setMediaSettings(MediaSettings(outputVolume = 50))
        runCurrent()
        assertEquals("live, on the tracks there are", 1.0, mic.volume, 0.0001)
        assertEquals(0.5, share.volume, 0.0001)
        assertEquals(0.5, carol.volume, 0.0001)

        val late = gateway.subscribe("dave")
        runCurrent()
        assertEquals("and on a track that comes later", 0.5, late.volume, 0.0001)

        engine.setMediaSettings(MediaSettings(outputVolume = 400))
        runCurrent()
        assertEquals("clamped to 200%", 4.0, mic.volume, 0.0001)
    }

    @Test
    fun settingsReachTheRoomAtOnceAndOnEveryJoin() = runTest {
        val gateway = FakeRoomGateway()
        val engine = newEngine(gateway, FakeCore())
        runCurrent()
        val chosen = MediaSettings(noiseSuppression = false, sensitivity = 20, micPreset = MicPreset.Music)
        engine.setMediaSettings(chosen)
        runCurrent()
        assertEquals("before any call", listOf(chosen), gateway.settings)

        engine.connect("wss://livekit.example", "token", 1u)
        runCurrent()
        assertEquals("again at the join", listOf(chosen, chosen), gateway.settings)
        assertEquals("before the mic is published", listOf("settings", "settings", "mic on"), gateway.calls.take(3))

        gateway.drop()
        runCurrent()
        advanceTimeBy(1_000)
        runCurrent()
        assertEquals("and at a rejoin", chosen, gateway.settings.last())
        val rejoin = gateway.calls.drop(3)
        assertTrue("the rejoin applies the settings before it publishes the mic: $rejoin",
            rejoin.indexOf("settings") in 0 until rejoin.indexOf("mic on"))
    }

    @Test
    fun aMicDroppedForItsSettingsComesBackThroughTheMuteRules() = runTest {
        val gateway = FakeRoomGateway()
        val engine = newEngine(gateway, FakeCore())
        runCurrent()
        engine.connect("wss://livekit.example", "token", 1u)
        runCurrent()
        gateway.calls.clear()

        gateway.republishOnApply = true
        engine.setMediaSettings(MediaSettings(echoCancellation = false))
        runCurrent()
        assertEquals("unmuted: published again", listOf("settings", "mic on"), gateway.calls)

        engine.setMuted(true)
        runCurrent()
        gateway.calls.clear()
        gateway.republishOnApply = true
        engine.setMediaSettings(MediaSettings(echoCancellation = true))
        runCurrent()
        assertEquals("muted: it stays off", listOf("settings", "mic off"), gateway.calls)

        gateway.calls.clear()
        engine.setMediaSettings(MediaSettings(noiseSuppression = false))
        runCurrent()
        assertEquals("a live change touches no mic", listOf("settings"), gateway.calls)
    }

    @Test
    fun aMicDroppedOutsideACallIsNotPublished() = runTest {
        val gateway = FakeRoomGateway()
        val engine = newEngine(gateway, FakeCore())
        runCurrent()
        gateway.republishOnApply = true
        engine.setMediaSettings(MediaSettings(echoCancellation = false))
        runCurrent()
        assertEquals(listOf("settings"), gateway.calls)
    }

    @Test
    fun dataSaverResizesALiveCameraWhenTheNetworkTurnsMetered() = runTest {
        val gateway = FakeRoomGateway()
        val engine = newEngine(gateway, FakeCore())
        runCurrent()
        engine.setMediaSettings(MediaSettings(dataSaver = true))
        engine.connect("wss://livekit.example", "token", 1u)
        engine.setCamera(true)
        runCurrent()
        assertEquals(listOf(true), gateway.cameras)

        gateway.emit(RoomGateway.Event.MeteredChanged(true))
        runCurrent()
        assertEquals("the gateway sizes it again for the network", listOf(true, true), gateway.cameras)

        engine.setCamera(false)
        runCurrent()
        gateway.emit(RoomGateway.Event.MeteredChanged(false))
        runCurrent()
        assertEquals("a camera that is off is left alone", listOf(true, true, false), gateway.cameras)
    }

    @Test
    fun withoutDataSaverTheNetworkLeavesTheCameraAlone() = runTest {
        val gateway = FakeRoomGateway()
        val engine = newEngine(gateway, FakeCore())
        runCurrent()
        engine.connect("wss://livekit.example", "token", 1u)
        engine.setCamera(true)
        runCurrent()
        gateway.emit(RoomGateway.Event.MeteredChanged(true))
        runCurrent()
        assertEquals(listOf(true), gateway.cameras)
    }

    @Test
    fun onlyAnUnrejectedNativeFailureIsWorthARepublish() {
        assertTrue(republishFor(TrackException.MediaException("Failed to apply audio processing options (ERROR)")))
        assertFalse(
            "the platform can't switch it: a new track would be the same",
            republishFor(TrackException.MediaException("Failed to apply audio processing options (REJECTED_PLATFORM_UNAVAILABLE)")),
        )
        assertFalse(republishFor(TrackException.MediaException("Failed to apply audio processing options (REJECTED_INVALID_COMBINATION)")))
        assertFalse(
            "a disposed track belongs to a room that is gone",
            republishFor(TrackException.InvalidTrackStateException("Cannot apply options to a disposed track")),
        )
        assertFalse(republishFor(IllegalStateException("anything else")))
    }

    @Test
    fun reportsCarryCallNumberAndSelfFirst() = runTest {
        val gateway = FakeRoomGateway()
        gateway.addParticipant("bob", "Bob")
        val core = FakeCore()
        val engine = newEngine(gateway, core)
        runCurrent()
        engine.connect("wss://livekit.example", "token", 9u)

        assertEquals(9uL, core.reports.last().first)
        val report = core.reports.last().second
        assertEquals(MediaStatus.Connected, report.status)
        assertEquals(listOf("me", "bob"), report.participants.map { it.identity })
        assertTrue(report.participants[0].isSelf)
        assertFalse(report.participants[1].isSelf)
        assertEquals("Me", report.participants[0].name)
        assertEquals(false, report.local.cameraOn)
        assertEquals(false, report.local.screenOn)
        assertEquals(true, report.local.maySpeak)
    }

    @Test
    fun unchangedReportIsSkipped() = runTest {
        val gateway = FakeRoomGateway()
        gateway.addParticipant("bob", "Bob")
        val core = FakeCore()
        val engine = newEngine(gateway, core)
        runCurrent()
        engine.connect("wss://livekit.example", "token", 2u)
        val sent = core.reports.size

        gateway.emit(RoomGateway.Event.Connected)
        runCurrent()
        assertEquals("the same room again is not a new report", sent, core.reports.size)

        gateway.setSpeaking(setOf("bob"))
        runCurrent()
        assertEquals("a change is", sent + 1, core.reports.size)
    }

    @Test
    fun rejoinBacksOffWithFreshToken() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        val engine = newEngine(gateway, core)
        runCurrent()
        engine.connect("wss://livekit.example", "first", 4u)
        gateway.failConnects = 100

        gateway.drop()
        runCurrent()
        assertEquals(MediaStatus.Reconnecting(1u), core.reports.last().second.status)

        // 500, then doubling, capped at 15 s.
        val waits = listOf(500L, 1_000L, 2_000L, 4_000L, 8_000L, 15_000L, 15_000L)
        for ((index, wait) in waits.withIndex()) {
            advanceTimeBy(wait - 1)
            runCurrent()
            assertEquals("no attempt ${index + 1} before its wait", index + 1, gateway.connects.size)
            advanceTimeBy(1)
            runCurrent()
            assertEquals("attempt ${index + 1} after its wait", index + 2, gateway.connects.size)
        }

        assertEquals("a fresh token for every attempt", waits.indices.map { "token-${it + 1}" }, core.tokens)
        assertEquals(core.tokens, gateway.connects.drop(1).map { it.second })
        assertEquals(MediaStatus.Reconnecting(8u), core.reports.last().second.status)
    }

    private fun kotlinx.coroutines.test.TestScope.droppedCall(
        gateway: FakeRoomGateway,
        core: FakeCore,
        network: kotlinx.coroutines.flow.MutableStateFlow<Boolean>,
    ): LiveKitMediaEngine {
        val engine = LiveKitMediaEngine(
            gateway, core, backgroundScope, RecordingLog(),
            clock = { testScheduler.currentTime }, networkUp = network,
        )
        runCurrent()
        return engine
    }

    /** The waits of all twenty attempts: 0.5, 1, 2, 4, 8, then fifteen of 15 s. */
    private val allWaits = 500L + 1_000 + 2_000 + 4_000 + 8_000 + 15 * 15_000

    @Test
    fun rejoinGivesUpAfterTheDesktopsAttempts() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        val engine = droppedCall(gateway, core, kotlinx.coroutines.flow.MutableStateFlow(true))
        engine.connect("wss://livekit.example", "first", 4u)
        gateway.failConnects = 100
        gateway.drop()
        runCurrent()

        advanceTimeBy(allWaits - 1)
        runCurrent()
        assertEquals(MediaStatus.Reconnecting(20u), core.reports.last().second.status)
        advanceTimeBy(1)
        runCurrent()
        assertEquals("the join and twenty rejoins", 21, gateway.connects.size)
        assertEquals("the room is let go", 1, gateway.disconnects)
        assertEquals(MediaStatus.Disconnected("could not reconnect"), core.reports.last().second.status)

        advanceTimeBy(600_000)
        runCurrent()
        assertEquals("and no more", 21, gateway.connects.size)
    }

    @Test
    fun aLastRejoinThatFailsAfterAnotherCallWasJoinedLeavesThatCallAlone() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        val engine = droppedCall(gateway, core, kotlinx.coroutines.flow.MutableStateFlow(true))
        engine.connect("wss://livekit.example", "first", 4u)
        gateway.failConnects = 19
        gateway.drop()
        runCurrent()
        advanceTimeBy(allWaits - 1)
        runCurrent()
        // The twentieth ends late, with an ordinary failure instead of the cancellation.
        val late = kotlinx.coroutines.CompletableDeferred<Unit>()
        gateway.duringConnect = {
            kotlinx.coroutines.withContext(kotlinx.coroutines.NonCancellable) { late.await() }
            throw IllegalStateException("the room refused")
        }
        advanceTimeBy(1)
        runCurrent()
        assertEquals(21, gateway.connects.size)
        gateway.duringConnect = null
        engine.disconnect()
        engine.connect("wss://livekit.example", "second", 5u)
        runCurrent()
        val disconnects = gateway.disconnects

        late.complete(Unit)
        runCurrent()
        assertEquals("the new call's room stays", disconnects, gateway.disconnects)
        assertEquals(5uL, core.reports.last().first)
        assertEquals(MediaStatus.Connected, core.reports.last().second.status)
    }

    @Test
    fun rejoinWaitsForTheNetworkAndTriesAtOnceWhenItIsBack() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        val network = kotlinx.coroutines.flow.MutableStateFlow(true)
        val engine = droppedCall(gateway, core, network)
        engine.connect("wss://livekit.example", "first", 4u)
        engine.setDeafened(true)
        runCurrent()
        network.value = false
        gateway.drop()
        runCurrent()

        advanceTimeBy(9 * 60_000L)
        runCurrent()
        assertEquals("no attempt is spent offline", 1, gateway.connects.size)
        assertEquals(MediaStatus.Reconnecting(1u), core.reports.last().second.status)

        network.value = true
        runCurrent()
        assertEquals(2, gateway.connects.size)
        assertEquals(MediaStatus.Connected, core.reports.last().second.status)
        assertEquals("still deafened", false, gateway.mic.last())
    }

    @Test
    fun aNetworkThatReturnsDuringABackOffIsTriedAtOnce() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        val network = kotlinx.coroutines.flow.MutableStateFlow(true)
        val engine = droppedCall(gateway, core, network)
        engine.connect("wss://livekit.example", "first", 4u)
        gateway.failConnects = 5
        gateway.drop()
        runCurrent()
        advanceTimeBy(500 + 1_000 + 2_000 + 4_000 + 8_000L)
        runCurrent()
        assertEquals(6, gateway.connects.size)

        network.value = false
        runCurrent()
        network.value = true
        runCurrent()
        assertEquals("not after the 15 s", 7, gateway.connects.size)
    }

    @Test
    fun aCallWithNoNetworkEndsAfterTheOfflineLimit() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        val network = kotlinx.coroutines.flow.MutableStateFlow(true)
        val engine = droppedCall(gateway, core, network)
        engine.connect("wss://livekit.example", "first", 4u)
        network.value = false
        gateway.drop()
        runCurrent()

        advanceTimeBy(500 + 10 * 60_000L - 1)
        runCurrent()
        assertEquals(MediaStatus.Reconnecting(1u), core.reports.last().second.status)
        advanceTimeBy(1)
        runCurrent()
        assertEquals(MediaStatus.Disconnected("could not reconnect"), core.reports.last().second.status)
        assertEquals(1, gateway.connects.size)
    }

    @Test
    fun leaveStopsRejoin() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        val engine = newEngine(gateway, core)
        runCurrent()
        engine.connect("wss://livekit.example", "first", 5u)
        gateway.failConnects = 100
        gateway.drop()
        runCurrent()

        advanceTimeBy(500)
        runCurrent()
        val attempts = gateway.connects.size
        assertEquals(2, attempts)

        engine.disconnect()
        runCurrent()
        advanceTimeBy(120_000)
        runCurrent()

        assertEquals("no attempt after the call was left", attempts, gateway.connects.size)
        assertEquals(1, core.tokens.size)
        assertEquals(1, gateway.disconnects)
    }

    @Test
    fun rejoinRestoresMuteDeafenAndVolumes() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        val engine = newEngine(gateway, core)
        runCurrent()
        engine.connect("wss://livekit.example", "first", 6u)
        gateway.addParticipant("bob", "Bob")
        engine.setParticipantVolume("bob", 30u)
        engine.setDeafened(true)
        runCurrent()

        gateway.failConnects = 1
        gateway.drop()
        runCurrent()
        advanceTimeBy(500)
        runCurrent()
        advanceTimeBy(1_000)
        runCurrent()

        assertEquals(MediaStatus.Connected, core.reports.last().second.status)
        assertEquals("still deafened: the mic stays off", false, gateway.mic.last())
        val late = gateway.subscribe("bob")
        runCurrent()
        assertFalse(late.enabled)
        assertEquals(0.3, late.volume, 0.0001)
    }

    // ----- camera flip and push to talk ------------------------------------------------------------

    @Test
    fun flipSwitchesToTheOtherCamera() = runTest {
        val gateway = FakeRoomGateway()
        val engine = newEngine(gateway, FakeCore())
        runCurrent()
        engine.connect("wss://livekit.example", "token", 1u)
        engine.setCamera(true)
        runCurrent()

        engine.switchCamera()
        runCurrent()
        assertEquals(listOf(CameraFacing.Back), gateway.cameraSwitches)

        engine.switchCamera()
        runCurrent()
        assertEquals(listOf(CameraFacing.Back, CameraFacing.Front), gateway.cameraSwitches)
    }

    @Test
    fun theChosenCameraSurvivesTheCameraOffAndOn() = runTest {
        val gateway = FakeRoomGateway()
        val engine = newEngine(gateway, FakeCore())
        runCurrent()
        engine.connect("wss://livekit.example", "token", 1u)
        engine.setCamera(true)
        engine.switchCamera()
        runCurrent()

        engine.setCamera(false)
        engine.setCamera(true)
        runCurrent()

        assertEquals("the camera turned on again on the back camera", listOf(CameraFacing.Back, CameraFacing.Back), gateway.cameraSwitches)
    }

    @Test
    fun aFailedCameraFlipKeepsTheChosenCamera() = runTest {
        val gateway = FakeRoomGateway()
        val engine = newEngine(gateway, FakeCore())
        runCurrent()
        engine.connect("wss://livekit.example", "token", 1u)
        engine.setCamera(true)
        runCurrent()

        gateway.switchCameraSucceeds = false
        engine.switchCamera()
        runCurrent()
        assertEquals("asked for the back camera", listOf(CameraFacing.Back), gateway.cameraSwitches)

        engine.setCamera(false)
        engine.setCamera(true)
        runCurrent()
        assertEquals("the failed flip did not become the call's camera", listOf(CameraFacing.Back), gateway.cameraSwitches)

        gateway.switchCameraSucceeds = true
        engine.switchCamera()
        runCurrent()
        assertEquals("the next flip still goes to the back camera", listOf(CameraFacing.Back, CameraFacing.Back), gateway.cameraSwitches)
    }

    @Test
    fun rejoinPublishesTheChosenCamera() = runTest {
        val gateway = FakeRoomGateway()
        val engine = newEngine(gateway, FakeCore())
        runCurrent()
        engine.connect("wss://livekit.example", "token", 1u)
        engine.setCamera(true)
        engine.switchCamera()
        runCurrent()

        gateway.failConnects = 1
        gateway.drop()
        runCurrent()
        advanceTimeBy(500)
        runCurrent()
        advanceTimeBy(1_000)
        runCurrent()

        assertEquals("the rejoined call still captures from the back camera", CameraFacing.Back, gateway.cameraSwitches.last())
        assertEquals("and its camera is published again", listOf(true, true), gateway.cameras)
    }

    @Test
    fun aNewCallStartsOnTheFrontCamera() = runTest {
        val gateway = FakeRoomGateway()
        val engine = newEngine(gateway, FakeCore())
        runCurrent()
        engine.connect("wss://livekit.example", "token", 1u)
        engine.switchCamera()
        runCurrent()
        engine.disconnect()
        runCurrent()
        engine.connect("wss://livekit.example", "token", 2u)
        engine.switchCamera()
        runCurrent()

        // Back in the first call, and back again in the next: the second call started on the front.
        assertEquals(listOf(CameraFacing.Back, CameraFacing.Back), gateway.cameraSwitches)
    }

    @Test
    fun theSpeakingRingFollowsTheLocalMicLevelUnderPushToTalk() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        val engine = newEngine(gateway, core)
        runCurrent()
        engine.connect("wss://livekit.example", "token", 1u)
        engine.setMediaSettings(MediaSettings(inputMode = InputMode.PushToTalk, sensitivity = 20))
        gateway.setSpeaking(setOf("me"))
        runCurrent()
        fun selfSpeaking() = core.reports.last().second.participants.first { it.isSelf }.speaking

        assertFalse("closed: not shown speaking", selfSpeaking())

        gateway.micStateNow = MicState(level = 40f, sending = true)
        engine.setPushToTalkHeld(true)
        runCurrent()
        assertEquals(true, gateway.pushToTalkHeld)
        assertTrue("held and above the threshold: shown speaking", selfSpeaking())

        gateway.micStateNow = MicState(level = 5f, sending = true)
        gateway.setSpeaking(setOf("me"))
        runCurrent()
        assertFalse("held but below the threshold: not shown speaking", selfSpeaking())

        engine.setPushToTalkHeld(false)
        runCurrent()
        assertEquals(false, gateway.pushToTalkHeld)
        assertFalse("released: not shown speaking", selfSpeaking())

        // Voice activity still follows the server's active speaker.
        engine.setMediaSettings(MediaSettings(inputMode = InputMode.VoiceActivity))
        gateway.setSpeaking(setOf("me"))
        runCurrent()
        assertTrue("voice activity: the server's speaker", selfSpeaking())
    }

    @Test
    fun aNewCallStartsWithTheTalkButtonReleased() = runTest {
        val gateway = FakeRoomGateway()
        val engine = newEngine(gateway, FakeCore())
        runCurrent()
        engine.connect("wss://livekit.example", "token", 1u)
        engine.setMediaSettings(MediaSettings(inputMode = InputMode.PushToTalk))
        engine.setPushToTalkHeld(true)
        runCurrent()
        assertEquals(true, gateway.pushToTalkHeld)

        engine.disconnect()
        runCurrent()
        assertEquals("the call's end releases the gate", false, gateway.pushToTalkHeld)

        engine.connect("wss://livekit.example", "token", 2u)
        runCurrent()
        assertEquals("a new call starts with it released", false, gateway.pushToTalkHeld)
    }

    @Test
    fun mutingClosesThePushToTalkGateAndHoldingDoesNotUnmute() = runTest {
        val gateway = FakeRoomGateway()
        val engine = newEngine(gateway, FakeCore())
        runCurrent()
        engine.connect("wss://livekit.example", "token", 1u)
        engine.setMediaSettings(MediaSettings(inputMode = InputMode.PushToTalk))
        engine.setPushToTalkHeld(true)
        runCurrent()
        assertEquals(true, gateway.pushToTalkHeld)

        engine.setMuted(true)
        runCurrent()
        assertEquals("a mute closes the gate", false, gateway.pushToTalkHeld)
        assertEquals("and the mic stays off", false, gateway.mic.last())

        engine.setPushToTalkHeld(true)
        runCurrent()
        assertEquals("holding a muted button does not open it", false, gateway.pushToTalkHeld)
        assertEquals(listOf(true, false), gateway.mic)
    }

    @Test
    fun failedConnectDoesNotRejoin() = runTest {
        val gateway = FakeRoomGateway().apply { failConnects = 1 }
        val core = FakeCore()
        val engine = newEngine(gateway, core)
        runCurrent()
        try {
            engine.connect("wss://livekit.example", "token", 1u)
            fail("connect should have failed")
        } catch (error: MediaException.Failed) {
            assertEquals("the room refused", error.reason)
        }
        runCurrent()
        advanceTimeBy(60_000)
        runCurrent()

        assertEquals("a join that never took is not rejoined", 1, gateway.connects.size)
        assertTrue("and asks core for no token", core.tokens.isEmpty())
        assertEquals("the half-open room is left once", 1, gateway.disconnects)
    }

    @Test
    fun aDuplicateIdentityEndsTheCallInsteadOfRejoining() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        val engine = newEngine(gateway, core)
        runCurrent()
        engine.connect("wss://livekit.example", "first", 1u)

        gateway.drop("DUPLICATE_IDENTITY", rejoinable = false, serverEnded = true)
        runCurrent()
        advanceTimeBy(60_000)
        runCurrent()

        assertEquals("the kick sticks: one connect, ever", 1, gateway.connects.size)
        assertTrue("and asks core for no token", core.tokens.isEmpty())
        assertEquals(
            MediaStatus.Disconnected("DUPLICATE_IDENTITY"),
            core.reports.last().second.status,
        )
    }

    @Test
    fun aRemovedParticipantEndsTheCallInsteadOfRejoining() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        val engine = newEngine(gateway, core)
        runCurrent()
        engine.connect("wss://livekit.example", "first", 1u)

        gateway.drop("PARTICIPANT_REMOVED", rejoinable = false, serverEnded = true)
        runCurrent()
        advanceTimeBy(60_000)
        runCurrent()

        assertEquals("the removal sticks: one connect, ever", 1, gateway.connects.size)
        assertTrue("and asks core for no token", core.tokens.isEmpty())
        assertEquals(
            MediaStatus.Disconnected("PARTICIPANT_REMOVED"),
            core.reports.last().second.status,
        )
    }

    @Test
    fun aServerEndedDropStopsARejoinInProgress() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        val engine = newEngine(gateway, core)
        runCurrent()
        engine.connect("wss://livekit.example", "first", 1u)
        gateway.drop()
        runCurrent()
        assertEquals(MediaStatus.Reconnecting(1u), core.reports.last().second.status)

        gateway.drop("PARTICIPANT_REMOVED", rejoinable = false, serverEnded = true)
        runCurrent()
        advanceTimeBy(60_000)
        runCurrent()

        assertEquals("no attempt after the server ended it", 1, gateway.connects.size)
        assertTrue(core.tokens.isEmpty())
        assertEquals(
            MediaStatus.Disconnected("PARTICIPANT_REMOVED"),
            core.reports.last().second.status,
        )
    }

    /**
     * The backend's grant for someone a moderator muted who may share video: canPublish stays and
     * only the microphone's source goes. The SDK throws on a mic it may not publish.
     */
    @Test
    fun aJoinWhileServerMutedAsksForNoMicAndSaysSo() = runTest {
        val gateway = FakeRoomGateway().apply { canPublishMicrophone = false }
        val core = FakeCore()
        val engine = newEngine(gateway, core)
        runCurrent()
        engine.connect("wss://livekit.example", "token", 1u)
        runCurrent()
        assertEquals("the mic isn't ours to publish", listOf(false), gateway.mic)
        assertFalse("and the call says so", core.reports.last().second.local.maySpeak)
    }

    /** Lifting a moderator's mute gives the microphone back; the user unmutes (livekit.controller.ts). */
    @Test
    fun liftingAModeratorsMuteDoesNotOpenTheMicByItself() = runTest {
        val gateway = FakeRoomGateway()
        val engine = newEngine(gateway, FakeCore())
        runCurrent()
        engine.connect("wss://livekit.example", "token", 1u)
        val noMic = RoomGateway.Permissions.of(true, listOf("CAMERA", "SCREEN_SHARE", "SCREEN_SHARE_AUDIO"))
        gateway.canPublishMicrophone = false
        gateway.emit(RoomGateway.Event.LocalPermissionsChanged(noMic))
        runCurrent()
        gateway.mic.clear()
        gateway.canPublishMicrophone = null
        gateway.emit(RoomGateway.Event.LocalPermissionsChanged(RoomGateway.Permissions.of(true, emptyList())))
        runCurrent()
        assertFalse("the mic opened on its own: ${gateway.mic}", gateway.mic.contains(true))
    }

    /** The user's unmute, pressed while the room won't let them speak, is not a mic left open for the lift. */
    @Test
    fun anUnmuteWithoutTheRightToSpeakStaysMutedAfterTheLift() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        val engine = newEngine(gateway, core)
        runCurrent()
        engine.connect("wss://livekit.example", "token", 1u)
        val noMic = RoomGateway.Permissions.of(true, listOf("CAMERA", "SCREEN_SHARE", "SCREEN_SHARE_AUDIO"))
        gateway.canPublishMicrophone = false
        gateway.emit(RoomGateway.Event.LocalPermissionsChanged(noMic))
        runCurrent()
        engine.setMuted(false)
        runCurrent()
        gateway.mic.clear()
        gateway.canPublishMicrophone = null
        gateway.emit(RoomGateway.Event.LocalPermissionsChanged(RoomGateway.Permissions.of(true, emptyList())))
        runCurrent()
        assertFalse("the mic opened at the lift: ${gateway.mic}", gateway.mic.contains(true))
        assertTrue("and it shows muted", core.reports.last().second.muted)
    }

    /**
     * The gateway has no permissions between a drop and the next join, which is no loss of the
     * right to speak: a deafen toggled meanwhile must not leave the user muted.
     */
    @Test
    fun aDeafenToggledDuringARejoinLeavesTheUserUnmuted() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        val engine = newEngine(gateway, core)
        runCurrent()
        engine.connect("wss://livekit.example", "token", 1u)
        runCurrent()

        gateway.drop()
        runCurrent()
        engine.setDeafened(true)
        runCurrent()
        engine.setDeafened(false)
        runCurrent()
        advanceTimeBy(500)
        runCurrent()

        assertEquals(MediaStatus.Connected, core.reports.last().second.status)
        assertFalse("the user was muted by the rejoin", core.reports.last().second.muted)
        assertTrue("and the mic is back on: ${gateway.mic}", gateway.mic.last())
    }

    @Test
    fun aMicFailureLeavesTheEngineRunning() = runTest {
        // The first refusal is in connect's restore, the second in what a room event started.
        val gateway = FakeRoomGateway().apply { failMic = 2 }
        val core = FakeCore()
        val log = RecordingLog()
        val engine = newEngine(gateway, core, log)
        runCurrent()
        engine.connect("wss://livekit.example", "token", 1u)
        assertEquals(
            "the join stands though the mic failed",
            MediaStatus.Connected,
            core.reports.last().second.status,
        )

        gateway.emit(RoomGateway.Event.LocalPermissionsChanged(RoomGateway.Permissions(true)))
        runCurrent()
        gateway.addParticipant("bob", "Bob")
        gateway.subscribe("bob")
        runCurrent()

        assertTrue(
            "the event loop still runs after an SDK exception",
            core.reports.last().second.participants.any { it.identity == "bob" },
        )
        assertEquals(
            "what happened is logged, not swallowed",
            listOf("the mic was not published", "the mic was not published"),
            log.messages,
        )
        assertTrue(log.errors.all { it is IllegalStateException && it.message == "the mic refused" })
    }

    /**
     * The room's permissions arrive while the join is still setting up its transport. A mic
     * published then has no sound and blocks the one the join publishes (#1424).
     */
    @Test
    fun permissionsDuringTheJoinPublishTheMicOnceTheRoomIsUp() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        val engine = newEngine(gateway, core)
        runCurrent()
        val held = CompletableDeferred<Unit>()
        gateway.duringConnect = { held.await() }
        val joining = launch { engine.connect("wss://livekit.example", "first", 1u) }
        runCurrent()
        gateway.emit(RoomGateway.Event.Connected)
        gateway.emit(RoomGateway.Event.LocalPermissionsChanged(RoomGateway.Permissions(true)))
        runCurrent()
        assertEquals("no mic before the room is up", emptyList<Boolean>(), gateway.mic)

        held.complete(Unit)
        joining.join()
        runCurrent()
        assertEquals("and one after", listOf(true), gateway.mic)
        assertEquals(MediaStatus.Connected, core.reports.last().second.status)
    }

    @Test
    fun aMuteDuringTheJoinHoldsOnceTheRoomIsUp() = runTest {
        val gateway = FakeRoomGateway()
        val engine = newEngine(gateway, FakeCore())
        runCurrent()
        val held = CompletableDeferred<Unit>()
        gateway.duringConnect = { held.await() }
        val joining = launch { engine.connect("wss://livekit.example", "first", 1u) }
        runCurrent()
        engine.setMuted(true)
        runCurrent()
        held.complete(Unit)
        joining.join()
        runCurrent()
        assertEquals("the mic never opens", listOf(false), gateway.mic)

        engine.setMuted(false)
        runCurrent()
        assertEquals("and unmutes as usual", listOf(false, true), gateway.mic)
    }

    @Test
    fun permissionsDuringARejoinPublishTheMicOnceTheRoomIsBack() = runTest {
        val gateway = FakeRoomGateway()
        val engine = newEngine(gateway, FakeCore())
        runCurrent()
        engine.connect("wss://livekit.example", "first", 1u)
        val held = CompletableDeferred<Unit>()
        gateway.duringConnect = { held.await() }
        gateway.drop()
        runCurrent()
        advanceTimeBy(500)
        runCurrent()
        assertEquals("in the rejoin's connect", 2, gateway.connects.size)
        gateway.mic.clear()
        gateway.emit(RoomGateway.Event.LocalPermissionsChanged(RoomGateway.Permissions(true)))
        runCurrent()
        assertEquals("no mic before the room is back", emptyList<Boolean>(), gateway.mic)

        held.complete(Unit)
        runCurrent()
        assertEquals("and one after", listOf(true), gateway.mic)
    }

    /** A cancelled rejoin that ends late must not let the mic out during the next call's join. */
    @Test
    fun aRejoinEndingLateDoesNotOpenTheMicDuringTheNextJoin() = runTest {
        val gateway = FakeRoomGateway()
        val engine = newEngine(gateway, FakeCore())
        runCurrent()
        engine.connect("wss://livekit.example", "first", 1u)
        val slowEnd = CompletableDeferred<Unit>()
        gateway.duringConnect = {
            try {
                CompletableDeferred<Unit>().await()
            } finally {
                withContext(NonCancellable) { slowEnd.await() }
            }
        }
        gateway.drop()
        runCurrent()
        advanceTimeBy(500)
        runCurrent()
        assertEquals("in the rejoin's connect", 2, gateway.connects.size)

        val held = CompletableDeferred<Unit>()
        gateway.duringConnect = { held.await() }
        val joining = launch { engine.connect("wss://livekit.example", "second", 2u) }
        runCurrent()
        assertEquals("in the next call's connect", 3, gateway.connects.size)
        gateway.mic.clear()
        slowEnd.complete(Unit)
        runCurrent()
        engine.setMuted(true)
        engine.setMuted(false)
        runCurrent()
        assertEquals("no mic before the room is up", emptyList<Boolean>(), gateway.mic)

        held.complete(Unit)
        joining.join()
        runCurrent()
        assertEquals("and one after", listOf(true), gateway.mic)
    }

    /**
     * The SDK's full reconnect republishes the mic as it was before; a mute pressed meanwhile had
     * no track to act on, so it is applied when the mic comes back.
     */
    @Test
    fun aMicRepublishedByTheSdkTakesTheMuteItMissed() = runTest {
        val gateway = FakeRoomGateway()
        val engine = newEngine(gateway, FakeCore())
        runCurrent()
        engine.connect("wss://livekit.example", "first", 1u)
        gateway.emit(RoomGateway.Event.Reconnecting)
        runCurrent()
        engine.setMuted(true)
        gateway.emit(RoomGateway.Event.Reconnected)
        runCurrent()
        gateway.mic.clear()

        gateway.emit(RoomGateway.Event.AudioPublished("bob", "TR_bob"))
        runCurrent()
        assertEquals("someone else's mic is not ours", emptyList<Boolean>(), gateway.mic)

        gateway.emit(RoomGateway.Event.AudioPublished(gateway.localIdentity, "TR_me"))
        runCurrent()
        assertEquals(listOf(false), gateway.mic)
    }

    @Test
    fun cancelledConnectLeavesTheRoom() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        val engine = newEngine(gateway, core)
        runCurrent()
        val held = CompletableDeferred<Unit>()
        gateway.duringConnect = { held.await() }
        val joining = launch { engine.connect("wss://livekit.example", "first", 1u) }
        runCurrent()
        assertEquals("in the room's connect", 1, gateway.connects.size)

        joining.cancel()
        joining.join()
        runCurrent()

        assertEquals("the half-open room is left", 1, gateway.disconnects)

        gateway.duringConnect = null
        engine.connect("wss://livekit.example", "second", 2u)
        assertEquals(2, gateway.connects.size)
        assertEquals(MediaStatus.Connected, core.reports.last().second.status)
        assertEquals(2uL, core.reports.last().first)
    }

    @Test
    fun lateClientInitiatedFromThePreviousRoomIsIgnored() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        val engine = newEngine(gateway, core)
        runCurrent()
        engine.connect("wss://livekit.example", "first", 1u)
        engine.disconnect()
        runCurrent()
        engine.connect("wss://livekit.example", "second", 2u)
        runCurrent()

        gateway.emit(
            RoomGateway.Event.Disconnected(
                "CLIENT_INITIATED",
                rejoinable = false,
                serverEnded = false,
            ),
        )
        runCurrent()
        advanceTimeBy(60_000)
        runCurrent()

        assertEquals("no rejoin for the room we already left", 2, gateway.connects.size)
        assertTrue(core.tokens.isEmpty())
        assertEquals(MediaStatus.Connected, core.reports.last().second.status)
    }

    @Test
    fun rejoinForgetsWhoWasSpeaking() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        val engine = newEngine(gateway, core)
        runCurrent()
        engine.connect("wss://livekit.example", "first", 8u)
        gateway.setSpeaking(setOf("me"))
        runCurrent()
        assertTrue(core.reports.last().second.participants.first().speaking)

        gateway.drop()
        runCurrent()
        advanceTimeBy(500)
        runCurrent()

        assertEquals(MediaStatus.Connected, core.reports.last().second.status)
        assertFalse(
            "the dropped room's speakers are gone",
            core.reports.last().second.participants.first().speaking,
        )

        gateway.setSpeaking(setOf("me"))
        runCurrent()
        assertTrue(core.reports.last().second.participants.first().speaking)
    }

    @Test
    fun tokenFailureBacksOffLikeAFailedAttempt() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore().apply { failTokens = 2 }
        val engine = newEngine(gateway, core)
        runCurrent()
        engine.connect("wss://livekit.example", "first", 1u)
        gateway.drop()
        runCurrent()

        advanceTimeBy(500)
        runCurrent()
        assertEquals("a refused token is a failed attempt", 1, gateway.connects.size)
        advanceTimeBy(1_000)
        runCurrent()
        assertEquals("and the wait doubles for the next", 1, gateway.connects.size)
        advanceTimeBy(2_000 - 1)
        runCurrent()
        assertEquals("the third attempt waits 2 s, not 500 ms", 1, gateway.connects.size)
        advanceTimeBy(1)
        runCurrent()

        assertEquals("the third attempt connects", 2, gateway.connects.size)
        assertEquals(MediaStatus.Connected, core.reports.last().second.status)
        assertEquals(listOf("token-1", "token-2", "token-3"), core.tokens)
    }

    @Test
    fun eventsAfterLeaveChangeNothing() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        val engine = newEngine(gateway, core)
        runCurrent()
        engine.connect("wss://livekit.example", "first", 7u)
        engine.disconnect()
        runCurrent()
        val reports = core.reports.size

        gateway.emit(RoomGateway.Event.Connected)
        gateway.addParticipant("bob", "Bob")
        gateway.setSpeaking(setOf("bob"))
        gateway.emit(RoomGateway.Event.ParticipantJoined("bob"))
        runCurrent()
        advanceTimeBy(60_000)
        runCurrent()

        assertEquals("no report for a call that was left", reports, core.reports.size)
        assertEquals(1, gateway.disconnects)
    }

    @Test
    fun undeafenKeepsAMutedMicOffAcrossARejoin() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        val engine = newEngine(gateway, core)
        runCurrent()
        engine.connect("wss://livekit.example", "first", 3u)
        engine.setMuted(true)
        engine.setDeafened(true)
        runCurrent()
        engine.setDeafened(false)
        runCurrent()

        assertEquals("undeafen leaves a muted mic muted", false, gateway.mic.last())

        gateway.drop()
        runCurrent()
        advanceTimeBy(500)
        runCurrent()

        assertEquals(MediaStatus.Connected, core.reports.last().second.status)
        assertEquals("and a rejoin does not publish it", false, gateway.mic.last())
    }

    // ----- reconnects (#1426) ----------------------------------------------------------------------

    /** A connected call, unmuted, with the camera on when [camera]. */
    private suspend fun kotlinx.coroutines.test.TestScope.inCall(
        gateway: FakeRoomGateway,
        core: FakeCore = FakeCore(),
        camera: Boolean = false,
    ): LiveKitMediaEngine {
        val engine = newEngine(gateway, core)
        runCurrent()
        engine.connect("wss://livekit.example", "token", 1u)
        if (camera) engine.setCamera(true)
        runCurrent()
        return engine
    }

    private fun kotlinx.coroutines.test.TestScope.emit(gateway: FakeRoomGateway, vararg events: RoomGateway.Event) {
        events.forEach(gateway::emit)
        runCurrent()
    }

    @Test
    fun aCameraAndMicTurnedOffDuringAReconnectStayOff() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        val engine = inCall(gateway, core, camera = true)

        emit(gateway, RoomGateway.Event.Reconnecting)
        engine.setCamera(false)
        engine.setMuted(true)
        runCurrent()
        gateway.mic.clear()
        gateway.cameras.clear()
        emit(gateway, RoomGateway.Event.Reconnected)

        assertFalse("the mic came back on: ${gateway.mic}", gateway.mic.contains(true))
        assertFalse("the camera came back on: ${gateway.cameras}", gateway.cameras.contains(true))
        assertTrue(core.reports.last().second.muted)
        assertFalse(core.reports.last().second.local.cameraOn)
    }

    @Test
    fun aCameraTurnedOffWhileTheMicIsStillBeingRestoredStaysOff() = runTest {
        val gateway = FakeRoomGateway()
        val engine = inCall(gateway, camera = true)
        emit(gateway, RoomGateway.Event.Reconnecting)
        gateway.cameras.clear()
        val held = CompletableDeferred<Unit>()
        gateway.micHold = held
        emit(gateway, RoomGateway.Event.Reconnected)

        engine.setCamera(false)
        held.complete(Unit)
        runCurrent()

        assertFalse("the camera came back on: ${gateway.cameras}", gateway.cameras.contains(true))
        assertFalse("the room is told", gateway.cameras.isEmpty())
    }

    @Test
    fun aCameraTurnedOffWhileItsRestoreIsHeldStaysOff() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        val engine = inCall(gateway, core, camera = true)
        emit(gateway, RoomGateway.Event.Reconnecting)
        gateway.cameras.clear()
        val held = CompletableDeferred<Unit>()
        gateway.cameraHold = held
        emit(gateway, RoomGateway.Event.Reconnected)

        val off = launch { engine.setCamera(false) }
        runCurrent()
        held.complete(Unit)
        off.join()
        runCurrent()

        assertEquals("the off comes after the restore", listOf(true, false), gateway.cameras)
        assertFalse(core.reports.last().second.local.cameraOn)
        // And it is what the call remembers: the next reconnect leaves the camera off.
        emit(gateway, RoomGateway.Event.Reconnecting, RoomGateway.Event.Reconnected)
        assertEquals(listOf(true, false, false), gateway.cameras)
    }

    /** A rejoin whose room is up but whose restore of the camera is held, as by a second drop. */
    private fun kotlinx.coroutines.test.TestScope.inRejoinRestore(gateway: FakeRoomGateway): CompletableDeferred<Unit> {
        val held = CompletableDeferred<Unit>()
        gateway.cameras.clear()
        gateway.cameraHold = held
        gateway.drop()
        runCurrent()
        advanceTimeBy(500)
        runCurrent()
        assertEquals("the rejoin is restoring the camera", listOf(true), gateway.cameras)
        emit(gateway, RoomGateway.Event.Reconnecting)
        return held
    }

    @Test
    fun aCameraTurnedOffInASecondDropDuringARejoinsRestoreReachesTheRoom() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        val engine = inCall(gateway, core, camera = true)
        val held = inRejoinRestore(gateway)

        val off = launch { engine.setCamera(false) }
        runCurrent()
        held.complete(Unit)
        off.join()
        runCurrent()

        assertEquals(listOf(true, false), gateway.cameras)
        assertFalse(core.reports.last().second.local.cameraOn)
    }

    @Test
    fun aRoomLostWhileARejoinRestoresItIsRejoinedAgain() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        inCall(gateway, core, camera = true)
        val held = inRejoinRestore(gateway)

        gateway.drop()
        held.complete(Unit)
        runCurrent()
        advanceTimeBy(500)
        runCurrent()

        assertEquals("a third connect", 3, gateway.connects.size)
        assertEquals(MediaStatus.Connected, core.reports.last().second.status)
    }

    @Test
    fun roomEventsAreHandledWhileThePermissionsMicIsHeld() = runTest {
        eventsPassWhileHeld(RoomGateway.Event.LocalPermissionsChanged(RoomGateway.Permissions(true)))
    }

    @Test
    fun roomEventsAreHandledWhileThePublishedMicIsHeld() = runTest {
        eventsPassWhileHeld(RoomGateway.Event.AudioPublished("me", "TR_mic"))
    }

    @Test
    fun roomEventsAreHandledWhileTheMeteredCameraIsHeld() = runTest {
        eventsPassWhileHeld(RoomGateway.Event.MeteredChanged(true))
    }

    /** [event] makes a mic or camera call that waits: the room's next event is handled meanwhile. */
    private suspend fun kotlinx.coroutines.test.TestScope.eventsPassWhileHeld(event: RoomGateway.Event) {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        val engine = inCall(gateway, core, camera = true)
        engine.setMediaSettings(MediaSettings(dataSaver = true))
        runCurrent()
        val calls = gateway.mic.size + gateway.cameras.size
        val held = CompletableDeferred<Unit>()
        gateway.micHold = held
        gateway.cameraHold = held

        gateway.addParticipant("bob", "Bob")
        emit(gateway, event, RoomGateway.Event.ParticipantJoined("bob"), RoomGateway.Event.Reconnecting)

        assertEquals("the event's call is waiting", calls + 1, gateway.mic.size + gateway.cameras.size)
        assertTrue("the loop waits for it", core.reports.last().second.status is MediaStatus.Reconnecting)
        held.complete(Unit)
        runCurrent()
    }

    @Test
    fun aCameraOnThatFailsLateDoesNotUndoANewerOn() = runTest {
        val gateway = FakeRoomGateway()
        val engine = inCall(gateway)
        val held = CompletableDeferred<Unit>()
        gateway.cameraHold = held
        gateway.failCamera = 1
        var failed = false
        val first = launch {
            try {
                engine.setCamera(true)
            } catch (_: MediaException.Failed) {
                failed = true
            }
        }
        val second = launch { engine.setCamera(true) }
        runCurrent()
        held.complete(Unit)
        first.join()
        second.join()
        assertTrue(failed)
        gateway.cameras.clear()

        emit(gateway, RoomGateway.Event.Reconnecting, RoomGateway.Event.Reconnected)
        assertEquals("the newer choice is on", listOf(true), gateway.cameras)
    }

    @Test
    fun aCameraThatNeverTurnedOnIsNotTriedAgain() = runTest {
        val gateway = FakeRoomGateway()
        val engine = inCall(gateway)
        val held = CompletableDeferred<Unit>()
        gateway.cameraHold = held
        gateway.failCamera = 2
        val both = List(2) { launch { runCatching { engine.setCamera(true) } } }
        runCurrent()
        held.complete(Unit)
        both.forEach { it.join() }

        emit(gateway, RoomGateway.Event.Reconnecting, RoomGateway.Event.Reconnected)
        assertEquals(false, gateway.cameras.last())
    }

    @Test
    fun aCameraOffThatFailsStaysOff() = runTest {
        val gateway = FakeRoomGateway()
        val engine = inCall(gateway, camera = true)
        gateway.failCamera = 1
        try {
            engine.setCamera(false)
            fail("the failure is reported")
        } catch (_: MediaException.Failed) {
        }

        emit(gateway, RoomGateway.Event.Reconnecting, RoomGateway.Event.Reconnected)
        assertEquals(listOf(true, false, false), gateway.cameras)
    }

    @Test
    fun aCameraOffWhoseCallerGivesUpStillReachesTheRoom() = runTest {
        val gateway = FakeRoomGateway()
        val engine = inCall(gateway)
        val held = CompletableDeferred<Unit>()
        gateway.cameraHold = held
        val on = launch { engine.setCamera(true) }
        runCurrent()
        val off = launch { engine.setCamera(false) }
        runCurrent()

        off.cancel()
        held.complete(Unit)
        on.join()
        off.join()

        assertEquals(listOf(true, false), gateway.cameras)
    }

    @Test
    fun aMuteWhileTheMicRestoreIsHeldWinsAndBlocksNoEvents() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        val engine = inCall(gateway, core)
        engine.setMuted(true)
        runCurrent()
        emit(gateway, RoomGateway.Event.Reconnecting)
        val held = CompletableDeferred<Unit>()
        gateway.micHold = held
        emit(gateway, RoomGateway.Event.Reconnected)

        engine.setMuted(false)
        engine.setMuted(true)
        gateway.addParticipant("bob", "Bob")
        gateway.subscribe("bob")
        runCurrent()
        assertTrue(
            "the event loop waits for no mic",
            core.reports.last().second.participants.any { it.identity == "bob" },
        )
        held.complete(Unit)
        runCurrent()

        assertFalse(gateway.mic.last())
    }

    @Test
    fun aCameraOnIsPublishedAgainAfterAReconnect() = runTest {
        val gateway = FakeRoomGateway()
        inCall(gateway, camera = true)
        emit(gateway, RoomGateway.Event.Reconnecting, RoomGateway.Event.Reconnected)
        assertEquals(listOf(true, true), gateway.cameras)
    }

    @Test
    fun aFlipDuringAReconnectIsMadeWhenTheCameraIsBack() = runTest {
        val gateway = FakeRoomGateway()
        val engine = inCall(gateway, camera = true)
        emit(gateway, RoomGateway.Event.Reconnecting)
        engine.switchCamera()
        runCurrent()
        assertEquals("no track to switch yet", emptyList<CameraFacing>(), gateway.cameraSwitches)

        emit(gateway, RoomGateway.Event.Reconnected)
        assertEquals(listOf(CameraFacing.Back), gateway.cameraSwitches)
    }

    /** A call dropped and in its rejoin's connect, which [held] releases. */
    private fun kotlinx.coroutines.test.TestScope.inRejoinConnect(gateway: FakeRoomGateway, held: CompletableDeferred<Unit>) {
        gateway.duringConnect = { held.await() }
        gateway.drop()
        runCurrent()
        advanceTimeBy(500)
        runCurrent()
        assertEquals("in the rejoin's connect", 2, gateway.connects.size)
    }

    @Test
    fun aCameraTurnedOnDuringARejoinIsPublishedOnceTheRoomIsBack() = runTest {
        val gateway = FakeRoomGateway()
        val engine = inCall(gateway)
        val held = CompletableDeferred<Unit>()
        inRejoinConnect(gateway, held)

        engine.setCamera(true)
        runCurrent()
        assertEquals("no room to tell yet", emptyList<Boolean>(), gateway.cameras)
        held.complete(Unit)
        runCurrent()
        assertEquals(listOf(true), gateway.cameras)
    }

    @Test
    fun aCameraTurnedOnAndOffDuringARejoinStaysOff() = runTest {
        val gateway = FakeRoomGateway()
        val engine = inCall(gateway)
        val held = CompletableDeferred<Unit>()
        inRejoinConnect(gateway, held)

        engine.setCamera(true)
        engine.setCamera(false)
        held.complete(Unit)
        runCurrent()

        assertFalse(gateway.cameras.contains(true))
    }

    @Test
    fun aHeldCameraOnDoesNotFollowIntoTheNextCall() = runTest {
        val gateway = FakeRoomGateway()
        val engine = inCall(gateway)
        val held = CompletableDeferred<Unit>()
        gateway.cameraHold = held
        val on = launch { engine.setCamera(true) }
        runCurrent()

        engine.disconnect()
        engine.connect("wss://livekit.example", "second", 2u)
        held.complete(Unit)
        on.join()
        runCurrent()
        // A rejoin of the second call publishes what that call has on: no camera.
        gateway.drop()
        runCurrent()
        advanceTimeBy(500)
        runCurrent()

        assertEquals(listOf(true), gateway.cameras)
    }

    @Test
    fun aMicAllowedDuringAReconnectCanBeUnmutedAfterIt() = runTest {
        val gateway = FakeRoomGateway().apply { canPublish = false }
        val core = FakeCore()
        val engine = inCall(gateway, core)
        emit(gateway, RoomGateway.Event.Reconnecting)
        gateway.canPublish = true
        emit(gateway, RoomGateway.Event.Reconnected)
        engine.setMuted(false)
        runCurrent()

        assertTrue(gateway.mic.last())
        assertFalse(core.reports.last().second.muted)
    }

    // The camera's rule: it is live only while the app shows it on, whatever took it away and
    // whatever comes back. [cameraShown] is what core gets, and [cameraLive] what the room has.

    private fun FakeCore.cameraShown() = reports.last().second.local.cameraOn

    private fun FakeRoomGateway.cameraLive() = localCamera?.muted == false

    private fun assertCamera(on: Boolean, gateway: FakeRoomGateway, core: FakeCore) {
        assertEquals("the camera is live", on, gateway.cameraLive())
        assertEquals("the camera shows as on", on, core.cameraShown())
    }

    private fun kotlinx.coroutines.test.TestScope.reconnect(gateway: FakeRoomGateway) =
        emit(gateway, RoomGateway.Event.Reconnecting, RoomGateway.Event.Reconnected)

    private fun kotlinx.coroutines.test.TestScope.rejoin(gateway: FakeRoomGateway) {
        gateway.drop()
        runCurrent()
        advanceTimeBy(500)
        runCurrent()
    }

    /** Core turns its camera off at the first report without it, and nothing turns it on again. */
    private fun assertNeverShownOff(core: FakeCore, from: Int) =
        assertTrue("shown off in between", core.reports.drop(from).all { it.second.local.cameraOn })

    @Test
    fun aCameraTheServerTookStaysOffAfterTheRightReturnsAndAReconnect() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        inCall(gateway, core, camera = true)
        gateway.changeRights { canPublishCamera = false }
        runCurrent()
        assertCamera(false, gateway, core)
        assertFalse("only the camera was lost", core.reports.last().second.muted)

        gateway.changeRights { canPublishCamera = true }
        reconnect(gateway)
        assertCamera(false, gateway, core)
        rejoin(gateway)
        assertCamera(false, gateway, core)
    }

    @Test
    fun aRightTakenAndGivenBackBeforeTheEngineLooksIsStillALoss() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        inCall(gateway, core, camera = true)
        gateway.changeRights { canPublish = false }
        gateway.changeRights { canPublish = true }
        runCurrent()

        assertCamera(false, gateway, core)
        assertTrue("the mic waits for the user", core.reports.last().second.muted)
        assertFalse(gateway.mic.last())
        reconnect(gateway)
        assertCamera(false, gateway, core)
    }

    @Test
    fun aCameraRightLostDuringAReconnectTurnsItOff() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        inCall(gateway, core, camera = true)
        emit(gateway, RoomGateway.Event.Reconnecting)
        gateway.canPublishCamera = false
        emit(gateway, RoomGateway.Event.Reconnected)
        assertCamera(false, gateway, core)

        gateway.changeRights { canPublishCamera = true }
        reconnect(gateway)
        assertCamera(false, gateway, core)
    }

    @Test
    fun aCameraRightLostDuringARejoinTurnsItOff() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        inCall(gateway, core, camera = true)
        gateway.canPublishCamera = false
        rejoin(gateway)
        assertCamera(false, gateway, core)
        assertFalse("not even tried", gateway.cameras.drop(1).contains(true))

        gateway.changeRights { canPublishCamera = true }
        rejoin(gateway)
        assertCamera(false, gateway, core)
    }

    @Test
    fun aCameraTheServerUnpublishedStaysOffAfterAReconnect() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        inCall(gateway, core, camera = true)
        gateway.serverUnpublishesCamera()
        runCurrent()
        assertCamera(false, gateway, core)

        reconnect(gateway)
        assertCamera(false, gateway, core)
    }

    @Test
    fun aCameraRightLostWhileItTurnsOnFailsThePress() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        val engine = inCall(gateway, core)
        val held = CompletableDeferred<Unit>()
        gateway.cameraHold = held
        var press: Result<Unit>? = null
        launch { press = runCatching { engine.setCamera(true) } }
        runCurrent()
        // Lost and back again, so that the publish itself goes through.
        gateway.changeRights { canPublishCamera = false }
        gateway.changeRights { canPublishCamera = true }
        runCurrent()
        held.complete(Unit)
        runCurrent()

        assertTrue("core shows a camera that returned as on", press!!.exceptionOrNull() is MediaException.Failed)
        assertCamera(false, gateway, core)
        reconnect(gateway)
        assertCamera(false, gateway, core)
    }

    @Test
    fun aCameraWithoutTheRightIsRefusedAndDoesNotOpenLater() = runTest {
        val gateway = FakeRoomGateway().apply { canPublishCamera = false }
        val core = FakeCore()
        val engine = inCall(gateway, core)
        assertFalse(core.reports.last().second.local.mayCamera)
        assertTrue(core.reports.last().second.local.mayShare)

        assertTrue(runCatching { engine.setCamera(true) }.exceptionOrNull() is MediaException.Unavailable)
        gateway.changeRights { canPublishCamera = true }
        reconnect(gateway)

        assertCamera(false, gateway, core)
    }

    @Test
    fun aCameraKeptThroughAReconnectNeverShowsOff() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        inCall(gateway, core, camera = true)
        val from = core.reports.size
        // The SDK has taken it down, and an unrelated event is handled before the reconnect's.
        gateway.beginReconnect()
        gateway.setSpeaking(setOf("me"))
        runCurrent()
        val held = CompletableDeferred<Unit>()
        gateway.cameraHold = held
        reconnect(gateway)
        gateway.setSpeaking(emptySet())
        runCurrent()
        held.complete(Unit)
        runCurrent()

        assertNeverShownOff(core, from)
        assertCamera(true, gateway, core)
    }

    @Test
    fun aCameraKeptThroughASecondDropNeverShowsOff() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        inCall(gateway, core, camera = true)
        val from = core.reports.size
        val held = CompletableDeferred<Unit>()
        gateway.cameraHold = held
        reconnect(gateway)
        // The second drop fails the publish the first reconnect's end had started.
        emit(gateway, RoomGateway.Event.Reconnecting)
        held.complete(Unit)
        runCurrent()
        emit(gateway, RoomGateway.Event.Reconnected)

        assertNeverShownOff(core, from)
        assertCamera(true, gateway, core)
    }

    @Test
    fun aCameraKeptThroughARejoinNeverShowsOff() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        inCall(gateway, core, camera = true)
        val from = core.reports.size
        gateway.failConnects = 1
        rejoin(gateway)
        advanceTimeBy(5_000)
        runCurrent()

        assertEquals(3, gateway.connects.size)
        assertNeverShownOff(core, from)
        assertCamera(true, gateway, core)
    }

    @Test
    fun aCameraThatCouldNotBeRepublishedShowsOffAndStaysOff() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        inCall(gateway, core, camera = true)
        gateway.failCamera = 1
        reconnect(gateway)
        assertCamera(false, gateway, core)

        reconnect(gateway)
        assertCamera(false, gateway, core)
        rejoin(gateway)
        assertCamera(false, gateway, core)
    }

    @Test
    fun aRepublishTheSdkFailedIsMadeGoodByTheEngine() = runTest {
        val gateway = FakeRoomGateway().apply { failCameraRepublish = true }
        val core = FakeCore()
        inCall(gateway, core, camera = true)
        reconnect(gateway)
        assertCamera(true, gateway, core)
    }

    @Test
    fun aCameraARejoinCouldNotPublishShowsOffAndStaysOff() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        inCall(gateway, core, camera = true)
        gateway.failCamera = 1
        rejoin(gateway)
        assertCamera(false, gateway, core)

        reconnect(gateway)
        assertCamera(false, gateway, core)
    }

    @Test
    fun aMicThatFailsAfterAReconnectDoesNotKeepTheCameraBack() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        val engine = inCall(gateway, core, camera = true)
        gateway.failMic = 1
        reconnect(gateway)
        assertCamera(true, gateway, core)

        emit(gateway, RoomGateway.Event.Reconnecting)
        engine.setCamera(false)
        gateway.failMic = 1
        emit(gateway, RoomGateway.Event.Reconnected)
        assertCamera(false, gateway, core)
    }

    /** The press fails and shows so; the settle's own enable, queued behind it, must not succeed for it. */
    @Test
    fun aPressThatFailsAfterAReconnectIsNotMadeGoodBehindTheUsersBack() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        val engine = inCall(gateway, core)
        emit(gateway, RoomGateway.Event.Reconnecting)
        val held = CompletableDeferred<Unit>()
        gateway.cameraHold = held
        var press: Result<Unit>? = null
        launch { press = runCatching { engine.setCamera(true) } }
        runCurrent()
        emit(gateway, RoomGateway.Event.Reconnected)
        gateway.failCamera = 1
        held.complete(Unit)
        runCurrent()

        assertTrue(press!!.exceptionOrNull() is MediaException.Failed)
        assertCamera(false, gateway, core)
    }

    @Test
    fun aCameraPressedAsTheRoomGoesIsPublishedByTheRejoin() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        val engine = inCall(gateway, core)
        val held = CompletableDeferred<Unit>()
        gateway.cameraHold = held
        var press: Result<Unit>? = null
        launch { press = runCatching { engine.setCamera(true) } }
        runCurrent()
        // The room goes from under the publish, which fails.
        gateway.drop()
        held.complete(Unit)
        runCurrent()
        assertEquals("the rejoin will publish it", Result.success(Unit), press)
        advanceTimeBy(500)
        runCurrent()

        assertCamera(true, gateway, core)
    }

    @Test
    fun aCameraResizedForTheNetworkNeverShowsOffAndAFailedOneDoes() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        val engine = inCall(gateway, core, camera = true)
        engine.setMediaSettings(MediaSettings(dataSaver = true))
        runCurrent()
        val from = core.reports.size
        val held = CompletableDeferred<Unit>()
        gateway.cameraHold = held
        // The resize unpublishes the track first.
        emit(gateway, RoomGateway.Event.MeteredChanged(true))
        gateway.serverUnpublishesCamera()
        runCurrent()
        held.complete(Unit)
        runCurrent()
        assertNeverShownOff(core, from)
        assertCamera(true, gateway, core)

        val again = CompletableDeferred<Unit>()
        gateway.cameraHold = again
        emit(gateway, RoomGateway.Event.MeteredChanged(false))
        gateway.serverUnpublishesCamera()
        gateway.failCamera = 1
        again.complete(Unit)
        runCurrent()
        assertCamera(false, gateway, core)
        reconnect(gateway)
        assertCamera(false, gateway, core)
    }

    @Test
    fun aScreenShareWithoutItsRightEnds() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        val engine = inCall(gateway, core)
        engine.startScreenShare(share())
        gateway.changeRights { canPublishScreen = false }
        runCurrent()

        assertFalse(core.reports.last().second.local.screenOn)
        assertFalse(core.reports.last().second.local.mayShare)
        assertNull("its capture ended", gateway.localScreen)
    }

    @Test
    fun aScreenShareWhoseRightWentDuringAReconnectEnds() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        val engine = inCall(gateway, core)
        engine.startScreenShare(share())
        emit(gateway, RoomGateway.Event.Reconnecting)
        gateway.canPublishScreen = false
        emit(gateway, RoomGateway.Event.Reconnected)

        assertFalse(core.reports.last().second.local.screenOn)
        assertNull(gateway.localScreen)
    }

    /** The gateway forgets a dropped room's identity and permissions before the drop is handled. */
    @Test
    fun aRoomGoneButNotYetReportedDoesNotMuteTheUser() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        val engine = inCall(gateway, core)
        gateway.localIdentity = ""
        gateway.canPublish = false

        emit(gateway, RoomGateway.Event.AudioPublished("", "TR_gone"))
        engine.setDeafened(true)
        engine.setDeafened(false)
        runCurrent()

        assertFalse("the user was muted", core.reports.last().second.muted)
    }

    private fun share(audio: Boolean = false, resolution: ShareResolution = ShareResolution.P1080, fps: UInt = 30u) =
        ScreenShareRequest(null, resolution, fps, audio)

    @Test
    fun screenShareOutsideACallIsUnavailable() = runTest {
        val gateway = FakeRoomGateway()
        val engine = newEngine(gateway, FakeCore())
        runCurrent()
        try {
            engine.startScreenShare(share())
            fail("no call, no share")
        } catch (error: MediaException.Unavailable) {
            assertEquals("screen share (not in a call)", error.what)
        }
        assertTrue("nothing was asked of the room", gateway.shareStarts.isEmpty())
        engine.stopScreenShare()
        assertEquals(
            "stopping no share still asks the room, which has nothing published to unpublish",
            1,
            gateway.shareStops,
        )
    }

    @Test
    fun screenShareWithoutConsentIsUnavailable() = runTest {
        val gateway = FakeRoomGateway().apply { shareConsent = false }
        val engine = newEngine(gateway, FakeCore())
        runCurrent()
        engine.connect("wss://livekit.example", "token", 1u)
        try {
            engine.startScreenShare(share())
            fail("no consent, no share")
        } catch (error: MediaException.Unavailable) {
            assertEquals("screen share (no consent)", error.what)
        }
        assertTrue(gateway.shareStarts.isEmpty())
    }

    @Test
    fun screenShareReportsItsTracksForTheReplay() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        val engine = newEngine(gateway, core)
        runCurrent()
        engine.connect("wss://livekit.example", "token", 1u)

        val started = engine.startScreenShare(share())
        runCurrent()

        assertEquals("video only: no audio was asked for", ShareStarted.NotAsked, started)
        assertEquals("the request's size and rate, as sent", ShareCapture(1920, 1080, 30), gateway.shareStarts.single())
        val report = core.reports.last().second
        assertTrue(report.local.screenOn)
        assertFalse(report.local.screenAudioOn)
        assertEquals(ShareTracks(videoSid = "local-screen-1", audioSid = null), report.local.screenTracks)
        assertEquals(
            "our own entry carries the share like anyone's",
            "local-screen-1",
            report.participants.first { it.isSelf }.screenShare?.trackSid,
        )
    }

    @Test
    fun screenShareConsentIsUsedOnce() = runTest {
        val gateway = FakeRoomGateway()
        val engine = newEngine(gateway, FakeCore())
        runCurrent()
        engine.connect("wss://livekit.example", "token", 1u)
        engine.startScreenShare(share())
        engine.stopScreenShare()
        try {
            engine.startScreenShare(share())
            fail("the consent started one share")
        } catch (error: MediaException.Unavailable) {
            assertEquals("screen share (no consent)", error.what)
        }
        assertEquals(1, gateway.shareStarts.size)
    }

    @Test
    fun screenShareWithAudioSharesTheScreenAndSaysTheAudioFailed() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        val engine = newEngine(gateway, core)
        runCurrent()
        engine.connect("wss://livekit.example", "token", 1u)

        val started = engine.startScreenShare(share(audio = true))
        runCurrent()

        assertTrue("the audio failed", started is ShareStarted.Failed)
        assertTrue("the screen is shared anyway", core.reports.last().second.local.screenOn)
        assertFalse(core.reports.last().second.local.screenAudioOn)
    }

    @Test
    fun screenShareThatFailsIsAnError() = runTest {
        val gateway = FakeRoomGateway().apply { failShare = true }
        val core = FakeCore()
        val engine = newEngine(gateway, core)
        runCurrent()
        engine.connect("wss://livekit.example", "token", 1u)
        try {
            engine.startScreenShare(share())
            fail("the projection refused")
        } catch (error: MediaException.Failed) {
            assertEquals("the projection refused", error.reason)
        }
        runCurrent()
        assertFalse(core.reports.last().second.local.screenOn)
        assertNull(core.reports.last().second.local.screenTracks)
    }

    @Test
    fun stoppingTheShareUnpublishesItOnce() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        val engine = newEngine(gateway, core)
        runCurrent()
        engine.connect("wss://livekit.example", "token", 1u)
        engine.startScreenShare(share())

        engine.stopScreenShare()
        runCurrent()

        assertEquals(1, gateway.shareStops)
        val report = core.reports.last().second
        assertFalse(report.local.screenOn)
        assertNull(report.local.screenTracks)
        assertNull(report.participants.first { it.isSelf }.screenShare)
        // The onStop our own stop fires is late news about a share already gone.
        engine.stopScreenShare()
        assertEquals(
            "every stop is asked of the room; the SDK has nothing published to unpublish",
            2,
            gateway.shareStops,
        )
    }

    @Test
    fun theSystemStoppingTheProjectionEndsTheShare() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        val engine = newEngine(gateway, core)
        runCurrent()
        engine.connect("wss://livekit.example", "token", 1u)
        engine.startScreenShare(share())
        runCurrent()
        assertTrue(core.reports.last().second.local.screenOn)

        gateway.systemStopsShare()
        runCurrent()

        val report = core.reports.last().second
        assertFalse("core hears the share ended (and turns it off)", report.local.screenOn)
        assertNull(report.local.screenTracks)
        assertEquals("the engine does not unpublish it again", 0, gateway.shareStops)
    }

    @Test
    fun aStopWhileTheShareStartsLeavesNothingBroadcasting() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        val engine = newEngine(gateway, core)
        runCurrent()
        engine.connect("wss://livekit.example", "token", 1u)

        // The room's publish takes its time; the user presses Stop before it returns, as the share
        // notification's button allows (the SDK posts it before publishing).
        val gate = CompletableDeferred<Unit>()
        gateway.shareStartGate = gate
        val starting = launch { runCatching { engine.startScreenShare(share()) } }
        runCurrent()
        assertEquals("the publish is under way", 1, gateway.shareStarts.size)

        val stopping = launch { engine.stopScreenShare() }
        runCurrent()
        gate.complete(Unit)
        runCurrent()
        starting.join()
        stopping.join()
        runCurrent()

        assertTrue("the room was asked to stop the share", gateway.shareStops >= 1)
        assertNull("and nothing is left published", gateway.localScreen)
        val report = core.reports.last().second
        assertFalse("core hears no share", report.local.screenOn)
        assertNull(report.local.screenTracks)

        // The share after it is a clean one, and its own stop is heard.
        gateway.shareStartGate = null
        gateway.shareConsent = true
        engine.startScreenShare(share())
        runCurrent()
        assertTrue("a later share starts", core.reports.last().second.local.screenOn)
        assertNotNull(gateway.localScreen)

        gateway.systemStopsShare()
        runCurrent()
        assertFalse("and its onStop still ends it", core.reports.last().second.local.screenOn)
        assertNull(gateway.localScreen)
    }

    @Test
    fun aStaleOnStopDoesNotEndTheNextShare() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        val engine = newEngine(gateway, core)
        runCurrent()
        engine.connect("wss://livekit.example", "token", 1u)
        engine.startScreenShare(share())
        gateway.shareConsent = true
        // A share replacing a share: the first one's stop arrives as the second runs.
        engine.startScreenShare(share())
        runCurrent()

        val report = core.reports.last().second
        assertTrue(report.local.screenOn)
        assertEquals("local-screen-2", report.local.screenTracks?.videoSid)
    }

    @Test
    fun aRepublishedShareReportsItsNewSid() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        val engine = newEngine(gateway, core)
        runCurrent()
        engine.connect("wss://livekit.example", "token", 1u)
        engine.startScreenShare(share())
        runCurrent()

        gateway.republishShare()
        runCurrent()

        assertEquals(
            "the replay restarts for the new publication",
            "local-screen-2",
            core.reports.last().second.local.screenTracks?.videoSid,
        )
    }

    @Test
    fun aRejoinComesBackWithoutTheShare() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        val engine = newEngine(gateway, core)
        runCurrent()
        engine.connect("wss://livekit.example", "token", 1u)
        engine.startScreenShare(share())
        runCurrent()

        gateway.drop()
        runCurrent()
        advanceTimeBy(500)
        runCurrent()

        assertEquals(MediaStatus.Connected, core.reports.last().second.status)
        assertFalse("the projection ended with the old room", core.reports.last().second.local.screenOn)
        assertEquals("nothing is republished", 1, gateway.shareStarts.size)
    }

    @Test
    fun leavingEndsTheShare() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        val engine = newEngine(gateway, core)
        runCurrent()
        engine.connect("wss://livekit.example", "token", 1u)
        engine.startScreenShare(share())
        engine.disconnect()
        runCurrent()
        gateway.shareConsent = true
        engine.connect("wss://livekit.example", "token", 2u)
        runCurrent()
        assertFalse("a new call starts without a share", core.reports.last().second.local.screenOn)
    }

    @Test
    fun shareCaptureMapsTheRequest() {
        assertEquals(ShareCapture(1920, 1080, 30), ShareCapture.of(ShareResolution.P1080, 30u))
        assertEquals(ShareCapture(1280, 720, 15), ShareCapture.of(ShareResolution.P720, 15u))
        assertEquals(ShareCapture(3840, 2160, 60), ShareCapture.of(ShareResolution.P2160, 60u))
        assertEquals(ShareCapture(854, 480, 30), ShareCapture.of(ShareResolution.P480, 30u))
        assertEquals(ShareCapture(0, 0, 30), ShareCapture.of(ShareResolution.NATIVE, 30u))
        assertEquals("an odd rate reads as 30", 30, ShareCapture.of(ShareResolution.P1440, 24u).fps)
    }

    @Test
    fun shareFrameKeepsTheScreensShape() {
        val p1080 = ShareCapture(1920, 1080, 30)
        assertEquals("a portrait phone fits by its height", 864 to 1920, p1080.frame(1080, 2400))
        assertEquals("and in landscape by its width", 1920 to 864, p1080.frame(2400, 1080))
        assertEquals("never scaled up", 720 to 1280, p1080.frame(720, 1280))
        assertEquals("native is its own size", 1080 to 2400, ShareCapture(0, 0, 30).frame(1080, 2400))
        assertEquals("even sides", 1276 to 720, ShareCapture(1280, 720, 30).frame(1279, 721))
    }

    @Test
    fun shareBitrateMatchesTheDesktop() {
        // semaphore-media-livekit's screen_share_bitrate for the same sizes.
        assertEquals(5_400_000, screenShareBitrate(1920, 1080, 30))
        assertEquals(150_000, screenShareBitrate(1, 1, 1))
        assertEquals(50_000_000, screenShareBitrate(7680, 4320, 240))
    }

    @Test
    fun screenSharePublishesH264WithAVp8Backup() {
        val defaults = screenSharePublishDefaults(1920, 1080, 30)
        assertEquals("h264", defaults.videoCodec)
        assertEquals("vp8", defaults.backupCodec?.codec)
        assertEquals(
            livekit.org.webrtc.RtpParameters.DegradationPreference.MAINTAIN_RESOLUTION,
            defaults.degradationPreference,
        )
        assertEquals(5_400_000, defaults.videoEncoding?.maxBitrate)
        assertEquals(30, defaults.videoEncoding?.maxFps)
        assertEquals(true, defaults.simulcast)
    }

    @Test
    fun cameraOnReportsLocalOn() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        val engine = newEngine(gateway, core)
        runCurrent()
        engine.connect("wss://livekit.example", "token", 1u)
        gateway.addParticipant("bob", "Bob")
        gateway.publishVideo("bob", "cam-bob", width = 1280, height = 720)
        runCurrent()

        engine.setCamera(true)
        runCurrent()

        assertEquals(listOf(true), gateway.cameras)
        val report = core.reports.last().second
        assertEquals(true, report.local.cameraOn)
        assertEquals("local-camera", report.participants.first().camera?.trackSid)
        assertEquals("cam-bob", report.participants.last().camera?.trackSid)
        assertEquals(1280u, report.participants.last().camera?.width)
    }

    @Test
    fun cameraWithoutPermissionIsUnavailable() = runTest {
        val gateway = FakeRoomGateway().apply {
            cameraUnavailable = "camera (CAMERA permission is not granted)"
        }
        val core = FakeCore()
        val engine = newEngine(gateway, core)
        runCurrent()
        engine.connect("wss://livekit.example", "token", 1u)
        runCurrent()

        try {
            engine.setCamera(true)
            fail("the camera must not be published without the permission")
        } catch (error: MediaException.Unavailable) {
            assertEquals("camera (CAMERA permission is not granted)", error.what)
        }
        assertTrue(gateway.cameras.isEmpty())
        assertEquals(false, core.reports.last().second.local.cameraOn)
    }

    @Test
    fun demandedTrackSubscribesOnce() = runTest {
        val gateway = FakeRoomGateway()
        val engine = newEngine(gateway, FakeCore())
        runCurrent()
        engine.connect("wss://livekit.example", "token", 1u)
        val camera = gateway.publishVideo("bob", "cam-bob")
        runCurrent()
        assertEquals("a tile nobody asked for is left alone", 0, camera.subscribes)

        engine.setVideoDemands(listOf(VideoDemand("cam-bob", 320u, 180u, false)))
        runCurrent()

        assertEquals("the tile on screen subscribes, once", 1, camera.subscribes)
        assertTrue(camera.desired)
    }

    @Test
    fun repeatedSpeakerEventsSendNoSubscriptionCalls() = runTest {
        val gateway = FakeRoomGateway()
        val engine = newEngine(gateway, FakeCore())
        runCurrent()
        engine.connect("wss://livekit.example", "token", 1u)
        val camera = gateway.publishVideo("bob", "cam-bob")
        engine.setVideoDemands(listOf(VideoDemand("cam-bob", 320u, 180u, false)))
        runCurrent()
        assertEquals(1, camera.subscribes)

        repeat(5) { gateway.setSpeaking(setOf("bob")) }
        gateway.emit(RoomGateway.Event.ParticipantJoined("sam"))
        engine.setVideoDemands(listOf(VideoDemand("cam-bob", 320u, 180u, false)))
        runCurrent()

        assertEquals("no subscribe call for events that change nothing", 1, camera.subscribes)
    }

    @Test
    fun aTileThatLeavesTheScreenIsUnsubscribed() = runTest {
        val gateway = FakeRoomGateway()
        val engine = newEngine(gateway, FakeCore())
        runCurrent()
        engine.connect("wss://livekit.example", "token", 1u)
        val bob = gateway.publishVideo("bob", "cam-bob")
        val sam = gateway.publishVideo("sam", "cam-sam")
        engine.setVideoDemands(listOf(VideoDemand("cam-bob", 320u, 180u, false), VideoDemand("cam-sam", 320u, 180u, false)))
        runCurrent()
        assertTrue(bob.desired && sam.desired)

        // Sam's tile scrolls off: Sam's camera is no longer watched.
        engine.setVideoDemands(listOf(VideoDemand("cam-bob", 320u, 180u, false)))
        runCurrent()

        assertFalse("the tile that left the screen downloads nothing", sam.desired)
        assertEquals(1, sam.unsubscribes)
        assertTrue(bob.desired)
        assertEquals("the tile still on screen is not touched", 1, bob.subscribes)
        assertEquals(0, bob.unsubscribes)
    }

    @Test
    fun joiningSubscribesOnlyMicsAndTheSoundboard() = runTest {
        val gateway = FakeRoomGateway()
        gateway.addParticipant("bob")
        val mic = gateway.publishAudio("bob")
        val soundboard = gateway.publishAudio("bob", "sb-bob", TrackSource.Unknown, SOUNDBOARD_TRACK_NAME)
        val camera = gateway.publishVideo("bob", "cam-bob")
        val share = gateway.publishVideo("bob", "share-bob", camera = false)
        val shareAudio = gateway.publishAudio("bob", "share-audio-bob", TrackSource.ScreenShareAudio)
        val other = gateway.publishAudio("bob", "other-bob", TrackSource.Unknown, "music")
        val engine = newEngine(gateway, FakeCore())
        runCurrent()

        engine.connect("wss://livekit.example", "token", 1u)
        runCurrent()

        assertTrue("the mic plays", mic.desired)
        assertTrue("the soundboard plays", soundboard.desired)
        assertFalse("a camera waits for Watch", camera.desired)
        assertFalse("a share waits for Watch", share.desired)
        assertFalse("share audio waits for its share", shareAudio.desired)
        assertFalse("an unknown track is not subscribed", other.desired)
        assertEquals("one subscribe each", listOf(1, 1), listOf(mic.subscribes, soundboard.subscribes))
    }

    @Test
    fun theSoundboardAtZeroDropsItsTracksAndRaisingItBringsThemBack() = runTest {
        val gateway = FakeRoomGateway()
        gateway.addParticipant("bob")
        val mic = gateway.publishAudio("bob")
        val soundboard = gateway.publishAudio("bob", "sb-bob", TrackSource.Unknown, SOUNDBOARD_TRACK_NAME)
        val engine = newEngine(gateway, FakeCore())
        runCurrent()
        engine.connect("wss://livekit.example", "token", 1u)
        runCurrent()

        engine.setSoundboardVolume(0u)
        runCurrent()
        assertFalse("nothing of it downloads", soundboard.desired)
        assertTrue("the mic is left alone", mic.desired)

        engine.setSoundboardVolume(30u)
        runCurrent()
        assertTrue(soundboard.desired)
        assertEquals(2, soundboard.subscribes)
    }

    @Test
    fun aMicPublishedMidCallIsSubscribed() = runTest {
        val gateway = FakeRoomGateway()
        val engine = newEngine(gateway, FakeCore())
        runCurrent()
        engine.connect("wss://livekit.example", "token", 1u)
        runCurrent()

        val mic = gateway.publishAudio("bob")
        val shareAudio = gateway.publishAudio("bob", "share-audio-bob", TrackSource.ScreenShareAudio)
        runCurrent()

        assertTrue(mic.desired)
        assertFalse(shareAudio.desired)
    }

    @Test
    fun watchingAShareSubscribesItsAudioAndStoppingUnsubscribesBoth() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        val engine = newEngine(gateway, core)
        runCurrent()
        engine.connect("wss://livekit.example", "token", 1u)
        val share = gateway.publishVideo("bob", "share-bob", camera = false)
        val shareAudio = gateway.publishAudio("bob", "share-audio-bob", TrackSource.ScreenShareAudio)
        val camera = gateway.publishVideo("bob", "cam-bob")
        runCurrent()
        assertTrue("share audio is reported before it is watched",
            core.reports.last().second.participants.last().screenShareAudio)

        engine.setVideoDemands(listOf(VideoDemand("share-bob", 1080u, 1920u, true)))
        runCurrent()
        assertTrue(share.desired && shareAudio.desired)
        assertFalse("watching a screen does not watch the camera", camera.desired)

        engine.setVideoDemands(emptyList())
        runCurrent()
        assertFalse(share.desired)
        assertFalse(shareAudio.desired)
    }

    @Test
    fun watchingWithNoTileDownloadsNothingYet() = runTest {
        val gateway = FakeRoomGateway()
        val engine = newEngine(gateway, FakeCore())
        runCurrent()
        engine.connect("wss://livekit.example", "token", 1u)
        val camera = gateway.publishVideo("bob", "cam-bob")
        engine.setWatchedStreams(listOf(WatchedStream("bob", WatchKind.CAMERA)))
        runCurrent()

        assertFalse("a watch with no tile subscribes nothing until a tile shows it", camera.desired)

        engine.setVideoDemands(listOf(VideoDemand("cam-bob", 320u, 180u, false)))
        runCurrent()
        assertTrue(camera.desired)
    }

    @Test
    fun aWatchedPictureThatLeavesTheScreenStaysSubscribedUntilStopWatching() = runTest {
        val gateway = FakeRoomGateway()
        val engine = newEngine(gateway, FakeCore())
        runCurrent()
        engine.connect("wss://livekit.example", "token", 1u)
        val share = gateway.publishVideo("bob", "share-bob", camera = false)
        val shareAudio = gateway.publishAudio("bob", "share-audio-bob", TrackSource.ScreenShareAudio)
        engine.setWatchedStreams(listOf(WatchedStream("bob", WatchKind.SCREEN)))
        engine.setVideoDemands(listOf(VideoDemand("share-bob", 1080u, 1920u, true)))
        runCurrent()
        assertTrue(share.desired && shareAudio.desired)

        // The call view closes: the share is paused (the SDK's adaptive stream), not dropped.
        engine.setVideoDemands(emptyList())
        runCurrent()
        assertTrue("paused, still subscribed", share.desired)
        assertTrue("the share's audio keeps playing", shareAudio.desired)
        assertEquals("no unsubscribe for a pause", 0, share.unsubscribes)

        engine.setVideoDemands(listOf(VideoDemand("share-bob", 1080u, 1920u, true)))
        runCurrent()
        assertEquals("back on screen with no new subscribe", 1, share.subscribes)

        // Stop watching: both go.
        engine.setWatchedStreams(emptyList())
        engine.setVideoDemands(emptyList())
        runCurrent()
        assertFalse(share.desired)
        assertFalse(shareAudio.desired)
    }

    @Test
    fun aWatchedShareAudioPublishedLaterIsReceived() = runTest {
        val gateway = FakeRoomGateway()
        val engine = newEngine(gateway, FakeCore())
        runCurrent()
        engine.connect("wss://livekit.example", "token", 1u)
        gateway.publishVideo("bob", "share-bob", camera = false)
        engine.setWatchedStreams(listOf(WatchedStream("bob", WatchKind.SCREEN)))
        runCurrent()

        val shareAudio = gateway.publishAudio("bob", "share-audio-bob", TrackSource.ScreenShareAudio)
        runCurrent()
        assertTrue(shareAudio.desired)
    }

    @Test
    fun aNewCallForgetsTheWatches() = runTest {
        val gateway = FakeRoomGateway()
        val engine = newEngine(gateway, FakeCore())
        runCurrent()
        engine.connect("wss://livekit.example", "token", 1u)
        engine.setWatchedStreams(listOf(WatchedStream("bob", WatchKind.SCREEN)))
        runCurrent()
        engine.disconnect()
        engine.connect("wss://livekit.example", "token", 2u)
        gateway.publishVideo("bob", "share-bob", camera = false)
        val shareAudio = gateway.publishAudio("bob", "share-audio-bob", TrackSource.ScreenShareAudio)
        runCurrent()

        assertFalse("a watch from the last call receives nothing in this one", shareAudio.desired)
    }

    @Test
    fun subscriptionsComeBackAfterAReconnect() = runTest {
        val gateway = FakeRoomGateway()
        val engine = newEngine(gateway, FakeCore())
        runCurrent()
        engine.connect("wss://livekit.example", "token", 1u)
        val mic = gateway.publishAudio("bob")
        val camera = gateway.publishVideo("bob", "cam-bob")
        engine.setVideoDemands(listOf(VideoDemand("cam-bob", 320u, 180u, false)))
        runCurrent()
        assertTrue(mic.desired && camera.desired)

        gateway.emit(RoomGateway.Event.Reconnecting)
        gateway.forgetSubscriptions()
        gateway.emit(RoomGateway.Event.Reconnected)
        runCurrent()

        assertTrue("the mic is asked for again", mic.desired)
        assertTrue("the watched camera is asked for again", camera.desired)
        assertEquals(2, mic.subscribes)
    }

    @Test
    fun micsComeBackWhenAFullReconnectReplacesThePublicationsBeforeReconnected() = runTest {
        val gateway = FakeRoomGateway()
        val engine = newEngine(gateway, FakeCore())
        runCurrent()
        engine.connect("wss://livekit.example", "token", 1u)
        gateway.publishAudio("bob")
        gateway.publishAudio("bob", "sb-bob", TrackSource.Unknown, SOUNDBOARD_TRACK_NAME)
        gateway.publishVideo("bob", "share-bob", camera = false)
        runCurrent()

        gateway.emit(RoomGateway.Event.Reconnecting)
        runCurrent()
        // The SDK has rebuilt the participants (same sids, new objects) before it says Reconnected.
        val fresh = gateway.replacePublications()
        gateway.emit(RoomGateway.Event.Reconnected)
        runCurrent()

        assertTrue("the new mic is subscribed", fresh.getValue("mic-bob").desired)
        assertTrue("the new soundboard is subscribed", fresh.getValue("sb-bob").desired)
    }

    @Test
    fun aTrackSubscribedWhileDeafenedNeverPlays() = runTest {
        val gateway = FakeRoomGateway()
        val engine = newEngine(gateway, FakeCore())
        runCurrent()
        engine.connect("wss://livekit.example", "token", 1u)
        engine.setScreenShareVolume("bob", 50u)
        engine.setDeafened(true)
        runCurrent()

        // Checked before the engine runs: the gateway already put the deafen and volume on it.
        val share = gateway.subscribe("bob", screenShareAudio = true)
        assertFalse(share.enabled)
        assertEquals(0.5, share.volume, 1e-9)
    }

    @Test
    fun subscriptionsComeBackAfterARejoin() = runTest {
        val gateway = FakeRoomGateway()
        val engine = newEngine(gateway, FakeCore())
        runCurrent()
        engine.connect("wss://livekit.example", "token", 1u)
        val mic = gateway.publishAudio("bob")
        val camera = gateway.publishVideo("bob", "cam-bob")
        val share = gateway.publishVideo("bob", "share-bob", camera = false)
        engine.setVideoDemands(listOf(VideoDemand("cam-bob", 320u, 180u, false)))
        runCurrent()

        gateway.forgetSubscriptions()
        gateway.drop()
        runCurrent()
        advanceTimeBy(1_000)
        runCurrent()

        assertEquals("rejoined", 2, gateway.connects.size)
        assertTrue(mic.desired)
        assertTrue("the camera still on screen", camera.desired)
        assertFalse("the share nobody watches", share.desired)
    }

    @Test
    fun lateVideoTrackFollowsDemands() = runTest {
        val gateway = FakeRoomGateway()
        val engine = newEngine(gateway, FakeCore())
        runCurrent()
        engine.connect("wss://livekit.example", "token", 1u)
        engine.setVideoDemands(listOf(VideoDemand("cam-bob", 320u, 180u, false)))
        runCurrent()

        val late = gateway.publishVideo("bob", "cam-bob")
        runCurrent()

        assertEquals("a camera published after the demand is subscribed, once", 1, late.subscribes)
    }

    @Test
    fun cameraOffReportsNoCameraAndCameraOffLocal() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        val engine = newEngine(gateway, core)
        runCurrent()
        engine.connect("wss://livekit.example", "token", 1u)
        engine.setCamera(true)
        runCurrent()
        assertEquals(true, core.reports.last().second.local.cameraOn)

        engine.setCamera(false)
        runCurrent()

        val report = core.reports.last().second
        assertEquals(false, report.local.cameraOn)
        assertNull("a camera turned off shows no frozen frame", report.participants.first().camera)
        assertEquals("the publication stays, muted, as in the SDK", true, gateway.localCamera?.muted)

        engine.setCamera(true)
        runCurrent()
        assertEquals(true, core.reports.last().second.local.cameraOn)
        assertEquals("local-camera", core.reports.last().second.participants.first().camera?.trackSid)
    }

    @Test
    fun mutedRemoteCameraIsReportedWithoutVideoAndUnmutingBringsItBack() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        val engine = newEngine(gateway, core)
        runCurrent()
        engine.connect("wss://livekit.example", "token", 1u)
        gateway.addParticipant("bob", "Bob")
        gateway.publishVideo("bob", "cam-bob")
        runCurrent()
        assertEquals("cam-bob", core.reports.last().second.participants.last().camera?.trackSid)

        gateway.muteVideo("bob", "cam-bob", true)
        runCurrent()
        assertNull("the grid shows the avatar", core.reports.last().second.participants.last().camera)

        gateway.muteVideo("bob", "cam-bob", false)
        runCurrent()
        assertEquals("cam-bob", core.reports.last().second.participants.last().camera?.trackSid)
    }

    @Test
    fun mutedScreenShareIsNotReported() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        val engine = newEngine(gateway, core)
        runCurrent()
        engine.connect("wss://livekit.example", "token", 1u)
        gateway.addParticipant("bob", "Bob")
        gateway.publishVideo("bob", "share-bob", camera = false)
        runCurrent()
        assertEquals("share-bob", core.reports.last().second.participants.last().screenShare?.trackSid)

        gateway.muteVideo("bob", "share-bob", true)
        runCurrent()
        assertNull(core.reports.last().second.participants.last().screenShare)
    }

    /**
     * The first unmute of a call, its publish still under way: the connection drops and comes back
     * quickly (the SDK says nothing to the room about that), the request is lost, and the publish
     * fails when it times out (#1481). Returns the hold that publish waits on.
     */
    private fun kotlinx.coroutines.test.TestScope.unmuteStillPublishing(
        gateway: FakeRoomGateway,
        core: FakeCore,
    ): Pair<LiveKitMediaEngine, CompletableDeferred<Unit>> {
        // Somebody to be heard by: alone, the engine does not join again for the mic.
        gateway.addParticipant("bob")
        val engine = newEngine(gateway, core)
        runCurrent()
        engine.setMuted(true)
        runCurrent()
        val held = CompletableDeferred<Unit>()
        backgroundScope.launch { engine.connect("wss://livekit.example", "token", 1u) }
        runCurrent()
        gateway.mic.clear()
        gateway.micHold = held
        engine.setMuted(false)
        runCurrent()
        assertEquals(listOf(true), gateway.mic)
        gateway.micHold = null
        return engine to held
    }

    private fun kotlinx.coroutines.test.TestScope.lose(held: CompletableDeferred<Unit>) {
        held.completeExceptionally(IllegalStateException("the mic was not published"))
        runCurrent()
    }

    private fun kotlinx.coroutines.test.TestScope.pass(ms: Long) {
        advanceTimeBy(ms)
        runCurrent()
    }

    private fun kotlinx.coroutines.test.TestScope.waitOutTheRetries() = pass(60_000)

    @Test
    fun aMicWhosePublishDidNotFinishIsPublishedAgain() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        val (engine, held) = unmuteStillPublishing(gateway, core)

        lose(held)
        pass(900)
        assertEquals("not into the connection that was just lost", listOf(true), gateway.mic)
        gateway.failMic = 1
        pass(100)
        pass(1_900)
        assertEquals(listOf(true), gateway.mic)
        pass(100)
        assertEquals(listOf(true, true), gateway.mic)

        waitOutTheRetries()
        assertEquals("and no more once it worked", listOf(true, true), gateway.mic)
        assertFalse(core.reports.last().second.muted)
        assertFalse(engine.micUnpublished.value)
    }

    @Test
    fun aMicPublishThatFinishesLateIsNotMadeAgain() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        val (_, held) = unmuteStillPublishing(gateway, core)

        held.complete(Unit)
        waitOutTheRetries()

        assertEquals(listOf(true), gateway.mic)
        assertFalse(core.reports.last().second.muted)
    }

    @Test
    fun aMicThatCannotBePublishedShowsOffAndSaysWhyUntilTheUserUnmutes() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        val (engine, held) = unmuteStillPublishing(gateway, core)
        // Three tries, the publish of a fresh join, and three more.
        gateway.failMic = 7

        lose(held)
        pass(13_900)
        assertEquals("still trying in the same room", 1, gateway.connects.size)
        pass(600)
        assertEquals("then the room is joined again", 2, gateway.connects.size)
        pass(13_900)
        assertFalse("still trying", core.reports.last().second.muted)
        pass(100)
        assertTrue(core.reports.last().second.muted)
        assertTrue(engine.micUnpublished.value)
        assertEquals("every try made, then taken down", 0, gateway.failMic)
        assertEquals(listOf(true, false), gateway.mic)
        assertFalse(gateway.micOpen)
        waitOutTheRetries()
        assertEquals("joined again once only", 2, gateway.connects.size)

        engine.setDeafened(true)
        engine.setDeafened(false)
        waitOutTheRetries()
        assertTrue("still muted, so still said", core.reports.last().second.muted && engine.micUnpublished.value)

        engine.setMuted(false)
        runCurrent()
        assertFalse(engine.micUnpublished.value)
        assertFalse(core.reports.last().second.muted)
        assertEquals(true, gateway.mic.last())
    }

    @Test
    fun aRetryNobodyAnswersEndsInAFreshJoinThatPublishesTheMic() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        val (engine, held) = unmuteStillPublishing(gateway, core)
        lose(held)
        gateway.micHold = CompletableDeferred()
        pass(1_000)
        assertEquals(listOf(true, true), gateway.mic)
        gateway.micHold = null

        pass(13_000)
        assertEquals("the old room is left first", 1, gateway.disconnects)
        assertEquals(MediaStatus.Reconnecting(1u), core.reports.last().second.status)
        pass(500)

        assertEquals(2, gateway.connects.size)
        assertEquals("published at once, not behind the lost one", listOf(true, true, true), gateway.mic)
        waitOutTheRetries()
        assertEquals(2, gateway.connects.size)
        assertEquals(MediaStatus.Connected, core.reports.last().second.status)
        assertFalse(core.reports.last().second.muted)
        assertFalse(engine.micUnpublished.value)
        assertTrue(gateway.micOpen)
    }

    /** The server may hold the lost request, so an unmute after it may never be answered. */
    @Test
    fun anUnmuteAfterALostPublishDoesNotWaitLongForAnAnswer() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        val (engine, held) = unmuteStillPublishing(gateway, core)
        lose(held)
        engine.setMuted(true)
        runCurrent()
        gateway.micHold = CompletableDeferred()
        engine.setMuted(false)
        runCurrent()
        assertEquals("tried at once", listOf(true, false, true), gateway.mic)
        gateway.micHold = null

        pass(14_500)

        assertEquals(2, gateway.connects.size)
        assertEquals(listOf(true, false, true, true), gateway.mic)
        assertFalse(core.reports.last().second.muted)
    }

    /** A publish of any kind, not only a retry, goes with the session it was made in. */
    @Test
    fun aFirstPublishLostToAFullReconnectDoesNotHoldUpTheNext() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        val (_, held) = unmuteStillPublishing(gateway, core)

        emit(gateway, RoomGateway.Event.Reconnecting)
        emit(gateway, RoomGateway.Event.Reconnected)

        assertFalse("nobody answered it", held.isCompleted)
        assertEquals(listOf(true, true), gateway.mic)
        waitOutTheRetries()
        assertEquals(listOf(true, true), gateway.mic)
        assertEquals(1, gateway.connects.size)
        assertFalse(core.reports.last().second.muted)
    }

    /** [change] while the mic is being published silences it. */
    private fun closesTheMic(atOnce: Boolean, change: suspend FakeRoomGateway.(LiveKitMediaEngine) -> Unit) = runTest {
        val gateway = FakeRoomGateway()
        val (engine, _) = unmuteStillPublishing(gateway, FakeCore())
        assertTrue(gateway.micOpen)

        gateway.change(engine)
        if (atOnce) assertFalse("before the engine's turn", gateway.micOpen)
        runCurrent()

        assertFalse(gateway.micOpen)
        assertEquals(listOf(true), gateway.mic)
        waitOutTheRetries()
        assertFalse(gateway.micOpen)
    }

    @Test
    fun aMuteClosesTheMicAtOnce() = closesTheMic(atOnce = true) { it.setMuted(true) }

    @Test
    fun aDeafenClosesTheMicAtOnce() = closesTheMic(atOnce = true) { it.setDeafened(true) }

    @Test
    fun leavingClosesTheMicAtOnce() = closesTheMic(atOnce = true) { it.disconnect() }

    @Test
    fun aLostRightToSpeakClosesTheMic() =
        closesTheMic(atOnce = false) { changeRights { canPublishMicrophone = false } }

    @Test
    fun onlyTheNewestMuteAndDeafenOpenTheMic() = runTest {
        val gateway = FakeRoomGateway()
        val (engine, _) = unmuteStillPublishing(gateway, FakeCore())
        engine.setMuted(true)
        engine.setMuted(false)
        engine.setMuted(true)
        runCurrent()
        assertFalse(gateway.micOpen)

        engine.setDeafened(true)
        engine.setMuted(false)
        runCurrent()
        assertFalse("still deafened", gateway.micOpen)
        engine.setDeafened(false)
        assertFalse("not before the engine's turn", gateway.micOpen)
        runCurrent()
        assertTrue("nothing holds it closed any more", gateway.micOpen)
        engine.setMuted(false)
        engine.setMuted(true)
        assertFalse("the unmute before it opens nothing", gateway.micOpen)
        runCurrent()
        assertFalse(gateway.micOpen)
    }

    @Test
    fun aRejoinOpensTheMicOnlyIfItIsStillWanted() = runTest {
        val gateway = FakeRoomGateway()
        val engine = newEngine(gateway, FakeCore())
        runCurrent()
        engine.connect("wss://livekit.example", "token", 1u)
        assertTrue(gateway.micOpen)
        gateway.drop()
        runCurrent()
        assertFalse("no room", gateway.micOpen)
        pass(500)
        assertTrue(gateway.micOpen)
        gateway.drop()
        runCurrent()
        engine.setMuted(true)
        pass(10_000)
        assertFalse(gateway.micOpen)
    }

    /** What the user or the room does while the mic waits to be published again wins. */
    private fun whileTheMicWaits(expected: List<Boolean>, change: suspend FakeRoomGateway.(LiveKitMediaEngine) -> Unit) = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        val (engine, held) = unmuteStillPublishing(gateway, core)
        lose(held)

        gateway.change(engine)
        waitOutTheRetries()

        assertEquals(expected, gateway.mic)
        assertFalse("nothing was given up", engine.micUnpublished.value)
    }

    @Test
    fun aMuteEndsTheRetries() = whileTheMicWaits(listOf(true, false)) { it.setMuted(true) }

    @Test
    fun aDeafenEndsTheRetries() = whileTheMicWaits(listOf(true, false)) { it.setDeafened(true) }

    @Test
    fun leavingEndsTheRetries() = whileTheMicWaits(listOf(true)) { it.disconnect() }

    @Test
    fun aLostRightToSpeakEndsTheRetries() =
        whileTheMicWaits(listOf(true, false)) { changeRights { canPublishMicrophone = false } }

    @Test
    fun anotherCallPublishesItsOwnMicOnce() =
        whileTheMicWaits(listOf(true, true)) { it.connect("wss://livekit.example", "token", 2u) }

    @Test
    fun aMuteAndUnmutePublishesAtOnceAndOnlyOnce() = whileTheMicWaits(listOf(true, false, true)) {
        it.setMuted(true)
        it.setMuted(false)
    }

    @Test
    fun aDroppedRoomsRejoinPublishesTheMicOnce() = whileTheMicWaits(listOf(true, true)) { drop() }

    @Test
    fun aRetryInFlightGivesWayToTheReconnectsOwnPublish() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        val (engine, held) = unmuteStillPublishing(gateway, core)
        lose(held)
        gateway.micHold = CompletableDeferred()
        pass(1_000)
        assertEquals("the retry is under way", listOf(true, true), gateway.mic)
        val settling = CompletableDeferred<Unit>()
        gateway.micHold = settling

        emit(gateway, RoomGateway.Event.Reconnecting)
        emit(gateway, RoomGateway.Event.Reconnected)
        assertEquals("not behind the lost one", listOf(true, true, true), gateway.mic)
        waitOutTheRetries()
        assertFalse("the retry's end does not mute it", core.reports.last().second.muted)

        gateway.micHold = null
        settling.complete(Unit)
        waitOutTheRetries()
        assertEquals("published, and left on", listOf(true, true, true), gateway.mic)
        assertFalse(core.reports.last().second.muted)
        assertFalse(engine.micUnpublished.value)
    }

    @Test
    fun ofSeveralMicCallsOnlyTheNewestIsMadeAgain() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        val (_, held) = unmuteStillPublishing(gateway, core)
        // Queued behind the publish under way.
        emit(gateway, RoomGateway.Event.LocalPermissionsChanged(RoomGateway.Permissions(true)))

        lose(held)
        waitOutTheRetries()

        assertEquals(listOf(true, true), gateway.mic)
        assertFalse(core.reports.last().second.muted)
    }

    @Test
    fun joiningDoesNotWaitForTheMicsRetries() = runTest {
        val gateway = FakeRoomGateway().apply { failMic = 3 }
        val core = FakeCore()
        val engine = newEngine(gateway, core)
        runCurrent()

        engine.connect("wss://livekit.example", "token", 1u)

        assertEquals("joined at once", 0L, testScheduler.currentTime)
        assertEquals(MediaStatus.Connected, core.reports.last().second.status)
        engine.setCamera(true)
        assertEquals(listOf(true), gateway.cameras)
        engine.setPushToTalkHeld(true)
        runCurrent()
        assertTrue(gateway.pushToTalkHeld)
        assertEquals(emptyList<Boolean>(), gateway.mic)
        waitOutTheRetries()
        assertEquals(listOf(true), gateway.mic)
        assertTrue("the held button outlives the wait", gateway.pushToTalkHeld)
    }

    @Test
    fun aMicMutedWhileItWasPublishingIsNotPublishedAgain() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        val (engine, held) = unmuteStillPublishing(gateway, core)
        engine.setMuted(true)
        runCurrent()

        lose(held)
        waitOutTheRetries()

        assertEquals(listOf(true, false), gateway.mic)
        assertTrue(core.reports.last().second.muted)
    }

    @Test
    fun aMicDeafenedWhileItWasPublishingIsNotPublishedAgain() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        val (engine, held) = unmuteStillPublishing(gateway, core)
        engine.setDeafened(true)
        runCurrent()

        lose(held)
        waitOutTheRetries()

        assertEquals(listOf(true, false), gateway.mic)
        assertTrue(core.reports.last().second.deafened)
    }

    @Test
    fun aCallLeftWhileTheMicWasPublishingPublishesNothing() = runTest {
        val gateway = FakeRoomGateway()
        val (engine, held) = unmuteStillPublishing(gateway, FakeCore())
        backgroundScope.launch { engine.disconnect() }
        runCurrent()

        lose(held)
        waitOutTheRetries()

        assertEquals(listOf(true), gateway.mic)
    }

    @Test
    fun aMicNoLongerAllowedWhileItWasPublishingIsNotPublishedAgain() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        val (_, held) = unmuteStillPublishing(gateway, core)
        gateway.changeRights { canPublishMicrophone = false }
        runCurrent()

        lose(held)
        waitOutTheRetries()

        assertEquals(1, gateway.mic.count { it })
        assertTrue(core.reports.last().second.muted)
    }

    @Test
    fun aMicPublishCutOffByAFullReconnectWaitsForIt() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        val (_, held) = unmuteStillPublishing(gateway, core)
        emit(gateway, RoomGateway.Event.Reconnecting)

        lose(held)
        waitOutTheRetries()
        assertEquals("no room to publish on yet", listOf(true), gateway.mic)

        emit(gateway, RoomGateway.Event.Reconnected)
        assertEquals(listOf(true, true), gateway.mic)
        assertFalse(core.reports.last().second.muted)
    }

    // ---- leaving ----

    @Test
    fun nothingQueuedBeforeALeaveOpensTheMicAgain() = runTest {
        val gateway = FakeRoomGateway()
        val (engine, _) = unmuteStillPublishing(gateway, FakeCore())
        gateway.micOpens.clear()

        // Queued ahead of the leave's turn.
        gateway.setSpeaking(setOf("bob"))
        engine.setPushToTalkHeld(false)
        backgroundScope.launch(start = CoroutineStart.UNDISPATCHED) { engine.disconnect() }
        runCurrent()

        assertFalse("closed", gateway.micOpens.first())
        assertEquals("and never opened again", emptyList<Boolean>(), gateway.micOpens.filter { it })
    }

    @Test
    fun aLeaveWhoseCallerGivesUpStillLeaves() = runTest {
        val gateway = FakeRoomGateway()
        val (engine, _) = unmuteStillPublishing(gateway, FakeCore())

        val leaving = backgroundScope.launch(start = CoroutineStart.UNDISPATCHED) { engine.disconnect() }
        leaving.cancel()
        runCurrent()

        assertEquals("the room is left, not kept with a closed mic", 1, gateway.disconnects)
    }

    @Test
    fun theNextCallsMicOpensAfterALeave() = runTest {
        val gateway = FakeRoomGateway()
        val engine = newEngine(gateway, FakeCore())
        runCurrent()
        engine.connect("wss://livekit.example", "token", 1u)
        engine.disconnect()
        assertFalse(gateway.micOpen)

        engine.connect("wss://livekit.example", "token", 2u)

        assertTrue(gateway.micOpen)
    }

    // ---- a slow quick reconnect ----

    @Test
    fun theTimeTheConnectionIsDownDoesNotCountAgainstTheMic() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        val (engine, held) = unmuteStillPublishing(gateway, core)
        lose(held)
        val answer = CompletableDeferred<Unit>()
        gateway.micHold = answer
        gateway.up = false
        pass(30_000)
        assertEquals("not joined again", 1, gateway.connects.size)
        gateway.up = true
        pass(5_000)
        answer.complete(Unit)
        waitOutTheRetries()

        assertEquals(1, gateway.connects.size)
        assertEquals(listOf(true, true), gateway.mic)
        assertFalse(core.reports.last().second.muted)
        assertFalse(engine.micUnpublished.value)
    }

    // ---- alone in the room ----

    /** The first unmute's publish is lost, and every retry goes unanswered, with nobody else there. */
    private fun kotlinx.coroutines.test.TestScope.unmuteLostWhileAlone(
        gateway: FakeRoomGateway,
        core: FakeCore,
    ): LiveKitMediaEngine {
        val (engine, held) = unmuteStillPublishing(gateway, core)
        gateway.removeParticipant("bob")
        lose(held)
        gateway.micHold = CompletableDeferred()
        pass(60_000)
        gateway.micHold = null
        assertEquals("a leave would end the call, and ring again", 0, gateway.disconnects)
        assertEquals(1, gateway.connects.size)
        assertFalse(core.reports.last().second.muted)
        assertFalse(engine.micUnpublished.value)
        return engine
    }

    private fun kotlinx.coroutines.test.TestScope.somebodyJoins(gateway: FakeRoomGateway) {
        gateway.addParticipant("carol")
        gateway.emit(RoomGateway.Event.ParticipantJoined("carol"))
        pass(2_000)
    }

    @Test
    fun aloneTheRoomIsJoinedAgainOnlyOnceSomebodyElseIsThere() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        unmuteLostWhileAlone(gateway, core)
        val tries = gateway.mic.size

        somebodyJoins(gateway)

        assertEquals(2, gateway.connects.size)
        assertEquals("published on the fresh join", tries + 1, gateway.mic.size)
        assertTrue(gateway.mic.last())
        assertFalse(core.reports.last().second.muted)
    }

    private fun aloneThen(change: suspend LiveKitMediaEngine.() -> Unit, connects: Int) = runTest {
        val gateway = FakeRoomGateway()
        val engine = unmuteLostWhileAlone(gateway, FakeCore())

        engine.change()
        runCurrent()
        somebodyJoins(gateway)
        waitOutTheRetries()

        assertEquals(connects, gateway.connects.size)
    }

    @Test
    fun aMuteWhileAloneCancelsTheRejoin() = aloneThen({ setMuted(true) }, connects = 1)

    @Test
    fun aLeaveWhileAloneCancelsTheRejoin() = aloneThen({ disconnect() }, connects = 1)

    @Test
    fun aNewCallWhileAloneCancelsTheRejoin() =
        aloneThen({ connect("wss://livekit.example", "token", 2u) }, connects = 2)

    // ---- a full reconnect that ends with Connected ----

    @Test
    fun aFullReconnectThatEndsWithConnectedDoesNotWaitForALostPublish() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        val (_, held) = unmuteStillPublishing(gateway, core)

        emit(gateway, RoomGateway.Event.Reconnecting)
        // The fake brings the room back on Reconnected only.
        gateway.finishReconnect()
        emit(gateway, RoomGateway.Event.Connected)

        assertFalse("nobody answered it", held.isCompleted)
        assertEquals(listOf(true, true), gateway.mic)
        waitOutTheRetries()
        assertEquals(1, gateway.connects.size)
        assertFalse(core.reports.last().second.muted)
    }

    // ---- while the room is joined again for the mic ----

    /** A mic that was not answered, and the room left to join again for it, not yet joined. */
    private fun kotlinx.coroutines.test.TestScope.rejoiningForTheMic(
        gateway: FakeRoomGateway,
        core: FakeCore,
    ): LiveKitMediaEngine {
        val (engine, held) = unmuteStillPublishing(gateway, core)
        lose(held)
        gateway.micHold = CompletableDeferred()
        pass(14_000)
        gateway.micHold = null
        assertEquals("left, to join again", 1, gateway.disconnects)
        assertEquals(1, gateway.connects.size)
        gateway.mic.clear()
        return engine
    }

    @Test
    fun aMuteDuringTheMicsRejoinIsKept() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        val engine = rejoiningForTheMic(gateway, core)

        engine.setMuted(true)
        waitOutTheRetries()

        assertEquals(2, gateway.connects.size)
        assertFalse("not published", gateway.mic.any { it })
        assertFalse(gateway.micOpen)
        assertTrue(core.reports.last().second.muted)
    }

    @Test
    fun aLeaveDuringTheMicsRejoinEndsIt() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        val engine = rejoiningForTheMic(gateway, core)

        engine.disconnect()
        waitOutTheRetries()

        assertEquals(1, gateway.connects.size)
        assertEquals(emptyList<Boolean>(), gateway.mic)
        assertFalse(gateway.micOpen)
    }

    @Test
    fun aNewCallDuringTheMicsRejoinIsTheOnlyOneJoined() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        val engine = rejoiningForTheMic(gateway, core)

        engine.connect("wss://livekit.example", "second", 2u)
        waitOutTheRetries()

        assertEquals(listOf("token", "second"), gateway.connects.map { it.second })
        assertEquals(listOf(true), gateway.mic)
        assertEquals(2uL, core.reports.last().first)
    }

    @Test
    fun aJoinThatFailsDuringTheMicsRejoinIsTriedAgain() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        rejoiningForTheMic(gateway, core)
        gateway.failConnects = 3

        waitOutTheRetries()

        assertEquals(5, gateway.connects.size)
        assertEquals(listOf(true), gateway.mic)
        assertEquals(MediaStatus.Connected, core.reports.last().second.status)
        assertFalse(core.reports.last().second.muted)
    }
}
