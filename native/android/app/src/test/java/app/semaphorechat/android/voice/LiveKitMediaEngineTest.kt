// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.voice

import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test
import uniffi.semaphore.MediaException
import uniffi.semaphore.MediaStatus
import uniffi.semaphore.ScreenShareRequest
import uniffi.semaphore.ShareResolution

/**
 * The engine's rules, over [FakeRoomGateway]: what it publishes, what deafen does, the volumes
 * that arrive late, the reports core gets, and the rejoin of a dropped call.
 */
@OptIn(ExperimentalCoroutinesApi::class)
class LiveKitMediaEngineTest {
    private fun kotlinx.coroutines.test.TestScope.newEngine(
        gateway: FakeRoomGateway,
        core: FakeCore,
    ) = LiveKitMediaEngine(gateway, core, backgroundScope)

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

        gateway.emit(RoomGateway.Event.Disconnected("network gone"))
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
        gateway.emit(RoomGateway.Event.Disconnected("network gone"))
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
        gateway.emit(RoomGateway.Event.Disconnected("network gone"))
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
    fun setCameraIsUnavailable() = runTest {
        val gateway = FakeRoomGateway()
        val engine = newEngine(gateway, FakeCore())
        runCurrent()
        try {
            engine.setCamera(true)
            fail("the camera is not implemented")
        } catch (error: MediaException.Unavailable) {
            assertEquals("camera", error.what)
        }
        try {
            engine.startScreenShare(ScreenShareRequest(null, ShareResolution.P1080, 30u, false))
            fail("the screen share is not implemented")
        } catch (error: MediaException.Unavailable) {
            assertEquals("screen share", error.what)
        }
        engine.stopScreenShare()
        engine.setVideoDemands(emptyList())
    }
}
