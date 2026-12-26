// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.content.ContentResolver
import android.content.ContentValues
import android.content.Context
import android.net.Uri
import android.os.Build
import android.provider.MediaStore
import android.system.Os
import android.system.OsConstants
import androidx.annotation.RequiresApi
import app.semaphorechat.android.kit.chat.displayName
import app.semaphorechat.android.kit.chat.shortName
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.withContext

/** The gallery folder a saved picture or video goes to (Android 10 and up: no permission asked). */
fun galleryFolder(video: Boolean): String = if (video) "Movies/Semaphore Chat" else "Pictures/Semaphore Chat"

/**
 * The viewer's Save: a sent picture or video copied through core's `file_range` straight into
 * the gallery ([saveToGallery], Android 10 and up, as Discord does), or into a file the system's
 * save picker gave ([saveTo], Android 8 and 9: no storage permission either way). The bytes
 * stream in pieces ([chunkFor]), resumed as [streamFile] does, whatever the file's size; a save that fails leaves nothing
 * in the person's folders.
 */
class MediaSaver(
    private val resolver: ContentResolver,
    private val ranges: FileRanges,
    /** No limit: the bytes go to the place the reader picked, not to the cache. */
    private val maxBytes: Long = Long.MAX_VALUE,
    /** Where a save that gave up keeps what arrived ([FileOpener.partial]); null: nowhere. */
    private val partials: FileOpener? = null,
    /** The files being written, so the next start can delete one the process's end cut off. */
    private val targets: SaveTargets? = null,
    private val online: StateFlow<Boolean> = partials?.online ?: MutableStateFlow(true),
    /** Free bytes where [Uri] is, or null when that can't be known (a remote document). */
    private val freeAt: (Uri) -> Long? = { freeBytes(resolver, it) },
    private val pause: suspend (Long) -> Unit = { delay(it) },
) {
    /** Saves to the gallery; says whether it did, and [why] not when that can be worded. */
    @RequiresApi(Build.VERSION_CODES.Q)
    suspend fun saveToGallery(
        fileId: String,
        name: String,
        mimeType: String,
        video: Boolean,
        size: Long? = null,
        progress: (Long, Long?) -> Unit = { _, _ -> },
        saved: (Uri) -> Unit = {},
        why: (String) -> Unit = {},
    ): Boolean =
        withContext(Dispatchers.IO) {
            val collection = if (video) {
                MediaStore.Video.Media.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY)
            } else {
                MediaStore.Images.Media.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY)
            }
            val values = ContentValues().apply {
                put(MediaStore.MediaColumns.DISPLAY_NAME, safeFileName(name))
                put(MediaStore.MediaColumns.MIME_TYPE, mimeType.substringBefore(';').trim().ifBlank { if (video) "video/mp4" else "image/png" })
                put(MediaStore.MediaColumns.RELATIVE_PATH, galleryFolder(video))
                put(MediaStore.MediaColumns.IS_PENDING, 1)
            }
            val uri = try {
                resolver.insert(collection, values)
            } catch (_: RuntimeException) {
                null
            } ?: return@withContext false
            targets?.add(uri)
            val done = try {
                copyInto(uri, fileId, name, size, why, progress)
            } catch (cancelled: CancellationException) {
                // Left the chat mid-save: the half-written entry goes, not a pending one for a week.
                withContext(NonCancellable) { runCatching { resolver.delete(uri, null, null) } }
                targets?.remove(uri)
                throw cancelled
            }
            if (done) {
                runCatching { resolver.update(uri, ContentValues().apply { put(MediaStore.MediaColumns.IS_PENDING, 0) }, null, null) }
            } else {
                runCatching { resolver.delete(uri, null, null) }
            }
            targets?.remove(uri)
            if (done) saved(uri)
            done
        }

    /** Saves into [target], a document the save picker made; says whether it did. */
    suspend fun saveTo(
        target: Uri,
        fileId: String,
        size: Long? = null,
        name: String = "",
        progress: (Long, Long?) -> Unit = { _, _ -> },
        why: (String) -> Unit = {},
    ): Boolean = withContext(Dispatchers.IO) {
        targets?.add(target)
        val done = try {
            copyInto(target, fileId, name, size, why, progress)
        } catch (cancelled: CancellationException) {
            withContext(NonCancellable) { deleteDocument(target) }
            targets?.remove(target)
            throw cancelled
        }
        if (!done) deleteDocument(target)
        targets?.remove(target)
        done
    }

    /** The picked document, gone: a picker's document, or (tests) a plain file. */
    private fun deleteDocument(target: Uri) = deleteTarget(resolver, target)

    /**
     * Streams the file into [uri], going on from a partial file when there is one. A save that gives
     * up on the server keeps what it wrote as the partial file, and [uri] is deleted by the caller.
     */
    private suspend fun copyInto(
        uri: Uri,
        fileId: String,
        name: String,
        size: Long?,
        why: (String) -> Unit,
        progress: (Long, Long?) -> Unit,
    ): Boolean {
        var written = 0L
        try {
            var partial = partials?.partial(fileId, size)
            if (size != null) {
                val free = freeAt(uri)
                // With a partial file there is a moment when its bytes are in both places.
                val have = partial?.length() ?: 0L
                if (free != null && free < maxOf(size - have, have)) throw NoSpaceLeft()
            }
            while (true) {
                val out = resolver.openOutputStream(uri, "w") ?: return false
                try {
                    return java.io.BufferedOutputStream(out, OPEN_CHUNK.toInt()).use { stream ->
                        val from = partial
                        streamFile(
                            ranges,
                            fileId,
                            stream,
                            maxBytes,
                            size,
                            pause,
                            progress = { done, total ->
                                written = done
                                progress(done, total)
                            },
                            from = from?.length() ?: 0,
                            online = online,
                            begin = {
                                from?.let { file ->
                                    written = file.length()
                                    file.inputStream().use { it.copyTo(stream) }
                                    file.delete()
                                }
                            },
                        )
                    }
                } catch (_: StalePartial) {
                    partial?.delete()
                    partial = null
                }
            }
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (failure: Throwable) {
            (if (outOfSpace(failure)) noSpaceText(shortName(displayName(name))) else noRangeText(failure))?.let(why)
            if (written > 0 && size != null && canPass(failure)) {
                partials?.keepPartial(fileId, { resolver.openInputStream(uri) }, written)
            }
            return false
        }
    }
}

/** A target gone: a document, a gallery entry, or (tests) a plain file. */
private fun deleteTarget(resolver: ContentResolver, target: Uri) {
    when {
        target.scheme == "file" -> target.path?.let { java.io.File(it).delete() }
        target.authority == MediaStore.AUTHORITY -> runCatching { resolver.delete(target, null, null) }
        else -> runCatching { android.provider.DocumentsContract.deleteDocument(resolver, target) }
    }
}

/** Free bytes on the file system [uri]'s file is on; null when it isn't a local file. */
private fun freeBytes(resolver: ContentResolver, uri: Uri): Long? = runCatching {
    resolver.openFileDescriptor(uri, "r")?.use {
        if (!OsConstants.S_ISREG(Os.fstat(it.fileDescriptor).st_mode)) return@use null
        val stat = Os.fstatvfs(it.fileDescriptor)
        stat.f_bavail * stat.f_frsize
    }
}.getOrNull()

/**
 * The targets of the saves under way, written down so that one the process's end cut off (it
 * would sit there looking whole) is deleted at the next start. Only what is recorded here is.
 */
class SaveTargets(private val context: Context) {
    private val prefs get() = context.getSharedPreferences("save-targets", Context.MODE_PRIVATE)

    /** On disk before a byte is written. */
    fun add(target: Uri) {
        synchronized(lock) { prefs.edit().putStringSet(KEY, recorded() + target.toString()).commit() }
    }

    fun remove(target: Uri) {
        synchronized(lock) { prefs.edit().putStringSet(KEY, recorded() - target.toString()).commit() }
    }

    private fun recorded(): Set<String> = prefs.getStringSet(KEY, emptySet()).orEmpty()

    /** At a start: what is still recorded was cut off. */
    fun deleteLeftovers() {
        val left = synchronized(lock) { recorded() }
        left.map(Uri::parse).forEach {
            runCatching { deleteTarget(context.contentResolver, it) }
            remove(it)
        }
    }

    private companion object {
        const val KEY = "targets"
        val lock = Any()
    }
}

/**
 * The system's save picker for one file, given its name and type (Android 8 and 9's Save): the
 * document it makes, or null when the user backed out.
 */
class SaveDocument : androidx.activity.result.contract.ActivityResultContract<Pair<String, String>, Uri?>() {
    override fun createIntent(context: android.content.Context, input: Pair<String, String>): android.content.Intent =
        android.content.Intent(android.content.Intent.ACTION_CREATE_DOCUMENT)
            .addCategory(android.content.Intent.CATEGORY_OPENABLE)
            .setType(input.second.substringBefore(';').trim().ifBlank { "application/octet-stream" })
            .putExtra(android.content.Intent.EXTRA_TITLE, safeFileName(input.first))

    override fun parseResult(resultCode: Int, intent: android.content.Intent?): Uri? =
        intent?.data.takeIf { resultCode == android.app.Activity.RESULT_OK }
}
