// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import uniffi.semaphore.OutgoingFileView
import uniffi.semaphore.OutgoingState
import uniffi.semaphore.OutgoingView

/** What [UploadWatch] asks of the app. */
interface UploadHost {
    /** Core's unfinished sends and uploads. */
    fun outgoing(): OutgoingView

    /** Core must stay connected in the background ([on]), or need not any more. */
    fun sending(on: Boolean)

    /** Starts [UploadService]; false when Android refuses. */
    fun startService(): Boolean

    /** Posts the notice that stays behind, or withdraws it (null). */
    fun alert(notice: UploadNotice?)

    fun cancelUploads(uploadIds: List<ULong>)
}

/**
 * Told of a send before core knows of it: the composer may first wait for the newest messages,
 * and leaving the app then must not suspend core under it.
 */
fun interface SendWatch {
    /**
     * A send with [files] files began, on the main thread. Call the result once when it is over,
     * with the notice to leave if it failed, else null.
     */
    fun composing(files: Int): (failed: UploadNotice?) -> Unit

    companion object {
        val None = SendWatch { {} }
    }
}

/**
 * Decides from core's [OutgoingView] what keeps running while the app is away (#1622): whether core
 * stays connected, what [UploadService] shows ([progress]; null ends it) and the notice left behind
 * when a file couldn't be sent.
 *
 * A send still being prepared ([composing]) counts as unfinished, for at most
 * [COMPOSE_LIMIT_MS].
 *
 * A file that failed with a retryable error counts as on its way for [SETTLE_MS] more: Android
 * reports the socket's error before the network's loss, and only then does core say it waits.
 *
 * Call it from one thread (the main one in the app); its timers run on [scope].
 */
class UploadWatch(
    private val host: UploadHost,
    private val scope: CoroutineScope,
    private var online: Boolean,
    private var away: Boolean,
    private val size: (Long) -> String,
) : SendWatch {
    private val progressFlow = MutableStateFlow<UploadNotice?>(null)

    /** The running notification, while there are files on their way. */
    val progress: StateFlow<UploadNotice?> = progressFlow.asStateFlow()

    /** Files whose failure has stood for [SETTLE_MS], and the ones still settling. */
    private val settled = mutableSetOf<ULong>()
    private val settling = mutableMapOf<ULong, Job>()

    /** Failures the user has seen, on screen or in a notice. */
    private val reported = mutableSetOf<ULong>()

    /** The files on their way at the last look, and the bytes of this batch already attached. */
    private var onTheWay = emptyMap<ULong, OutgoingFileView>()
    private var done = 0L

    private var textTimer: Job? = null
    private var textExpired = false
    private var offlineTimer: Job? = null
    private var gaveUp = false
    private var paused = false
    private var kept = false
    private var serviceAsked = false

    /** Sends still being prepared. */
    private class Composing(val files: Boolean) {
        var limit: Job? = null
    }

    private val composing = mutableSetOf<Composing>()

    /** The notice says one of them failed; it stays until the app is opened. */
    private var unsent = false

    /** True at first: a notice an earlier process left has nothing behind it any more. */
    private var alertShown = true
    private var closed = false

    /** A file is on its way, or a send with files is being prepared: ending the process loses it. */
    @Synchronized
    fun uploading(): Boolean =
        composing.any { it.files } || host.outgoing().files.any { it.state !is OutgoingState.Failed }

    /** Core's view changed. */
    @Synchronized
    fun changed() = evaluate()

    @Synchronized
    fun network(up: Boolean) {
        online = up
        if (up) gaveUp = false
        evaluate()
    }

    @Synchronized
    override fun composing(files: Int): (failed: UploadNotice?) -> Unit {
        val send = Composing(files > 0)
        composing.add(send)
        send.limit = after(COMPOSE_LIMIT_MS) { composing.remove(send) }
        evaluate()
        return { failed -> composed(send, failed) }
    }

    @Synchronized
    private fun composed(send: Composing, failed: UploadNotice?) {
        composing.remove(send)
        send.limit?.cancel()
        if (failed != null && away && !closed) {
            unsent = true
            show(failed)
        }
        evaluate()
    }

    /** Signed out, or another account: what the last one was sending is no longer told. */
    @Synchronized
    fun sessionEnded() {
        composing.forEach { it.limit?.cancel() }
        composing.clear()
        if (unsent) {
            unsent = false
            withdraw()
        }
        evaluate()
    }

    /** The app is leaving the screen: Android still allows starting a service now. */
    @Synchronized
    fun left() {
        away = true
        serviceAsked = false
        evaluate()
    }

    /** The app is on screen again, which also resets Android's daily limit. */
    @Synchronized
    fun returned() {
        away = false
        gaveUp = false
        if (paused || unsent) {
            paused = false
            unsent = false
            withdraw()
        }
        evaluate()
    }

    /** Android ends the service (`onTimeout`). */
    @Synchronized
    fun timedOut() {
        pause()
        evaluate()
    }

    /** Android refused to put the service in the foreground. */
    @Synchronized
    fun startRefused() {
        if (away) timedOut()
    }

    private fun pause() {
        paused = true
        show(UploadText.paused(host.outgoing().files))
    }

    /** The notification's Cancel. */
    @Synchronized
    fun cancel() {
        // Those the notification shows: not a file that failed and waits for Retry.
        val shown = onTheWay.keys.toList()
        onTheWay = emptyMap()
        done = 0
        host.cancelUploads(shown)
    }

    @Synchronized
    fun close() {
        closed = true
        textTimer?.cancel()
        offlineTimer?.cancel()
        settling.values.forEach { it.cancel() }
        composing.forEach { it.limit?.cancel() }
        progressFlow.value = null
        withdraw()
    }

    private fun show(notice: UploadNotice) {
        alertShown = true
        host.alert(notice)
    }

    private fun withdraw() {
        if (!alertShown) return
        alertShown = false
        host.alert(null)
    }

    private fun evaluate() {
        if (closed) return
        val view = host.outgoing()
        val failed = view.files.filter { it.state is OutgoingState.Failed }
        val failedIds = failed.map { it.uploadId }.toSet()
        settled.retainAll(failedIds)
        reported.retainAll(failedIds)
        settling.keys.filter { it !in failedIds }.forEach { settling.remove(it)?.cancel() }
        for (file in failed) {
            val id = file.uploadId
            if (id in settled || id in settling) continue
            if ((file.state as OutgoingState.Failed).error.retryable) {
                settling[id] = after(SETTLE_MS) {
                    settling.remove(id)
                    settled.add(id)
                }
            } else {
                settled.add(id)
            }
        }
        val final = failed.filter { it.uploadId in settled }
        val live = view.files.filter { it.uploadId !in settled }

        // A file that left core's view without failing was attached.
        val listed = view.files.map { it.uploadId }.toSet()
        done += onTheWay.values.filter { it.uploadId !in listed && it.state !is OutgoingState.Failed }
            .sumOf { it.sizeBytes.toLong() }
        onTheWay = live.associateBy { it.uploadId }
        if (live.isEmpty()) done = 0

        if (view.files.isEmpty() && composing.isEmpty()) {
            gaveUp = false
            paused = false
        }

        // With no network for too long, give up holding the phone awake.
        if (away && !online && live.isNotEmpty() && !gaveUp) {
            if (offlineTimer == null) {
                offlineTimer = after(OFFLINE_LIMIT_MS) {
                    offlineTimer = null
                    gaveUp = true
                    val files = host.outgoing().files
                    reported.addAll(files.filter { it.state is OutgoingState.Failed }.map { it.uploadId })
                    show(UploadText.failed(files))
                }
            }
        } else {
            offlineTimer?.cancel()
            offlineTimer = null
        }

        // A send with no file on its way: the socket stays open for its answer, briefly.
        val pending = view.pendingSends > 0u || composing.any { !it.files }
        val textOnly = away && live.isEmpty() && pending
        if (textOnly) {
            if (textTimer == null && !textExpired) {
                textTimer = after(TEXT_LIMIT_MS) {
                    textTimer = null
                    textExpired = true
                }
            }
        } else {
            textTimer?.cancel()
            textTimer = null
            textExpired = false
        }

        val wanted = (live.isNotEmpty() || composing.any { it.files }) && !gaveUp && !paused
        val waiting = if (away) textOnly && !textExpired else pending
        val keep = wanted || waiting
        if (keep != kept) {
            kept = keep
            host.sending(keep)
        }

        progressFlow.value = when {
            !wanted -> null
            live.isEmpty() -> UploadText.preparing()
            else -> UploadText.running(live, done, online, size)
        }
        if (!wanted) {
            serviceAsked = false
        } else if (away && !serviceAsked) {
            serviceAsked = true
            if (!host.startService()) {
                pause()
                evaluate()
                return
            }
        }

        if (!away) reported.addAll(final.map { it.uploadId })
        when {
            gaveUp || paused -> Unit
            final.isEmpty() -> if (!unsent) withdraw()
            live.isEmpty() && final.any { it.uploadId !in reported } -> {
                reported.addAll(final.map { it.uploadId })
                show(UploadText.failed(final))
            }
        }
    }

    private fun after(ms: Long, then: () -> Unit): Job = scope.launch {
        delay(ms)
        synchronized(this@UploadWatch) {
            then()
            evaluate()
        }
    }

    companion object {
        /** How long a retryable failure stands before it counts. */
        const val SETTLE_MS = 10_000L

        /** How long a send without files keeps core connected in the background. */
        const val TEXT_LIMIT_MS = 15_000L

        const val OFFLINE_LIMIT_MS = 10 * 60_000L

        /** How long a send still being prepared holds core: longer than its requests can take. */
        const val COMPOSE_LIMIT_MS = 2 * 60_000L
    }
}
