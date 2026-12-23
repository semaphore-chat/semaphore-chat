// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.kit.Presence
import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.groupMembers
import app.semaphorechat.android.screens.memberStateLabel
import app.semaphorechat.android.screens.onlineCount
import app.semaphorechat.android.screens.presenceOf
import java.util.concurrent.atomic.AtomicReference
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.semaphore.CoreEvent
import uniffi.semaphore.DisplayRole
import uniffi.semaphore.CoreListener
import uniffi.semaphore.LoadState
import uniffi.semaphore.MemberList
import uniffi.semaphore.MemberView
import uniffi.semaphore.SemaphoreCore
import uniffi.semaphore.SemaphoreCoreInterface
import uniffi.semaphore.SessionState
import uniffi.semaphore.UserView
import uniffi.semaphore.ViewKey
import uniffi.semaphore.WallClock

/**
 * CoreStore.watchMembers across accounts: a list one account loaded is not what the next account
 * sees after a sign-out, even before any event names that community again.
 */
class CoreStoreMembersJvmTest {
    private object Clock : WallClock {
        override fun nowMs(): ULong = System.currentTimeMillis().toULong()
    }

    private object Quiet : CoreListener {
        override fun onEvent(event: CoreEvent) = Unit
    }

    private fun until(what: String, timeoutMs: Long = 15_000, condition: () -> Boolean) {
        val deadline = System.nanoTime() + timeoutMs * 1_000_000
        while (!condition()) {
            check(System.nanoTime() < deadline) { "timed out waiting for $what" }
            Thread.sleep(10)
        }
    }

    private fun member(id: String, online: Boolean, idle: Boolean = false) =
        MemberView(UserView(id, id, null, null), status = null, online = online, idle = idle, displayRole = null, colour = null, roles = emptyList(), joinedAtMs = null)

    @Test
    fun idleMembersStayOnlineWithTheAwayPresence() {
        val model = CoreStore.membersOf(MemberList(listOf(member("u-idle", online = true, idle = true)), truncated = false, onlineTotal = null, onlineTruncated = false), emptyList())
        val item = (model.members as Load.Ready).value.single()
        assertTrue(item.online)
        assertTrue(item.idle)
        assertEquals(Presence.Away, presenceOf(item.online, item.idle))
        assertEquals(1, onlineCount(model))
        assertEquals(listOf("Online — 1"), groupMembers(listOf(item)).map { "${it.title} — ${it.members.size}" })
        assertEquals("idle", memberStateLabel(item))
    }

    @Test
    fun theNextAccountNeverSeesThePreviousAccountsMembers() {
        val community = "c-x"
        val pipe = EventPipe()
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
        val session = AtomicReference<SessionState>(SessionState.SignedIn(UserView("u-a", "a", null, null)))
        val list = AtomicReference(MemberList(listOf(member("u-a", true), member("u-friend-of-a", true)), truncated = false, onlineTotal = null, onlineTruncated = false))
        val core = object : SemaphoreCoreInterface by SemaphoreCore(Clock, Quiet) {
            override fun session(): SessionState = session.get()
            override fun loadState(view: ViewKey): LoadState = LoadState.Ready
            override fun membersPresence(): LoadState = LoadState.Ready
            override fun members(communityId: String): MemberList? = if (session.get() is SessionState.SignedIn) list.get() else null
        }
        val store = CoreStore(core, scope, pipe.events)
        fun ids() = (store.watchMembers(community).value.members as? Load.Ready)?.value?.map { it.id }
        try {
            // Account A opens community X.
            until("A's members") { ids() == listOf("u-a", "u-friend-of-a") }

            // A signs out: the session's burst.
            session.set(SessionState.SignedOut)
            pipe.onEvent(CoreEvent.ViewChanged(ViewKey.Session))
            until("the list reset") { store.watchMembers(community).value.members is Load.Loading }

            // B signs in: until a burst reads B's list, the entry is loading, never A's.
            list.set(MemberList(listOf(member("u-b", true)), truncated = false, onlineTotal = null, onlineTruncated = false))
            session.set(SessionState.SignedIn(UserView("u-b", "b", null, null)))
            assertNotEquals(listOf("u-a", "u-friend-of-a"), ids())
            pipe.onEvent(CoreEvent.ViewChanged(ViewKey.Session))
            until("B's members") { ids() == listOf("u-b") }
        } finally {
            pipe.close()
            scope.cancel()
        }
    }

    @Test
    fun membersCarryTheirGroupsIdAndColoursFromCore() {
        val role = DisplayRole("r-mods", "Moderator", 20, "#5fd49a")
        val view = member("u-mod", online = true, idle = false).copy(displayRole = role, colour = "#ff8fb8", roles = listOf(role))
        val model = CoreStore.membersOf(MemberList(listOf(view), truncated = true, onlineTotal = 1_200u, onlineTruncated = true), emptyList())
        val item = (model.members as Load.Ready).value.single()
        assertEquals("r-mods", item.roleId)
        assertEquals("#ff8fb8", item.colour)
        assertEquals(listOf<String?>("#5fd49a"), item.roleColours)
        assertEquals(1_200, model.onlineTotal)
        assertTrue(model.onlineTruncated)
    }

    @Test
    fun authorColoursAreReadAgainWhenTheRoleStylesChange() {
        val pipe = EventPipe()
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
        val colours = AtomicReference(mapOf("u-a" to "#ff8fb8"))
        val core = object : SemaphoreCoreInterface by SemaphoreCore(Clock, Quiet) {
            override fun session(): SessionState = SessionState.SignedIn(UserView("u-a", "a", null, null))
            override fun authorColours(communityId: String): Map<String, String> = colours.get()
        }
        val store = CoreStore(core, scope, pipe.events)
        try {
            val state = store.authorColours("c-1")
            until("the first map") { state.value == colours.get() }
            colours.set(mapOf("u-a" to "#5fd49a"))
            pipe.onEvent(CoreEvent.ViewChanged(ViewKey.RoleStyles("c-1")))
            until("the new map") { state.value == colours.get() }
            // A DM has no community, so no colours.
            assertEquals(emptyMap<String, String>(), store.authorColours(null).value)
        } finally {
            pipe.close()
            scope.cancel()
        }
    }
}
