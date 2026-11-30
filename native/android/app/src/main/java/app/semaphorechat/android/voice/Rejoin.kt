// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.voice

/**
 * How long a dropped call waits before each rejoin: 500 ms, then double, up to 15 s, for as long as
 * the call is wanted. Pure, so the schedule is tested without a clock.
 */
internal object Rejoin {
    const val FIRST_DELAY_MS = 500L
    const val MAX_DELAY_MS = 15_000L

    /** The wait before attempt [attempt], numbered from 1. */
    fun delayMs(attempt: UInt): Long {
        var delay = FIRST_DELAY_MS
        repeat((attempt.toInt() - 1).coerceIn(0, 16)) {
            delay = (delay * 2).coerceAtMost(MAX_DELAY_MS)
        }
        return delay
    }
}
