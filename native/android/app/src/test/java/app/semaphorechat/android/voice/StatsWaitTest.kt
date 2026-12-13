// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.voice

import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.async
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Test

/** [bothSidesStats]: one peer connection that never answers does not discard the other's stats. */
@OptIn(ExperimentalCoroutinesApi::class)
class StatsWaitTest {
    private fun stat(id: String) = RtcStat(id, "transport", emptyMap())

    @Test
    fun theSideThatAnsweredIsKeptWhenTheOtherTimesOut() = runTest {
        val publisher = CompletableDeferred<List<RtcStat>>()
        val subscriber = CompletableDeferred<List<RtcStat>>()
        val both = async { bothSidesStats(publisher, subscriber, timeoutMs = 2_000) }
        runCurrent()
        val fast = listOf(stat("publisher"))
        publisher.complete(fast)
        advanceTimeBy(2_000)
        runCurrent()
        val stats = both.await()
        assertEquals("the publisher answered", fast, stats.publisher)
        assertEquals("the subscriber never came", emptyList<RtcStat>(), stats.subscriber)
    }

    @Test
    fun bothSidesThatAnswerAreKept() = runTest {
        val publisher = CompletableDeferred<List<RtcStat>>(listOf(stat("publisher")))
        val subscriber = CompletableDeferred<List<RtcStat>>(listOf(stat("subscriber")))
        val stats = bothSidesStats(publisher, subscriber, timeoutMs = 2_000)
        assertEquals(listOf(stat("publisher")), stats.publisher)
        assertEquals(listOf(stat("subscriber")), stats.subscriber)
    }
}
