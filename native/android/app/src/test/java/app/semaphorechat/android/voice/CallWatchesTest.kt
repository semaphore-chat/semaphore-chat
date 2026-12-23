// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.voice

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.semaphore.ConnectionQuality
import uniffi.semaphore.LocalMediaView
import uniffi.semaphore.LocalShare
import uniffi.semaphore.ParticipantView
import uniffi.semaphore.ReplayState
import uniffi.semaphore.ShareVideoCodec
import uniffi.semaphore.UserView
import uniffi.semaphore.VideoTrackView
import uniffi.semaphore.VoiceRoom
import uniffi.semaphore.VoiceStatus
import uniffi.semaphore.VoiceView
import uniffi.semaphore.WatchKind
import uniffi.semaphore.WatchedStream

/** [CallWatches]: which Watch is dropped, and when the set is handed to core again. */
class CallWatchesTest {
    /** Sam ("lk-sam"), publishing his camera when one is given. */
    private fun view(status: VoiceStatus, camera: VideoTrackView? = null) = VoiceView(
        status = status,
        channelId = "vc-squad",
        room = VoiceRoom.Channel("vc-squad", "c-couch"),
        muted = false,
        deafened = false,
        participants = listOf(
            ParticipantView(
                identity = "lk-sam",
                user = UserView(id = "u-sam", username = "Sam", displayName = "Sam", avatarFileId = null),
                isSelf = false,
                speaking = false,
                muted = false,
                deafened = false,
                camera = camera,
                screenShare = null,
                screenShareAudio = false,
                quality = ConnectionQuality.UNKNOWN,
                serverMuted = false,
                canModerate = null,
                volumePercent = 100u,
                screenShareVolumePercent = 100u,
            ),
        ),
        reconnectAttempt = null,
        error = null,
        local = LocalMediaView(
            camera = LocalShare.Off,
            screen = LocalShare.Off,
            screenCodec = ShareVideoCodec.H264,
            screenVp8Reason = null,
            screenAudio = LocalShare.Off,
            mayCamera = false,
            mayShare = false,
            maySpeak = true,
            screenTracks = null,
            soundboard = null,
        ),
        serverMuted = false,
        replay = ReplayState.Off,
        replayAudioWaitUntilMs = null,
        replayRetryAtMs = null,
        ended = null,
    )

    @Test
    fun aWatchOfAStreamTheLastConnectedViewDidNotPublishIsIgnored() {
        val watches = CallWatches()
        watches.onView(view(VoiceStatus.CONNECTED))

        watches.set("lk-sam", WatchKind.CAMERA, true)
        assertTrue("nothing to watch: nothing is added", watches.streams.isEmpty())
        assertNull(watches.toSend())

        // The camera is there now: Watch adds it.
        watches.onView(view(VoiceStatus.CONNECTED, camera = VideoTrackView("c-sam", 640u, 360u)))
        watches.set("lk-sam", WatchKind.CAMERA, true)
        assertEquals(setOf(WatchedStream("lk-sam", WatchKind.CAMERA)), watches.streams)
        assertEquals(listOf(WatchedStream("lk-sam", WatchKind.CAMERA)), watches.toSend())
    }

    @Test
    fun aSameRoomRejoinSendsTheWatchedSetAgain() {
        val stream = WatchedStream("lk-sam", WatchKind.CAMERA)
        val watches = CallWatches()
        watches.onView(view(VoiceStatus.CONNECTED, camera = VideoTrackView("c-sam", 640u, 360u)))
        watches.set("lk-sam", WatchKind.CAMERA, true)
        assertEquals(listOf(stream), watches.toSend())
        assertNull("an unchanged view sends nothing", watches.toSend())

        // The same room joins again: its engine starts with nothing, so the CONNECTING view sends
        // nothing and keeps the watch, and the CONNECTED view after it hands the set over again.
        watches.onView(view(VoiceStatus.CONNECTING, camera = VideoTrackView("c-sam", 640u, 360u)))
        assertNull("the connecting engine has nothing yet", watches.toSend())
        watches.onView(view(VoiceStatus.CONNECTED, camera = VideoTrackView("c-sam", 640u, 360u)))
        assertEquals(listOf(stream), watches.toSend())
        assertTrue(watches.streams.contains(stream))
    }
}
