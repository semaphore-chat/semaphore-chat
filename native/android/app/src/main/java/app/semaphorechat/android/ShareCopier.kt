// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import java.io.File
import java.io.IOException
import java.io.InputStream
import java.util.UUID
import java.util.concurrent.atomic.AtomicLong
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Deferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.async
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive

/** All of one share's copies together may take no more than this on disk: the largest limit a
 * server can set. */
const val SHARE_TOTAL_BYTES = 2L * 1024 * 1024 * 1024

/** Free space kept on the phone beyond a copy's own size. */
const val SHARE_FREE_MARGIN_BYTES = 50L * 1024 * 1024

/** A stream that delivers nothing for this long is given up on. */
const val SHARE_STALL_MS = 30_000L

/**
 * A picked file's open or stream may be silent this long: a cloud provider may download the whole
 * file first. The reader sees the progress and can cancel.
 */
const val PICK_STALL_MS = 10L * 60 * 1000

/** The copier for the composer's own picks. */
fun pickCopier(limit: Long, dir: File, now: () -> Long = { System.nanoTime() / 1_000_000 }, pollMs: Long = 250L): ShareCopier =
    ShareCopier(dir, limit, totalLimit = limit, stallMs = PICK_STALL_MS, now = now, pollMs = pollMs)

/**
 * One shared file before it is copied: what its provider said ([name] and [mimeType] already made
 * safe, [sizeBytes] when known) and how to open it. [open] throws or returns null when it can't.
 */
class ShareSource(val name: String, val sizeBytes: Long?, val mimeType: String, val open: () -> InputStream?)

/** A shared file copied into the app's cache: sent from [file], which is deleted once it is no longer needed. */
class SharedFile(val name: String, val mimeType: String, val file: File) {
    /**
     * The composer's file, moved into [outgoing] first (when given), where the sweeps of the
     * share's and the camera's folders don't reach it. [PickedFile.discard] deletes it.
     */
    fun picked(outgoing: File? = null): PickedFile {
        val held = outgoing
            ?.takeIf { it != file.parentFile && (it.mkdirs() || it.isDirectory) }
            ?.let { File(it, file.name) }
            ?.takeIf { file.renameTo(it) }
            ?: file
        return PickedFile(name, held.length(), mimeType, discard = { held.delete() }, file = held) {
            try {
                held.readBytes()
            } catch (_: IOException) {
                throw UnreadableFile(name)
            }
        }
    }
}

/** Why a shared file wasn't taken. Logged by kind only: never a name or an address. */
enum class ShareFailure { Unreadable, TooLarge, TotalTooLarge, NoSpace, Stalled }

/** What a copy came to: the files copied, in order, and those that weren't with why. */
class ShareCopyResult(val files: List<SharedFile>, val failures: List<Pair<String, ShareFailure>>)

/**
 * Copies a share's files into [dir], one at a time, so they outlive the sending app's grant: each
 * at most [perFileLimit] bytes, all of them at most [totalLimit], never leaving the phone with less
 * than [SHARE_FREE_MARGIN_BYTES] free ([freeBytes]), and a stream that delivers nothing for
 * [stallMs] is given up on, as is an open that takes that long. A blocked call can't be
 * interrupted: its stream is closed and the call left behind on [readers]. Nothing here stops a
 * stream that trickles: a share has an overall deadline ([ShareStore]); a pick has none, only the
 * reader's Cancel.
 */
class ShareCopier(
    private val dir: File,
    private val perFileLimit: Long,
    private val totalLimit: Long = SHARE_TOTAL_BYTES,
    private val freeBytes: (File) -> Long = { it.usableSpace },
    private val stallMs: Long = SHARE_STALL_MS,
    private val pollMs: Long = 250L,
    private val readers: CoroutineScope = CoroutineScope(SupervisorJob() + Dispatchers.IO),
    private val now: () -> Long = { System.nanoTime() / 1_000_000 },
    /** Hears each failure's kind (logged; a name or an address never is). */
    private val logFailure: (ShareFailure) -> Unit = { AppLog.w(TAG, "share file not taken: $it") },
) {
    /**
     * Copies [sources]; [written] hears the bytes of the file being copied so far, [progress] how
     * many files are done. Cancelling deletes what was copied.
     */
    suspend fun copy(sources: List<ShareSource>, written: (Long) -> Unit = {}, progress: (Int) -> Unit = {}): ShareCopyResult {
        val files = mutableListOf<SharedFile>()
        val failures = mutableListOf<Pair<String, ShareFailure>>()
        var total = 0L
        try {
            dir.mkdirs()
            sources.forEachIndexed { index, source ->
                val target = File(dir, UUID.randomUUID().toString())
                when (val outcome = copyOne(source, target, totalLimit - total, written)) {
                    is Outcome.Copied -> {
                        total += outcome.bytes
                        files += SharedFile(source.name, source.mimeType, target)
                    }
                    is Outcome.Failed -> {
                        target.delete()
                        failures += source.name to outcome.why
                        logFailure(outcome.why)
                    }
                }
                progress(index + 1)
            }
        } catch (cancelled: CancellationException) {
            files.forEach { it.file.delete() }
            throw cancelled
        }
        return ShareCopyResult(files, failures)
    }

    private sealed interface Outcome {
        class Copied(val bytes: Long) : Outcome
        class Failed(val why: ShareFailure) : Outcome
    }

    private suspend fun copyOne(source: ShareSource, target: File, room: Long, onBytes: (Long) -> Unit): Outcome {
        val expected = source.sizeBytes ?: 0L
        if (expected > perFileLimit) return Outcome.Failed(ShareFailure.TooLarge)
        if (expected > room) return Outcome.Failed(ShareFailure.TotalTooLarge)
        if (freeBytes(dir) - expected < SHARE_FREE_MARGIN_BYTES) return Outcome.Failed(ShareFailure.NoSpace)
        val lastProgress = AtomicLong(now())
        // Opening is a call into the sending app, which may never return: under the same watchdog.
        val opening: Deferred<InputStream?> = readers.async {
            try {
                source.open()
            } catch (_: Exception) {
                // IOException, SecurityException (the grant is gone), anything a provider throws.
                null
            }
        }
        val opened = try {
            awaitOrStall(opening, lastProgress)
        } catch (cancelled: CancellationException) {
            leave(opening)
            throw cancelled
        }
        val input = when (opened) {
            is Waited.Done -> opened.value ?: return Outcome.Failed(ShareFailure.Unreadable)
            Waited.Stalled -> {
                leave(opening)
                return Outcome.Failed(ShareFailure.Stalled)
            }
        }
        val limit = minOf(perFileLimit, room)
        val read: Deferred<Outcome> = readers.async { copyStream(input, target, limit, lastProgress, onBytes) }
        try {
            while (true) {
                if (read.isCompleted) return read.await()
                if (now() - lastProgress.get() > stallMs) {
                    abandon(read, input, target)
                    return Outcome.Failed(ShareFailure.Stalled)
                }
                delay(pollMs)
            }
        } catch (cancelled: CancellationException) {
            abandon(read, input, target)
            throw cancelled
        }
    }

    private sealed interface Waited<out T> {
        class Done<T>(val value: T) : Waited<T>
        data object Stalled : Waited<Nothing>
    }

    /** [work]'s answer, or [Waited.Stalled] once it has taken longer than [stallMs] (still running then). */
    private suspend fun <T> awaitOrStall(work: Deferred<T>, started: AtomicLong): Waited<T> {
        while (true) {
            if (work.isCompleted) return Waited.Done(work.await())
            if (now() - started.get() > stallMs) return Waited.Stalled
            delay(pollMs)
        }
    }

    /** An open left behind (it can't be interrupted): whatever it opens, now or later, is closed. */
    @OptIn(kotlinx.coroutines.ExperimentalCoroutinesApi::class)
    private fun leave(opening: Deferred<InputStream?>) {
        opening.invokeOnCompletion { failure ->
            if (failure == null) runCatching { opening.getCompleted()?.close() }
        }
    }

    private fun abandon(read: Deferred<Outcome>, input: InputStream, target: File) {
        read.cancel()
        runCatching { input.close() }
        target.delete()
    }

    private fun CoroutineScope.copyStream(
        input: InputStream,
        target: File,
        limit: Long,
        lastProgress: AtomicLong,
        onBytes: (Long) -> Unit,
    ): Outcome {
        var written = 0L
        try {
            input.use { stream ->
                target.outputStream().use { out ->
                    val buffer = ByteArray(64 * 1024)
                    while (isActive) {
                        val count = stream.read(buffer)
                        if (count < 0) break
                        lastProgress.set(now())
                        written += count
                        if (written > limit) {
                            target.delete()
                            return Outcome.Failed(if (limit < perFileLimit) ShareFailure.TotalTooLarge else ShareFailure.TooLarge)
                        }
                        // The space can go while copying (another app writing): stop before the phone fills.
                        if (written % CHECK_SPACE_EVERY < count && freeBytes(dir) < SHARE_FREE_MARGIN_BYTES) {
                            target.delete()
                            return Outcome.Failed(ShareFailure.NoSpace)
                        }
                        out.write(buffer, 0, count)
                        onBytes(written)
                    }
                }
            }
        } catch (_: Exception) {
            target.delete()
            // A write that failed for want of space says so.
            val full = freeBytes(dir) < SHARE_FREE_MARGIN_BYTES
            return Outcome.Failed(if (full) ShareFailure.NoSpace else ShareFailure.Unreadable)
        }
        if (!isActive) {
            target.delete()
            return Outcome.Failed(ShareFailure.Stalled)
        }
        return Outcome.Copied(written)
    }

    companion object {
        private const val TAG = "SemaphoreShare"
        private const val CHECK_SPACE_EVERY = 8L * 1024 * 1024

        /** Deletes everything under [dir] (a share's copies left by an earlier process). */
        fun sweep(dir: File) {
            dir.listFiles()?.forEach { it.deleteRecursively() }
        }

        /** Deletes files under [dir] last changed more than [maxAgeMs] ago. */
        fun sweepOlderThan(dir: File, maxAgeMs: Long, nowMs: Long = System.currentTimeMillis()) {
            dir.listFiles()?.forEach { if (nowMs - it.lastModified() > maxAgeMs) it.deleteRecursively() }
        }
    }
}
