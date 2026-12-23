// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.screens.CommunityChannels
import app.semaphorechat.android.screens.Load
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicInteger
import java.util.concurrent.atomic.AtomicReference
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.semaphore.ChannelKind
import uniffi.semaphore.ChannelNotifyLevelView
import uniffi.semaphore.ChannelPreset
import uniffi.semaphore.ChannelRow
import uniffi.semaphore.CoreEvent
import uniffi.semaphore.CoreListener
import uniffi.semaphore.LoadState
import uniffi.semaphore.NotifyLevel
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
        position = 0, unreadCount = 0u, mentionCount = 0u, voiceUsers = emptyList(), voiceDeafened = emptyList(), voiceServerMuted = emptyList(),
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

    @Test
    fun aMutedChannelIsMarkedAndFollowsItsLevel() {
        val community = "c-muted"
        val pipe = EventPipe()
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
        val rows = listOf(channel("general", community), channel("memes", community))
        val muted = AtomicReference(setOf("memes"))
        val loads = CopyOnWriteArrayList<String>()

        val core = object : SemaphoreCoreInterface by SemaphoreCore(Clock, Quiet) {
            override fun session(): SessionState = SessionState.SignedIn(me = UserView("u-me", "me", "Me", null))
            override fun loadState(view: ViewKey): LoadState = LoadState.Ready
            override fun channels(communityId: String): List<ChannelRow> = rows
            override suspend fun loadChannelLevels(communityId: String) {
                loads += communityId
            }

            // "other" has no level known yet: it stays as it was.
            override fun channelNotifyLevelKnown(channelId: String): ChannelNotifyLevelView? {
                val level = if (channelId in muted.get()) NotifyLevel.MUTED else NotifyLevel.ALL
                return ChannelNotifyLevelView(LoadState.Ready, level, level)
            }
        }

        val store = CoreStore(core, scope, pipe.events)
        try {
            val channels = store.watch(community)
            fun mutedNames() = (channels.value as? Load.Ready<CommunityChannels>)?.value?.text?.filter { it.muted }?.map { it.name }
            until("memes muted") { mutedNames() == listOf("memes") }
            until("the levels asked for") { community in loads }

            muted.set(setOf("general"))
            pipe.onEvent(CoreEvent.ViewChanged(ViewKey.ChannelNotifyLevel("general")))
            until("the new level") { mutedNames() == listOf("general") }

            muted.set(emptySet())
            pipe.onEvent(CoreEvent.ViewChanged(ViewKey.NotificationSettings))
            until("unmuted") { mutedNames() == emptyList<String>() }

            // The list's arrival asks core for the levels again.
            val before = loads.size
            pipe.onEvent(CoreEvent.ViewChanged(ViewKey.Channels(community)))
            until("asked again") { loads.size > before }
        } finally {
            pipe.close()
            scope.cancel()
        }
    }

    @Test
    fun aListThatLandsBetweenItsTwoReadsIsNeverAnEmptyReady() {
        // #1053: the channel list lands while CoreStore reads it: one of core's two reads (the rows,
        // the load state) sees it before and the other after. The fake core lands it at the end of
        // whichever read comes first.
        val community = "c-landing"
        val pipe = EventPipe()
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
        val landed = AtomicBoolean(false)
        val rows = listOf(channel("general", community))
        val testThread = Thread.currentThread()
        // The collector's re-read waits until the test has looked at the first value.
        val firstValueSeen = CountDownLatch(1)
        val core = object : SemaphoreCoreInterface by SemaphoreCore(Clock, Quiet) {
            override fun session(): SessionState {
                if (Thread.currentThread() != testThread) check(firstValueSeen.await(15, TimeUnit.SECONDS))
                return SessionState.SignedIn(me = UserView("u-me", "me", "Me", null))
            }

            override fun loadState(view: ViewKey): LoadState {
                if (view != ViewKey.Channels(community)) return LoadState.Loading
                return (if (landed.get()) LoadState.Ready else LoadState.Loading).also { landed.set(true) }
            }

            override fun channels(communityId: String): List<ChannelRow> {
                if (communityId != community) return emptyList()
                return (if (landed.get()) rows else emptyList()).also { landed.set(true) }
            }
        }
        val store = CoreStore(core, scope, pipe.events)
        try {
            // The value the watch starts with: the read on this thread, before the collector's.
            val channels = store.watch(community)
            val first = channels.value
            firstValueSeen.countDown()
            assertTrue(
                "an empty list called Ready: $first",
                first is Load.Loading || (first as? Load.Ready<CommunityChannels>)?.value?.text?.map { it.name } == listOf("general"),
            )
            // And the collector's re-read has the list.
            until("the re-read") {
                (channels.value as? Load.Ready<CommunityChannels>)?.value?.text?.map { it.name } == listOf("general")
            }
        } finally {
            firstValueSeen.countDown()
            pipe.close()
            scope.cancel()
        }
    }
}
