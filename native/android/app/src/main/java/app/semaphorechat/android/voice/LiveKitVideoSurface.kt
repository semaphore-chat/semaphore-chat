// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.voice

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import app.semaphorechat.android.kit.voice.PictureSize
import app.semaphorechat.android.kit.voice.VideoSurface
import io.livekit.android.renderer.TextureViewRenderer
import io.livekit.android.room.Room
import io.livekit.android.room.track.VideoTrack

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
        this.size = size
    }

    override fun attach(renderer: TextureViewRenderer) {
        room.initVideoRenderer(renderer)
        track.addRenderer(renderer)
    }

    override fun detach(renderer: TextureViewRenderer) {
        track.removeRenderer(renderer)
        renderer.release()
    }
}
