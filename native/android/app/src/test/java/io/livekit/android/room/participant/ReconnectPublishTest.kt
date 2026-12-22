// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package io.livekit.android.room.participant

import android.Manifest
import android.app.Application
import app.semaphorechat.android.NativeSharingTestRunner
import io.livekit.android.room.DefaultsManager
import io.livekit.android.room.ReconnectType
import io.livekit.android.room.Room
import io.livekit.android.room.track.video.CaptureDispatchObserver
import io.livekit.android.room.track.LocalVideoTrack
import io.livekit.android.room.track.LocalVideoTrackOptions
import io.livekit.android.room.track.Track
import io.livekit.android.room.track.VideoCaptureParameter
import io.livekit.android.test.MockE2ETest
import io.livekit.android.test.mock.MockEglBase
import io.livekit.android.test.mock.MockRTCThreadToken
import io.livekit.android.test.mock.MockVideoCapturer
import io.livekit.android.test.mock.MockVideoSource
import io.livekit.android.test.mock.MockVideoStreamTrack
import io.livekit.android.test.mock.TestData
import io.livekit.android.webrtc.peerconnection.overrideExecutorAndDispatcher
import java.io.IOException
import java.util.concurrent.Executors
import kotlinx.coroutines.Deferred
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.async
import kotlinx.coroutines.asCoroutineDispatcher
import livekit.LivekitRtc
import livekit.org.webrtc.PeerConnection
import livekit.org.webrtc.VideoCapturer
import livekit.org.webrtc.VideoSource
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNotSame
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TestRule
import org.junit.runner.RunWith
import org.junit.runners.model.Statement
import org.robolectric.Shadows
import org.robolectric.annotation.Config

/**
 * The LiveKit patch's republish gate (#1426): while the SDK reconnects from scratch, a mic or
 * camera change waits until our tracks have been republished, and one turned off stays off.
 * Unpatched (livekit-android 2.31.0) every case fails:
 * `-Psemaphore.livekitPatch=off --tests '*ReconnectPublishTest'`.
 *
 * A case drops the connection ([drop]), lets the SDK reconnect ([rejoin], [subscriberUp],
 * [publisherUp]) and watches which tracks it asks the server to add.
 */
@OptIn(ExperimentalCoroutinesApi::class)
@RunWith(NativeSharingTestRunner::class)
@Config(sdk = [34], application = Application::class)
class ReconnectPublishTest : MockE2ETest() {

    /** The SDK's test base leaves the RTC thread on this case's dispatcher; see LocalParticipantPatchTest. */
    @get:Rule(order = Int.MIN_VALUE)
    val restoreRtcThread = TestRule { base, _ ->
        object : Statement() {
            override fun evaluate() {
                try {
                    base.evaluate()
                } finally {
                    val rtc = Executors.newSingleThreadExecutor { runnable ->
                        Thread(runnable, "LK_RTC_THREAD_restored").apply { isDaemon = true }
                    }
                    overrideExecutorAndDispatcher(rtc, rtc.asCoroutineDispatcher())
                }
            }
        }
    }

    /** Every track the client asked the server to add, in order. */
    private val added = mutableListOf<LivekitRtc.AddTrackRequest>()

    /** While set, a request to add a track gets no answer until [answer]. */
    private var holdAdds = false

    private val local get() = room.localParticipant

    private val mic get() = local.getTrackPublication(Track.Source.MICROPHONE)

    private val camera get() = local.getTrackPublication(Track.Source.CAMERA)

    @Before
    fun setUpRoom() {
        Shadows.shadowOf(context as Application)
            .grantPermissions(Manifest.permission.RECORD_AUDIO, Manifest.permission.CAMERA)
        room.setReconnectionType(ReconnectType.FORCE_FULL_RECONNECT)
        wsFactory.registerSignalRequestHandler { request ->
            if (!request.hasAddTrack()) return@registerSignalRequestHandler false
            added += request.addTrack
            holdAdds
        }
    }

    private fun settle() {
        coroutineRule.dispatcher.scheduler.advanceTimeBy(100)
        coroutineRule.dispatcher.scheduler.runCurrent()
    }

    /** Publishes the mic, and the camera when [withCamera], then forgets that they were added. */
    private suspend fun publish(withCamera: Boolean = false) {
        assertTrue(local.setMicrophoneEnabled(true))
        if (withCamera) assertTrue(local.publishVideoTrack(cameraTrack()))
        // As a real publish does: the reconnect then waits for the publisher before republishing.
        component.rtcEngine().negotiatePublisher()
        settle()
        added.clear()
    }

    private fun drop() {
        disconnectPeerConnection()
        coroutineRule.dispatcher.scheduler.advanceTimeBy(1000)
        assertEquals(Room.State.RECONNECTING, room.state)
    }

    /** The server's answer to the reconnect's join. */
    private fun rejoin() {
        wsFactory.listener.onOpen(wsFactory.ws, createOpenResponse(wsFactory.request))
        simulateMessageFromServer(TestData.JOIN)
        settle()
    }

    /** The receiving connection comes up: the room says Reconnected. */
    private fun subscriberUp() {
        connectPeerConnection()
        settle()
    }

    /** The sending connection comes up: the SDK republishes. */
    private fun publisherUp() {
        getPublisherPeerConnection().moveToIceConnectionState(PeerConnection.IceConnectionState.CONNECTED)
        settle()
    }

    private fun reconnect() {
        rejoin()
        subscriberUp()
        publisherUp()
    }

    private fun answer(request: LivekitRtc.AddTrackRequest) {
        simulateMessageFromServer(
            TestData.LOCAL_TRACK_PUBLISHED.toBuilder()
                .setTrackPublished(TestData.LOCAL_TRACK_PUBLISHED.trackPublished.toBuilder().setCid(request.cid))
                .build(),
        )
        settle()
    }

    /** [change] as the app makes it, without waiting; a refusal by exception reads as false. */
    private fun change(change: suspend () -> Boolean): Deferred<Boolean> =
        coroutineRule.scope.async { runCatching { change() }.getOrDefault(false) }

    private suspend fun assertDone(result: Deferred<Boolean>, expected: Boolean) {
        assertTrue("the change is still waiting", result.isCompleted)
        assertEquals(expected, result.await())
    }

    @Test
    fun aMicFirstEnabledDuringTheReconnectIsAddedOnceTheRoomIsBack() = runTest {
        connect()
        drop()
        val enable = change { local.setMicrophoneEnabled(true) }
        rejoin()
        assertEquals("nothing is added before the connection is up", 0, added.size)

        subscriberUp()
        publisherUp()

        assertDone(enable, true)
        assertEquals(1, added.size)
        assertEquals(false, mic?.muted)
    }

    @Test
    fun aMutedMicEnabledBeforeTheRepublishEndsPublishedAndLive() = runTest {
        connect()
        publish()
        assertTrue(local.setMicrophoneEnabled(false))
        drop()
        rejoin()
        subscriberUp()
        assertEquals("Reconnected, not yet republished", Room.State.CONNECTED, room.state)

        val enable = change { local.setMicrophoneEnabled(true) }
        publisherUp()

        assertDone(enable, true)
        assertNotNull(mic)
        assertEquals(false, mic?.muted)
    }

    @Test
    fun aMicTurnedOffDuringTheDropIsNotRepublished() = runTest {
        connect()
        publish()
        drop()
        val disable = change { local.setMicrophoneEnabled(false) }
        reconnect()

        assertDone(disable, true)
        assertEquals(emptyList<LivekitRtc.AddTrackRequest>(), added)
        assertNull(mic)
    }

    @Test
    fun aCameraTurnedOffDuringTheDropIsNotRepublished() = runTest {
        connect()
        publish(withCamera = true)
        drop()
        val disable = change { local.setCameraEnabled(false) }
        reconnect()

        assertDone(disable, true)
        assertNull(camera)
        assertEquals("only the mic comes back", 1, added.size)
        assertNotNull(mic)
    }

    @Test
    fun anOffAfterAWaitingOnIsTheLastWordForTheMic() = runTest {
        connect()
        publish()
        drop()
        val enable = change { local.setMicrophoneEnabled(true) }
        val disable = change { local.setMicrophoneEnabled(false) }
        reconnect()

        assertDone(enable, true)
        assertDone(disable, true)
        assertEquals("never published, not even for a moment", emptyList<LivekitRtc.AddTrackRequest>(), added)
        assertNull(mic)
    }

    @Test
    fun anOffAfterAWaitingOnIsTheLastWordForTheCamera() = runTest {
        connect()
        publish(withCamera = true)
        assertTrue(local.setMicrophoneEnabled(false))
        drop()
        val enable = change { local.setCameraEnabled(true) }
        val disable = change { local.setCameraEnabled(false) }
        reconnect()

        assertDone(enable, true)
        assertDone(disable, true)
        assertEquals(emptyList<LivekitRtc.AddTrackRequest>(), added)
        assertNull(camera)
    }

    @Test
    fun aMicTurnedOffWhileItIsBeingRepublishedEndsMuted() = runTest {
        connect()
        publish()
        drop()
        holdAdds = true
        reconnect()
        val republish = added.single()
        val track = local.getOrCreateDefaultAudioTrack()

        val disable = change { local.setMicrophoneEnabled(false) }
        settle()
        assertFalse("silenced at once", track.enabled)
        holdAdds = false
        answer(republish)

        assertDone(disable, true)
        assertEquals(true, mic?.muted)
    }

    @Test
    fun leavingDuringTheReconnectRefusesAWaitingEnable() = runTest {
        connect()
        drop()
        val enable = change { local.setMicrophoneEnabled(true) }
        settle()
        assertFalse("waits for the reconnect", enable.isCompleted)

        room.disconnect()
        settle()

        assertDone(enable, false)
        assertEquals(emptyList<LivekitRtc.AddTrackRequest>(), added)
    }

    @Test
    fun anEnableWaitsOutFailedAttemptsAndIsAddedOnce() = runTest {
        connect()
        drop()
        val enable = change { local.setMicrophoneEnabled(true) }
        repeat(2) {
            val attempt = wsFactory.ws
            wsFactory.listener.onFailure(attempt, IOException("no server"), null)
            coroutineRule.dispatcher.scheduler.advanceTimeBy(5_000)
            assertNotSame("another attempt", attempt, wsFactory.ws)
        }
        assertFalse(enable.isCompleted)

        reconnect()

        assertDone(enable, true)
        assertEquals(1, added.size)
        assertEquals(false, mic?.muted)
    }

    private fun cameraTrack() = LocalVideoTrack(
        capturer = MockVideoCapturer(),
        source = MockVideoSource(),
        name = "",
        options = LocalVideoTrackOptions(
            isScreencast = false,
            deviceId = null,
            position = null,
            captureParams = VideoCaptureParameter(width = 1280, height = 720, maxFps = 30),
        ),
        rtcTrack = MockVideoStreamTrack(),
        peerConnectionFactory = component.peerConnectionFactory(),
        context = context,
        eglBase = MockEglBase(),
        defaultsManager = DefaultsManager(),
        // Makes new tracks only when the capture format changes, which no case here does.
        trackFactory = object : LocalVideoTrack.Factory {
            override fun create(
                capturer: VideoCapturer,
                source: VideoSource,
                name: String,
                options: LocalVideoTrackOptions,
                rtcTrack: livekit.org.webrtc.VideoTrack,
                dispatchObserver: CaptureDispatchObserver?,
            ): LocalVideoTrack = error("no new track is made here")
        },
        rtcThreadToken = MockRTCThreadToken(),
    )
}
