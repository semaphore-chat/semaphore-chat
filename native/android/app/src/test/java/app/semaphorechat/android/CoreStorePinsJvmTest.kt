// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.screens.Load
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.semaphore.ChannelModeration
import uniffi.semaphore.ChannelModerationView
import uniffi.semaphore.ConnectionState
import uniffi.semaphore.CoreEvent
import uniffi.semaphore.CoreListener
import uniffi.semaphore.LoadState
import uniffi.semaphore.PinnedList
import uniffi.semaphore.SemaphoreCore
import uniffi.semaphore.SemaphoreCoreInterface
import uniffi.semaphore.SessionState
import uniffi.semaphore.UserView
import uniffi.semaphore.ViewKey
import uniffi.semaphore.WallClock

/**
 * CoreStore.pins: its first read runs on the caller's thread, and core's first fetch can land (and
 * the collector apply it to the new store) while that read is under way, which then writes the
 * Loading it read first over the collector's Ready. No later burst comes to correct it: the list
 * stayed "loading" for good (PinsFlowJvmTest on main, run 49119369010). The fake core holds the
 * first read until the collector's read has been written and its burst is over, so the race is exact.
 */
class CoreStorePinsJvmTest {
    private object Clock : WallClock {
        override fun nowMs(): ULong = System.currentTimeMillis().toULong()
    }

    /** Nothing reaches this core's own listener: the test pushes the events it means to. */
    private object Quiet : CoreListener {
        override fun onEvent(event: CoreEvent) = Unit
    }

    private fun until(what: String, condition: () -> Boolean) {
        val deadline = System.nanoTime() + 15_000_000_000
        while (!condition()) {
            check(System.nanoTime() < deadline) { "timed out waiting for $what" }
            Thread.sleep(10)
        }
    }

    @Test
    fun aPinsListWhoseFetchLandsDuringItsFirstReadEndsReady() {
        val channel = "t-pins"
        val pipe = EventPipe()
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
        val caller = Thread.currentThread()
        val landed = AtomicBoolean(false)
        val collectorRead = CountDownLatch(1)
        val laterBurstSent = AtomicBoolean(false)
        val laterBurstBegan = CountDownLatch(1)

        val core = object : SemaphoreCoreInterface by SemaphoreCore(Clock, Quiet) {
            override fun session(): SessionState = SessionState.SignedIn(me = UserView("u-me", "me", "Me", null))

            // Read once per burst, before the pins: a burst after the landing one has begun.
            override fun connection(): ConnectionState {
                if (laterBurstSent.get()) laterBurstBegan.countDown()
                return ConnectionState.CONNECTED
            }

            override fun pinnedMessages(channelId: String): PinnedList =
                PinnedList(if (landed.get()) LoadState.Ready else LoadState.Loading, emptyList())

            override fun channelModeration(channelId: String): ChannelModerationView {
                val view = ChannelModerationView(LoadState.Ready, ChannelModeration(pin = true, unpin = true, removeAny = false))
                if (Thread.currentThread() != caller) {
                    if (landed.get()) collectorRead.countDown()
                    return view
                }
                // The caller's first read has seen Loading: the fetch it started lands now, and
                // core says so, before this read writes.
                landed.set(true)
                pipe.onEvent(CoreEvent.ViewChanged(ViewKey.Pins(channelId)))
                check(collectorRead.await(15, TimeUnit.SECONDS)) { "the landing was not applied" }
                // A later burst, about something else: its start proves the landing's burst (and
                // the Ready it wrote) is over.
                laterBurstSent.set(true)
                pipe.onEvent(CoreEvent.ViewChanged(ViewKey.Rail))
                check(laterBurstBegan.await(15, TimeUnit.SECONDS)) { "the later burst did not begin" }
                return view
            }
        }

        val store = CoreStore(core, scope, pipe.events)
        try {
            val pins = store.pins(channel)
            until("the pins, loaded") { pins.model.value.pins is Load.Ready }
            assertEquals(0, pins.model.value.count)
            store.closePins(pins)
        } finally {
            pipe.close()
            scope.cancel()
        }
    }
}
