// Semaphore Chat's Android Compose kit. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.kit.stories

import app.semaphorechat.android.kit.voice.PictureSize
import app.semaphorechat.android.kit.voice.VideoSurface
import io.livekit.android.renderer.TextureViewRenderer

/**
 * A video surface for the stories: no track, so the tile shows its frame and controls, and the
 * renderer is left as the SDK's own black surface. Attaching a real track needs a room.
 */
object FakeVideoSurface : VideoSurface {
    override val size: PictureSize? get() = null

    override fun sized(size: PictureSize) = Unit

    override fun attach(renderer: TextureViewRenderer) = Unit

    override fun detach(renderer: TextureViewRenderer) = Unit
}
