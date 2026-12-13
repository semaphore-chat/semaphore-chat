// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.voice

import uniffi.semaphore.VideoDemand

/**
 * Which remote tracks a call downloads. Joining subscribes only the microphones and the
 * soundboard; a camera, a screen share and the screen's audio download nothing until watched. The
 * web client's `useTrackSubscription` and core's `reception` (desktop) follow the same rule.
 *
 * Android has no Watch button yet, so a video tile on screen (core's [VideoDemand]) is the watch,
 * as `reception` treats a demand with no watched streams; a tile that leaves the screen, or the
 * call view closing, stops watching it.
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

/**
 * Whether each of [tracks] should be subscribed, in order, with [demands] the tiles on screen.
 * Audio mics always; the soundboard unless [soundboard] is off (Settings > Voice & video,
 * "Soundboard sounds"); a video track while its tile is on screen; a screen's audio while that
 * person's screen tile is on screen; anything else never.
 *
 * Turning the soundboard off can't silence a sound an Android phone plays: the SDK can only mix it
 * into that person's mic (#1182).
 */
fun subscriptions(
    tracks: List<RemoteTrackInfo>,
    demands: List<VideoDemand>,
    soundboard: Boolean = true,
): List<Boolean> {
    val demanded = demands.mapTo(mutableSetOf()) { it.trackSid }
    // Whose screen a tile shows: their share's audio comes with it.
    val screensShown = tracks
        .filter { it.video && it.source == TrackSource.ScreenShare && it.sid in demanded }
        .mapTo(mutableSetOf()) { it.identity }
    return tracks.map { track ->
        when {
            track.video -> track.sid in demanded
            track.name == SOUNDBOARD_TRACK_NAME -> soundboard
            track.source == TrackSource.Microphone -> true
            track.source == TrackSource.ScreenShareAudio -> track.identity in screensShown
            else -> false
        }
    }
}
