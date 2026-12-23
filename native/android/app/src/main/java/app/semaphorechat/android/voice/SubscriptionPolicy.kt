// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.voice

import uniffi.semaphore.Reception
import uniffi.semaphore.RemoteSource
import uniffi.semaphore.VideoDemand
import uniffi.semaphore.WatchedStream
import uniffi.semaphore.trackReception

/**
 * Which remote tracks a call downloads: core's `reception` (`track_reception` through the
 * bindings), the rule the desktop and the web follow too. Joining receives only the microphones
 * and the soundboard; a camera, a screen share and the screen's audio download nothing until the
 * user presses Watch ([WatchedStream]), and Stop watching unsubscribes them. A watched picture
 * that no tile shows (scrolled away, the call view closed) is [Reception.PAUSE]d rather than
 * dropped, so it comes back with one message.
 *
 * A tile on screen ([VideoDemand]) is received whatever the watched set says, so the call view
 * asks only for watched tiles.
 */

/** Where a remote publication comes from, as LiveKit labels it. */
enum class TrackSource { Microphone, Camera, ScreenShare, ScreenShareAudio, Unknown }

/**
 * The soundboard's publication name. Its source is `Unknown` (the SDK's source enum is fixed), so
 * it is told apart by name, as on the web (`SOUNDBOARD_TRACK_NAME`).
 */
const val SOUNDBOARD_TRACK_NAME = "soundboard"

/** Someone else's published track, as the policy needs it. */
data class RemoteTrackInfo(
    val identity: String,
    val sid: String,
    val name: String,
    val source: TrackSource,
    val video: Boolean,
)

private fun TrackSource.remote(): RemoteSource = when (this) {
    TrackSource.Microphone -> RemoteSource.MICROPHONE
    TrackSource.Camera -> RemoteSource.CAMERA
    TrackSource.ScreenShare -> RemoteSource.SCREEN_SHARE
    TrackSource.ScreenShareAudio -> RemoteSource.SCREEN_SHARE_AUDIO
    TrackSource.Unknown -> RemoteSource.UNKNOWN
}

/**
 * What to do with each of [tracks], in order: core's answer for the [watched] streams and the
 * tiles on screen ([demands]), with the soundboard dropped while [soundboard] is off (Settings >
 * Voice & video, "Soundboard volume" at 0; core has no such setting).
 *
 * Turning the soundboard off can't silence a sound an Android phone plays: the SDK can only mix it
 * into that person's mic (#1182).
 */
fun receptions(
    tracks: List<RemoteTrackInfo>,
    watched: List<WatchedStream>,
    demands: List<VideoDemand>,
    soundboard: Boolean = true,
): List<Reception> {
    if (tracks.isEmpty()) return emptyList()
    val answers = trackReception(
        tracks.map { uniffi.semaphore.RemoteTrackInfo(it.identity, it.sid, it.name, it.source.remote(), it.video) },
        watched,
        demands,
    )
    return tracks.mapIndexed { index, track ->
        if (!soundboard && !track.video && track.name == SOUNDBOARD_TRACK_NAME) Reception.DROP else answers[index]
    }
}
