// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.screens.CommunityChannels
import app.semaphorechat.android.screens.Load
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicInteger
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.semaphore.ChannelKind
import uniffi.semaphore.ChannelPreset
import uniffi.semaphore.ChannelRow
import uniffi.semaphore.CoreEvent
import uniffi.semaphore.CoreListener
import uniffi.semaphore.LoadState
import uniffi.semaphore.SemaphoreCore
import uniffi.semaphore.SemaphoreCoreInterface
import uniffi.semaphore.SessionState
import uniffi.semaphore.UserView
import uniffi.semaphore.ViewKey
import uniffi.semaphore.WallClock

/**
 * CoreStore.watch: its first read runs on the caller's thread, and the change that invalidates it
 * can be applied by the collector before the entry exists. The fake core's [FakeCore.channels]
 * holds the first read until the collector has applied that change, so the race is exact.
 */
class CoreStoreWatchJvmTest {
    private object Clock : WallClock {
        override fun nowMs(): ULong = System.currentTimeMillis().toULong()
    }

    /** Nothing reaches this core's own listener: the test pushes the events it means to. */
    private object Quiet : CoreListener {
        override fun onEvent(event: CoreEvent) = Unit
    }

    private fun channel(id: String, community: String) = ChannelRow(
        id = id, communityId = community, name = id, kind = ChannelKind.TEXT, isPrivate = false,
        position = 0, unreadCount = 0u, mentionCount = 0u, voiceUsers = emptyList(),
        slowmodeSeconds = 0u, permissions = null, preset = ChannelPreset.NORMAL,
    )

    private fun until(what: String, timeoutMs: Long = 15_000, condition: () -> Boolean) {
        val deadline = System.nanoTime() + timeoutMs * 1_000_000
        while (!condition()) {
            check(System.nanoTime() < deadline) { "timed out waiting for $what" }
            Thread.sleep(10)
        }
    }

    @Test
    fun aWatchedViewsFirstReadIsNotTheOneItsChangeOvertook() {
        val community = "c-watched"
        val elsewhere = "c-elsewhere"
        val pipe = EventPipe()
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
        val firstChangeApplied = CountDownLatch(1)
        val elsewheresRead = CountDownLatch(1)
        val firstChangeSent = AtomicBoolean(false)
        val secondChangeSent = AtomicBoolean(false)
        val reads = AtomicInteger()
        val rows = listOf(channel("general", community))

        val core = object : SemaphoreCoreInterface by SemaphoreCore(Clock, Quiet) {
            override fun session(): SessionState {
                // Every burst reads the session first: this says the first change's burst began.
                if (firstChangeSent.get()) firstChangeApplied.countDown()
                return SessionState.SignedIn(me = UserView("u-me", "me", "Me", null))
            }

            override fun loadState(view: ViewKey): LoadState = LoadState.Ready

            override fun channels(communityId: String): List<ChannelRow> {
                if (communityId != community) {
                    // The second change's burst re-reads this community: it runs only after the
                    // first burst finished, so the first read can now return its stale value.
                    if (secondChangeSent.get()) elsewheresRead.countDown()
                    return listOf(channel("random", elsewhere))
                }
                if (reads.incrementAndGet() > 1) return rows
                // Core's view changes, and core says so, while this first read is under way.
                firstChangeSent.set(true)
                pipe.onEvent(CoreEvent.ViewChanged(ViewKey.Channels(community)))
                check(firstChangeApplied.await(15, TimeUnit.SECONDS)) { "the first change was not applied" }
                // A second burst, for a community watched before this one: its read proves the
                // first burst is over, and it does not touch this community's entry.
                secondChangeSent.set(true)
                pipe.onEvent(CoreEvent.ViewChanged(ViewKey.Channels(elsewhere)))
                check(elsewheresRead.await(15, TimeUnit.SECONDS)) { "the second change was not applied" }
                return emptyList() // the value read before the change
            }
        }

        val store = CoreStore(core, scope, pipe.events)
        try {
            // Watched before the race, so the second burst has an entry to re-read.
            val other = store.watch(elsewhere)
            until("the other community's channels") { other.value is Load.Ready }

            val channels = store.watch(community)
            until("the re-read after the overtaken one") {
                (channels.value as? Load.Ready<CommunityChannels>)?.value?.text?.map { it.name } == listOf("general")
            }
            val ready = channels.value as Load.Ready<CommunityChannels>
            assertEquals(listOf("general"), ready.value.text.map { it.name })
        } finally {
            pipe.close()
            scope.cancel()
        }
    }
}
