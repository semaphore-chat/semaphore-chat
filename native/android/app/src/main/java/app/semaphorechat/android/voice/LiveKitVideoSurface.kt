// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.voice

import android.view.View
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import app.semaphorechat.android.kit.voice.PictureSize
import app.semaphorechat.android.kit.voice.VideoSurface
import io.livekit.android.renderer.TextureViewRenderer
import io.livekit.android.room.Room
import io.livekit.android.room.track.RemoteVideoTrack
import io.livekit.android.room.track.VideoTrack
import io.livekit.android.room.track.video.ViewVisibility

/**
 * A [VideoSurface] over one LiveKit track. [Room.initVideoRenderer] gives the tile's renderer the
 * room's Egl context, and the track paints into it; [detach] takes the renderer off the track and
 * releases it, as the SDK requires when a tile leaves the grid.
 */
class LiveKitVideoSurface(
    private val room: Room,
    private val track: VideoTrack,
) : VideoSurface {
    override var size: PictureSize? by mutableStateOf(null)
        private set

    override fun sized(size: PictureSize) {
        if (!size.blank()) this.size = size
    }

    /** Stops telling the SDK of each renderer's layouts. Main thread only, like attach and detach. */
    private val following = mutableMapOf<TextureViewRenderer, () -> Unit>()

    override fun attach(renderer: TextureViewRenderer) {
        room.initVideoRenderer(renderer)
        if (track is RemoteVideoTrack) {
            val visibility = ViewVisibility(renderer)
            following[renderer] = visibility.followLayout(renderer)
            track.addRenderer(renderer, visibility)
        } else {
            track.addRenderer(renderer)
        }
    }

    override fun detach(renderer: TextureViewRenderer) {
        following.remove(renderer)?.invoke()
        track.removeRenderer(renderer)
        renderer.release()
    }
}

/** Not a picture: LiveKit's server ends a stream it pauses or closes with black frames of 8x8. */
internal fun PictureSize.blank(): Boolean = width <= 8 && height <= 8

/**
 * Looks at [view] again whenever it gets another size, until the returned function is called. A size
 * with nothing to draw is left to the SDK's own look: a view passing through it (entering the call's
 * small window) would ask the server for a picture of no height.
 *
 * The adaptive stream pauses a track no renderer shows, and a new renderer has no size, so every
 * stream starts paused. By itself the SDK looks again only 2 s after the window's last layout, so
 * every picture started late, and in the call's small window that look sometimes never came: the
 * stream stayed paused, with no picture and the window's shape never known.
 */
internal fun ViewVisibility.followLayout(view: View): () -> Unit {
    val listener = View.OnLayoutChangeListener { _, left, top, right, bottom, oldLeft, oldTop, oldRight, oldBottom ->
        val resized = right - left != oldRight - oldLeft || bottom - top != oldBottom - oldTop
        if (resized && right > left && bottom > top) recalculate()
    }
    view.addOnLayoutChangeListener(listener)
    return { view.removeOnLayoutChangeListener(listener) }
}
