// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.voice

import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.semaphore.VideoDemand

/** The opt-in rule: mics and the soundboard always, cameras and shares only while their tile is on screen. */
class SubscriptionPolicyTest {
    private fun track(identity: String, sid: String, source: TrackSource, name: String = "", video: Boolean? = null) =
        RemoteTrackInfo(
            identity,
            sid,
            name,
            source,
            video ?: (source == TrackSource.Camera || source == TrackSource.ScreenShare),
        )

    private fun tile(sid: String) = VideoDemand(sid, 640u, 360u, false)

    private val room = listOf(
        track("pri", "mic-pri", TrackSource.Microphone),
        track("pri", "sb-pri", TrackSource.Unknown, SOUNDBOARD_TRACK_NAME),
        track("pri", "cam-pri", TrackSource.Camera),
        track("pri", "share-pri", TrackSource.ScreenShare),
        track("pri", "share-audio-pri", TrackSource.ScreenShareAudio),
        track("pri", "music-pri", TrackSource.Unknown, "music"),
        track("aiko", "share-aiko", TrackSource.ScreenShare),
        track("aiko", "share-audio-aiko", TrackSource.ScreenShareAudio),
    )

    @Test
    fun joiningReceivesOnlyMicsAndTheSoundboard() {
        assertEquals(
            listOf(true, true, false, false, false, false, false, false),
            subscriptions(room, emptyList()),
        )
    }

    @Test
    fun soundboardSoundsOffLeavesTheSoundboardTracksOut() {
        assertEquals(
            listOf(true, false, false, false, false, false, false, false),
            subscriptions(room, emptyList(), soundboard = false),
        )
    }

    @Test
    fun aCameraTileReceivesThatCameraOnly() {
        assertEquals(
            listOf(true, true, true, false, false, false, false, false),
            subscriptions(room, listOf(tile("cam-pri"))),
        )
    }

    @Test
    fun aScreenTileBringsThatPersonsShareAudio() {
        assertEquals(
            listOf(true, true, false, true, true, false, false, false),
            subscriptions(room, listOf(tile("share-pri"))),
        )
    }

    @Test
    fun aSecondCameraIsNotReceivedForTheFirstOnesTile() {
        val two = listOf(track("pri", "cam-1", TrackSource.Camera), track("pri", "cam-2", TrackSource.Camera))
        assertEquals(listOf(true, false), subscriptions(two, listOf(tile("cam-1"))))
    }

    @Test
    fun aVideoTrackLabelledMicOrSoundboardIsNotReceived() {
        val odd = listOf(
            track("pri", "v-mic", TrackSource.Microphone, video = true),
            track("pri", "v-sb", TrackSource.Unknown, SOUNDBOARD_TRACK_NAME, video = true),
        )
        assertEquals(listOf(false, false), subscriptions(odd, emptyList()))
        assertEquals("video still follows its tile", listOf(true, false), subscriptions(odd, listOf(tile("v-mic"))))
    }
}
