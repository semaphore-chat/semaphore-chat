// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.voice

import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.semaphore.Reception
import uniffi.semaphore.Reception.DROP
import uniffi.semaphore.Reception.PAUSE
import uniffi.semaphore.Reception.RECEIVE
import uniffi.semaphore.VideoDemand
import uniffi.semaphore.WatchKind
import uniffi.semaphore.WatchedStream

/**
 * The opt-in rule through core's `track_reception`: mics and the soundboard always; cameras and
 * shares only once watched, flowing while a tile shows them and paused while none does. Core's own
 * tests cover the rule; these check the mapping and the soundboard setting the app adds.
 */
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

    private fun watch(identity: String, kind: WatchKind) = WatchedStream(identity, kind)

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

    private fun answers(
        watched: List<WatchedStream> = emptyList(),
        demands: List<VideoDemand> = emptyList(),
        soundboard: Boolean = true,
    ): List<Reception> = receptions(room, watched, demands, soundboard)

    @Test
    fun joiningReceivesOnlyMicsAndTheSoundboard() {
        assertEquals(listOf(RECEIVE, RECEIVE, DROP, DROP, DROP, DROP, DROP, DROP), answers())
    }

    @Test
    fun soundboardSoundsOffLeavesTheSoundboardTracksOut() {
        assertEquals(listOf(RECEIVE, DROP, DROP, DROP, DROP, DROP, DROP, DROP), answers(soundboard = false))
    }

    @Test
    fun aWatchedCameraWithNoTileIsPausedAndWithItsTileReceived() {
        val watched = listOf(watch("pri", WatchKind.CAMERA))
        assertEquals(PAUSE, answers(watched)[2])
        assertEquals(RECEIVE, answers(watched, listOf(tile("cam-pri")))[2])
        assertEquals("the screen is not watched with the camera", DROP, answers(watched)[3])
    }

    @Test
    fun aWatchedScreenBringsItsAudioEvenWithNoTile() {
        val watched = listOf(watch("pri", WatchKind.SCREEN))
        assertEquals(listOf(PAUSE, RECEIVE), answers(watched).subList(3, 5))
        assertEquals("someone else's share stays out", listOf(DROP, DROP), answers(watched).subList(6, 8))
    }

    @Test
    fun stopWatchingDropsTheStreamAndItsAudio() {
        assertEquals(listOf(DROP, DROP, DROP), answers(emptyList()).subList(2, 5))
    }

    @Test
    fun aVideoTrackLabelledMicOrSoundboardIsNotReceived() {
        val odd = listOf(
            track("pri", "v-mic", TrackSource.Microphone, video = true),
            track("pri", "v-sb", TrackSource.Unknown, SOUNDBOARD_TRACK_NAME, video = true),
        )
        assertEquals(listOf(DROP, DROP), receptions(odd, emptyList(), emptyList()))
        assertEquals("the soundboard setting leaves video alone", listOf(DROP, DROP), receptions(odd, emptyList(), emptyList(), soundboard = false))
    }

    @Test
    fun noTracksIsNoAnswers() {
        assertEquals(emptyList<Reception>(), receptions(emptyList(), emptyList(), emptyList()))
    }
}
