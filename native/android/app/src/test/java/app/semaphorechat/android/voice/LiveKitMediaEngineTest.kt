// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.voice

import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test
import uniffi.semaphore.MediaException
import uniffi.semaphore.MediaStatus
import uniffi.semaphore.ScreenShareRequest
import uniffi.semaphore.ShareResolution
import uniffi.semaphore.VideoDemand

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

        // 500, then doubling, capped at 15 s; unbounded.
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

    @Test
    fun aMicFailureLeavesTheEngineRunning() = runTest {
        // The first refusal is in connect's restore, the second inside the event collector.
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
            listOf("the mic and audio were not restored", "a room event was not handled"),
            log.messages,
        )
        assertTrue(log.errors.all { it is IllegalStateException && it.message == "the mic refused" })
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

    @Test
    fun screenShareIsUnavailable() = runTest {
        val gateway = FakeRoomGateway()
        val engine = newEngine(gateway, FakeCore())
        runCurrent()
        try {
            engine.startScreenShare(ScreenShareRequest(null, ShareResolution.P1080, 30u, false))
            fail("the screen share is not implemented")
        } catch (error: MediaException.Unavailable) {
            assertEquals("screen share", error.what)
        }
        engine.stopScreenShare()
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
    fun undemandedTrackIsNotUnsubscribed() = runTest {
        val gateway = FakeRoomGateway()
        val engine = newEngine(gateway, FakeCore())
        runCurrent()
        engine.connect("wss://livekit.example", "token", 1u)
        val bob = gateway.publishVideo("bob", "cam-bob")
        val sam = gateway.publishVideo("sam", "cam-sam")
        engine.setVideoDemands(listOf(VideoDemand("cam-bob", 320u, 180u, false), VideoDemand("cam-sam", 320u, 180u, false)))
        runCurrent()
        assertTrue(bob.desired && sam.desired)

        // Sam's tile scrolls off: adaptive stream pauses it, the engine leaves it subscribed.
        engine.setVideoDemands(listOf(VideoDemand("cam-bob", 320u, 180u, false)))
        runCurrent()

        assertTrue("the tile that left the screen stays subscribed", sam.desired)
        assertEquals(1, sam.subscribes)
        assertEquals(1, bob.subscribes)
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
}
