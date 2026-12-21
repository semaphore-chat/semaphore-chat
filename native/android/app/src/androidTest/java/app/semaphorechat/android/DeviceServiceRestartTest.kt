// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.Manifest
import android.content.Context
import android.os.Build
import android.os.SystemClock
import androidx.activity.ComponentActivity
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith

/**
 * A foreground service stopped and started again at once, against the real system, which Robolectric
 * does not imitate:
 *  - a stop that runs after the next start was asked for must not take that start down with it;
 *  - a second stop, while that start is still on its way, must not go to the system directly:
 *    Android kills the app when a service goes while it still owes a `startForeground`
 *    (ForegroundServiceDidNotStartInTimeException), so a regression ends the test process.
 */
@RunWith(AndroidJUnit4::class)
class DeviceServiceRestartTest {
    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val context: Context = instrumentation.targetContext
    private lateinit var scenario: ActivityScenario<ComponentActivity>

    @Before
    fun showTheApp() {
        if (Build.VERSION.SDK_INT >= 33) {
            instrumentation.uiAutomation.grantRuntimePermission(context.packageName, Manifest.permission.POST_NOTIFICATIONS)
        }
        // No session: the app stops the connection service itself when it finds nobody signed in.
        runBlocking { SemaphoreHost.shutdownForTest() }
        // A foreground service may only be started while the app is on screen. An empty screen, since
        // the app's own would make a session.
        scenario = ActivityScenario.launch(ComponentActivity::class.java)
        ConnectionService.stop(context)
        CallService.stop(context)
        until("both services stopped") { !ConnectionService.running && !CallService.running }
    }

    @After
    fun stopBoth() {
        ConnectionService.stop(context)
        CallService.stop(context)
        until("both services stopped") { !ConnectionService.running && !CallService.running }
        scenario.close()
    }

    @Test
    fun theConnectionServiceSurvivesAStopAndStartAtOnce() = restart(
        start = { ConnectionService.start(context, "https://chat.example.org") },
        stop = { ConnectionService.stop(context) },
        running = { ConnectionService.running },
    )

    @Test
    fun theCallServiceSurvivesAStopAndStartAtOnce() = restart(
        // Listen-only: the microphone type needs a permission this test is not about.
        start = { CallService.start(context, "General", micAllowed = false) },
        stop = { CallService.stop(context) },
        running = { CallService.running },
    )

    @Test
    fun theConnectionServiceSurvivesAStopWhileItsRestartIsOnItsWay() = stopTheRestart(
        start = { ConnectionService.start(context, "https://chat.example.org") },
        stop = { ConnectionService.stop(context) },
        running = { ConnectionService.running },
    )

    @Test
    fun theCallServiceSurvivesAStopWhileItsRestartIsOnItsWay() = stopTheRestart(
        start = { CallService.start(context, "General", micAllowed = false) },
        stop = { CallService.stop(context) },
        running = { CallService.running },
    )

    private fun stopTheRestart(start: () -> Unit, stop: () -> Unit, running: () -> Boolean) {
        repeat(STOP_ROUNDS) { round ->
            start()
            until("start ${round + 1}") { running() }
            stop()
            // Stopped, but the system has not destroyed the old service yet: its `onDestroy` runs
            // with the next start on its way.
            val deadline = SystemClock.elapsedRealtime() + 1_000
            while (running() && SystemClock.elapsedRealtime() < deadline) Thread.yield()
            start()
            // The stop is to fall after that `onDestroy` and before the new service's
            // `startForeground`, a few milliseconds that differ from phone to phone.
            SystemClock.sleep((round % STOP_DELAYS_MS).toLong())
            stop()
            instrumentation.waitForIdleSync()
            until("stop ${round + 1}") { !running() }
        }
    }

    private fun restart(start: () -> Unit, stop: () -> Unit, running: () -> Boolean) {
        start()
        until("the first start") { running() }
        repeat(ROUNDS) { round ->
            // In one go on the main thread, so the start is on its way before the stop runs there.
            instrumentation.runOnMainSync {
                stop()
                start()
            }
            instrumentation.waitForIdleSync()
            // Up to stay: it is up before the stop runs too, and down for a moment between the two.
            var since = SystemClock.elapsedRealtime()
            until("start ${round + 2} to last") {
                val now = SystemClock.elapsedRealtime()
                if (!running()) since = now
                now - since >= SETTLE_MS
            }
        }
    }

    private fun until(what: String, condition: () -> Boolean) {
        val deadline = SystemClock.elapsedRealtime() + DeviceSignIn.timeoutMs
        while (!condition() && SystemClock.elapsedRealtime() < deadline) SystemClock.sleep(20)
        assertTrue("timed out waiting for $what", condition())
    }

    private companion object {
        const val ROUNDS = 10
        const val SETTLE_MS = 300L
        const val STOP_ROUNDS = 60
        const val STOP_DELAYS_MS = 12
    }
}
