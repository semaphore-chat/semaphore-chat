// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** The rule that decides whether a tap in the settings list may leave the pages over it. */
class SettingsGuardTest {
    private val list = Route.Settings()
    private val notifications = Route.Settings(SettingsSection.Notifications)
    private val profile = Route.Settings(SettingsSection.Profile)
    private val stack = listOf(Route.Community("c1"), list, notifications, Route.PushSetup)

    @Test
    fun cleanPagesNeverBlock() {
        assertEquals(LeaveVerdict.Go, leaveVerdict(stack, emptyMap()))
        assertEquals(LeaveVerdict.Go, leaveVerdict(stack, mapOf(notifications to false, Route.PushSetup to false)))
    }

    @Test
    fun aDirtyTopPageStays() {
        assertEquals(LeaveVerdict.Stay, leaveVerdict(stack.dropLast(1), mapOf(notifications to true)))
    }

    @Test
    fun aDirtyPageUnderTheTopIsGoneBackTo() {
        assertEquals(LeaveVerdict.Back(notifications), leaveVerdict(stack, mapOf(notifications to true)))
    }

    @Test
    fun theTopmostDirtyPageDecides() {
        val deep = listOf(Route.Community("c1"), Route.CommunitySettings("c1"), Route.RoleSettings("c1", "r1"), Route.RoleMembers("c1", "r1"), Route.MemberRoles("c1", "u1"))
        val dirty = mapOf(Route.RoleSettings("c1", "r1") to true, Route.RoleMembers("c1", "r1") to true)
        assertEquals(LeaveVerdict.Back(Route.RoleMembers("c1", "r1")), leaveVerdict(deep, dirty))
        assertEquals(LeaveVerdict.Stay, leaveVerdict(deep, dirty + (Route.MemberRoles("c1", "u1") to true)))
    }

    @Test
    fun theListAndPagesOfOtherFramesAreNotAsked() {
        // Only the frame on top is the guard's: a dirty entry of a page that left the stack is ignored.
        assertEquals(LeaveVerdict.Go, leaveVerdict(stack, mapOf(profile to true, list to true)))
        assertEquals(LeaveVerdict.Go, leaveVerdict(listOf(Route.Community("c1")), mapOf(notifications to true)))
    }

    @Test
    fun theGuardKeepsAPageOverWhichSomethingWasPushedAndForgetsOneThatWasPopped() {
        var stackNow = stack
        var back: Route? = null
        val guard = SettingsGuard({ stackNow }, { back = it })
        var flags = 0
        val leave = guard.register(notifications) { true to { flags++ } }
        val leavePush = guard.register(Route.PushSetup) { false to {} }

        // Something pushed over the page: it leaves the composition, its route stays on the stack.
        leave()
        assertTrue(guard.blocked())
        assertEquals(notifications, back)
        assertEquals(1, flags)

        // Popped: the entry goes with the route.
        back = null
        stackNow = listOf(Route.Community("c1"), list, profile)
        leavePush()
        assertFalse(guard.blocked())
        assertEquals(null, back)
        assertEquals(1, flags)
    }

    @Test
    fun aPageThatIsStillShownIsReadWhenAsked() {
        var dirty = false
        var flags = 0
        val guard = SettingsGuard({ stack.dropLast(1) }, {})
        guard.register(notifications) { dirty to { flags++ } }
        assertFalse(guard.blocked())
        dirty = true
        assertTrue(guard.blocked())
        assertEquals(1, flags)
    }

    @Test
    fun aPageThatCameBackReplacesItsKeptState() {
        val guard = SettingsGuard({ stack }, {})
        guard.register(notifications) { true to {} }()
        guard.register(notifications) { false to {} }
        assertFalse(guard.blocked())
    }
}
