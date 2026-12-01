// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.app.Application
import android.app.NotificationManager
import android.content.Intent
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config

/**
 * Who may start a call tap: only the app's own PendingIntents reach [CallIntentActivity] (not
 * exported), which forwards the tap and opens the app with no ring in the intent; the exported
 * launcher activity ignores a call action and ring extras, whoever sent them. Also the ring's own
 * bookkeeping around its notification ([ActiveRings], an expired ring, the held push ring).
 */
@RunWith(NativeSharingTestRunner::class)
@Config(sdk = [34], application = Application::class)
@OptIn(kotlinx.coroutines.ExperimentalCoroutinesApi::class)
class CallIntentRobolectricTest {
    private val app = RuntimeEnvironment.getApplication()
    private val manager = app.getSystemService(NotificationManager::class.java)
    private val dm = "0f6f0c1e-2f4a-4b31-9d6e-3c1a2b4c5d21"
    private val now = System.currentTimeMillis()
    private val ring = Ring(dm, "Priya", "u-priya", "Priya", false, now, now + RING_MS, "tok")

    @Before
    fun fresh() {
        shadowOf(manager).setNotificationsEnabled(true)
        manager.cancelAll()
        SemaphoreHost.clearPendingCallForTest()
        ActiveRings.gone(dm)
        LastPushedRing.clear()
    }

    @After
    fun after() {
        SemaphoreHost.clearPendingCallForTest()
    }

    @Test
    fun theLauncherActivityIgnoresACallActionWithRingExtras() {
        for (action in listOf(IncomingCallNotification.ACTION_ANSWER, IncomingCallNotification.ACTION_SHOW)) {
            val foreign = RingExtras.put(Intent(app, MainActivity::class.java), ring).setAction(action)
            // The activity is not created (its content starts the process-wide core): the intent
            // arrives as a tap on the running one does.
            Robolectric.buildActivity(MainActivity::class.java).newIntent(foreign)
            assertNull("$action reached callTapped", SemaphoreHost.pendingCallForTest())
        }
    }

    @Test
    fun theTrampolineForwardsAnAnswerAndOpensTheAppWithNoRing() {
        val controller = Robolectric.buildActivity(CallIntentActivity::class.java, IncomingCallNotification.answerIntent(app, ring)).create()
        assertEquals(CallTap(ring, answer = true), SemaphoreHost.pendingCallForTest())
        assertTrue(controller.get().isFinishing)
        val next = shadowOf(app).nextStartedActivity
        assertEquals(MainActivity::class.java.name, next.component?.className)
        assertNull("no ring in the intent to the launcher", RingExtras.of(next.extras))
        assertNull(next.action)
    }

    @Test
    fun theTrampolineForwardsATapAsAShow() {
        Robolectric.buildActivity(CallIntentActivity::class.java, IncomingCallNotification.showIntent(app, ring)).create()
        assertEquals(CallTap(ring, answer = false), SemaphoreHost.pendingCallForTest())
    }

    @Test
    fun theTrampolineForwardsNothingForAnotherAction() {
        val odd = RingExtras.put(Intent(app, CallIntentActivity::class.java), ring).setAction(Intent.ACTION_VIEW)
        Robolectric.buildActivity(CallIntentActivity::class.java, odd).create()
        assertNull(SemaphoreHost.pendingCallForTest())
    }

    @Test
    fun theNotificationsIntentsTargetTheTrampolineWithDistinctData() {
        val answer = IncomingCallNotification.answerIntent(app, ring)
        val show = IncomingCallNotification.showIntent(app, ring)
        assertEquals(CallIntentActivity::class.java.name, answer.component?.className)
        assertEquals(CallIntentActivity::class.java.name, show.component?.className)
        assertNotEquals(answer.data, show.data)
    }

    @Test
    fun aRingThatIsOverPostsNothingAndIsNotActive() {
        IncomingCallNotification.show(app, ring.copy(expiresAtMs = now - 1), 0, inCall = false)
        assertTrue(manager.activeNotifications.isEmpty())
        assertFalse(dm in ActiveRings.shown.value)
    }

    @Test
    fun aRingIsActiveOnceShown() {
        IncomingCallNotification.show(app, ring, RING_MS, inCall = false)
        assertTrue(dm in ActiveRings.shown.value)
        assertEquals(1, manager.activeNotifications.size)
        IncomingCallNotification.withdraw(app, dm)
        assertFalse(dm in ActiveRings.shown.value)
    }

    @Test
    fun aRingWithNotificationsOffIsNotActive() {
        shadowOf(manager).setNotificationsEnabled(false)
        IncomingCallNotification.show(app, ring, RING_MS, inCall = false)
        assertFalse(dm in ActiveRings.shown.value)
    }

    @Test
    fun theFullScreenRingWaitsForTheRingsEndAndNoLonger() = runTest {
        var over = false
        val clock = { 10_000L }
        val waiting = launch {
            awaitRingEnd(expiresAtMs = 12_500L, nowMs = clock)
            over = true
        }
        advanceTimeBy(2_499)
        runCurrent()
        assertFalse("still ringing", over)
        advanceTimeBy(1)
        runCurrent()
        assertTrue("over at the ring's end", over)
        waiting.join()
    }

    @Test
    fun aRingThatIsAlreadyOverEndsAtOnce() = runTest {
        var over = false
        launch {
            awaitRingEnd(expiresAtMs = 9_000L, nowMs = { 10_000L })
            over = true
        }
        runCurrent()
        assertTrue(over)
    }

    @Test
    fun aPushRingWithNoSessionIsHeldUntilTakenOrStopped() {
        LastPushedRing.put(ring)
        IncomingCallNotification.withdraw(app, "another-dm")
        assertEquals(ring, LastPushedRing.take())
        assertNull("taken once", LastPushedRing.take())
        LastPushedRing.put(ring)
        IncomingCallNotification.withdraw(app, dm)
        assertNull("a stopped ring is not held", LastPushedRing.take())
    }
}
