// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.voice

import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.withTimeoutOrNull

/** Whether the device has a network. */
typealias NetworkUp = StateFlow<Boolean>

/**
 * How long a dropped call waits before each rejoin, and when it gives up: 500 ms, then double, up
 * to 15 s, for [MAX_ATTEMPTS] attempts, as the desktop engine's `RejoinPolicy`. Pure, so the
 * schedule is tested without a clock.
 */
internal object Rejoin {
    const val FIRST_DELAY_MS = 500L
    const val MAX_DELAY_MS = 15_000L

    /** Failed attempts before the call ends (about 4 minutes of waits). */
    const val MAX_ATTEMPTS = 20u

    /**
     * How long one outage may spend with no network, where no attempt is made or counted. Long
     * enough for a tunnel, a lift or a router restart; short enough that the call's wake lock,
     * Wi-Fi lock and microphone service are not held for hours.
     */
    const val MAX_OFFLINE_MS = 10 * 60_000L

    /** A network nobody watches. */
    fun alwaysUp(): NetworkUp = MutableStateFlow(true)

    /** Waits [ms], or only until a network that went comes back: that is worth trying at once. */
    suspend fun backOff(network: NetworkUp, ms: Long) {
        withTimeoutOrNull(ms) {
            network.first { !it }
            network.first { it }
        }
    }

    /** Waits for the network to come, at most [ms]; false when there is still none. */
    suspend fun awaitNetwork(network: NetworkUp, ms: Long): Boolean =
        withTimeoutOrNull(ms) { network.first { it } } != null

    /** The wait before attempt [attempt], numbered from 1. */
    fun delayMs(attempt: UInt): Long {
        var delay = FIRST_DELAY_MS
        repeat((attempt.toInt() - 1).coerceIn(0, 16)) {
            delay = (delay * 2).coerceAtMost(MAX_DELAY_MS)
        }
        return delay
    }
}
