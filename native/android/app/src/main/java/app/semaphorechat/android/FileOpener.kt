// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.kit.chat.displayName
import app.semaphorechat.android.kit.chat.shortName
import app.semaphorechat.android.screens.fileSizeText
import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.webkit.MimeTypeMap
import androidx.core.content.FileProvider
import app.semaphorechat.android.kit.chat.displayName
import java.io.File
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.delay
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.withContext
import uniffi.semaphore.CoreException
import uniffi.semaphore.FileRange
import uniffi.semaphore.SemaphoreCore
import uniffi.semaphore.fileTooLarge
import uniffi.semaphore.retryDelay

/** The `FileProvider`'s authority: `<applicationId>.files` (AndroidManifest.xml). */
fun fileAuthority(context: Context) = "${context.packageName}.files"

/** The directory under the cache that opened files are written to, and the only one the provider serves. */
const val OPEN_DIR = "open"

/** Bytes per ranged read of a small file (and of one whose size isn't known yet). */
const val OPEN_CHUNK = 256 * 1024L

/** Above this a file is read [MEDIUM_CHUNK] at a time, and a download shows its progress. */
const val PROGRESS_MIN = 8L * 1024 * 1024

/** Bytes per ranged read above [PROGRESS_MIN]. */
const val MEDIUM_CHUNK = 1024 * 1024L

/**
 * Bytes per ranged read above [MAX_OPEN_BYTES]. Each piece is one request and the server takes 500
 * a minute: 2 GB in pieces of [OPEN_CHUNK] would be 8192 of them, in these 512.
 */
const val LARGE_CHUNK = 4 * 1024 * 1024L

/**
 * The piece a file of [total] bytes is read in: memory stays about this size however big the file
 * is.
 */
fun chunkFor(total: Long?): Long = when {
    total == null || total <= PROGRESS_MIN -> OPEN_CHUNK
    total <= MAX_OPEN_BYTES -> MEDIUM_CHUNK
    else -> LARGE_CHUNK
}

/**
 * How often in a row one piece is asked for again before the download fails. With core's
 * `retry_delay` (2, 4, 8, 16, 30, then 60 s) that is about three minutes without a byte.
 */
const val MAX_STALLED_READS = 8

/** The name a file is written under until it is whole: no safe name starts with a dot. */
const val PARTIAL_NAME = ".partial"

/**
 * A file bigger than this isn't staged: at [OPEN_CHUNK] its bytes are not held in memory, so this
 * bounds the cache, not the heap (a phone's cache holds this one file). Files sent from this app
 * are far smaller; one sent from the web can be as big as the instance allows.
 */
const val MAX_OPEN_BYTES = 256L * 1024 * 1024

/**
 * The most of a file fetched whole, for a server that ignores `Range` ([noRangeText]): core holds
 * it in memory, so larger files (and ones of unknown size) keep the refusal.
 */
const val MAX_WHOLE_FETCH = 64L * 1024 * 1024

/**
 * A file name that is safe to write under a directory of ours: no path separators or `..` (a
 * sender picks the name), no bidi controls (the shared [displayName] strip, so it can't read as
 * another name) and no other control characters, at most [MAX_NAME_BYTES] UTF-8 bytes with its
 * extension kept, never empty or hidden.
 */
fun safeFileName(name: String): String {
    val cleaned = buildString {
        displayName(name).forEach { c ->
            append(
                when {
                    c == '/' || c == '\\' || c == ':' || c == '\u0000' -> '_'
                    Character.isISOControl(c) -> '_'
                    else -> c
                },
            )
        }
    }.trim().trimStart('.')
    val base = cleaned.ifEmpty { "file" }
    return truncateBytes(base, MAX_NAME_BYTES)
}

/** At most this many UTF-8 bytes of a name reach the file system (the file system's own limit is 255). */
private const val MAX_NAME_BYTES = 200

/** The extension kept when a name is cut: no longer than this, or it is not an extension. */
private const val MAX_EXTENSION = 16

/**
 * [name] cut to at most [maxBytes] UTF-8 bytes without splitting a character (a name can be all
 * emoji), its extension kept when it has one short enough to be one.
 */
private fun truncateBytes(name: String, maxBytes: Int): String {
    if (name.toByteArray(Charsets.UTF_8).size <= maxBytes) return name
    val dot = name.lastIndexOf('.')
    val extension = if (dot > 0 && name.length - dot <= MAX_EXTENSION) name.substring(dot) else ""
    val body = name.substring(0, name.length - extension.length)
    val room = maxBytes - extension.toByteArray(Charsets.UTF_8).size
    val cut = StringBuilder()
    var used = 0
    var at = 0
    while (at < body.length) {
        val point = body.codePointAt(at)
        val bytes = utf8Length(point)
        if (used + bytes > room) break
        cut.appendCodePoint(point)
        used += bytes
        at += Character.charCount(point)
    }
    return cut.toString() + extension
}

/** UTF-8 bytes [point] takes. */
private fun utf8Length(point: Int): Int = when {
    point < 0x80 -> 1
    point < 0x800 -> 2
    point < 0x10000 -> 3
    else -> 4
}

/**
 * Whether [name]'s extension names a type other than [type] (the message's MIME type). The intent's
 * data type is what a receiver trusts, so a file whose name says another type is handed to the
 * share sheet instead: it gives the bytes to an app to save or send, not to a viewer primed by a
 * name the sender chose. An extension Android doesn't know counts as a disagreement.
 */
fun typeMismatch(name: String, type: String): Boolean {
    val mime = type.substringBefore(';').trim()
    if (mime.isEmpty() || mime.equals("application/octet-stream", ignoreCase = true)) return false
    val extension = name.substringAfterLast('.', "").lowercase()
    if (extension.isEmpty()) return false
    val named = MimeTypeMap.getSingleton().getMimeTypeFromExtension(extension) ?: return true
    return !named.equals(mime, ignoreCase = true)
}

/** The code of a `file_range` refused by a server that ignores `Range` for a file this large. */
const val NO_RANGE_CODE = "CLIENT_NO_RANGE"

/**
 * What to show when [failure] is that refusal ("This server doesn't support partial downloads"),
 * else null. Such a file can't be read in pieces: playing it fails, and opening, sharing and
 * saving it fetch it whole when it is small enough ([streamFile]).
 */
fun noRangeText(failure: Throwable): String? =
    (failure as? CoreException.Refused)?.takeIf { it.code == NO_RANGE_CODE }?.refusalMessage

/** A file's bytes in `[start, end]` (end inclusive) and its whole size, when the server knows it. */
fun interface FileRanges {
    suspend fun read(fileId: String, start: Long, end: Long): FileRange

    /** The whole file in one request, held in memory; null when this source can't. */
    suspend fun whole(fileId: String): ByteArray? = null
}

/** Core's two ways to a file, with the session's auth. */
private fun coreRanges(core: SemaphoreCore) = object : FileRanges {
    override suspend fun read(fileId: String, start: Long, end: Long) =
        core.fileRange(fileId, start.toULong(), end.toULong())

    override suspend fun whole(fileId: String) = core.file(fileId, false)
}

/**
 * Opens a sent file in another app: reads it through core's `file_range` in pieces ([chunkFor])
 * (the session's auth), writes them to `cache/open/<file id>/<safe name>` and hands that out
 * read-only through the provider, with an `ACTION_VIEW` for its type. From a server that ignores
 * `Range` a file of at most [MAX_WHOLE_FETCH] comes in one request instead. Refuses a file over
 * [maxBytes], before its bytes are written when the server's first read says so. With no app for
 * the type, or a name whose extension disagrees with it, the share sheet offers the rest (Files to
 * save it, another app to send it to). Opened files are cleared at start and on sign-out ([clear]);
 * nothing goes to shared storage, and nothing written for a session that has since ended is
 * handed out.
 */
class FileOpener(
    private val context: Context,
    /** Where the bytes come from: also the viewer's video and Save. */
    val ranges: FileRanges,
    /** Most bytes one file may take in the cache. */
    private val maxBytes: Long = MAX_OPEN_BYTES,
    /** Where the Intent is started: the main thread, or a test's. */
    private val main: CoroutineDispatcher = Dispatchers.Main,
    /** Free bytes where the cache is. */
    private val freeSpace: (File) -> Long = { it.usableSpace },
    /** Waits before a piece is asked for again. */
    private val pause: suspend (Long) -> Unit = { delay(it) },
) {
    /** A file opened over core's `file_range` (the session's auth). */
    constructor(context: Context, core: SemaphoreCore, maxBytes: Long = MAX_OPEN_BYTES) :
        this(context, coreRanges(core), maxBytes)

    private val lock = Any()

    /** Bumped by [clear]: a stage started under an older one never yields a URI. */
    private var generation = 0

    private val root get() = File(context.cacheDir, OPEN_DIR)

    /** Whether a file of [size] bytes can be opened here; a bigger one can only be saved. */
    fun fits(size: Long?): Boolean = size == null || size <= maxBytes

    /** Deletes what a download cut off by the process's end had written. */
    fun sweepPartial() {
        root.walk().filter { it.isFile && it.name == PARTIAL_NAME }.toList().forEach { it.delete() }
    }

    /**
     * Says whether something opened it; [why] hears a failure worth wording ([noRangeText],
     * [TooLargeFile], no space left).
     * [size] is the message's word for the file's size ([streamFile]); [progress] hears the bytes
     * written and the whole size.
     */
    suspend fun open(
        fileId: String,
        name: String,
        mimeType: String,
        size: Long? = null,
        progress: (Long, Long?) -> Unit = { _, _ -> },
        why: (String) -> Unit = {},
    ): Boolean {
        val uri = try {
            stage(fileId, name, size, progress) ?: return false
        } catch (cancelled: CancellationException) {
            // The screen went away: not a reason to report a failure.
            throw cancelled
        } catch (failure: Throwable) {
            // A failed fetch, a full cache, a stream that broke: the tap says it couldn't open.
            failureText(failure, name)?.let(why)
            return false
        }
        val type = mimeType.ifBlank { "application/octet-stream" }
        return withContext(main) {
            try {
                if (typeMismatch(name, type)) {
                    share(uri, type)
                } else {
                    val view = Intent(Intent.ACTION_VIEW).setDataAndType(uri, type)
                        .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK)
                    context.startActivity(view)
                    true
                }
            } catch (_: ActivityNotFoundException) {
                share(uri, type)
            } catch (_: RuntimeException) {
                // A receiver that won't start for another reason (no permission to this URI, a
                // malformed one) is a tap that didn't open: never a crash.
                false
            }
        }
    }

    /**
     * Reads the file into the cache and returns the URI another app may read, or null when the
     * session ended while it was read (nothing of another account's is then handed out).
     */
    suspend fun stage(
        fileId: String,
        name: String,
        size: Long? = null,
        progress: (Long, Long?) -> Unit = { _, _ -> },
    ): Uri? {
        val started = synchronized(lock) { generation }
        val file = withContext(Dispatchers.IO) {
            // The id names the directory, so two files of one name never meet; a server id is a
            // UUID, but it goes through the same check as the name.
            File(File(root, safeFileName(fileId)).apply { mkdirs() }, safeFileName(name))
        }
        // Written beside its name and renamed when whole, so a cut-off one is never opened.
        val partial = File(file.parentFile, PARTIAL_NAME)
        val done = try {
            withContext(Dispatchers.IO) {
                // Said before a byte is fetched; a disk that fills later fails the write.
                if (size != null && fits(size) && size > freeSpace(context.cacheDir)) throw NoSpaceLeft()
                write(fileId, partial, size, started, progress).also { whole ->
                    // Not after a sign-out: [clear] has already taken what was written.
                    if (whole && synchronized(lock) { generation == started } && !partial.renameTo(file)) {
                        throw java.io.IOException("couldn't keep the file")
                    }
                }
            }
        } catch (cancelled: CancellationException) {
            file.parentFile?.deleteRecursively()
            throw cancelled
        } catch (refused: Throwable) {
            file.parentFile?.deleteRecursively()
            throw refused
        }
        if (!done || synchronized(lock) { generation != started }) {
            file.parentFile?.deleteRecursively()
            return null
        }
        return FileProvider.getUriForFile(context, fileAuthority(context), file)
    }

    /** Streams the file's bytes into [file]; false when the session ended before the last one. */
    private suspend fun write(
        fileId: String,
        file: File,
        size: Long?,
        started: Int,
        progress: (Long, Long?) -> Unit,
    ): Boolean = java.io.BufferedOutputStream(file.outputStream(), OPEN_CHUNK.toInt()).use { out ->
        streamFile(ranges, fileId, out, maxBytes, size, pause, progress) { synchronized(lock) { generation != started } }
    }

    /**
     * Stages the file and offers it to another app through the share sheet (the viewer's Share).
     * Says whether the sheet opened.
     */
    suspend fun share(
        fileId: String,
        name: String,
        mimeType: String,
        size: Long? = null,
        progress: (Long, Long?) -> Unit = { _, _ -> },
        why: (String) -> Unit = {},
    ): Boolean {
        val uri = try {
            stage(fileId, name, size, progress) ?: return false
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (failure: Throwable) {
            failureText(failure, name)?.let(why)
            return false
        }
        val type = mimeType.ifBlank { "application/octet-stream" }
        return withContext(main) { share(uri, type) }
    }

    /** Why [name] couldn't be read, when that can be worded. Shown in a toast: a long name is cut. */
    private fun failureText(failure: Throwable, name: String): String? = when {
        failure is TooLargeFile -> fileTooLarge(shortName(displayName(name)), fileSizeText(maxBytes))
        outOfSpace(failure) -> noSpaceText(shortName(displayName(name)))
        else -> noRangeText(failure)
    }

    private fun share(uri: Uri, type: String): Boolean {
        val send = Intent(Intent.ACTION_SEND).setType(type).putExtra(Intent.EXTRA_STREAM, uri)
            .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        return try {
            context.startActivity(Intent.createChooser(send, null).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
            true
        } catch (_: RuntimeException) {
            false
        }
    }

    /** Deletes every opened file (at start and when the session ends: they were another account's). */
    fun clear() {
        synchronized(lock) { generation++ }
        root.deleteRecursively()
    }
}

/**
 * Copies a sent file's bytes into [out] through core's `file_range`, a piece at a time
 * ([chunkFor]), so memory stays one piece whatever the file's size. Refuses a file over [maxBytes]
 * ([TooLargeFile]), before more than the first piece is written when the server says its size.
 * Returns false when [stopped] says the session ended before the last piece (the caller throws the
 * copy away).
 *
 * A piece that fails in a way that can pass (the connection dropped or stalled, 429, a 5xx) is
 * asked for again from the same byte after core's `retry_delay`, which is never shorter than the
 * server's `Retry-After`; [MAX_STALLED_READS] failures in a row end it.
 *
 * A server that refuses the first range ([noRangeText]) is asked once for the whole file
 * ([FileRanges.whole]), if [size] (the message's) is known and at most [MAX_WHOLE_FETCH].
 */
suspend fun streamFile(
    ranges: FileRanges,
    fileId: String,
    out: java.io.OutputStream,
    maxBytes: Long,
    size: Long? = null,
    pause: suspend (Long) -> Unit = { delay(it) },
    progress: (Long, Long?) -> Unit = { _, _ -> },
    stopped: () -> Boolean = { false },
): Boolean {
    var start = 0L
    var total: Long? = null
    var stalled = 0
    while (total == null || start < total) {
        if (stopped()) return false
        currentCoroutineContext().ensureActive()
        val range = try {
            ranges.read(fileId, start, start + chunkFor(total ?: size) - 1)
        } catch (refused: CoreException.Refused) {
            // Only before any byte is written: the whole file would repeat what is already there.
            val whole = size != null && size <= minOf(maxBytes, MAX_WHOLE_FETCH)
            if (start > 0 || !whole || noRangeText(refused) == null) throw refused
            val bytes = ranges.whole(fileId) ?: throw refused
            return writePieces(bytes, out, maxBytes, stopped)
        } catch (failed: CoreException.Server) {
            if (!canPass(failed) || ++stalled > MAX_STALLED_READS) throw failed
            pause(retryDelay(stalled.toUInt(), failed.retryAfterMs).toMillis())
            continue
        }
        val said = range.size?.toLong()
        // The server's own count: refused before more than the first piece is written.
        if (said != null && said > maxBytes) throw TooLargeFile(said)
        if (said != null) total = said
        val bytes = range.bytes
        if (bytes.isEmpty()) {
            // Short of the size the server gave: cut off, not a whole file.
            total?.let { if (start < it) throw java.io.IOException("the file ended at $start of $it bytes") }
            // No more bytes and no size: the file ended at what was written.
            break
        }
        stalled = 0
        out.write(bytes)
        start += bytes.size
        if (start > maxBytes) throw TooLargeFile(start)
        progress(start, total)
    }
    return true
}

/** Whether asking again could help: no answer, too many requests, or the server's own fault. */
private fun canPass(failed: CoreException.Server): Boolean {
    val status = failed.status.toInt()
    return failed.retryable || status == 0 || status == 408 || status == 429 || status >= 500
}

/** Whether [failure] is the disk being full. */
fun outOfSpace(failure: Throwable): Boolean = generateSequence(failure) { it.cause }.take(5).any {
    it is NoSpaceLeft ||
        (it as? android.system.ErrnoException)?.errno == android.system.OsConstants.ENOSPC ||
        it.message?.let { words -> "ENOSPC" in words || "No space left" in words } == true
}

/** What is said when [name] doesn't fit on the phone (a download, or a shared file's copy). */
fun noSpaceText(name: String): String = "Not enough free space on this phone for \"$name\""

/** [bytes] into [out] a piece at a time, so a cancel or a session's end is seen between them. */
private suspend fun writePieces(
    bytes: ByteArray,
    out: java.io.OutputStream,
    maxBytes: Long,
    stopped: () -> Boolean,
): Boolean {
    if (bytes.size > maxBytes) throw TooLargeFile(bytes.size.toLong())
    var at = 0
    while (at < bytes.size) {
        if (stopped()) return false
        currentCoroutineContext().ensureActive()
        val count = minOf(OPEN_CHUNK.toInt(), bytes.size - at)
        out.write(bytes, at, count)
        at += count
    }
    return true
}

/** The cache has less room than the file needs. */
class NoSpaceLeft : java.io.IOException("No space left")

/** A file the server says is bigger than one [FileOpener] stages. */
class TooLargeFile(val bytes: Long) : java.io.IOException("file too large")
