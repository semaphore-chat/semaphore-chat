// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.screens.DmCallMode
import app.semaphorechat.android.screens.Route
import app.semaphorechat.android.screens.dmCallMode
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.semaphore.IncomingCallView
import uniffi.semaphore.PushedCallRing
import uniffi.semaphore.UserView

/**
 * Where a ring shows (the in-app prompt with the ringer, or the call notification), how it moves
 * when the app comes and goes, the in-call variants, and the expiry core can't time itself.
 */
@OptIn(kotlinx.coroutines.ExperimentalCoroutinesApi::class)
class IncomingCallControllerTest {
    private class FakeOutputs : RingOutputs {
        val log = mutableListOf<String>()
        val remaining = mutableListOf<Long>()

        override fun showNotification(ring: Ring, remainingMs: Long, inCall: Boolean) {
            log += "notify ${ring.dmGroupId}${if (inCall) " quiet" else ""}"
            remaining += remainingMs
        }

        override fun withdrawNotification(dmGroupId: String, server: String?) {
            log += "withdraw $dmGroupId"
        }

        override fun startRinger(inCall: Boolean) {
            log += if (inCall) "buzz" else "ring"
        }

        override fun stopRinger() {
            log += "stop"
        }
    }

    private fun ring(dm: String = "dm-1", expiresAt: Long = RING_MS) = Ring(
        dmGroupId = dm,
        name = "Priya",
        callerId = "u-priya",
        callerName = "Priya",
        isGroup = false,
        startedAtMs = 0,
        expiresAtMs = expiresAt,
    )

    private fun TestScope.controller(outputs: FakeOutputs, expired: MutableList<Long>) = IncomingCallController(
        outputs,
        backgroundScope,
        clockMs = { testScheduler.currentTime },
        expire = { expired += testScheduler.currentTime },
        dispatcher = StandardTestDispatcher(testScheduler),
    )

    @Test
    fun aRingIsReadInItsTurnSoAnOlderReadNeverWins() = runTest {
        val outputs = FakeOutputs()
        val controller = controller(outputs, mutableListOf())
        var held: Ring? = ring()
        controller.update { RingNow(held, foreground = true, inCall = false) }
        // The ring ends before the first read's turn comes.
        held = null
        controller.update { RingNow(held, foreground = true, inCall = false) }
        runCurrent()
        assertNull(controller.ring.value)
        assertEquals(emptyList<String>(), outputs.log)
    }

    @Test
    fun aRingInAProcessWithNoWindowIsANotification() = runTest {
        val state = HostLifecycle()
        state.notificationAction(true)
        state.started()
        state.notificationAction(false)
        val outputs = FakeOutputs()
        controller(outputs, mutableListOf()).update(ring(), state.foreground, false)
        runCurrent()
        assertEquals(listOf("notify dm-1"), outputs.log)
    }

    @Test
    fun inTheForegroundItRingsInTheAppWithNoNotification() = runTest {
        val outputs = FakeOutputs()
        val controller = controller(outputs, mutableListOf())
        controller.update(ring(), foreground = true, inCall = false)
        runCurrent()
        // Any notification the push service posted for it (no core then) goes now.
        assertEquals(listOf("withdraw dm-1", "ring"), outputs.log)
        assertEquals("dm-1", controller.ring.value?.dmGroupId)
    }

    @Test
    fun inTheBackgroundItIsTheCallNotificationWithItsTimeLeft() = runTest {
        val outputs = FakeOutputs()
        val controller = controller(outputs, mutableListOf())
        advanceTimeBy(10_000)
        controller.update(ring(), foreground = false, inCall = false)
        runCurrent()
        assertEquals(listOf("notify dm-1"), outputs.log)
        assertEquals(listOf(RING_MS - 10_000), outputs.remaining)
        assertNull("no in-app prompt", controller.ring.value)
    }

    @Test
    fun theRingMovesBetweenTheAppAndTheNotificationAsTheAppComesAndGoes() = runTest {
        val outputs = FakeOutputs()
        val controller = controller(outputs, mutableListOf())
        controller.update(ring(), foreground = true, inCall = false)
        runCurrent()
        controller.update(ring(), foreground = false, inCall = false)
        runCurrent()
        controller.update(ring(), foreground = true, inCall = false)
        runCurrent()
        assertEquals(listOf("withdraw dm-1", "ring", "stop", "notify dm-1", "withdraw dm-1", "ring"), outputs.log)
    }

    @Test
    fun theSameRingReadAgainChangesNothing() = runTest {
        val outputs = FakeOutputs()
        val controller = controller(outputs, mutableListOf())
        repeat(3) { controller.update(ring(), foreground = false, inCall = false) }
        runCurrent()
        assertEquals(listOf("notify dm-1"), outputs.log)
    }

    @Test
    fun aStoppedRingTakesItsNotificationOrRingerWithIt() = runTest {
        val outputs = FakeOutputs()
        val controller = controller(outputs, mutableListOf())
        controller.update(ring(), foreground = false, inCall = false)
        controller.update(null, foreground = false, inCall = false)
        controller.update(ring(), foreground = true, inCall = false)
        controller.update(null, foreground = true, inCall = false)
        runCurrent()
        assertEquals(listOf("notify dm-1", "withdraw dm-1", "withdraw dm-1", "ring", "stop"), outputs.log)
        assertNull(controller.ring.value)
    }

    @Test
    fun aNewerRingForAnotherDmReplacesTheNotification() = runTest {
        val outputs = FakeOutputs()
        val controller = controller(outputs, mutableListOf())
        controller.update(ring("dm-1"), foreground = false, inCall = false)
        controller.update(ring("dm-2"), foreground = false, inCall = false)
        runCurrent()
        assertEquals(listOf("notify dm-1", "withdraw dm-1", "notify dm-2"), outputs.log)
    }

    @Test
    fun inAnotherCallItBuzzesInsteadOfRinging() = runTest {
        val outputs = FakeOutputs()
        val controller = controller(outputs, mutableListOf())
        controller.update(ring(), foreground = true, inCall = true)
        runCurrent()
        controller.update(ring(), foreground = false, inCall = true)
        runCurrent()
        assertEquals(listOf("withdraw dm-1", "buzz", "stop", "notify dm-1 quiet"), outputs.log)
    }

    @Test
    fun coreIsToldToExpireTheRingAtItsEnd() = runTest {
        val outputs = FakeOutputs()
        val expired = mutableListOf<Long>()
        val controller = controller(outputs, expired)
        controller.update(ring(expiresAt = 30_000), foreground = true, inCall = false)
        runCurrent()
        advanceTimeBy(29_999)
        runCurrent()
        assertTrue(expired.isEmpty())
        advanceTimeBy(1)
        runCurrent()
        assertEquals(listOf(30_000L), expired)
    }

    @Test
    fun aRingThatStopsEarlyIsNotExpiredLater() = runTest {
        val expired = mutableListOf<Long>()
        val controller = controller(FakeOutputs(), expired)
        controller.update(ring(), foreground = true, inCall = false)
        runCurrent()
        controller.update(null, foreground = true, inCall = false)
        runCurrent()
        advanceTimeBy(RING_MS * 2)
        runCurrent()
        assertTrue(expired.isEmpty())
    }

    @Test
    fun theTimeLeftIsCappedAndNeverNegative() {
        assertEquals(RING_MS, ringRemainingMs(expiresAtMs = 10 * RING_MS, nowMs = 0))
        assertEquals(5_000L, ringRemainingMs(expiresAtMs = 15_000, nowMs = 10_000))
        assertEquals(0L, ringRemainingMs(expiresAtMs = 10_000, nowMs = 15_000))
    }

    @Test
    fun theRingPlace() {
        assertEquals(RingPlace.None, ringPlace(ringing = false, foreground = true))
        assertEquals(RingPlace.InApp, ringPlace(ringing = true, foreground = true))
        assertEquals(RingPlace.Notification, ringPlace(ringing = true, foreground = false))
    }

    @Test
    fun aRingFromCoreOrFromAPushCarriesWhatTheNotificationNeeds() {
        val view = IncomingCallView(
            dmGroupId = "dm-1",
            groupName = "Launch crew",
            caller = UserView("u-priya", "priya", "Priya R", null),
            isGroup = true,
            startedAtMs = 1_000uL,
            expiresAtMs = 31_000uL,
        )
        val fromCore = Ring.of(view, "token")
        assertEquals("Launch crew", fromCore.name)
        assertEquals("Priya R", fromCore.callerName)
        assertEquals("token", fromCore.declineToken)
        assertEquals(31_000L, fromCore.expiresAtMs)

        val push = PushedCallRing("dm-1", "u-priya", "Priya", false, 1_000uL, 31_000uL, "t")
        val fromPush = Ring.of(push)
        assertEquals("Priya", fromPush.name)
        assertEquals(push, fromPush.toPushed())
    }

    @Test
    fun aOneToOneRingShowsTheCallersPictureAndAGroupRingNone() {
        val caller = UserView("u-priya", "priya", "Priya R", "f-priya")
        fun view(group: Boolean) = IncomingCallView("dm-1", "Launch crew", caller, group, 1_000uL, 31_000uL)
        assertEquals("f-priya", Ring.of(view(group = false), null).picture)
        assertEquals("f-priya", Ring.of(view(group = true), null).callerAvatarFileId)
        assertNull("a group shows its name, not one caller", Ring.of(view(group = true), null).picture)
        assertNull("a push ring has no picture", Ring.of(PushedCallRing("dm-1", "u-priya", "Priya", false, 1_000uL, 31_000uL, null)).picture)
    }

    @Test
    fun theDmCallModeFollowsTheWebsOrder() {
        assertEquals(DmCallMode.Joining, dmCallMode(inHere = true, joiningHere = true, ringingHere = true))
        assertEquals(DmCallMode.InCall, dmCallMode(inHere = true, joiningHere = false, ringingHere = true))
        assertEquals(DmCallMode.Ringing, dmCallMode(inHere = false, joiningHere = false, ringingHere = true))
        assertEquals(DmCallMode.Idle, dmCallMode(inHere = false, joiningHere = false, ringingHere = false))
    }

    @Test
    fun theBannerStaysOffItsOwnDmAndTheCallScreens() {
        assertTrue(incomingBannerVisible(Route.Inbox, "dm-1"))
        assertTrue(incomingBannerVisible(Route.Dm("dm-2"), "dm-1"))
        assertFalse(incomingBannerVisible(Route.Dm("dm-1"), "dm-1"))
        assertFalse(incomingBannerVisible(Route.DmCall("dm-2"), "dm-1"))
        assertFalse(incomingBannerVisible(Route.Voice("c", "v"), "dm-1"))
    }
}
