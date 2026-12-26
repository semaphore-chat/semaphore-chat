// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.widget.Toast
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

/** The words of a download's notices and refusals. */
object DownloadText {
    const val CANCEL = "Cancel"
    const val CANCEL_ALL = "Cancel all"
    const val ALREADY = "Already downloading"
    const val TOO_LARGE = "Too large to open here. Choose where to save it."
    const val DONE = "Downloaded, tap to open"
    fun downloaded(name: String) = "Downloaded $name"
}

/** The running downloads as one notice: the file [fileId] names, or several (null). */
data class DownloadNotice(val title: String, val percent: Int, val fileId: String?) {
    val cancel: String get() = if (fileId == null) DownloadText.CANCEL_ALL else DownloadText.CANCEL
}

/** Where downloads show how far they are, and that one is ready. */
interface DownloadNotices {
    /** Whether a notice would be seen; when not, the file's row shows the progress. */
    fun enabled(): Boolean

    /** The long downloads running now; null: none. */
    fun show(notice: DownloadNotice?)

    /** "Downloaded, tap to open", where a tap starts [open]. False when it can't be shown. */
    fun done(fileId: String, name: String, open: Intent, saved: Boolean): Boolean

    companion object {
        val None = object : DownloadNotices {
            override fun enabled() = true

            override fun show(notice: DownloadNotice?) = Unit

            override fun done(fileId: String, name: String, open: Intent, saved: Boolean) = false
        }
    }
}

/**
 * The downloads running now (saves, and files being opened or shared), by file. They are the
 * session's, so leaving a chat doesn't stop one, and [UploadService] keeps the process alive for
 * them after the app is left ([left]); Cancel ([cancel]) and signing out ([cancelAll]) do stop
 * one. [say] shows how one ended.
 */
class MediaSaves(
    private val scope: CoroutineScope,
    private val notices: DownloadNotices = DownloadNotices.None,
    private val inForeground: () -> Boolean = { true },
    private val startService: () -> Unit = {},
    private val say: (String) -> Unit,
) {
    private class Download(val name: String, val chat: Any?, val job: Job, var total: Long?) {
        var done = 0L

        /** A notice said it is ready: nothing else needs saying. */
        var told = false

        val large get() = (total ?: 0) > PROGRESS_MIN
    }

    private val lock = Any()
    private val jobs = LinkedHashMap<String, Download>()
    private val chats = ArrayList<Any>()
    private val running = MutableStateFlow<Set<String>>(emptySet())
    private val summary = MutableStateFlow<DownloadNotice?>(null)
    private val perRow = MutableStateFlow<Map<String, Float>>(emptyMap())
    private var posted: DownloadNotice? = null

    /** The ids of the files being downloaded. */
    val saving: StateFlow<Set<String>> = running.asStateFlow()

    /** What the service shows while anything runs. */
    val progress: StateFlow<DownloadNotice?> = summary.asStateFlow()

    /** How far each long download is, for its row: only while no notice can show it. */
    val rows: StateFlow<Map<String, Float>> = perRow.asStateFlow()

    /** [chat] is on screen until closed. */
    fun chatShown(chat: Any): AutoCloseable {
        synchronized(lock) { chats.add(chat) }
        return AutoCloseable { synchronized(lock) { chats.remove(chat) } }
    }

    /** Whether the person is no longer where [fileId]'s download was started. */
    fun away(fileId: String): Boolean = synchronized(lock) {
        val chat = jobs[fileId]?.chat
        !inForeground() || (chat != null && chat !in chats)
    }

    /**
     * [item] is ready and the person is elsewhere: a quiet notice, whose tap starts [open].
     * Without notifications, a few words.
     */
    fun finished(item: MediaItem, open: Intent, saved: Boolean = false) {
        val name = displayName(item.name)
        synchronized(lock) { jobs[item.fileId] }?.told = true
        if (!notices.done(item.fileId, name, open, saved)) say(DownloadText.downloaded(name))
    }

    /** The app is leaving the screen: Android still allows starting a service now. */
    fun left() {
        if (running.value.isNotEmpty()) startService()
    }

    /** What a download of [item] reports its bytes to. */
    fun progress(item: MediaItem): (Long, Long?) -> Unit = { done, total ->
        synchronized(lock) {
            jobs[item.fileId]?.let {
                it.done = done
                if (total != null) it.total = total
                publish()
            }
        }
    }

    /** A save: says "Saved", or why it wasn't. */
    fun start(item: MediaItem, write: suspend (why: (String) -> Unit) -> Boolean): Boolean =
        start(item, "Saved", "Couldn't save ${displayName(item.name)}", write)

    /**
     * Runs [write] for [item], unless that file is being downloaded already (false, and said).
     * Says [done] (nothing when null) or, when [write] gave no reason of its own, [failed].
     */
    fun start(
        item: MediaItem,
        done: String?,
        failed: String,
        write: suspend (why: (String) -> Unit) -> Boolean,
    ): Boolean = synchronized(lock) {
        if (item.fileId in jobs) {
            refuse()
            return false
        }
        var download: Download? = null
        val job = scope.launch(UiDispatcher, CoroutineStart.LAZY) {
            var why: String? = null
            val whole = write { why = it }
            (if (!whole) why ?: failed else done.takeIf { download?.told != true })?.let(say)
        }
        val added = Download(displayName(item.name), chats.lastOrNull(), job, item.sizeBytes)
        download = added
        jobs[item.fileId] = added
        publish()
        job.invokeOnCompletion {
            synchronized(lock) {
                if (jobs[item.fileId] === added) jobs.remove(item.fileId)
                publish()
            }
        }
        job.start()
        true
    }

    /** A second action on a file that is being downloaded. */
    fun refuse() = say(DownloadText.ALREADY)

    /** Under [lock]. */
    private fun publish() {
        running.value = jobs.keys.toSet()
        val large = jobs.entries.filter { it.value.large }
        val shown = large.ifEmpty { jobs.entries.toList() }
        val total = shown.sumOf { it.value.total ?: 0 }
        val percent = if (total > 0) (shown.sumOf { it.value.done } * 100 / total).toInt().coerceIn(0, 100) else 0
        val notice = shown.singleOrNull()?.let { DownloadNotice("Downloading ${it.value.name}", percent, it.key) }
            ?: DownloadNotice("Downloading ${shown.size} files", percent, null).takeIf { shown.isNotEmpty() }
        summary.value = notice
        val wanted = notice.takeIf { large.isNotEmpty() }
        if (wanted != posted) {
            posted = wanted
            notices.show(wanted)
        }
        perRow.value = if (large.isEmpty() || notices.enabled()) {
            emptyMap()
        } else {
            large.associate { (id, it) -> id to (it.done.toFloat() / (it.total ?: 1)).coerceIn(0f, 1f) }
        }
    }

    fun cancel(fileId: String) {
        synchronized(lock) { jobs[fileId] }?.job?.cancel()
    }

    fun cancelAll() {
        synchronized(lock) { jobs.values.toList() }.forEach { it.job.cancel() }
    }
}

/** What a tap on "Downloaded" starts for a saved file: the chooser starts a lone app at once. */
fun openSaved(uri: Uri, mimeType: String): Intent = Intent.createChooser(
    Intent(Intent.ACTION_VIEW)
        .setDataAndType(uri, mimeType.substringBefore(';').trim().ifBlank { "application/octet-stream" })
        .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION),
    null,
).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)

/**
 * Opens (or, [share], shares) [item] in another app: a download like a save, the session's, with
 * its progress and Cancel. One too large to open here is offered to [save] instead. When it has
 * arrived after the person went elsewhere, nothing opens: a notice does.
 */
fun handOut(
    context: Context,
    files: FileOpener,
    saves: MediaSaves,
    save: (MediaItem) -> Unit,
    item: MediaItem,
    share: Boolean,
) {
    if (!files.fits(item.sizeBytes)) {
        // [save] says so itself when the file is already on its way.
        if (item.fileId !in saves.saving.value) Toast.makeText(context, DownloadText.TOO_LARGE, Toast.LENGTH_LONG).show()
        save(item)
        return
    }
    val verb = if (share) "share" else "open"
    saves.start(item, null, "Couldn't $verb ${displayName(item.name)}") { why ->
        val progress = saves.progress(item)
        val onScreen = { !saves.away(item.fileId) }
        val later: (Intent) -> Unit = { saves.finished(item, it) }
        if (share) {
            files.share(item.fileId, item.name, item.mimeType, item.sizeBytes, progress, onScreen, later, why)
        } else {
            files.open(item.fileId, item.name, item.mimeType, item.sizeBytes, progress, onScreen, later, why)
        }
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
        // Kept over a restart, so a file cut off by the process's end can still be deleted.
        runCatching {
            context.contentResolver.takePersistableUriPermission(
                uri,
                Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION,
            )
        }
        val started = item != null && saves.start(item) { why ->
            val saved = saver.saveTo(uri, item.fileId, item.sizeBytes, item.name, saves.progress(item), why)
            if (saved && saves.away(item.fileId)) saves.finished(item, openSaved(uri, item.mimeType), saved = true)
            saved
        }
        // Nothing will be written into it: no empty file left.
        if (!started) runCatching { android.provider.DocumentsContract.deleteDocument(context.contentResolver, uri) }
    }
    return remember(saves, saver, viewer, picker) {
        val file: (MediaItem) -> Unit = { item ->
            if (item.fileId !in saves.saving.value) {
                viewer.pendingSave = item
                picker.launch(item.name to item.mimeType)
            } else {
                saves.refuse()
            }
        }
        val media: (MediaItem) -> Unit = { item ->
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                saves.start(item) { why ->
                    saver.saveToGallery(item.fileId, item.name, item.mimeType, item.video, item.sizeBytes, saves.progress(item), saved = { uri ->
                        if (saves.away(item.fileId)) saves.finished(item, openSaved(uri, item.mimeType), saved = true)
                    }, why = why)
                }
            } else {
                file(item)
            }
        }
        SaveActions(media, file)
    }
}
