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
import java.io.File
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.delay
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.first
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

/** Above this a file is read [LARGE_CHUNK] at a time, and a download shows its progress. */
const val PROGRESS_MIN = 8L * 1024 * 1024

/**
 * Bytes per ranged read above [PROGRESS_MIN]. Each piece is one request: the bundled nginx takes 10
 * a second from an address and the server 500 a minute, so 2 GB is 512 pieces.
 */
const val LARGE_CHUNK = 4 * 1024 * 1024L

/**
 * The piece a file of [total] bytes is read in: memory stays about this size however big the file
 * is.
 */
fun chunkFor(total: Long?): Long = if (total == null || total <= PROGRESS_MIN) OPEN_CHUNK else LARGE_CHUNK

/** How often a piece is asked for again before the first byte arrives. */
const val QUICK_RETRIES = 2

/** After the first byte: give up after this long online without a byte. */
const val GIVE_UP_MS = 4 * 60_000L

/** A partial file is kept this long for another try. */
const val PARTIAL_KEPT_MS = 24 * 60 * 60_000L

/** At most about 8 pieces a second, shared by every download (the server's proxy allows 10). */
class PieceLimiter(
    private val spacingMs: Long = 125,
    private val now: () -> Long = ::monotonicMs,
    private val pause: suspend (Long) -> Unit = { delay(it) },
) {
    private var next = 0L

    suspend fun await() {
        val wait = synchronized(this) {
            val time = now()
            val slot = maxOf(next, time)
            next = slot + spacingMs
            slot - time
        }
        if (wait > 0) pause(wait)
    }

    companion object {
        val shared = PieceLimiter()
    }
}

fun monotonicMs(): Long = System.nanoTime() / 1_000_000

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
    /** Whether the phone has a network: time without one doesn't count against a download. */
    val online: StateFlow<Boolean> = MutableStateFlow(true),
    private val wallClock: () -> Long = System::currentTimeMillis,
) {
    /** A file opened over core's `file_range` (the session's auth). */
    constructor(context: Context, core: SemaphoreCore, online: StateFlow<Boolean> = MutableStateFlow(true)) :
        this(context, coreRanges(core), online = online)

    private val lock = Any()

    /** Bumped by [clear]: a stage started under an older one never yields a URI. */
    private var generation = 0

    private val root get() = File(context.cacheDir, OPEN_DIR)

    /** Whether a file of [size] bytes can be opened here; a bigger one can only be saved. */
    fun fits(size: Long?): Boolean = size == null || size <= maxBytes

    private fun partialOf(fileId: String) = File(File(root, safeFileName(fileId)), PARTIAL_NAME)

    /**
     * What an earlier try left of a file of [size] bytes, to go on from, or null. One that can't be
     * that file's (no size to hold it against, too long) or is a day old is deleted.
     */
    fun partial(fileId: String, size: Long?): File? {
        val file = partialOf(fileId)
        if (!file.isFile) return null
        if (size == null || file.length() == 0L || file.length() >= size || stale(file)) {
            file.delete()
            return null
        }
        return file
    }

    /**
     * Keeps [from] (what a save wrote before it gave up) for another try. Only when there is room
     * for it in the cache.
     */
    fun keepPartial(fileId: String, from: () -> java.io.InputStream?, length: Long) {
        val file = partialOf(fileId)
        if (length > freeSpace(context.cacheDir)) return
        try {
            file.parentFile?.mkdirs()
            val input = from() ?: return
            input.use { source -> file.outputStream().use { source.copyTo(it) } }
            file.setLastModified(wallClock())
        } catch (_: Exception) {
            file.delete()
        }
    }

    private fun stale(file: File) = wallClock() - file.lastModified() > PARTIAL_KEPT_MS

    /**
     * At a start: opened files of an earlier run go, and partial files older than a day. A younger
     * partial file stays, so trying again goes on from it.
     */
    fun sweep() {
        root.walkBottomUp().forEach { file ->
            when {
                file.isFile && (file.name != PARTIAL_NAME || stale(file)) -> file.delete()
                // Only an empty directory goes.
                file.isDirectory && file != root -> file.delete()
            }
        }
    }

    /** Deletes the whole files and leaves partial ones ([sweep]); nothing under way is handed out. */
    fun clearOpened() {
        synchronized(lock) { generation++ }
        sweep()
    }

    /**
     * Says whether something opened it; [why] hears a failure worth wording ([noRangeText],
     * [TooLargeFile], no space left).
     * [size] is the message's word for the file's size ([streamFile]); [progress] hears the bytes
     * written and the whole size. When [onScreen] says the person is elsewhere by then, nothing is
     * started: [later] gets the Intent a tap would start.
     */
    suspend fun open(
        fileId: String,
        name: String,
        mimeType: String,
        size: Long? = null,
        progress: (Long, Long?) -> Unit = { _, _ -> },
        onScreen: () -> Boolean = { true },
        later: (Intent) -> Unit = {},
        why: (String) -> Unit = {},
    ): Boolean {
        val uri = try {
            stage(fileId, name, size, progress) ?: return false
        } catch (cancelled: CancellationException) {
            // Cancelled: not a reason to report a failure.
            throw cancelled
        } catch (failure: Throwable) {
            // A failed fetch, a full cache, a stream that broke: the tap says it couldn't open.
            failureText(failure, name)?.let(why)
            return false
        }
        val type = mimeType.ifBlank { "application/octet-stream" }
        return withContext(main) {
            val view = Intent(Intent.ACTION_VIEW).setDataAndType(uri, type)
                .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK)
            if (!onScreen()) {
                // The chooser starts a lone app at once, and says so when there is none.
                later(if (typeMismatch(name, type)) chooser(uri, type) else openChooser(view))
                return@withContext true
            }
            try {
                if (typeMismatch(name, type)) {
                    share(uri, type)
                } else {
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
     * session ended while it was read (nothing of another account's is then handed out). A whole
     * file of this size that is already there is handed out again, and a partial one is gone on from.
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
        if (size != null && file.isFile && file.length() == size) {
            return FileProvider.getUriForFile(context, fileAuthority(context), file)
        }
        // Written beside its name and renamed when whole, so a cut-off one is never opened.
        val partial = File(file.parentFile, PARTIAL_NAME)
        val done = try {
            withContext(Dispatchers.IO) {
                var from = partial(fileId, size)?.length() ?: 0L
                // Said before a byte is fetched; a disk that fills later fails the write.
                if (size != null && fits(size) && size - from > freeSpace(context.cacheDir)) throw NoSpaceLeft()
                file.parentFile?.mkdirs()
                var whole: Boolean
                while (true) {
                    try {
                        whole = write(fileId, partial, size, from, started, progress)
                        break
                    } catch (_: StalePartial) {
                        partial.delete()
                        from = 0
                    }
                }
                // Not after a sign-out: [clear] has already taken what was written.
                if (whole && synchronized(lock) { generation == started } && !partial.renameTo(file)) {
                    throw java.io.IOException("couldn't keep the file")
                }
                whole
            }
        } catch (cancelled: CancellationException) {
            discard(partial)
            throw cancelled
        } catch (failed: Throwable) {
            // Given up on a server that may answer later: what arrived is kept for another try.
            if (size != null && canPass(failed) && partial.length() > 0) {
                partial.setLastModified(wallClock())
            } else {
                discard(partial)
            }
            throw failed
        }
        if (!done || synchronized(lock) { generation != started }) {
            discard(partial)
            return null
        }
        return FileProvider.getUriForFile(context, fileAuthority(context), file)
    }

    private fun discard(partial: File) {
        partial.delete()
        // Only when nothing else is in it.
        partial.parentFile?.delete()
    }

    /** Streams the file's bytes into [file]; false when the session ended before the last one. */
    private suspend fun write(
        fileId: String,
        file: File,
        size: Long?,
        from: Long,
        started: Int,
        progress: (Long, Long?) -> Unit,
    ): Boolean = java.io.BufferedOutputStream(java.io.FileOutputStream(file, from > 0), OPEN_CHUNK.toInt()).use { out ->
        streamFile(ranges, fileId, out, maxBytes, size, pause, progress, from = from, online = online) {
            synchronized(lock) { generation != started }
        }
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
        onScreen: () -> Boolean = { true },
        later: (Intent) -> Unit = {},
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
        return withContext(main) {
            if (onScreen()) {
                share(uri, type)
            } else {
                later(chooser(uri, type))
                true
            }
        }
    }

    /** Why [name] couldn't be read, when that can be worded. Shown in a toast: a long name is cut. */
    private fun failureText(failure: Throwable, name: String): String? = when {
        failure is TooLargeFile -> fileTooLarge(shortName(displayName(name)), fileSizeText(maxBytes))
        outOfSpace(failure) -> noSpaceText(shortName(displayName(name)))
        else -> noRangeText(failure)
    }

    private fun chooser(uri: Uri, type: String): Intent {
        val send = Intent(Intent.ACTION_SEND).setType(type).putExtra(Intent.EXTRA_STREAM, uri)
            .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        return Intent.createChooser(send, null).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
    }

    private fun openChooser(view: Intent): Intent =
        Intent.createChooser(view, null).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)

    private fun share(uri: Uri, type: String): Boolean {
        return try {
            context.startActivity(chooser(uri, type))
            true
        } catch (_: RuntimeException) {
            false
        }
    }

    /** Deletes every opened and partial file (sign-out, another account: they were not this one's). */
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
 * server's `Retry-After`. Before the first byte [QUICK_RETRIES] times. After it, until
 * [GIVE_UP_MS] online pass without one; while [online] says there is no network it waits for one,
 * and that time doesn't count.
 *
 * [from] bytes are had already (a partial file's): the copy goes on there, and [begin] runs before
 * the first of the rest is written. [StalePartial] when the server's size isn't [size] any more.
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
    from: Long = 0,
    online: StateFlow<Boolean> = MutableStateFlow(true),
    begin: () -> Unit = {},
    now: () -> Long = ::monotonicMs,
    limit: suspend () -> Unit = PieceLimiter.shared::await,
    stopped: () -> Boolean = { false },
): Boolean {
    var start = from
    var total: Long? = null
    var failures = 0
    var began = false
    var mark = now()
    var waited = 0L
    while (total == null || start < total) {
        if (stopped()) return false
        currentCoroutineContext().ensureActive()
        limit()
        val range = try {
            ranges.read(fileId, start, start + chunkFor(total ?: size) - 1)
        } catch (refused: CoreException.Refused) {
            if (start > 0 && !began && noRangeText(refused) != null) throw StalePartial()
            // Only before any byte is written: the whole file would repeat what is already there.
            val whole = size != null && size <= minOf(maxBytes, MAX_WHOLE_FETCH)
            if (start > 0 || !whole || noRangeText(refused) == null) throw refused
            val bytes = ranges.whole(fileId) ?: throw refused
            return writePieces(bytes, out, maxBytes, stopped)
        } catch (failed: CoreException.Server) {
            // The file is shorter than what is had.
            if (from > 0 && !began && failed.status.toInt() == 416) throw StalePartial()
            if (!canPass(failed)) throw failed
            if (!began) {
                if (++failures > QUICK_RETRIES) throw failed
            } else if (!online.value) {
                online.first { it }
                failures = 0
                mark = now()
                continue
            } else {
                failures++
                waited += now() - mark
                mark = now()
                if (waited >= GIVE_UP_MS) throw failed
            }
            pause(retryDelay(failures.toUInt(), failed.retryAfterMs).toMillis())
            continue
        }
        val said = range.size?.toLong()
        // The server's own count: refused before more than the first piece is written.
        if (said != null && said > maxBytes) throw TooLargeFile(said)
        if (from > 0 && !began && said != size) throw StalePartial()
        if (said != null) total = said
        val bytes = range.bytes
        if (bytes.isEmpty()) {
            // Short of the size the server gave: cut off, not a whole file.
            total?.let { if (start < it) throw java.io.IOException("the file ended at $start of $it bytes") }
            // No more bytes and no size: the file ended at what was written.
            break
        }
        if (!began) begin()
        began = true
        failures = 0
        waited = 0
        out.write(bytes)
        start += bytes.size
        mark = now()
        if (start > maxBytes) throw TooLargeFile(start)
        progress(start, total)
    }
    return true
}

/** Whether asking again could help: no answer, too many requests, or the server's own fault. */
fun canPass(failure: Throwable): Boolean {
    val failed = failure as? CoreException.Server ?: return false
    val status = failed.status.toInt()
    return failed.retryable || status == 408 || status == 429 || status >= 500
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

/** What was kept of a file doesn't fit the one the server has now. */
class StalePartial : java.io.IOException("the file changed")

/** The cache has less room than the file needs. */
class NoSpaceLeft : java.io.IOException("No space left")

/** A file the server says is bigger than one [FileOpener] stages. */
class TooLargeFile(val bytes: Long) : java.io.IOException("file too large")
