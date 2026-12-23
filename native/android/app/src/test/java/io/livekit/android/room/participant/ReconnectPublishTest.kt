// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package io.livekit.android.room.participant

import android.Manifest
import android.app.Application
import android.content.Intent
import app.semaphorechat.android.NativeSharingTestRunner
import io.livekit.android.room.DefaultsManager
import io.livekit.android.room.ReconnectType
import io.livekit.android.room.Room
import io.livekit.android.room.track.video.CaptureDispatchObserver
import io.livekit.android.room.track.LocalVideoTrack
import io.livekit.android.room.track.LocalVideoTrackOptions
import io.livekit.android.room.track.Track
import io.livekit.android.room.track.screencapture.ScreenCaptureParams
import io.livekit.android.room.track.VideoCaptureParameter
import io.livekit.android.test.MockE2ETest
import io.livekit.android.test.mock.MockEglBase
import io.livekit.android.test.mock.MockRTCThreadToken
import io.livekit.android.test.mock.MockVideoCapturer
import io.livekit.android.test.mock.MockVideoSource
import io.livekit.android.test.mock.MockVideoStreamTrack
import io.livekit.android.test.mock.TestData
import io.livekit.android.webrtc.peerconnection.overrideExecutorAndDispatcher
import io.livekit.android.util.LKLog
import io.livekit.android.util.LoggingLevel
import java.io.IOException
import java.util.concurrent.Executors
import kotlinx.coroutines.Deferred
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.async
import kotlinx.coroutines.asCoroutineDispatcher
import kotlinx.coroutines.runBlocking
import livekit.LivekitModels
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
 * camera change waits until our tracks have been republished, and one turned off stays off, as
 * does a screen share.
 * Without the patch (livekit-android 2.31.0, `-Psemaphore.livekitPatch=off --tests
 * '*ReconnectPublishTest'`) every case fails but four: [aScreenShareLeftOnIsRepublished] guards what
 * already worked, [aCameraTurnedOffWhileTheRoomClosesIsNotTouchedOnceDisposed] guards the
 * patch's own code, and the two about a publish nobody answers (#1481) pin what the SDK does,
 * which the engine's retry relies on.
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

    private val share get() = local.getTrackPublication(Track.Source.SCREEN_SHARE)

    private val camera get() = local.getTrackPublication(Track.Source.CAMERA)

    @Before
    fun setUpRoom() {
        Shadows.shadowOf(context as Application)
            .grantPermissions(Manifest.permission.RECORD_AUDIO, Manifest.permission.CAMERA)
        room.setReconnectionType(ReconnectType.FORCE_FULL_RECONNECT)
        wsFactory.registerSignalRequestHandler { request ->
            if (!request.hasAddTrack()) return@registerSignalRequestHandler false
            added += request.addTrack
            if (request.addTrack.source == LivekitModels.TrackSource.SCREEN_SHARE && !holdAdds) {
                // The harness answers every video track as a camera.
                wsFactory.receiveMessage(published(request.addTrack))
                return@registerSignalRequestHandler true
            }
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
        simulateMessageFromServer(published(request))
        settle()
    }

    private fun published(request: LivekitRtc.AddTrackRequest): LivekitRtc.SignalResponse {
        val track = when (request.source) {
            LivekitModels.TrackSource.SCREEN_SHARE ->
                TestData.LOCAL_VIDEO_TRACK.toBuilder().setSid("TR_local_share").setSource(request.source).build()
            LivekitModels.TrackSource.CAMERA -> TestData.LOCAL_VIDEO_TRACK
            else -> TestData.LOCAL_AUDIO_TRACK
        }
        return LivekitRtc.SignalResponse.newBuilder()
            .setTrackPublished(LivekitRtc.TrackPublishedResponse.newBuilder().setCid(request.cid).setTrack(track))
            .build()
    }

    /** [change] as the app makes it, without waiting; a refusal by exception reads as false. */
    private fun change(change: suspend () -> Boolean): Deferred<Boolean> =
        coroutineRule.scope.async { runCatching { change() }.getOrDefault(false) }

    private suspend fun assertDone(result: Deferred<Boolean>, expected: Boolean) {
        assertTrue("the change is still waiting", result.isCompleted)
        assertEquals(expected, result.await())
    }

    @Test
    fun aMicEnabledAgainWhileItsPublishIsUnansweredAddsOneTrack() = runTest {
        connect()
        holdAdds = true
        val first = change { local.setMicrophoneEnabled(true) }
        val second = change { local.setMicrophoneEnabled(true) }
        settle()
        assertEquals("the second waits for the first", 1, added.size)

        answer(added.single())

        assertDone(first, true)
        assertDone(second, true)
        assertEquals(1, added.size)
        assertEquals(1, local.trackPublications.size)
    }

    @Test
    fun aMicPublishNobodyAnswersFailsAndTheNextOnePublishes() = runTest {
        connect()
        holdAdds = true
        val first = change { local.setMicrophoneEnabled(true) }
        coroutineRule.dispatcher.scheduler.advanceTimeBy(21_000)
        coroutineRule.dispatcher.scheduler.runCurrent()
        assertDone(first, false)
        assertNull(mic)

        val second = change { local.setMicrophoneEnabled(true) }
        settle()
        assertEquals(2, added.size)
        answer(added.last())

        assertDone(second, true)
        assertEquals(1, local.trackPublications.size)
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

    /** Publishes the mic and a screen share, whose capture [capturer] is. */
    private suspend fun publishShare(capturer: CountingCapturer): LocalVideoTrack {
        assertTrue(local.setMicrophoneEnabled(true))
        val track = videoTrack(capturer, screencast = true)
        assertTrue(local.publishVideoTrack(track))
        assertNotNull(share)
        component.rtcEngine().negotiatePublisher()
        settle()
        added.clear()
        return track
    }

    private fun sharesAdded() = added.count { it.source == LivekitModels.TrackSource.SCREEN_SHARE }

    @Test
    fun aScreenShareStoppedDuringTheDropIsNotRepublished() = runTest {
        connect()
        val capturer = CountingCapturer()
        publishShare(capturer)
        drop()
        val stop = change { local.setScreenShareEnabled(false) }
        settle()

        assertDone(stop, true)
        assertTrue("the capture ends at once", capturer.stops > 0)
        reconnect()

        assertEquals("never published, not even for a moment", 0, sharesAdded())
        assertNull(share)
        assertNotNull("the mic comes back", mic)
    }

    @Test
    fun aScreenShareLeftOnIsRepublished() = runTest {
        connect()
        publishShare(CountingCapturer())
        drop()
        reconnect()

        assertEquals(1, sharesAdded())
        assertEquals(false, share?.muted)
    }

    @Test
    fun aScreenShareStoppedWhileItIsBeingRepublishedEndsUnpublished() = runTest {
        connect()
        val capturer = CountingCapturer()
        val track = publishShare(capturer)
        assertTrue(local.setMicrophoneEnabled(false))
        drop()
        holdAdds = true
        reconnect()
        val republish = added.single()

        val stop = change { local.setScreenShareEnabled(false) }
        settle()
        assertFalse("sends nothing from now on", track.enabled)
        assertFalse("waits for the publish in flight", stop.isCompleted)
        holdAdds = false
        answer(republish)

        assertDone(stop, true)
        assertNull(share)
        assertTrue("the capture ended", capturer.stops > 0)
    }

    @Test
    fun aScreenShareStartHeldByTheReconnectThenStoppedNeverStarts() = runTest {
        connect()
        drop()
        var stopped = false
        val start = coroutineRule.scope.async {
            runCatching { local.setScreenShareEnabled(true, ScreenCaptureParams(Intent(), onStop = { stopped = true })) }
        }
        val stop = change { local.setScreenShareEnabled(false) }
        reconnect()

        assertTrue(start.isCompleted)
        assertEquals("refused, before any capture began", Result.success(false), start.await())
        assertFalse(stopped)
        assertDone(stop, true)
        assertEquals(0, added.size)
    }

    @Test
    fun aClosingRoomStartsNothingForTheEnablesThatWaited() = runTest {
        connect()
        // Only a camera, so that enabling the mic has to make its track.
        assertTrue(local.publishVideoTrack(cameraTrack()))
        component.rtcEngine().negotiatePublisher()
        settle()
        added.clear()
        // The server's answer to the leave would close the connection before the cleanup.
        val ignoreLeave: (LivekitRtc.SignalRequest) -> Boolean = { it.hasLeave() }
        wsFactory.registerSignalRequestHandler(ignoreLeave)
        drop()
        rejoin()
        subscriberUp()
        assertEquals("connected, but not republished yet", Room.State.CONNECTED, room.state)
        // The first waits for the republish, the second for the first.
        val enables = List(2) { coroutineRule.scope.async { runCatching { local.setMicrophoneEnabled(true) } } }
        settle()
        // Making a mic track now throws, so an enable that tries is seen, whatever disposes it later.
        val app = Shadows.shadowOf(context as Application)
        app.denyPermissions(Manifest.permission.RECORD_AUDIO)

        room.disconnect()
        settle()

        enables.forEach { assertEquals(Result.success(false), it.await()) }
        assertEquals("nothing is published on a closing room", 0, added.count { it.source == LivekitModels.TrackSource.MICROPHONE })
        // The next connect works again.
        app.grantPermissions(Manifest.permission.RECORD_AUDIO)
        wsFactory.unregisterSignalRequestHandler(ignoreLeave)
        connect()
        assertTrue(local.setMicrophoneEnabled(true))
    }

    @Test
    fun aCameraTurnedOffWhileTheRoomClosesIsNotTouchedOnceDisposed() = runTest {
        connect()
        val capturer = CountingCapturer()
        assertTrue(local.publishVideoTrack(videoTrack(capturer)))
        assertTrue(local.setMicrophoneEnabled(true))
        // The server's answer to the leave would end the republish before the cleanup.
        wsFactory.registerSignalRequestHandler { it.hasLeave() }
        component.rtcEngine().negotiatePublisher()
        settle()
        added.clear()
        drop()
        holdAdds = true
        reconnect()
        answer(added.single())
        assertNotNull("the camera is back", camera)
        assertEquals("and the mic is being republished", 2, added.size)
        // The user's off lands in the middle of the cleanup, right after the camera's dispose.
        capturer.onDispose = { runBlocking { local.setCameraEnabled(false) } }

        room.disconnect()
        settle()

        assertTrue("the room's end disposes the camera", capturer.disposed)
        assertEquals("a disposed capture was stopped", 0, capturer.stopsAfterDispose)
    }

    /**
     * Stopping a capture waits for its thread, where the projection's onStop may be asking for the
     * same lock at that moment: the stop must not hold it.
     */
    @Test
    fun aScreenShareStoppedDuringTheDropDoesNotHoldTheLockItsCaptureThreadNeeds() = runTest {
        connect()
        val capturer = CountingCapturer()
        publishShare(capturer)
        drop()
        var captureThreadGotThrough: Boolean? = null
        capturer.onStop = {
            capturer.onStop = {}
            // Any change to our tracks takes the lock.
            val captureThread = Thread { runBlocking { local.setCameraEnabled(false) } }.apply {
                isDaemon = true
                start()
                join(5_000)
            }
            captureThreadGotThrough = !captureThread.isAlive
        }

        val stop = change { local.setScreenShareEnabled(false) }
        settle()

        assertEquals("the capture thread waits for the stop, which waits for it", true, captureThreadGotThrough)
        assertDone(stop, true)
    }

    /**
     * The system ends the share while it is being republished, and the republish finishes in the
     * middle of handling that.
     */
    @Test
    fun aScreenShareTheSystemEndsAsItsRepublishFinishesIsNotLeftPublished() = runTest {
        connect()
        val track = publishShare(CountingCapturer())
        assertTrue(local.setMicrophoneEnabled(false))
        drop()
        holdAdds = true
        reconnect()
        val republish = added.single()
        assertNull("not back yet", share)

        // The unpublish finds nothing to take down, and says so in the log.
        val logger = LKLog.logger
        LKLog.logger = object : LKLog.Logger {
            override fun log(level: LoggingLevel, throwable: Throwable?, message: String) {
                if ("never published" !in message) return
                LKLog.logger = logger
                answer(republish)
            }
        }
        try {
            systemEnds(track)
        } finally {
            LKLog.logger = logger
        }
        settle()

        assertNull("a share that ended is still published", share)
    }

    /**
     * What a share's onStop does, on the capture's thread. A real projection needs EGL, so this calls
     * the patch's handler; the plain SDK only unpublishes.
     */
    private fun systemEnds(track: Track) {
        val handler = runCatching { LocalParticipant::class.java.getDeclaredMethod("endShare", Track::class.java) }.getOrNull()
            ?: return local.unpublishTrack(track)
        handler.isAccessible = true
        handler.invoke(local, track)
    }

    /** A capture that counts its stops, and says whether one came after its dispose. */
    private class CountingCapturer : VideoCapturer by MockVideoCapturer() {
        var stops = 0
        var stopsAfterDispose = 0
        var disposed = false
        var onDispose: () -> Unit = {}
        var onStop: () -> Unit = {}

        override fun stopCapture() {
            stops++
            if (disposed) stopsAfterDispose++
            onStop()
        }

        override fun dispose() {
            if (disposed) return
            disposed = true
            onDispose()
        }
    }

    private fun cameraTrack() = videoTrack(MockVideoCapturer())

    private fun videoTrack(capturer: VideoCapturer, screencast: Boolean = false) = LocalVideoTrack(
        capturer = capturer,
        source = MockVideoSource(),
        name = "",
        options = LocalVideoTrackOptions(
            isScreencast = screencast,
            deviceId = null,
            position = null,
            captureParams = VideoCaptureParameter(width = 1280, height = 720, maxFps = 30),
        ),
        rtcTrack = MockVideoStreamTrack(),
        peerConnectionFactory = component.peerConnectionFactory(),
        context = context,
        eglBase = MockEglBase(),
        defaultsManager = DefaultsManager(),
        trackFactory = noNewTracks,
        rtcThreadToken = MockRTCThreadToken(),
    )

    /** A track makes new tracks only when its capture format changes, which no case here does. */
    private val noNewTracks = object : LocalVideoTrack.Factory {
        override fun create(
            capturer: VideoCapturer,
            source: VideoSource,
            name: String,
            options: LocalVideoTrackOptions,
            rtcTrack: livekit.org.webrtc.VideoTrack,
            dispatchObserver: CaptureDispatchObserver?,
        ): LocalVideoTrack = error("no new track is made here")
    }
}
