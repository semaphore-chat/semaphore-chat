// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package io.livekit.android.room.track

import android.app.Application
import app.semaphorechat.android.NativeSharingTestRunner
import io.livekit.android.test.MockE2ETest
import io.livekit.android.test.mock.MockMediaStream
import io.livekit.android.test.mock.MockRtpReceiver
import io.livekit.android.test.mock.MockVideoStreamTrack
import io.livekit.android.test.mock.TestData
import io.livekit.android.test.mock.createMediaStreamId
import io.livekit.android.webrtc.peerconnection.overrideExecutorAndDispatcher
import java.util.concurrent.Executors
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.asCoroutineDispatcher
import kotlinx.coroutines.test.advanceUntilIdle
import livekit.LivekitRtc
import livekit.org.webrtc.MediaStream
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TestRule
import org.junit.runner.RunWith
import org.junit.runners.model.Statement
import org.robolectric.annotation.Config

/**
 * The LiveKit patch's RemoteTrackPublication (native/android/livekit-patch, README.md "LiveKit
 * patch"), on the SDK class this module's build ships: a paused video is paused at the server only.
 * Unpatched (livekit-android 2.31.0), the SDK also stops the track in libwebrtc, which takes a
 * packet still on its way for an unknown stream and takes the picture's sink away for good.
 */
@OptIn(ExperimentalCoroutinesApi::class)
@RunWith(NativeSharingTestRunner::class)
@Config(sdk = [34], application = Application::class)
class RemoteTrackPublicationPatchTest : MockE2ETest() {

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

    /** What the server was asked, in order: true for a paused track. */
    private fun pausesAsked(): List<Boolean> = wsFactory.ws.sentRequests
        .map { LivekitRtc.SignalRequest.parseFrom(it.toByteArray()) }
        .filter { it.hasTrackSetting() }
        .map { it.trackSetting.disabled }

    @Test
    fun aPausedVideoIsPausedAtTheServerAndNeverStoppedInWebRtc() = runTest {
        connect()
        simulateMessageFromServer(TestData.PARTICIPANT_JOIN)
        val video = MockVideoStreamTrack()
        val stream = createMediaStreamId(TestData.REMOTE_PARTICIPANT.sid, TestData.REMOTE_VIDEO_TRACK.sid)
        room.onAddTrack(MockRtpReceiver.create(), video, arrayOf<MediaStream>(MockMediaStream(id = stream)))
        advanceUntilIdle()
        val publication = room.remoteParticipants.values.single().trackPublications
            .getValue(TestData.REMOTE_VIDEO_TRACK.sid) as RemoteTrackPublication
        assertTrue("subscribed", publication.subscribed)
        val before = pausesAsked().size

        publication.setEnabled(false)
        advanceUntilIdle()
        assertTrue("still received", video.shouldReceive())
        publication.setEnabled(true)
        advanceUntilIdle()
        assertTrue(video.shouldReceive())
        assertEquals("the server was told both", listOf(true, false), pausesAsked().drop(before))
    }
}
