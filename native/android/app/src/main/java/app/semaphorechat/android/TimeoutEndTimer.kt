// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/**
 * The waits before asking again about a timeout whose end has passed while the server still
 * reports it (a device clock ahead of the server's): 30 s, 2 min, 5 min, then no more.
 */
val TIMEOUT_RECHECK_MS = listOf(30_000L, 120_000L, 300_000L)

/**
 * Waits for a timeout's end and then [ask]s core to read it again: the server says nothing when a
 * timeout runs out (#1190). Used for a member's profile and long-press sheet, and for Settings >
 * Moderation's timeout list (its soonest end).
 *
 * [follow] each end as it is read. A new end is waited for by this device's clock. The same end
 * read again once its timer has fired means the server still says it holds: asked again after the
 * next of [TIMEOUT_RECHECK_MS], and no more once those are used up, so it never loops. An end this
 * clock has already passed when first read starts on those waits too, rather than asking at once.
 */
class TimeoutEndTimer(
    private val scope: CoroutineScope,
    private val now: () -> Long,
    private val ask: () -> Unit,
) {
    private val lock = Any()
    private var until: Long? = null
    /** Re-asks used up for [until]. */
    private var tries = 0
    /** Waiting for [until]; null once it fired (or with nothing to wait for). */
    private var job: Job? = null

    /** Whether a wait is set for [end]; false with nothing to wait for (null, or its re-asks used up). */
    fun follow(end: Long?): Boolean {
        synchronized(lock) {
            if (end == null) {
                stop()
                return false
            }
            if (until == end && job != null) return true
            job?.cancel()
            job = null
            val fresh = until != end
            until = end
            val current = now()
            val wait = if (fresh && end > current) {
                tries = 0
                end - current
            } else {
                if (fresh) tries = 0
                if (tries >= TIMEOUT_RECHECK_MS.size) return false
                TIMEOUT_RECHECK_MS[tries].also { tries++ }
            }
            lateinit var mine: Job
            mine = scope.launch(start = CoroutineStart.LAZY) {
                delay(wait)
                // Fired: the next read of this end (core's, after the ask) may set the next wait.
                synchronized(lock) { if (job === mine) job = null }
                ask()
            }
            job = mine
            mine.start()
            return true
        }
    }

    /** Nothing to wait for any more (the sheet or the page closed). */
    fun cancel() = synchronized(lock) { stop() }

    private fun stop() {
        job?.cancel()
        job = null
        until = null
        tries = 0
    }
}
