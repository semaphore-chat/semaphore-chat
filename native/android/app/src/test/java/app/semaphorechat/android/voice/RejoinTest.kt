// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.voice

import org.junit.Assert.assertEquals
import org.junit.Test

/** [Rejoin]'s wait schedule: 500 ms, doubling, capped at 15 s. */
class RejoinTest {
    @Test
    fun waitingDoublesAndHoldsAtTheCap() {
        assertEquals(500L, Rejoin.delayMs(1u))
        assertEquals(1_000L, Rejoin.delayMs(2u))
        assertEquals(2_000L, Rejoin.delayMs(3u))
        assertEquals(4_000L, Rejoin.delayMs(4u))
        assertEquals(8_000L, Rejoin.delayMs(5u))
        assertEquals(15_000L, Rejoin.delayMs(6u))
        assertEquals("capped", 15_000L, Rejoin.delayMs(7u))
        assertEquals("and stays capped", 15_000L, Rejoin.delayMs(40u))
    }

    @Test
    fun aZeroAttemptIsTheFirstWait() {
        assertEquals(500L, Rejoin.delayMs(0u))
    }
}
