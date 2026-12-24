// Semaphore Chat's Android Compose kit. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.kit.stories

import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.remember
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Canvas
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.Paint
import app.semaphorechat.android.kit.AvatarImages
import app.semaphorechat.android.kit.Kit
import app.semaphorechat.android.kit.LocalAvatarImages
import app.semaphorechat.android.kit.chat.AttachmentImages
import app.semaphorechat.android.kit.chat.FilePictures
import app.semaphorechat.android.kit.chat.LocalFilePictures
import app.semaphorechat.android.kit.chat.ImageLoad
import app.semaphorechat.android.kit.chat.LocalAttachmentImages
import kotlinx.coroutines.flow.MutableStateFlow

/** A picture for the stories: bands of the palette's colours, [width]×[height] pixels. */
fun storyImage(width: Int, height: Int, a: Color, b: Color): ImageBitmap {
    val image = ImageBitmap(width, height)
    val canvas = Canvas(image)
    val bands = 6
    repeat(bands) { i ->
        val paint = Paint().apply { color = if (i % 2 == 0) a else b }
        canvas.drawRect(Rect(0f, height * i / bands.toFloat(), width.toFloat(), height * (i + 1) / bands.toFloat()), paint)
    }
    return image
}

/**
 * Pictures by file id: `img-*` and `emoji-*` load, `slow-*` stay loading, anything else fails (the
 * file row). Avatars: `avatar-warm*` and `avatar-*` load (two pictures), `slow-*` stay loading,
 * anything else fails (the initials).
 */
@Composable
fun WithImages(content: @Composable () -> Unit) {
    val palette = Kit.palette
    val images = remember(palette) {
        val wide = storyImage(640, 360, palette.accent, palette.surface)
        val tall = storyImage(270, 480, palette.positive, palette.surface)
        // A community emoji: a small square in a band of the accent.
        val emoji = storyImage(64, 64, palette.accent, palette.positive)
        AttachmentImages { id, _, _ ->
            MutableStateFlow(
                when {
                    id.startsWith("emoji") -> ImageLoad.Ready(emoji)
                    id.startsWith("img-tall") -> ImageLoad.Ready(tall)
                    id.startsWith("img") -> ImageLoad.Ready(wide)
                    id.startsWith("slow") -> ImageLoad.Loading
                    else -> ImageLoad.Failed
                },
            )
        }
    }
    val avatars = remember(palette) {
        // Two people's pictures and a community's icon: bands, so the crop to the shape shows.
        val warm = storyImage(96, 96, palette.warning, palette.accent)
        val cool = storyImage(96, 96, palette.positive, palette.surface)
        AvatarImages { id, _ ->
            MutableStateFlow(
                when {
                    id.startsWith("avatar-warm") -> ImageLoad.Ready(warm)
                    id.startsWith("avatar") -> ImageLoad.Ready(cool)
                    id.startsWith("slow") -> ImageLoad.Loading
                    else -> ImageLoad.Failed
                },
            )
        }
    }
    // Previews of files about to be sent, by path: "broken" ones can't be read.
    val files = remember(palette) {
        val preview = storyImage(192, 144, palette.accent, palette.positive)
        FilePictures { path -> MutableStateFlow(if ("broken" in path) ImageLoad.Failed else ImageLoad.Ready(preview)) }
    }
    CompositionLocalProvider(LocalAttachmentImages provides images, LocalAvatarImages provides avatars, LocalFilePictures provides files, content = content)
}
