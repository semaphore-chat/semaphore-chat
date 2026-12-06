// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.voice

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.semaphore.VideoDemand

/** The opt-in rule: mics and the soundboard always, cameras and shares only while watched. */
class SubscriptionPolicyTest {
    private val none = emptySet<Watch>()

    @Test
    fun micAndSoundboardAreAlwaysSubscribed() {
        assertTrue(wantsSubscription("pri", TrackSource.Microphone, "", none))
        assertTrue(wantsSubscription("pri", TrackSource.Unknown, SOUNDBOARD_TRACK_NAME, none))
    }

    @Test
    fun streamsWaitForWatch() {
        for (source in listOf(TrackSource.Camera, TrackSource.ScreenShare, TrackSource.ScreenShareAudio, TrackSource.Unknown)) {
            assertFalse("$source", wantsSubscription("pri", source, "", none))
        }
    }

    @Test
    fun aWatchedCameraIsSubscribedForThatPersonOnly() {
        val watched = setOf(Watch("pri", WatchKind.Camera))
        assertTrue(wantsSubscription("pri", TrackSource.Camera, "", watched))
        assertFalse(wantsSubscription("aiko", TrackSource.Camera, "", watched))
        assertFalse("a camera watch is not a screen watch", wantsSubscription("pri", TrackSource.ScreenShare, "", watched))
        assertFalse(wantsSubscription("pri", TrackSource.ScreenShareAudio, "", watched))
    }

    @Test
    fun aWatchedScreenBringsItsAudio() {
        val watched = setOf(Watch("pri", WatchKind.Screen))
        assertTrue(wantsSubscription("pri", TrackSource.ScreenShare, "", watched))
        assertTrue(wantsSubscription("pri", TrackSource.ScreenShareAudio, "", watched))
        assertFalse(wantsSubscription("pri", TrackSource.Camera, "", watched))
        assertFalse(wantsSubscription("aiko", TrackSource.ScreenShareAudio, "", watched))
    }

    @Test
    fun watchedComesFromTheDemandedTiles() {
        val pri = RoomGateway.Participant(
            identity = "pri",
            name = "Pri",
            speaking = false,
            muted = false,
            quality = uniffi.semaphore.ConnectionQuality.GOOD,
            audioTracks = emptyList(),
            videoTracks = listOf(
                FakeRoomGateway.FakeVideo("cam-pri"),
                FakeRoomGateway.FakeVideo("share-pri", camera = false),
            ),
        )
        val aiko = pri.copy(identity = "aiko", videoTracks = listOf(FakeRoomGateway.FakeVideo("cam-aiko")))
        val demands = listOf(VideoDemand("share-pri", 1080u, 1920u, true), VideoDemand("cam-aiko", 88u, 88u, false))

        assertEquals(
            setOf(Watch("pri", WatchKind.Screen), Watch("aiko", WatchKind.Camera)),
            watchedFrom(demands, listOf(pri, aiko)),
        )
        assertEquals(none, watchedFrom(listOf(VideoDemand("gone", 1u, 1u, false)), listOf(pri, aiko)))
    }
}
