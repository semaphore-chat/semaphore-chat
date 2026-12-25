// Semaphore Chat's Android Compose kit. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.kit.chat

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.ImageDecoder
import android.graphics.Matrix
import android.media.ExifInterface
import android.os.Build
import android.util.LruCache
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.asImageBitmap
import java.io.File
import java.io.IOException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch

/** Small pictures of files on this phone that are about to be sent: the app's decoder, or the stories' fixtures. */
fun interface FilePictures {
    fun picture(path: String): StateFlow<ImageLoad>
}

/** The longest side of a decoded preview, in pixels: enough for the tile's square on any screen. */
private const val PREVIEW_SIDE = 192

/** Previews kept, so that a tile still has its picture once the sent copy is deleted. */
private const val PREVIEWS_KEPT = 20

@OptIn(ExperimentalCoroutinesApi::class)
private object DecodedPictures : FilePictures {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO.limitedParallelism(2))
    private val cache = LruCache<String, StateFlow<ImageLoad>>(PREVIEWS_KEPT)

    override fun picture(path: String): StateFlow<ImageLoad> = synchronized(cache) {
        cache.get(path) ?: MutableStateFlow<ImageLoad>(ImageLoad.Loading).also { flow ->
            cache.put(path, flow)
            scope.launch { flow.value = decodePreview(File(path)) }
        }
    }
}

/** [file] decoded small, turned as a photo says; [ImageLoad.Failed] for anything that isn't a picture. */
fun decodePreview(file: File): ImageLoad = try {
    val bitmap = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
        ImageDecoder.decodeBitmap(ImageDecoder.createSource(file)) { decoder, info, _ ->
            var sample = 1
            while (maxOf(info.size.width, info.size.height) / (sample * 2) >= PREVIEW_SIDE) sample *= 2
            decoder.setTargetSampleSize(sample)
        }
    } else {
        decodeBeforeP(file)
    }
    if (bitmap == null) ImageLoad.Failed else ImageLoad.Ready(bitmap.asImageBitmap())
} catch (_: Exception) {
    ImageLoad.Failed
} catch (_: OutOfMemoryError) {
    ImageLoad.Failed
}

/** Below Android 9 the decoder ignores a photo's EXIF orientation: it is applied here. */
internal fun decodeBeforeP(file: File): Bitmap? {
    val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
    BitmapFactory.decodeFile(file.path, bounds)
    var sample = 1
    while (maxOf(bounds.outWidth, bounds.outHeight) / (sample * 2) >= PREVIEW_SIDE) sample *= 2
    val bitmap = BitmapFactory.decodeFile(file.path, BitmapFactory.Options().apply { inSampleSize = sample }) ?: return null
    val turn = orientationMatrix(file) ?: return bitmap
    return Bitmap.createBitmap(bitmap, 0, 0, bitmap.width, bitmap.height, turn, true)
}

/** What the file's EXIF orientation asks for; null for upright, or a file without one. */
@Suppress("ExifInterface")
private fun orientationMatrix(file: File): Matrix? {
    val orientation = try {
        ExifInterface(file.path).getAttributeInt(ExifInterface.TAG_ORIENTATION, ExifInterface.ORIENTATION_NORMAL)
    } catch (_: IOException) {
        return null
    }
    val (degrees, mirrored) = when (orientation) {
        ExifInterface.ORIENTATION_FLIP_HORIZONTAL -> 0f to true
        ExifInterface.ORIENTATION_ROTATE_180 -> 180f to false
        ExifInterface.ORIENTATION_FLIP_VERTICAL -> 180f to true
        ExifInterface.ORIENTATION_TRANSPOSE -> 90f to true
        ExifInterface.ORIENTATION_ROTATE_90 -> 90f to false
        ExifInterface.ORIENTATION_TRANSVERSE -> 270f to true
        ExifInterface.ORIENTATION_ROTATE_270 -> 270f to false
        else -> return null
    }
    return Matrix().apply {
        setRotate(degrees)
        if (mirrored) postScale(-1f, 1f)
    }
}

val LocalFilePictures = staticCompositionLocalOf<FilePictures> { DecodedPictures }
