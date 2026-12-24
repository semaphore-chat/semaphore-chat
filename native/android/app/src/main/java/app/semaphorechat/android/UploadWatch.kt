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

    /** Starts [UploadService]; Android may refuse. */
    fun startService()

    /** Posts the notice that stays behind, or withdraws it (null). */
    fun alert(notice: UploadNotice?)

    fun cancelUploads()
}

/**
 * Decides from core's [OutgoingView] what keeps running while the app is away (#1622): whether core
 * stays connected, what [UploadService] shows ([progress]; null ends it) and the notice left behind
 * when a file couldn't be sent.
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
) {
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

    /** True at first: a notice an earlier process left has nothing behind it any more. */
    private var alertShown = true
    private var closed = false

    /** Core's view changed. */
    @Synchronized
    fun changed() = evaluate()

    @Synchronized
    fun network(up: Boolean) {
        online = up
        if (up) gaveUp = false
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
        if (paused) {
            paused = false
            withdraw()
        }
        evaluate()
    }

    /** Android ends the service (`onTimeout`). */
    @Synchronized
    fun timedOut() {
        paused = true
        show(UploadText.paused(host.outgoing().files))
        evaluate()
    }

    /** The notification's Cancel. */
    @Synchronized
    fun cancel() {
        onTheWay = emptyMap()
        done = 0
        host.cancelUploads()
    }

    @Synchronized
    fun close() {
        closed = true
        textTimer?.cancel()
        offlineTimer?.cancel()
        settling.values.forEach { it.cancel() }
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

        if (view.files.isEmpty()) {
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
        val textOnly = away && live.isEmpty() && view.pendingSends > 0u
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

        val wanted = live.isNotEmpty() && !gaveUp && !paused
        val waiting = if (away) textOnly && !textExpired else view.pendingSends > 0u
        val keep = wanted || waiting
        if (keep != kept) {
            kept = keep
            host.sending(keep)
        }

        progressFlow.value = if (wanted) UploadText.running(live, done, online, size) else null
        if (!wanted) {
            serviceAsked = false
        } else if (away && !serviceAsked) {
            serviceAsked = true
            host.startService()
        }

        if (!away) reported.addAll(final.map { it.uploadId })
        when {
            gaveUp || paused -> Unit
            final.isEmpty() -> withdraw()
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
    }
}
