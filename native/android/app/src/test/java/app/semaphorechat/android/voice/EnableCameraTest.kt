// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.voice

import android.Manifest
import android.app.Application
import app.semaphorechat.android.NativeSharingTestRunner
import io.livekit.android.room.participant.VideoTrackPublishDefaults
import io.livekit.android.room.track.LocalVideoTrack
import io.livekit.android.room.track.LocalVideoTrackOptions
import io.livekit.android.room.track.Track
import io.livekit.android.room.track.VideoCaptureParameter
import io.livekit.android.test.MockE2ETest
import io.livekit.android.test.mock.TestData
import io.livekit.android.test.mock.camera.MockCameraProvider
import io.livekit.android.webrtc.peerconnection.overrideExecutorAndDispatcher
import java.util.concurrent.Executors
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.asCoroutineDispatcher
import livekit.LivekitModels
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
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

/** [enableCamera] on the SDK's own room, over its test harness and a fake camera. */
@OptIn(ExperimentalCoroutinesApi::class)
@RunWith(NativeSharingTestRunner::class)
@Config(sdk = [34], application = Application::class)
class EnableCameraTest : MockE2ETest() {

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

    private val normal = LocalVideoTrackOptions().captureParams
    private val small = VideoCaptureParameter(640, 360, 15)

    private val local get() = room.localParticipant
    private val camera get() = local.getTrackPublication(Track.Source.CAMERA)

    private suspend fun enable(capture: VideoCaptureParameter) = local.enableCamera(capture, VideoTrackPublishDefaults())

    private fun assertLive(capture: VideoCaptureParameter) {
        assertEquals("published and live", false, camera?.muted)
        val track = camera?.track as LocalVideoTrack
        assertFalse("a disposed track", track.isDisposed)
        assertEquals(capture, track.options.captureParams)
    }

    @Before
    fun setUpCamera() {
        Shadows.shadowOf(context as Application).grantPermissions(Manifest.permission.CAMERA)
        MockCameraProvider.register()
    }

    @Test
    fun aCameraResizedTurnsOnAgainAndAgain() = runTest {
        connect()
        enable(normal)
        assertLive(normal)

        enable(small)
        assertLive(small)
        assertTrue(local.setCameraEnabled(false))
        assertEquals(true, camera?.muted)
        enable(normal)
        assertLive(normal)
        // Unpublished, as when the server takes it down: the next enable starts from the kept track.
        local.unpublishTrack(checkNotNull(camera?.track))
        assertNull(camera)
        enable(normal)
        assertLive(normal)
    }

    @Test
    fun aCameraTheRoomRefusesIsReported() = runTest {
        val join = TestData.JOIN.join
        val permission = join.participant.permission.toBuilder()
            .clearCanPublishSources()
            .addCanPublishSources(LivekitModels.TrackSource.MICROPHONE)
        val noCamera = join.toBuilder().setParticipant(join.participant.toBuilder().setPermission(permission))
        connect(TestData.JOIN.toBuilder().setJoin(noCamera).build())

        assertTrue(runCatching { enable(normal) }.exceptionOrNull() is IllegalStateException)
        assertNull(camera)
    }
}
