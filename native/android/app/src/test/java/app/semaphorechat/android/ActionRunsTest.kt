// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import java.util.concurrent.CountDownLatch
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.atomic.AtomicInteger
import kotlin.concurrent.thread
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * [ActionRuns], NotificationActionService's bookkeeping: each action holds core connected once
 * and releases it exactly once, and the service stops only when nothing is running.
 */
class ActionRunsTest {
    private val holds = AtomicInteger()
    private val releases = AtomicInteger()
    private val stops = CopyOnWriteArrayList<Int>()
    private val runs = ActionRuns(hold = { on -> if (on) holds.incrementAndGet() else releases.incrementAndGet() }) { stops += it }

    @Test
    fun aReleaseIsIdempotent() {
        val run = runs.begin(1)
        run.release()
        run.release()
        run.release()
        assertEquals(1, holds.get())
        assertEquals("released once", 1, releases.get())
        assertEquals(listOf(1), stops)
    }

    @Test
    fun theServiceStopsWithTheNewestStartOnlyOnceNothingRuns() {
        val first = runs.begin(1)
        val second = runs.begin(2)
        first.release()
        assertTrue("the second still runs", stops.isEmpty())
        second.release()
        assertEquals(listOf(2), stops)
    }

    @Test
    fun anIntentWithNothingToRunStopsOnlyAnIdleService() {
        val run = runs.begin(1)
        runs.idle(2)
        assertTrue("an action runs: not stopped", stops.isEmpty())
        run.release()
        assertEquals("stopped with the newest start id", listOf(2), stops)
        runs.idle(3)
        assertEquals(listOf(2, 3), stops)
    }

    @Test
    fun closingReleasesWhatStillRunsOnceAndALateReleaseIsANoOp() {
        val first = runs.begin(1)
        runs.begin(2)
        runs.close()
        assertEquals(2, releases.get())
        assertEquals(0, runs.count)
        // The cancelled coroutine's `finally` releases after onDestroy did.
        first.release()
        assertEquals("not released twice", 2, releases.get())
        assertTrue("a destroyed service is not stopped again", stops.isEmpty())
    }

    @Test
    fun beginsAndReleasesOnManyThreadsBalance() {
        val threads = 16
        val each = 200
        val go = CountDownLatch(1)
        val workers = (1..threads).map { t ->
            thread {
                go.await()
                repeat(each) { i ->
                    val run = runs.begin(t * 1000 + i)
                    run.release()
                    run.release()
                }
            }
        }
        go.countDown()
        workers.forEach { it.join() }
        assertEquals(threads * each, holds.get())
        assertEquals(threads * each, releases.get())
        assertEquals(0, runs.count)
    }
}
