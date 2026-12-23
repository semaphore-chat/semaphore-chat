// Semaphore Chat's Android Compose kit. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.kit.stories

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import app.semaphorechat.android.kit.Kit
import app.semaphorechat.android.kit.chat.AttachmentImages
import app.semaphorechat.android.kit.chat.ImageLoad
import app.semaphorechat.android.kit.chat.LocalAttachmentImages
import app.semaphorechat.android.kit.chat.LocalViewerPictures
import app.semaphorechat.android.kit.chat.MediaItem
import app.semaphorechat.android.kit.chat.MediaViewer
import app.semaphorechat.android.kit.chat.RemotePicture
import app.semaphorechat.android.kit.chat.VideoFace
import app.semaphorechat.android.kit.chat.VideoPage
import app.semaphorechat.android.kit.chat.VideoView
import app.semaphorechat.android.kit.chat.ViewerPictures
import kotlinx.coroutines.flow.MutableStateFlow

/**
 * The viewer's pictures by id: `wide`, `tall`, `strip` (very tall), `band` (very wide) and `clip`
 * (a video's still) are in; `slow` is still on its way (the tile's copy shows); `slowbare` has no
 * tile copy either; `broken` fails over its tile copy, `gone` fails with nothing.
 */
@Composable
private fun WithViewerPictures(content: @Composable () -> Unit) {
    val palette = Kit.palette
    val (tiles, full) = remember(palette) {
        val wide = storyImage(1280, 720, palette.accent, palette.surface)
        val tall = storyImage(540, 960, palette.positive, palette.surface)
        val strip = storyImage(120, 2400, palette.warning, palette.surface)
        val band = storyImage(2400, 120, palette.accent, palette.positive)
        val small = storyImage(160, 90, palette.accent, palette.surface)
        fun shape(id: String) = when {
            id.startsWith("tall") -> tall
            id.startsWith("strip") -> strip
            id.startsWith("band") -> band
            else -> wide
        }
        val tiles = AttachmentImages { id, _, _ ->
            MutableStateFlow(
                when {
                    id.startsWith("slowbare") || id.startsWith("gone") -> ImageLoad.Failed
                    id.startsWith("slow") || id.startsWith("broken") || id.startsWith("clip") -> ImageLoad.Ready(small)
                    else -> ImageLoad.Ready(shape(id))
                },
            )
        }
        val full = ViewerPictures { id, _, _ ->
            MutableStateFlow(
                when {
                    id.startsWith("slow") -> RemotePicture.Loading
                    id.startsWith("broken") || id.startsWith("gone") -> RemotePicture.Failed
                    else -> RemotePicture.Still(shape(id))
                },
            )
        }
        tiles to full
    }
    CompositionLocalProvider(LocalAttachmentImages provides tiles, LocalViewerPictures provides full) {
        // Something behind it, as a chat would be: the viewer covers it.
        Box(Modifier.fillMaxSize().background(Kit.palette.surface)) { content() }
    }
}

private fun picture(id: String, name: String = "$id.png") = MediaItem(id, name, "image/png", video = false, thumbnail = true)

@Composable
private fun Viewer(items: List<MediaItem>, index: Int = 0, saving: Boolean = false, video: VideoPage? = null) {
    WithViewerPictures {
        if (video == null) {
            MediaViewer(items, index, onIndexChange = {}, onClose = {}, onShare = {}, onSave = {}, saving = saving)
        } else {
            MediaViewer(items, index, onIndexChange = {}, onClose = {}, onShare = {}, onSave = {}, saving = saving, video = video)
        }
    }
}

private fun playing(face: VideoFace): VideoPage = { item, _, chrome ->
    VideoView(item, face, chrome, onPlayPause = {}, onSeek = {}, onMute = {}) {}
}

private val clip = MediaItem("clip-1", "launch.mp4", "video/mp4", video = true, thumbnail = true)

val MEDIA_VIEWER_KIT_STORIES: List<Story> = listOf(
    Story("kit-media-viewer") { Viewer(listOf(picture("wide", "sunset.png"))) },
    Story("kit-media-viewer-several") { Viewer(listOf(picture("wide-1"), picture("tall-2", "portrait.jpg"), picture("wide-3")), index = 1) },
    Story("kit-media-viewer-loading") { Viewer(listOf(picture("slow", "sunset.png"))) },
    Story("kit-media-viewer-loading-bare") { Viewer(listOf(picture("slowbare", "sunset.png"))) },
    Story("kit-media-viewer-failed") { Viewer(listOf(picture("gone", "sunset.png"))) },
    Story("kit-media-viewer-failed-over-tile") { Viewer(listOf(picture("broken", "sunset.png"))) },
    Story("kit-media-viewer-very-tall") { Viewer(listOf(picture("strip", "receipt.png"))) },
    Story("kit-media-viewer-very-wide") { Viewer(listOf(picture("band", "panorama.jpg"))) },
    Story("kit-media-viewer-long-name") {
        Viewer(
            listOf(picture("wide-1", "a-very-long-file-name-from-the-camera-roll-2026-12-11-at-09.41.27-edited-final-v3.png"), picture("wide-2")),
            saving = true,
        )
    },
    Story("kit-media-viewer-video") {
        Viewer(listOf(clip, picture("wide-2")), video = playing(VideoFace(ready = true, durationMs = 83_000, positionMs = 21_000, width = 1280, height = 720)))
    },
    Story("kit-media-viewer-video-playing-muted") {
        Viewer(
            listOf(clip),
            video = playing(VideoFace(ready = true, rendered = false, playing = true, muted = true, durationMs = 3_725_000, positionMs = 61_000, width = 1280, height = 720)),
        )
    },
    Story("kit-media-viewer-video-loading") { Viewer(listOf(clip), video = playing(VideoFace(playing = true))) },
    Story("kit-media-viewer-video-failed") { Viewer(listOf(clip), video = playing(VideoFace(failed = true))) },
    Story("kit-media-viewer-video-no-range") {
        Viewer(listOf(clip), video = playing(VideoFace(failed = true, refusal = "This server doesn't support partial downloads")))
    },
    // No player: the still and its controls, as the page beside the one showing draws.
    Story("kit-media-viewer-video-still") { Viewer(listOf(clip)) },
)
