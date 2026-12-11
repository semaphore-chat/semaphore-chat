// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.content.ContentResolver
import android.graphics.BitmapFactory
import android.net.Uri
import android.os.SystemClock
import android.provider.OpenableColumns
import android.util.LruCache
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import app.semaphorechat.android.kit.chat.AttachmentImages
import app.semaphorechat.android.kit.chat.ImageLoad
import app.semaphorechat.android.screens.ComposerCaps
import app.semaphorechat.android.screens.fileSizeText
import java.io.IOException
import java.io.InputStream
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Semaphore
import kotlinx.coroutines.sync.withPermit
import uniffi.semaphore.SemaphoreCoreInterface

/**
 * The largest attachment Android sends: sending reads each file whole into memory ([readCapped]),
 * so a server limit of hundreds of megabytes (the schema allows up to 1 GB) would run the app out
 * of memory. Streaming uploads would lift this (#1222).
 */
const val ANDROID_MAX_ATTACHMENT_BYTES = 100L * 1024 * 1024

/**
 * The largest attachment this phone takes from a server whose limit is [serverBytes]: the server's
 * own limit, no more than [ANDROID_MAX_ATTACHMENT_BYTES].
 */
fun androidAttachmentLimit(serverBytes: Long?): Long =
    minOf(ComposerCaps.maxFileBytes(serverBytes), ANDROID_MAX_ATTACHMENT_BYTES)

/**
 * The instance's upload limit as it is now, or the web's 10 MB when it sent none. Read at pick
 * time, never remembered when a screen opens: on a cold start from a notification the
 * conversation opens before the probe answers (`serverInfo()` is still null), so a cap remembered
 * then can be stale.
 */
fun uploadLimitNow(core: SemaphoreCoreInterface): Long =
    ComposerCaps.maxFileBytes(core.serverInfo()?.maxFileBytes?.toLong())

/** The most a pick may read now: [uploadLimitNow], capped for this phone's heap. */
fun attachmentReadLimit(core: SemaphoreCoreInterface): Long =
    androidAttachmentLimit(core.serverInfo()?.maxFileBytes?.toLong())

/**
 * A file picked for the next message. Its bytes are read only when it is sent ([read]), so ten
 * picked files cost nothing until then. [sizeBytes] is what the picker said, or null when it
 * didn't say.
 */
class PickedFile(
    val name: String,
    val sizeBytes: Long?,
    val mimeType: String,
    val read: () -> ByteArray,
)

/** A file couldn't be read, or turned out bigger than its size said. Never carries its contents. */
class UnreadableFile(val name: String) : IOException("unreadable file")

/**
 * Why picking [picked] on top of [queued] files is refused, as desktop's `attachment_problem` says
 * it, or null: attaching turned off here, a file over the size limit (the server's, or this
 * phone's own [ANDROID_MAX_ATTACHMENT_BYTES]), or too many files. The whole pick is refused, as on
 * desktop.
 */
fun attachProblem(
    queued: Int,
    picked: List<PickedFile>,
    canAttach: Boolean,
    channelName: String,
    maxFileBytes: Long = ComposerCaps.MAX_FILE_BYTES,
): String? {
    if (!canAttach) {
        return if (channelName.isEmpty()) "Attaching files is turned off in this channel" else "Attaching files is turned off in #$channelName"
    }
    // The server's limit is the one named when it is the tighter: past it the upload would fail anyway.
    picked.firstOrNull { (it.sizeBytes ?: 0) > maxFileBytes }?.let {
        return "File \"${it.name}\" exceeds the ${fileSizeText(maxFileBytes)} size limit"
    }
    picked.firstOrNull { (it.sizeBytes ?: 0) > androidAttachmentLimit(maxFileBytes) }?.let {
        return "File \"${it.name}\" is too large to send from this phone (max ${fileSizeText(ANDROID_MAX_ATTACHMENT_BYTES)})"
    }
    if (queued + picked.size > ComposerCaps.MAX_FILES) return "Maximum ${ComposerCaps.MAX_FILES} files per message"
    return null
}

/**
 * Reads [input] whole, refusing past [limit] bytes: a picker's size can be missing or wrong, so the
 * limit holds while reading, not only before. The buffer is sized from [expected] (the size the
 * picker gave) so a large file isn't copied while growing; the growth past that is still bounded by
 * [limit].
 */
fun readCapped(input: InputStream, limit: Long, name: String, expected: Long? = null): ByteArray {
    // A megabyte up front at most: the picker's size may be wrong in the other direction too.
    val initial = expected?.coerceIn(0, minOf(limit, 1L shl 20))?.toInt() ?: (8 * 1024)
    val out = java.io.ByteArrayOutputStream(initial)
    val buffer = ByteArray(64 * 1024)
    var total = 0L
    while (true) {
        val read = input.read(buffer)
        if (read < 0) break
        total += read
        if (total > limit) throw UnreadableFile(name)
        out.write(buffer, 0, read)
    }
    return out.toByteArray()
}

/** What a content URI says about itself: its name, its size (when known) and its type. [limit]
 * bounds what [PickedFile.read] may return (a picture's own limit, or an attachment's). */
fun pickedFile(resolver: ContentResolver, uri: Uri, limit: Long): PickedFile {
    var name: String? = null
    var size: Long? = null
    resolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE), null, null, null)?.use { cursor ->
        if (cursor.moveToFirst()) {
            val nameAt = cursor.getColumnIndex(OpenableColumns.DISPLAY_NAME)
            val sizeAt = cursor.getColumnIndex(OpenableColumns.SIZE)
            if (nameAt >= 0 && !cursor.isNull(nameAt)) name = cursor.getString(nameAt)
            if (sizeAt >= 0 && !cursor.isNull(sizeAt)) size = cursor.getLong(sizeAt).takeIf { it >= 0 }
        }
    }
    val shown = name?.takeIf { it.isNotBlank() } ?: uri.lastPathSegment?.substringAfterLast('/')?.takeIf { it.isNotBlank() } ?: "file"
    val mime = resolver.getType(uri) ?: "application/octet-stream"
    return PickedFile(shown, size, mime) {
        try {
            val input = resolver.openInputStream(uri) ?: throw UnreadableFile(shown)
            input.use { readCapped(it, limit, shown, size) }
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (unreadable: UnreadableFile) {
            throw unreadable
        } catch (_: IOException) {
            // The picker withdrew the file, the stream broke, or storage went away since picking.
            throw UnreadableFile(shown)
        } catch (_: SecurityException) {
            // The grant was revoked, or the provider refuses this app the bytes it named.
            throw UnreadableFile(shown)
        }
    }
}

/** An image file bigger than this isn't decoded (desktop's `MAX_IMAGE_BYTES`, semaphore-app/src/files.rs). */
const val MAX_IMAGE_BYTES = 16 * 1024 * 1024
/** Pixels in one frame of a still image past which it isn't decoded (desktop's `MAX_IMAGE_PIXELS`). */
const val MAX_IMAGE_PIXELS = 64_000_000L
/** The same for GIF and WebP, which may be animated (desktop's `MAX_ANIMATED_PIXELS`). */
const val MAX_ANIMATED_PIXELS = 4_000_000L

/**
 * Whether an image of [byteCount] bytes and [width]×[height] pixels (read from its header) may be
 * decoded, by desktop's rules: never past the byte or pixel limits, and a tighter pixel limit for
 * the formats that animate.
 */
fun imageDecodable(byteCount: Int, width: Int, height: Int, mimeType: String?): Boolean {
    if (byteCount > MAX_IMAGE_BYTES || width <= 0 || height <= 0) return false
    val pixels = width.toLong() * height.toLong()
    val animated = mimeType == "image/gif" || mimeType == "image/webp"
    return pixels <= if (animated) MAX_ANIMATED_PIXELS else MAX_IMAGE_PIXELS
}

/** The power-of-two step that brings a [width]×[height] image within [maxSide] on its longer side. */
fun sampleSize(width: Int, height: Int, maxSide: Int): Int =
    app.semaphorechat.android.kit.chat.sampleSize(width, height, maxSide)

/**
 * The tiles' pictures, through core's `file` (the session's auth and refresh). Decoded pictures
 * are kept in a memory cache bounded by their bytes; nothing is written to disk. A picture that
 * isn't an image, is too big by desktop's rules, or fails to fetch is [ImageLoad.Failed], and the
 * tile draws its file row instead. A failure is remembered for [FAILED_TTL_MS], so scrolling back
 * over a broken picture does not fetch it again, and forgotten after it, so the next draw tries
 * again. At most [PARALLEL] fetches and decodes run at once.
 */
class AttachmentLoader(
    /** The file's bytes, or its small copy: core's `file`, or a test's. */
    private val fetch: suspend (fileId: String, thumbnail: Boolean) -> ByteArray,
    private val scope: CoroutineScope,
    /** Pixels on the longer side a decoded picture needs at most (a 320 dp box on this screen). */
    private val maxSide: Int,
    /** The clock the failure cache reads, in milliseconds: a test's own. */
    private val now: () -> Long = { SystemClock.elapsedRealtime() },
) : AttachmentImages {
    private val lock = Any()
    private val flows = HashMap<Pair<String, Boolean>, MutableStateFlow<ImageLoad>>()
    /** When each key last failed: the negative cache, so a broken picture is not refetched. */
    private val failures = HashMap<Pair<String, Boolean>, Long>()
    private val gate = Semaphore(PARALLEL)
    private val decoded = object : LruCache<Pair<String, Boolean>, ImageBitmap>(cacheBytes()) {
        override fun sizeOf(key: Pair<String, Boolean>, value: ImageBitmap) = value.width * value.height * 4
        override fun entryRemoved(evicted: Boolean, key: Pair<String, Boolean>, old: ImageBitmap, new: ImageBitmap?) {
            // Fetched again the next time a tile asks.
            if (evicted) synchronized(lock) { flows.remove(key) }
        }
    }

    /** The session's pictures were cleared; a load started under an older one must not land. */
    private var generation = 0

    override fun image(fileId: String, thumbnail: Boolean, sizeBytes: Long?): StateFlow<ImageLoad> {
        val key = fileId to thumbnail
        synchronized(lock) {
            flows[key]?.let { return it }
            // A failure less than a minute old stands: scrolling back over a broken picture costs
            // no fetch. An older one is forgotten and the picture tried again.
            val failedAt = failures[key]
            if (failedAt != null) {
                if (now() - failedAt < FAILED_TTL_MS) return MutableStateFlow(ImageLoad.Failed)
                failures.remove(key)
            }
            // What the message says the file is: a full picture over the decode limits costs nothing
            // to refuse. A thumbnail is small whatever the file is.
            if (!thumbnail && sizeBytes != null && sizeBytes > MAX_IMAGE_BYTES) {
                return MutableStateFlow(ImageLoad.Failed)
            }
            val flow = MutableStateFlow<ImageLoad>(ImageLoad.Loading)
            flows[key] = flow
            val started = generation
            scope.launch(Dispatchers.IO) { flow.value = load(key, started) }
            return flow
        }
    }

    private suspend fun load(key: Pair<String, Boolean>, started: Int): ImageLoad = gate.withPermit {
        decoded.get(key)?.let { return@withPermit ImageLoad.Ready(it) }
        val bytes = try {
            fetch(key.first, key.second)
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (_: Throwable) {
            // Not only CoreException: a failed picture must never end the process.
            return@withPermit failed(key)
        }
        if (stale(started)) return@withPermit ImageLoad.Failed
        try {
            val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
            BitmapFactory.decodeByteArray(bytes, 0, bytes.size, bounds)
            if (!imageDecodable(bytes.size, bounds.outWidth, bounds.outHeight, bounds.outMimeType)) {
                return@withPermit failed(key)
            }
            val options = BitmapFactory.Options().apply { inSampleSize = sampleSize(bounds.outWidth, bounds.outHeight, maxSide) }
            val bitmap = BitmapFactory.decodeByteArray(bytes, 0, bytes.size, options) ?: return@withPermit failed(key)
            val image = bitmap.asImageBitmap()
            // The session may have ended while it decoded: another account's picture is not cached.
            if (stale(started)) {
                bitmap.recycle()
                return@withPermit ImageLoad.Failed
            }
            decoded.put(key, image)
            ImageLoad.Ready(image)
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (_: Throwable) {
            // A decode can run out of memory or hit a corrupt header: the row stands in.
            failed(key)
        }
    }

    private fun stale(started: Int): Boolean = synchronized(lock) { generation != started }

    /** Remembers the failure for [FAILED_TTL_MS], so the tile's next draw is served from it. */
    private fun failed(key: Pair<String, Boolean>): ImageLoad {
        synchronized(lock) {
            flows.remove(key)
            failures[key] = now()
        }
        return ImageLoad.Failed
    }

    /** The session ended: forget every picture, which was another account's, and every failure. */
    fun clear() {
        synchronized(lock) {
            generation++
            flows.clear()
            failures.clear()
        }
        decoded.evictAll()
    }

    private companion object {
        const val PARALLEL = 4
        /** How long a failed picture is served from the negative cache instead of fetched again. */
        const val FAILED_TTL_MS = 60_000L

        /** An eighth of the heap, as Android's guidance for a bitmap cache suggests. */
        fun cacheBytes(): Int = (Runtime.getRuntime().maxMemory() / 8).coerceAtMost(Int.MAX_VALUE.toLong()).toInt()
    }
}
