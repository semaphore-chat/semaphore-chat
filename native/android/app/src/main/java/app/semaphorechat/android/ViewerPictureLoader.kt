// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.graphics.BitmapFactory
import android.util.LruCache
import androidx.compose.ui.graphics.asImageBitmap
import app.semaphorechat.android.kit.chat.RemotePicture
import app.semaphorechat.android.kit.chat.ViewerPictures
import app.semaphorechat.android.kit.chat.viewerSampleSize
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch

/**
 * The viewer's pictures at screen size, through core's `file` (the session's auth): decoded no
 * larger than [maxSide] on the longer side, by desktop's limits ([imageDecodable]). A GIF or WebP
 * keeps its file so it plays ([RemotePicture.Animated]). The last few are kept in memory, bounded
 * by [budgetBytes]; nothing goes to disk. A failure is not remembered: opening it again tries
 * again. [clear] (sign-out) drops everything, and a load started before it never lands.
 */
class ViewerPictureLoader(
    private val fetch: suspend (fileId: String) -> ByteArray,
    private val scope: CoroutineScope,
    private val maxSide: () -> Int,
    budgetBytes: Int = cacheBytes(),
) : ViewerPictures {
    private val lock = Any()
    private val flows = HashMap<String, MutableStateFlow<RemotePicture>>()
    private var generation = 0
    private val kept = object : LruCache<String, RemotePicture>(budgetBytes) {
        override fun sizeOf(key: String, value: RemotePicture): Int = when (value) {
            is RemotePicture.Still -> value.image.width * value.image.height * 4
            is RemotePicture.Animated -> value.bytes.size + value.first.width * value.first.height * 4
            else -> 1
        }

        override fun entryRemoved(evicted: Boolean, key: String, old: RemotePicture, new: RemotePicture?) {
            if (evicted) synchronized(lock) { flows.remove(key) }
        }
    }

    override fun picture(fileId: String, mimeType: String, sizeBytes: Long?): StateFlow<RemotePicture> {
        synchronized(lock) {
            kept.get(fileId)?.let { return MutableStateFlow(it) }
            flows[fileId]?.let { if (it.value != RemotePicture.Failed) return it }
            if (sizeBytes != null && sizeBytes > MAX_IMAGE_BYTES) return MutableStateFlow(RemotePicture.Failed)
            val flow = MutableStateFlow<RemotePicture>(RemotePicture.Loading)
            flows[fileId] = flow
            val started = generation
            scope.launch(Dispatchers.Default) {
                val result = load(fileId, started)
                synchronized(lock) {
                    if (generation != started) return@launch
                    if (result is RemotePicture.Still || result is RemotePicture.Animated) kept.put(fileId, result)
                    flow.value = result
                }
            }
            return flow
        }
    }

    private suspend fun load(fileId: String, started: Int): RemotePicture {
        val bytes = try {
            fetch(fileId)
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (_: Throwable) {
            return RemotePicture.Failed
        }
        if (synchronized(lock) { generation != started }) return RemotePicture.Failed
        return try {
            val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
            BitmapFactory.decodeByteArray(bytes, 0, bytes.size, bounds)
            if (!imageDecodable(bytes.size, bounds.outWidth, bounds.outHeight, bounds.outMimeType)) return RemotePicture.Failed
            val options = BitmapFactory.Options().apply { inSampleSize = viewerSampleSize(bounds.outWidth, bounds.outHeight, maxSide()) }
            val bitmap = BitmapFactory.decodeByteArray(bytes, 0, bytes.size, options) ?: return RemotePicture.Failed
            val image = bitmap.asImageBitmap()
            if (bounds.outMimeType == "image/gif" || bounds.outMimeType == "image/webp") {
                RemotePicture.Animated(bytes, image)
            } else {
                RemotePicture.Still(image)
            }
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (_: Throwable) {
            // Out of memory, a corrupt header: the viewer says it couldn't load it.
            RemotePicture.Failed
        }
    }

    /** Drops every picture (the session ended: they were another account's). */
    fun clear() {
        synchronized(lock) {
            generation++
            flows.clear()
            kept.evictAll()
        }
    }

    companion object {
        /** A tenth of the heap: two or three screens of pictures. */
        fun cacheBytes(): Int = (Runtime.getRuntime().maxMemory() / 10).coerceAtMost(Int.MAX_VALUE.toLong()).toInt()
    }
}
