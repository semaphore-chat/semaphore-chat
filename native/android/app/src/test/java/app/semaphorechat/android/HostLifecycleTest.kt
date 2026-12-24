// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.HostLifecycle.Action
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** [HostLifecycle]'s transitions: when core is suspended, resumed, or left alone. */
class HostLifecycleTest {
    private val state = HostLifecycle()

    @Test
    fun backgroundingSuspendsAndComingBackResumes() {
        assertEquals(Action.None, state.started())
        assertEquals(Action.Suspend, state.backgrounded())
        assertEquals("already suspended", Action.None, state.backgrounded())
        assertEquals(Action.Resume, state.foregrounded())
        assertEquals("nothing to resume any more", Action.None, state.foregrounded())
        assertEquals(Action.Suspend, state.backgrounded())
    }

    @Test
    fun aSessionThatFinishedStartingInTheBackgroundStartsSuspended() {
        assertEquals("no session yet", Action.None, state.backgrounded())
        assertEquals(Action.Suspend, state.started())
        assertEquals(Action.Resume, state.foregrounded())
    }

    @Test
    fun theServiceRunningKeepsCoreConnectedInTheBackground() {
        assertEquals(Action.None, state.started())
        assertEquals(Action.None, state.keepConnected(true))
        assertEquals(Action.None, state.backgrounded())
        assertEquals(Action.None, state.foregrounded())
        assertTrue(state.keepsConnected)
    }

    @Test
    fun aDisconnectInTheBackgroundSuspendsCore() {
        state.started()
        state.keepConnected(true)
        state.backgrounded()
        assertEquals(Action.Suspend, state.keepConnected(false))
        assertFalse(state.keepsConnected)
        assertEquals("already suspended", Action.None, state.keepConnected(false))
        assertEquals(Action.Resume, state.foregrounded())
    }

    @Test
    fun theServiceStartingInTheBackgroundResumesWhatItsStopSuspended() {
        state.started()
        assertEquals(Action.Suspend, state.backgrounded())
        // The service's start command can arrive after onStop (started at sign-in, the user left
        // before Android delivered it): the service, not the window, keeps the connection now.
        assertEquals(Action.Resume, state.keepConnected(true))
        assertTrue(state.keepsConnected)
        assertEquals("still connected", Action.None, state.backgrounded())
        assertEquals("never suspended", Action.None, state.foregrounded())
    }

    @Test
    fun anEndedSessionLeavesNothingToSuspendOrResume() {
        state.started()
        state.backgrounded()
        state.ended()
        assertEquals(Action.None, state.foregrounded())
        assertEquals(Action.None, state.keepConnected(true))
    }

    @Test
    fun foregroundFollowsTheWindowAndNotTheService() {
        assertFalse("no window has started", state.foreground)
        state.foregrounded()
        assertTrue(state.foreground)
        state.backgrounded()
        assertFalse(state.foreground)
        state.foregrounded()
        assertTrue(state.foreground)
        state.keepConnected(true)
        state.backgrounded()
        assertFalse("the service keeps core connected, not the window", state.foreground)
    }

    @Test
    fun inCallKeepsCoreResumedInBackground() {
        assertEquals(Action.None, state.started())
        assertEquals(Action.None, state.inCall(true))
        assertEquals("a call in the background keeps the socket", Action.None, state.backgrounded())
        assertEquals(Action.None, state.foregrounded())
        assertEquals(Action.None, state.backgrounded())
        assertEquals(Action.Suspend, state.inCall(false))
    }

    @Test
    fun inCallOffWithNoServiceSuspendsInTheBackground() {
        state.started()
        state.inCall(true)
        assertEquals(Action.None, state.inCall(false))
        assertEquals(Action.Suspend, state.backgrounded())
        assertEquals("already suspended", Action.None, state.backgrounded())
    }

    @Test
    fun aCallStartingInTheBackgroundResumesWhatTheStopSuspended() {
        state.started()
        assertEquals(Action.Suspend, state.backgrounded())
        assertEquals(Action.Resume, state.inCall(true))
        assertEquals("the call keeps it connected", Action.None, state.backgrounded())
    }

    @Test
    fun stoppingTheConnectionServiceDuringACallDoesNotSuspend() {
        state.started()
        state.keepConnected(true)
        state.inCall(true)
        state.backgrounded()
        assertEquals("the call still needs the socket", Action.None, state.keepConnected(false))
    }

    @Test
    fun aRefusalReevaluatesOnlyInTheForeground() {
        var refreshes = 0
        refreshAfterRefusal(foreground = false) { refreshes++ }
        assertEquals("a background refusal waits for the next foreground", 0, refreshes)
        refreshAfterRefusal(foreground = true) { refreshes++ }
        assertEquals(1, refreshes)
    }

    @Test
    fun aNotificationActionInTheBackgroundResumesCoreAndSuspendsItAfter() {
        state.foregrounded()
        state.started()
        assertEquals(Action.Suspend, state.backgrounded())
        assertEquals(Action.Resume, state.notificationAction(true))
        assertEquals("a second action rides on the first", Action.None, state.notificationAction(true))
        assertEquals("one is still running", Action.None, state.notificationAction(false))
        assertEquals(Action.Suspend, state.notificationAction(false))
    }

    @Test
    fun anActionInAProcessItStartedSuspendsCoreWhenItEnds() {
        // No window has ever started: the push woke nothing but the notification.
        assertEquals(Action.None, state.notificationAction(true))
        assertEquals("not suspended while the action runs", Action.None, state.started())
        assertEquals(Action.Suspend, state.notificationAction(false))
    }

    @Test
    fun anActionLeavesCoreAloneWhileTheAppIsOnScreenOrSomethingElseKeepsIt() {
        state.foregrounded()
        state.started()
        state.notificationAction(true)
        assertEquals("on screen", Action.None, state.notificationAction(false))

        state.keepConnected(true)
        state.backgrounded()
        state.notificationAction(true)
        assertEquals("the service keeps it", Action.None, state.notificationAction(false))
        assertEquals(Action.Suspend, state.keepConnected(false))
    }

    @Test
    fun theServiceStoppingDuringAnActionWaitsForTheAction() {
        state.foregrounded()
        state.started()
        state.keepConnected(true)
        state.backgrounded()
        state.notificationAction(true)
        assertEquals("the action still needs the socket", Action.None, state.keepConnected(false))
        assertEquals(Action.Suspend, state.notificationAction(false))
    }

    @Test
    fun aProcessAnActionStartedIsNotOnScreenAfterIt() {
        state.notificationAction(true)
        state.started()
        state.notificationAction(false)
        assertFalse(state.foreground)
    }

    @Test
    fun theAppLeavesTheScreenWithItsLastWindow() {
        val windows = VisibleWindows()
        val main = Any()
        val ring = Any()
        windows.started(ring)
        // The next activity starts before the last one stops.
        windows.started(main)
        assertFalse(windows.stopped(ring, recreating = false))
        assertTrue(windows.stopped(main, recreating = false))
        assertFalse("not twice", windows.stopped(main, recreating = false))
    }

    @Test
    fun aRotationIsNotLeavingTheScreen() {
        val windows = VisibleWindows()
        val before = Any()
        val after = Any()
        windows.started(before)
        assertFalse(windows.stopped(before, recreating = true))
        windows.started(after)
        windows.started(after)
        assertTrue("one window, however often it says so", windows.stopped(after, recreating = false))
    }

    @Test
    fun backgroundedButConnectedIsIdleAndForegroundClearsIt() {
        state.started()
        assertFalse("in front, not idle", state.idle)
        state.keepConnected(true)
        assertEquals(Action.None, state.backgrounded())
        assertTrue("the service keeps core connected in the background", state.idle)
        assertEquals(Action.None, state.foregrounded())
        assertFalse("back on screen, not idle", state.idle)
    }

    @Test
    fun aCallInTheBackgroundIsIdleAndSuspendingIsNot() {
        state.started()
        state.inCall(true)
        assertEquals(Action.None, state.backgrounded())
        assertTrue("a call does not stop idle", state.idle)
        assertEquals(Action.Suspend, state.inCall(false))
        assertFalse("suspended core is offline, not idle", state.idle)
        assertEquals(Action.Resume, state.inCall(true))
        assertEquals(Action.None, state.backgrounded())
        assertTrue("resumed in the background because of the call", state.idle)
    }

    @Test
    fun aSuspendedBackgroundIsNotIdleEvenWhenResumedForAnAction() {
        state.started()
        assertEquals(Action.Suspend, state.backgrounded())
        assertFalse(state.idle)
        assertEquals(Action.Resume, state.notificationAction(true))
        assertTrue(state.idle)
        assertEquals(Action.Suspend, state.notificationAction(false))
        assertFalse(state.idle)
    }

    @Test
    fun aSessionStartedInTheBackgroundWhileConnectedIsIdle() {
        state.keepConnected(true)
        state.backgrounded()
        assertEquals(Action.None, state.started())
        assertTrue(state.idle)
        state.ended()
        assertFalse("no session, nothing idle", state.idle)
    }

    @Test
    fun somethingSendingKeepsCoreConnectedInTheBackgroundUntilItSettles() {
        state.started()
        assertEquals(Action.None, state.sending(true))
        assertEquals(Action.None, state.backgrounded())
        assertTrue(state.idle)
        assertEquals(Action.Suspend, state.sending(false))
        assertEquals("already suspended", Action.None, state.sending(false))
        assertEquals("a retry after giving up", Action.Resume, state.sending(true))
    }

    @Test
    fun sendingAndEachOtherReasonHoldCoreTogether() {
        val reasons = listOf<Pair<String, (Boolean) -> Action>>(
            "service" to state::keepConnected,
            "call" to state::inCall,
            "action" to state::notificationAction,
        )
        state.started()
        for ((name, reason) in reasons) {
            state.foregrounded()
            state.sending(true)
            reason(true)
            assertEquals(name, Action.None, state.backgrounded())
            assertEquals("$name ends while sending", Action.None, reason(false))
            assertEquals(name, Action.Suspend, state.sending(false))
            state.foregrounded()
            state.sending(true)
            reason(true)
            state.backgrounded()
            assertEquals("sending ends during a $name", Action.None, state.sending(false))
            assertEquals(name, Action.Suspend, reason(false))
        }
    }

    @Test
    fun aSessionThatEndedKeepsNothingSending() {
        state.started()
        state.sending(true)
        state.ended()
        state.started()
        assertEquals(Action.Suspend, state.backgrounded())
    }
}
