// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.net.Uri
import android.os.Build
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.platform.LocalContext
import app.semaphorechat.android.kit.UiDispatcher
import app.semaphorechat.android.kit.chat.MediaItem
import app.semaphorechat.android.kit.chat.displayName
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch

/** Where a long download shows how far it is (and offers Cancel). */
interface DownloadNotices {
    fun progress(fileId: String, name: String, percent: Int)

    fun end(fileId: String)

    companion object {
        val None = object : DownloadNotices {
            override fun progress(fileId: String, name: String, percent: Int) = Unit

            override fun end(fileId: String) = Unit
        }
    }
}

/**
 * The downloads running now (saves, and files being opened or shared), by file. They are the
 * session's, so leaving a chat doesn't stop one; Cancel ([cancel]) and signing out ([cancelAll])
 * do, and what had been written is then deleted. [say] shows how one ended.
 */
class MediaSaves(
    private val scope: CoroutineScope,
    private val notices: DownloadNotices = DownloadNotices.None,
    private val say: (String) -> Unit,
) {
    private val lock = Any()
    private val jobs = HashMap<String, Job>()
    private val running = MutableStateFlow<Set<String>>(emptySet())

    /** The ids of the files being saved. */
    val saving: StateFlow<Set<String>> = running.asStateFlow()

    /** The percent each notice shows. */
    private val shown = HashMap<String, Int>()

    /** What a download of [item] reports its bytes to: a notice for a file over [PROGRESS_MIN]. */
    fun progress(item: MediaItem): (Long, Long?) -> Unit = { done, total ->
        if (total != null && total > PROGRESS_MIN) {
            val percent = (done * 100 / total).toInt().coerceIn(0, 100)
            synchronized(lock) {
                if (item.fileId in jobs && shown.put(item.fileId, percent) != percent) {
                    notices.progress(item.fileId, displayName(item.name), percent)
                }
            }
        }
    }

    /** A save: says "Saved", or why it wasn't. */
    fun start(item: MediaItem, write: suspend (why: (String) -> Unit) -> Boolean): Boolean =
        start(item, "Saved", "Couldn't save ${displayName(item.name)}", write)

    /**
     * Runs [write] for [item], unless that file is being downloaded already (false). Says [done]
     * (nothing when null) or, when [write] gave no reason of its own, [failed].
     */
    fun start(
        item: MediaItem,
        done: String?,
        failed: String,
        write: suspend (why: (String) -> Unit) -> Boolean,
    ): Boolean = synchronized(lock) {
        if (item.fileId in jobs) return false
        val job = scope.launch(UiDispatcher, CoroutineStart.LAZY) {
            var why: String? = null
            val whole = write { why = it }
            (if (whole) done else why ?: failed)?.let(say)
        }
        jobs[item.fileId] = job
        running.value = jobs.keys.toSet()
        job.invokeOnCompletion {
            synchronized(lock) {
                if (jobs.remove(item.fileId, job) && shown.remove(item.fileId) != null) notices.end(item.fileId)
                running.value = jobs.keys.toSet()
            }
        }
        job.start()
        true
    }

    fun cancel(fileId: String) {
        synchronized(lock) { jobs[fileId] }?.cancel()
    }

    fun cancelAll() {
        synchronized(lock) { jobs.values.toList() }.forEach { it.cancel() }
    }
}

/** A chat's two ways to save: [media] from the viewer, [file] from a tile or a message's actions. */
class SaveActions(val media: (MediaItem) -> Unit, val file: (MediaItem) -> Unit)

/**
 * [media] goes to the gallery (Android 10 and up); [file], and a picture on older Android, to the
 * document the system's save dialog makes. [viewer] keeps the item across the dialog.
 */
@Composable
fun rememberSaveActions(saves: MediaSaves, saver: MediaSaver, viewer: MediaViewerState): SaveActions {
    val context = LocalContext.current
    val picker = rememberLauncherForActivityResult(SaveDocument()) { uri: Uri? ->
        val item = viewer.pendingSave
        viewer.pendingSave = null
        if (uri == null) return@rememberLauncherForActivityResult
        val started = item != null && saves.start(item) { why -> saver.saveTo(uri, item.fileId, item.sizeBytes, item.name, saves.progress(item), why) }
        // Nothing will be written into it: no empty file left.
        if (!started) runCatching { android.provider.DocumentsContract.deleteDocument(context.contentResolver, uri) }
    }
    return remember(saves, saver, viewer, picker) {
        val file: (MediaItem) -> Unit = { item ->
            if (item.fileId !in saves.saving.value) {
                viewer.pendingSave = item
                picker.launch(item.name to item.mimeType)
            }
        }
        val media: (MediaItem) -> Unit = { item ->
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                saves.start(item) { why ->
                    saver.saveToGallery(item.fileId, item.name, item.mimeType, item.video, item.sizeBytes, saves.progress(item), why)
                }
            } else {
                file(item)
            }
        }
        SaveActions(media, file)
    }
}
