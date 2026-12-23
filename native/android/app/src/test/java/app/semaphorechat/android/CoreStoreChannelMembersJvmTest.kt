// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.MembersModel
import java.util.concurrent.atomic.AtomicInteger
import java.util.concurrent.atomic.AtomicReference
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.StateFlow
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.semaphore.ChannelKind
import uniffi.semaphore.ChannelMembersView
import uniffi.semaphore.ChannelPreset
import uniffi.semaphore.ChannelRow
import uniffi.semaphore.CoreEvent
import uniffi.semaphore.CoreListener
import uniffi.semaphore.ErrorView
import uniffi.semaphore.LoadState
import uniffi.semaphore.MemberList
import uniffi.semaphore.MemberSource
import uniffi.semaphore.MemberView
import uniffi.semaphore.SemaphoreCore
import uniffi.semaphore.SemaphoreCoreInterface
import uniffi.semaphore.SessionState
import uniffi.semaphore.UserView
import uniffi.semaphore.ViewKey
import uniffi.semaphore.WallClock

/**
 * The members sheet over a channel ([CoreStore.watchChannelMembers]): which people it shows, by
 * the "Which list to show" table of the message-gaps design. The community has an `outsider` who
 * is not in the private channel; in no state may the sheet over that channel name them.
 */
class CoreStoreChannelMembersJvmTest {
    private object Clock : WallClock {
        override fun nowMs(): ULong = System.currentTimeMillis().toULong()
    }

    private object Quiet : CoreListener {
        override fun onEvent(event: CoreEvent) = Unit
    }

    private val community = "c-lumen"
    private val failure = LoadState.Failed(ErrorView("FORBIDDEN", "Forbidden (403)", false, null))

    private fun channel(id: String, private: Boolean) = ChannelRow(
        id = id, communityId = community, name = id, kind = ChannelKind.TEXT, isPrivate = private,
        position = 0, unreadCount = 0u, mentionCount = 0u, voiceUsers = emptyList(), voiceDeafened = emptyList(), voiceServerMuted = emptyList(),
        slowmodeSeconds = 0u, permissions = null, preset = ChannelPreset.NORMAL,
    )

    private fun member(id: String) =
        MemberView(UserView(id, id, null, null), status = null, online = true, idle = false, displayRole = null, colour = null, roles = emptyList(), joinedAtMs = null)

    private fun until(what: String, timeoutMs: Long = 15_000, condition: () -> Boolean) {
        val deadline = System.nanoTime() + timeoutMs * 1_000_000
        while (!condition()) {
            check(System.nanoTime() < deadline) { "timed out waiting for $what" }
            Thread.sleep(10)
        }
    }

    /** What the core says, set by each test; the community and the private channel never agree on people. */
    private class World {
        val channelList = AtomicReference<LoadState>(LoadState.Ready)
        val rows = AtomicReference<List<ChannelRow>>(emptyList())
        val communityList = AtomicReference<List<MemberView>?>(null)
        val communityState = AtomicReference<LoadState>(LoadState.Ready)
        val presence = AtomicReference<LoadState>(LoadState.Ready)
        val privateView = AtomicReference(ChannelMembersView(LoadState.Loading, emptyList(), false))
        val privateReads = AtomicInteger()
        val retries = AtomicInteger()
        /** Public channels hidden from some role. */
        val restricted = AtomicReference<Set<String>>(emptySet())
        /** Core doesn't know yet which list is the channel's. */
        val sourceUnknown = AtomicReference(false)
        val session = AtomicReference<SessionState>(SessionState.SignedIn(UserView("me", "me", null, null)))
    }

    private val world = World()
    private val pipe = EventPipe()
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)

    private val core = object : SemaphoreCoreInterface by SemaphoreCore(Clock, Quiet) {
        override fun session(): SessionState = world.session.get()
        override fun loadState(view: ViewKey): LoadState = when (view) {
            is ViewKey.Channels -> world.channelList.get()
            is ViewKey.Members -> world.communityState.get()
            else -> LoadState.Ready
        }
        override fun channels(communityId: String): List<ChannelRow> = world.rows.get()
        override fun members(communityId: String): MemberList? = world.communityList.get()?.let { MemberList(it, truncated = false, onlineTotal = null, onlineTruncated = false) }
        override fun membersPresence(): LoadState = world.presence.get()
        override fun memberSource(channelId: String): MemberSource {
            val row = world.rows.get().first { it.id == channelId }
            if (world.sourceUnknown.get()) return MemberSource.PENDING
            return if (row.isPrivate || channelId in world.restricted.get()) MemberSource.CHANNEL else MemberSource.COMMUNITY
        }
        override fun channelMembers(channelId: String): ChannelMembersView {
            world.privateReads.incrementAndGet()
            return world.privateView.get()
        }
        override fun retryFailed() {
            world.retries.incrementAndGet()
        }
    }

    private val fence = CollectorFence()
    private val store = CoreStore(core, scope, pipe.events, fence)

    init {
        world.rows.set(listOf(channel("secret", private = true), channel("general", private = false)))
        world.communityList.set(listOf(member("me"), member("friend"), member("outsider")))
        world.privateView.set(ChannelMembersView(LoadState.Ready, listOf(member("me"), member("friend")), false))
    }

    @After
    fun close() {
        pipe.close()
        scope.cancel()
    }

    /** Opens the sheet over [channel], reads it and closes it again. */
    private fun ids(channel: String): List<String>? =
        (shown(channel) as? Load.Ready)?.value?.map { it.id }

    private fun shown(channel: String) = store.watchChannelMembers(community, channel)
        .also { store.forgetChannelMembers(channel, it) }.value.members

    /**
     * Makes a change, says so, and waits until the collector is done with it. Opening a sheet queues
     * one more read there, which would otherwise pick up the change a test makes next, whatever its
     * event does.
     */
    private fun settle(event: ViewKey, change: () -> Unit) {
        change()
        pipe.onEvent(CoreEvent.ViewChanged(event))
        fence.pass(pipe::onEvent)
    }

    private fun ids(state: StateFlow<MembersModel>): List<String>? = (state.value.members as? Load.Ready)?.value?.map { it.id }

    @Test
    fun aPrivateChannelShowsItsOwnMembersAndNotTheCommunitys() {
        assertEquals(listOf("me", "friend"), ids("secret"))
        assertTrue(world.privateReads.get() >= 1)
    }

    @Test
    fun aPublicChannelShowsTheCommunitysMembers() {
        assertEquals(listOf("me", "friend", "outsider"), ids("general"))
        assertEquals("a public channel never asks for a channel list", 0, world.privateReads.get())
    }

    @Test
    fun aPublicChannelHiddenFromARoleShowsOnlyWhoSeesIt() {
        world.restricted.set(setOf("general"))
        assertEquals(listOf("me", "friend"), ids("general"))
    }

    @Test
    fun aCutOffChannelListSaysItIsCutOff() {
        world.privateView.set(ChannelMembersView(LoadState.Ready, listOf(member("me")), truncated = true))
        assertTrue(store.watchChannelMembers(community, "secret").value.truncated)
    }

    @Test
    fun whileItIsntKnownWhichListIsTheChannelsTheSheetIsASkeletonThenTheList() {
        world.sourceUnknown.set(true)
        val state = store.watchChannelMembers(community, "general")
        assertTrue(state.value.members is Load.Loading)
        assertEquals(0, world.privateReads.get())
        world.sourceUnknown.set(false)
        world.restricted.set(setOf("general"))
        pipe.onEvent(CoreEvent.ViewChanged(ViewKey.Channels(community)))
        until("the channel's list") { ids(state) == listOf("me", "friend") }
    }

    @Test
    fun whileTheChannelListLoadsTheSheetIsASkeletonEvenWithACommunityListAtHand() {
        world.channelList.set(LoadState.Loading)
        world.rows.set(emptyList())
        assertTrue(shown("secret") is Load.Loading)
        assertEquals(0, world.privateReads.get())
    }

    @Test
    fun aFailedChannelListIsAFailureNotTheCommunitysMembers() {
        world.channelList.set(failure)
        world.rows.set(emptyList())
        val model = store.watchChannelMembers(community, "secret").value
        assertEquals(Load.Failed("Forbidden (403)"), model.members)
        assertFalse("the community's members are never the answer", ids("secret") != null)
    }

    @Test
    fun aFailedChannelListIsAFailureForACachedPublicRowToo() {
        // The channel became private while the phone was offline: the old row still says public.
        world.channelList.set(failure)
        assertEquals(Load.Failed("Forbidden (403)"), shown("general"))
        assertEquals("a cached private row still reads its own list", listOf("me", "friend"), ids("secret"))
    }

    @Test
    fun aChannelTurningPrivateWhileTheSheetIsOpenSwitchesToItsOwnList() {
        val state = store.watchChannelMembers(community, "general")
        settle(ViewKey.Members(community)) { world.communityList.set(listOf(member("me"), member("outsider"))) }
        assertEquals(listOf("me", "outsider"), ids(state))
        world.rows.set(listOf(channel("general", private = true)))
        pipe.onEvent(CoreEvent.ViewChanged(ViewKey.Channels(community)))
        until("the private list") { ids(state) == listOf("me", "friend") }
    }

    @Test
    fun signingOutWithTheSheetOpenEmptiesIt() {
        val state = store.watchChannelMembers(community, "secret")
        settle(ViewKey.PrivateMembers("secret")) { world.privateView.set(ChannelMembersView(LoadState.Ready, listOf(member("me")), false)) }
        assertEquals(listOf("me"), ids(state))
        world.session.set(SessionState.SignedOut)
        pipe.onEvent(CoreEvent.ViewChanged(ViewKey.Session))
        until("the sheet to go back to loading") { state.value.members is Load.Loading }
    }

    @Test
    fun closingAnOlderSheetLeavesTheNewerOneOverTheSameChannelCurrent() {
        val older = store.watchChannelMembers(community, "secret")
        val newer = store.watchChannelMembers(community, "secret")
        store.forgetChannelMembers("secret", older)
        world.privateView.set(ChannelMembersView(LoadState.Ready, listOf(member("me")), false))
        pipe.onEvent(CoreEvent.ViewChanged(ViewKey.PrivateMembers("secret")))
        until("the newer sheet to follow") { ids(newer) == listOf("me") }
    }

    @Test
    fun aLoadedChannelListWithoutThisChannelIsAFailureToo() {
        world.rows.set(listOf(channel("general", private = false)))
        assertEquals(Load.Failed(CoreStore.CHANNEL_GONE), shown("secret"))
    }

    @Test
    fun aFailedPrivateListIsAFailureNotTheCommunitysMembers() {
        world.privateView.set(ChannelMembersView(failure, emptyList(), false))
        assertEquals(Load.Failed("Forbidden (403)"), shown("secret"))
    }

    @Test
    fun aPrivateListStillLoadingIsASkeletonNotTheCommunitysMembers() {
        world.privateView.set(ChannelMembersView(LoadState.Loading, emptyList(), false))
        assertTrue(shown("secret") is Load.Loading)
    }

    @Test
    fun theOnlineMapFailingIsAFailureToo() {
        // Core says Failed when either the list or the online map failed (members may be present).
        world.privateView.set(ChannelMembersView(failure, listOf(member("me")), false))
        assertEquals(Load.Failed("Forbidden (403)"), shown("secret"))
    }

    @Test
    fun theOutsiderIsNeverShownInAnyStateOfThePrivateSheet() {
        val states = listOf(
            ChannelMembersView(LoadState.Loading, emptyList(), false),
            ChannelMembersView(failure, emptyList(), false),
            ChannelMembersView(LoadState.Ready, listOf(member("me")), false),
        )
        for (state in states) {
            world.privateView.set(state)
            val shown = (store.watchChannelMembers(community, "secret").value.members as? Load.Ready)?.value.orEmpty()
            assertFalse(state.state.toString(), shown.any { it.id == "outsider" })
        }
    }

    @Test
    fun tryAgainReadsAgainAndShowsTheListOnceItLoads() {
        world.privateView.set(ChannelMembersView(failure, emptyList(), false))
        val state = store.watchChannelMembers(community, "secret")
        assertTrue(state.value.members is Load.Failed)
        val reads = world.privateReads.get()

        world.privateView.set(ChannelMembersView(LoadState.Ready, listOf(member("me"), member("friend")), false))
        store.retry()
        until("Try again to reach core and the list to load") { world.retries.get() == 1 && state.value.members is Load.Ready }
        assertTrue(world.privateReads.get() > reads)
        assertEquals(listOf("me", "friend"), (state.value.members as Load.Ready).value.map { it.id })
    }

    @Test
    fun openingTheSheetAgainReadsAgain() {
        assertEquals(listOf("me", "friend"), ids("secret"))
        // The list changed while the sheet was closed (no event reached the closed sheet).
        world.privateView.set(ChannelMembersView(LoadState.Ready, listOf(member("me")), false))
        assertEquals(listOf("me"), ids("secret"))
    }

    @Test
    fun switchingBetweenAPublicAndAPrivateChannelShowsEachOnesList() {
        assertEquals(listOf("me", "friend"), ids("secret"))
        assertEquals(listOf("me", "friend", "outsider"), ids("general"))
        assertEquals(listOf("me", "friend"), ids("secret"))
    }

    @Test
    fun theSheetFollowsCoresPrivateMembersChange() {
        val state = store.watchChannelMembers(community, "secret")
        assertEquals(2, (state.value.members as Load.Ready).value.size)
        world.privateView.set(ChannelMembersView(LoadState.Ready, listOf(member("me"), member("friend"), member("newcomer")), false))
        pipe.onEvent(CoreEvent.ViewChanged(ViewKey.PrivateMembers("secret")))
        until("the newcomer") { (state.value.members as? Load.Ready)?.value?.size == 3 }
    }

    @Test
    fun theChannelListArrivingTurnsTheSkeletonIntoThePrivateList() {
        world.channelList.set(LoadState.Loading)
        world.rows.set(emptyList())
        val state = store.watchChannelMembers(community, "secret")
        assertTrue(state.value.members is Load.Loading)
        world.channelList.set(LoadState.Ready)
        world.rows.set(listOf(channel("secret", private = true)))
        pipe.onEvent(CoreEvent.ViewChanged(ViewKey.Channels(community)))
        until("the private list") { (state.value.members as? Load.Ready)?.value?.map { it.id } == listOf("me", "friend") }
    }
}
