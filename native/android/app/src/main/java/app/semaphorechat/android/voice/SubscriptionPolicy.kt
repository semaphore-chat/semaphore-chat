// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.voice

import uniffi.semaphore.VideoDemand

/**
 * Which remote tracks a call downloads. Streams are opt-in: joining subscribes only the
 * microphones and the soundboard; a camera, a screen share and its audio download nothing until
 * they are watched, and stop when they no longer are. The web client's `useTrackSubscription`
 * and the desktop engine follow the same rule.
 */

/** Where a remote publication comes from, as far as the policy cares. */
enum class TrackSource { Microphone, Camera, ScreenShare, ScreenShareAudio, Unknown }

/** What can be watched of one person: their screen share (with its audio) or their camera. */
enum class WatchKind { Screen, Camera }

/** One watched stream: [identity]'s screen or camera. */
data class Watch(val identity: String, val kind: WatchKind)

/**
 * The soundboard's publication name. Its source is `Unknown` (the SDK's source enum is fixed), so
 * it is told apart by name, as on the web (`SOUNDBOARD_TRACK_NAME`).
 */
const val SOUNDBOARD_TRACK_NAME = "soundboard"

/**
 * Whether [identity]'s publication from [source], named [name], should be subscribed while
 * [watched] is what the user watches. Mic and soundboard always; a camera while that person's
 * camera is watched; a screen share and its audio while that person's screen is watched; anything
 * else never.
 */
fun wantsSubscription(identity: String, source: TrackSource, name: String, watched: Set<Watch>): Boolean =
    when {
        source == TrackSource.Microphone || name == SOUNDBOARD_TRACK_NAME -> true
        source == TrackSource.Camera -> Watch(identity, WatchKind.Camera) in watched
        source == TrackSource.ScreenShare || source == TrackSource.ScreenShareAudio ->
            Watch(identity, WatchKind.Screen) in watched
        else -> false
    }

/**
 * What the user watches, from the tiles core asked frames for: a demanded camera watches that
 * person's camera, a demanded share watches their screen (and so its audio). Android has no Watch
 * button: a video tile on screen is its opt-in, and a tile that leaves the screen stops watching.
 */
fun watchedFrom(demands: List<VideoDemand>, participants: List<RoomGateway.Participant>): Set<Watch> {
    val sids = demands.mapTo(mutableSetOf()) { it.trackSid }
    return participants.flatMapTo(mutableSetOf()) { participant ->
        participant.videoTracks
            .filter { it.sid in sids }
            .map { Watch(participant.identity, if (it.camera) WatchKind.Camera else WatchKind.Screen) }
    }
}
