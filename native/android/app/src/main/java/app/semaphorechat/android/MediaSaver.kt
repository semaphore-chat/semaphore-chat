// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.content.ContentResolver
import android.content.ContentValues
import android.net.Uri
import android.os.Build
import android.provider.MediaStore
import androidx.annotation.RequiresApi
import app.semaphorechat.android.kit.chat.displayName
import app.semaphorechat.android.kit.chat.shortName
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.withContext

/** The gallery folder a saved picture or video goes to (Android 10 and up: no permission asked). */
fun galleryFolder(video: Boolean): String = if (video) "Movies/Semaphore Chat" else "Pictures/Semaphore Chat"

/**
 * The viewer's Save: a sent picture or video copied through core's `file_range` straight into
 * the gallery ([saveToGallery], Android 10 and up, as Discord does), or into a file the system's
 * save picker gave ([saveTo], Android 8 and 9: no storage permission either way). The bytes
 * stream in pieces ([chunkFor]), resumed as [streamFile] does, whatever the file's size; a failed read leaves nothing behind.
 */
class MediaSaver(
    private val resolver: ContentResolver,
    private val ranges: FileRanges,
    /** No limit: the bytes go to the place the reader picked, not to the cache. */
    private val maxBytes: Long = Long.MAX_VALUE,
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
            val done = try {
                copyInto(uri, fileId, name, size, why, progress)
            } catch (cancelled: CancellationException) {
                // Left the chat mid-save: the half-written entry goes, not a pending one for a week.
                withContext(NonCancellable) { runCatching { resolver.delete(uri, null, null) } }
                throw cancelled
            }
            if (done) {
                runCatching { resolver.update(uri, ContentValues().apply { put(MediaStore.MediaColumns.IS_PENDING, 0) }, null, null) }
            } else {
                runCatching { resolver.delete(uri, null, null) }
            }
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
        val done = try {
            copyInto(target, fileId, name, size, why, progress)
        } catch (cancelled: CancellationException) {
            withContext(NonCancellable) { deleteDocument(target) }
            throw cancelled
        }
        if (!done) deleteDocument(target)
        done
    }

    /** The picked document, gone: a picker's document, or (tests) a plain file. */
    private fun deleteDocument(target: Uri) {
        if (target.scheme == "file") {
            target.path?.let { java.io.File(it).delete() }
        } else {
            runCatching { android.provider.DocumentsContract.deleteDocument(resolver, target) }
        }
    }

    private suspend fun copyInto(
        uri: Uri,
        fileId: String,
        name: String,
        size: Long?,
        why: (String) -> Unit,
        progress: (Long, Long?) -> Unit,
    ): Boolean = try {
        val out = resolver.openOutputStream(uri, "w") ?: return false
        java.io.BufferedOutputStream(out, OPEN_CHUNK.toInt()).use {
            streamFile(ranges, fileId, it, maxBytes, size, progress = progress)
        }
    } catch (cancelled: CancellationException) {
        throw cancelled
    } catch (failure: Throwable) {
        (if (outOfSpace(failure)) noSpaceText(shortName(displayName(name))) else noRangeText(failure))?.let(why)
        false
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
