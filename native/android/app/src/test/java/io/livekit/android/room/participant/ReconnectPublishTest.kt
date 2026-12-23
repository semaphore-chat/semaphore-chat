// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package io.livekit.android.room.participant

import android.Manifest
import android.app.Application
import android.content.Intent
import app.semaphorechat.android.NativeSharingTestRunner
import app.semaphorechat.android.voice.FakeCore
import app.semaphorechat.android.voice.LiveKitConnection
import app.semaphorechat.android.voice.FakeRoomGateway
import app.semaphorechat.android.voice.LiveKitMediaEngine
import app.semaphorechat.android.voice.MicProcessor
import app.semaphorechat.android.voice.RoomGateway
import app.semaphorechat.android.voice.enableMicrophone
import io.livekit.android.events.RoomEvent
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
import java.nio.FloatBuffer
import java.util.concurrent.Executors
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Deferred
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.async
import kotlinx.coroutines.asCoroutineDispatcher
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.mapNotNull
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.test.StandardTestDispatcher
import livekit.LivekitModels
import livekit.LivekitRtc
import livekit.org.webrtc.PeerConnection
import livekit.org.webrtc.VideoCapturer
import livekit.org.webrtc.VideoSource
import org.junit.After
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
import uniffi.semaphore.MediaStatus

/**
 * The LiveKit patch's republish gate (#1426): while the SDK reconnects from scratch, a mic or
 * camera change waits until our tracks have been republished, and one turned off stays off, as
 * does a screen share.
 * Without the patch (livekit-android 2.31.0, `-Psemaphore.livekitPatch=off --tests
 * '*ReconnectPublishTest'`) every case fails but [aScreenShareLeftOnIsRepublished], which guards what
 * already worked, [aCameraTurnedOffWhileTheRoomClosesIsNotTouchedOnceDisposed], which guards the
 * patch's own code, and the cases of a first publish cut off (#1481), which the engine makes again:
 * those run [LiveKitMediaEngine] on this room ([unmuteOnTheEngine]).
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

    /** Track ids the server holds a request for: it queues every other one, and never answers. */
    private val queued = mutableSetOf<String>()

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
            holdAdds || request.addTrack.cid in queued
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

    private val core = FakeCore()

    /** How often the engine left the room. With [refuseLeave], leaving fails before the SDK hears of it. */
    private var leaves = 0

    /** For a case that must not leave: a rejoin it did not expect would hang it, not fail it. */
    private var refuseLeave = false
    private val engineScope by lazy { CoroutineScope(StandardTestDispatcher(coroutineRule.dispatcher.scheduler) + SupervisorJob()) }

    @After
    fun stopEngine() = engineScope.cancel()

    /** The app's own part of the audio path: what is captured goes through it on its way out. */
    private val capture = MicProcessor()

    /** The user speaks for 10 ms: the samples that leave our processor for WebRTC's mic tracks. */
    private fun captured(): FloatArray =
        FloatArray(480) { 8_000f }.also { capture.process(FloatBuffer.wrap(it), it.size) }

    private fun assertSilent(why: String) = assertTrue(why, captured().all { it == 0f })

    private fun assertHeard(why: String) = assertTrue(why, captured().all { it == 8_000f })

    /** The app's engine in a call on this room, muted. */
    private suspend fun callOnTheEngine(): LiveKitMediaEngine {
        connect()
        // A camera is up, so the reconnect has a sending connection to bring back too.
        assertTrue(local.publishVideoTrack(cameraTrack()))
        component.rtcEngine().negotiatePublisher()
        getPublisherPeerConnection().moveToIceConnectionState(PeerConnection.IceConnectionState.CONNECTED)
        settle()
        added.clear()
        // Somebody to be heard by: alone, the engine does not join again for the mic.
        val fake = FakeRoomGateway().apply { addParticipant("bob") }
        var joined = false
        val gateway = object : RoomGateway by fake {
            override val events = room.events.events.mapNotNull {
                when (it) {
                    is RoomEvent.Reconnecting -> RoomGateway.Event.Reconnecting
                    is RoomEvent.Reconnected -> RoomGateway.Event.Reconnected
                    else -> null
                }
            }
            override fun snapshot() = fake.snapshot().copy(connected = room.state == Room.State.CONNECTED)
            override suspend fun setMicrophoneEnabled(on: Boolean) = local.enableMicrophone(on)
            override fun setMicOpen(open: Boolean) = capture.setOpen(open)
            override fun connectionUp() = LiveKitConnection.isUp(local)
            override suspend fun connect(url: String, token: String) {
                // The first join is the harness's own.
                if (joined) room.connect(url, token)
                joined = true
                fake.connect(url, token)
            }
            override fun disconnect() {
                leaves++
                check(!refuseLeave) { "a test that must not leave" }
                room.disconnect()
                fake.disconnect()
            }
        }
        val engine = LiveKitMediaEngine(gateway, core, engineScope, { what, error -> println("engine: $what: ${error.stackTraceToString()}") })
        engine.setMuted(true)
        // Not awaited: this test would go on inside the engine's one-at-a-time dispatcher and block it.
        engineScope.launch { engine.connect(TestData.EXAMPLE_URL, "token", 1u) }
        settle()
        return engine
    }

    /** [callOnTheEngine], whose first unmute is waiting for the server's answer. */
    private suspend fun unmuteOnTheEngine(): LiveKitMediaEngine {
        val engine = callOnTheEngine()
        holdAdds = true
        engine.setMuted(false)
        settle()
        assertEquals("the mic's publish is under way", 1, micsAdded())
        return engine
    }

    private fun micsAdded() = added.count { it.source == LivekitModels.TrackSource.MICROPHONE }

    private fun pass(ms: Long) {
        coroutineRule.dispatcher.scheduler.advanceTimeBy(ms)
        coroutineRule.dispatcher.scheduler.runCurrent()
    }

    /** The signal connection closes; the SDK opens another, which the server has yet to answer. */
    private fun closeSocket() {
        val closed = wsFactory.ws
        closed.close(1001, "going away")
        settle()
        assertNull("the SDK fails the publish at once", mic)
        pass(500)
        assertNotSame("a new socket", closed, wsFactory.ws)
    }

    private fun assertMicLive(engine: LiveKitMediaEngine) {
        assertEquals("published and live", false, mic?.muted)
        assertTrue("its track is on", mic?.track?.enabled == true)
        assertHeard("and carries what is said")
        assertFalse("and shown on", core.reports.last().second.muted)
        assertFalse(engine.micUnpublished.value)
    }

    @Test
    fun aMicWhoseSocketClosedMidPublishIsPublishedOnceTheConnectionIsBack() = runTest {
        room.setReconnectionType(ReconnectType.DEFAULT)
        val engine = unmuteOnTheEngine()
        holdAdds = false

        closeSocket()
        assertEquals("a quick reconnect: the room says nothing", Room.State.CONNECTED, room.state)
        pass(3_000)
        assertEquals("nothing can be sent yet", 1, micsAdded())
        wsFactory.listener.onOpen(wsFactory.ws, createOpenResponse(wsFactory.request))
        simulateMessageFromServer(TestData.RECONNECT)
        pass(3_000)

        assertMicLive(engine)
        assertEquals(2, micsAdded())
    }

    /** The socket has 10 s and ICE 20 s more: that long, the connection is not given up on. */
    @Test
    fun aSlowQuickReconnectDoesNotJoinAgain() = runTest {
        room.setReconnectionType(ReconnectType.DEFAULT)
        val engine = unmuteOnTheEngine()
        holdAdds = false
        refuseLeave = true

        closeSocket()
        // ICE has to come up again on the new network.
        getPublisherPeerConnection().moveToIceConnectionState(PeerConnection.IceConnectionState.CHECKING)
        wsFactory.listener.onOpen(wsFactory.ws, createOpenResponse(wsFactory.request))
        simulateMessageFromServer(TestData.RECONNECT)
        pass(16_000)
        assertEquals("still in the same join", 0, leaves)
        assertEquals("the retry is held until ICE is up", 1, micsAdded())
        getPublisherPeerConnection().moveToIceConnectionState(PeerConnection.IceConnectionState.CONNECTED)
        pass(3_000)

        assertMicLive(engine)
        assertEquals(2, micsAdded())
        assertEquals(0, leaves)
    }

    @Test
    fun aMicWhoseSocketClosedMidPublishIsPublishedOnceByAFullReconnect() = runTest {
        val engine = unmuteOnTheEngine()
        holdAdds = false

        closeSocket()
        assertEquals(Room.State.RECONNECTING, room.state)
        pass(3_000)
        reconnect()
        pass(3_000)

        assertMicLive(engine)
        assertEquals(2, micsAdded())
    }

    /** The full reconnect drops the retry's request, which nobody would answer for 20 s. */
    @Test
    fun aMicRetryLostToAFullReconnectIsMadeAgainAsSoonAsTheRoomIsBack() = runTest {
        room.setReconnectionType(ReconnectType.DEFAULT)
        val engine = unmuteOnTheEngine()
        holdAdds = false

        closeSocket()
        // The retry waits on the new socket, which never answers: the SDK gives it 10 s.
        pass(11_000)
        assertEquals(Room.State.RECONNECTING, room.state)
        reconnect()

        assertMicLive(engine)
        assertEquals(2, micsAdded())
    }

    /** The room is left and joined again for the mic; the server answers the join. */
    private fun joinAgain() {
        assertEquals(MediaStatus.Reconnecting(1u), core.reports.last().second.status)
        reconnect()
        assertEquals(Room.State.CONNECTED, room.state)
    }

    @Test
    fun aMicNobodyAnswersShowsOffAndIsNotLiveAfterALateAnswer() = runTest {
        val engine = unmuteOnTheEngine()
        // The first publish's 20 s, then the retries' time.
        pass(35_000)
        assertTrue("tried again", micsAdded() > 1)
        joinAgain()
        pass(35_000)

        assertTrue(core.reports.last().second.muted)
        assertTrue("and the call says why", engine.micUnpublished.value)
        assertSilent("shown off")
        val tries = micsAdded()
        added.filter { it.source == LivekitModels.TrackSource.MICROPHONE }.forEach(::answer)
        pass(30_000)
        assertNull(mic)
        assertFalse("captures nothing", local.getOrCreateDefaultAudioTrack().enabled)
        assertEquals(tries, micsAdded())
    }

    /** The quick reconnect works, but the server has the first request and queues every other. */
    private suspend fun loseOnlyTheAnswer(): LiveKitMediaEngine {
        room.setReconnectionType(ReconnectType.DEFAULT)
        val engine = unmuteOnTheEngine()
        holdAdds = false
        queued += added.last().cid
        closeSocket()
        wsFactory.listener.onOpen(wsFactory.ws, createOpenResponse(wsFactory.request))
        simulateMessageFromServer(TestData.RECONNECT)
        pass(2_000)
        assertEquals("the retry is under way", 2, micsAdded())
        assertNull(mic)
        assertTrue("with its track on", local.getOrCreateDefaultAudioTrack().enabled)
        return engine
    }

    @Test
    fun aMicWhoseAnswerWasLostIsPublishedOnceByAFreshJoin() = runTest {
        val engine = loseOnlyTheAnswer()
        val old = local.getOrCreateDefaultAudioTrack()
        pass(13_000)
        assertEquals("the server let go of all we had", 0, local.trackPublications.size)
        assertTrue("the old track is gone for good", old.isDisposed)

        joinAgain()
        pass(1_000)

        assertMicLive(engine)
        assertNotSame(old, mic?.track)
        assertFalse("under an id the server does not hold", added.last().cid in queued)
        val tries = micsAdded()
        pass(60_000)
        assertEquals("published once", tries, micsAdded())
        assertEquals(1, local.trackPublications.values.count { it.source == Track.Source.MICROPHONE })
        assertMicLive(engine)
    }

    @Test
    fun anUnmuteAfterALostAnswerIsPublishedByAFreshJoin() = runTest {
        val engine = loseOnlyTheAnswer()
        engine.setMuted(true)
        pass(60_000)
        assertEquals("muted: nothing to join again for", Room.State.CONNECTED, room.state)

        engine.setMuted(false)
        pass(15_000)
        joinAgain()
        pass(1_000)

        assertMicLive(engine)
    }

    /** [close] while the mic is first published, or while it is published again ([retrying]). */
    private fun silencesAtOnce(
        retrying: Boolean,
        close: LiveKitMediaEngine.() -> Unit,
        reopen: LiveKitMediaEngine.() -> Unit,
    ) = runTest {
        val engine = if (retrying) loseOnlyTheAnswer() else unmuteOnTheEngine()
        val track = local.getOrCreateDefaultAudioTrack()
        assertHeard("live")

        engine.close()
        assertTrue("under way", track.enabled)
        assertSilent("before anything else runs")
        settle()
        assertSilent("and after")
        assertEquals("a retry ends there", !retrying, track.enabled)

        engine.reopen()
        settle()
        assertHeard("the newest state wants it")
        engine.close()
        assertSilent("again")
        pass(60_000)
        assertSilent("and it stays so")
        assertFalse(track.enabled)
        assertNull("nothing was published behind it", mic)
    }

    private fun muteSilences(retrying: Boolean) =
        silencesAtOnce(retrying, { setMuted(true) }, { setMuted(false) })

    private fun deafenSilences(retrying: Boolean) =
        silencesAtOnce(retrying, { setDeafened(true) }, { setDeafened(false) })

    /** As `TelecomCoreActions.hold` and `resume` put it to core. */
    private fun holdSilences(retrying: Boolean) = silencesAtOnce(
        retrying,
        { setMuted(true); setDeafened(true) },
        { setDeafened(false); setMuted(false) },
    )

    @Test
    fun aMuteSilencesTheMicWhileItIsPublished() = muteSilences(retrying = false)

    @Test
    fun aMuteSilencesTheMicWhileItIsPublishedAgain() = muteSilences(retrying = true)

    @Test
    fun aDeafenSilencesTheMicWhileItIsPublished() = deafenSilences(retrying = false)

    @Test
    fun aDeafenSilencesTheMicWhileItIsPublishedAgain() = deafenSilences(retrying = true)

    @Test
    fun aHoldSilencesTheMicWhileItIsPublished() = holdSilences(retrying = false)

    @Test
    fun aHoldSilencesTheMicWhileItIsPublishedAgain() = holdSilences(retrying = true)

    /** The full reconnect drops a first publish too, made on a quick one that then failed. */
    @Test
    fun anUnmuteLostToAFullReconnectIsMadeAgainAsSoonAsTheRoomIsBack() = runTest {
        room.setReconnectionType(ReconnectType.DEFAULT)
        val engine = callOnTheEngine()
        closeSocket()
        engine.setMuted(false)
        settle()
        assertTrue("under way", local.getOrCreateDefaultAudioTrack().enabled)

        pass(11_000)
        assertEquals(Room.State.RECONNECTING, room.state)
        reconnect()

        assertMicLive(engine)
        assertEquals(1, micsAdded())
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
