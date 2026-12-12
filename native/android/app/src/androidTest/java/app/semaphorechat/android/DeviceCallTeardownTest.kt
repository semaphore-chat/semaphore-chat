// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.content.Context
import android.util.Log
import androidx.compose.ui.test.junit4.createEmptyComposeRule
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import io.livekit.android.util.LKLog
import io.livekit.android.util.LoggingLevel
import java.io.File
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger
import java.util.concurrent.locks.LockSupport
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import uniffi.semaphore.VoiceJoinOptions
import uniffi.semaphore.VoiceStatus

/**
 * A call that ends while LiveKit is still negotiating it must not take the app down (#1258).
 *
 * The SDK applies a remote description (the server's answer, or its offer) while the RTC thread
 * is free, and a close in that gap disposes the PeerConnection; unpatched, the description's end
 * then adds the ICE candidates queued meanwhile to the freed connection, a native SIGSEGV
 * (livekit/client-sdk-android#1090, fixed for this app by native/android/livekit-patch).
 *
 * Each of [RUNS] joins of the LiveKit stack's room closes the room the moment the first ICE
 * candidate after a description arrives, from another thread, as a hang-up landing mid-connect
 * does: a jitter of 0 to 1.5 ms moves the close across the window. A native crash ends the
 * instrumentation ("Process crashed"), which fails the run. Then it leaves through core, so the
 * next join starts clean. How many closes landed is logged under [TAG].
 *
 * It does not reproduce the race: on the emulator, 40 of 40 closes landed without the patch
 * (`SEMAPHORE_LIVEKIT_PATCH=off`) and the app lived, so the close comes before the description is
 * applied. It is a light regression loop for a hang-up during connect; the fix's proof is the JVM
 * LiveKitPatchTest. The trigger and the assertion that it fired read LiveKit's verbose log lines
 * ("received server answer", "received server offer", "received ice candidate"): the SDK has no
 * event for a description or a trickled candidate, so a rename there fails the assertion, which
 * says so, rather than passing silently.
 */
@RunWith(AndroidJUnit4::class)
class DeviceCallTeardownTest {
    @get:Rule
    val compose = createEmptyComposeRule()

    private val context: Context = InstrumentationRegistry.getInstrumentation().targetContext
    private val arguments = InstrumentationRegistry.getArguments()
    private val room = arguments.getString("voiceChannel").orEmpty()

    @Before
    fun freshStart() {
        context.getSharedPreferences(NotificationPermission.PREFS, Context.MODE_PRIVATE)
            .edit().putBoolean(NotificationPermission.ASKED, true).commit()
        runBlocking { SemaphoreHost.shutdownForTest() }
        listOf("core", "secrets", "last-community").forEach { File(context.noBackupFilesDir, it).deleteRecursively() }
    }

    /** Closes the room at the first ICE candidate after a description, once [arm]ed. */
    private class CloseMidNegotiation(private val session: SemaphoreHost.Session) : LKLog.Logger {
        @Volatile private var armed = false
        @Volatile private var sawDescription = false
        @Volatile private var jitterNanos = 0L
        @Volatile var closed = CountDownLatch(1)
            private set
        val fired = AtomicInteger()

        fun arm(jitterNanos: Long) {
            this.jitterNanos = jitterNanos
            sawDescription = false
            closed = CountDownLatch(1)
            armed = true
        }

        override fun log(priority: LoggingLevel, t: Throwable?, message: String) {
            if (!armed) return
            if (message.startsWith("received server answer") || message.startsWith("received server offer")) {
                sawDescription = true
            } else if (sawDescription && message.startsWith("received ice candidate")) {
                armed = false
                val latch = closed
                Thread {
                    if (jitterNanos > 0) LockSupport.parkNanos(jitterNanos)
                    session.disconnectRoomForTest()
                    fired.incrementAndGet()
                    latch.countDown()
                }.start()
            }
        }
    }

    @Test
    fun aRoomClosedWhileItsDescriptionsApplyLeavesTheAppRunning() {
        val server = arguments.getString("server")
        assumeTrue("native/scripts/android-device-test.sh passes the server and the LiveKit stack", server != null && room.isNotEmpty())
        val scenario = ActivityScenario.launch(MainActivity::class.java)
        val level = LKLog.loggingLevel
        val logger = LKLog.logger
        try {
            DeviceSignIn.signIn(compose, server!!)
            val session = checkNotNull(SemaphoreHost.current())
            val core = session.host.core()
            val trigger = CloseMidNegotiation(session)
            LKLog.loggingLevel = LoggingLevel.VERBOSE
            LKLog.logger = trigger
            repeat(RUNS) { run ->
                trigger.arm(jitterNanos = (run % 4) * 500_000L)
                // The join fails when the close lands inside it; that is the point.
                runBlocking { runCatching { core.joinVoiceWith(room, VoiceJoinOptions(muted = false, deafened = false)) } }
                trigger.closed.await(JOIN_WAIT_MS, TimeUnit.MILLISECONDS)
                runBlocking { runCatching { core.leaveVoice() } }
                DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) { core.voice().status == VoiceStatus.DISCONNECTED }
            }
            Log.i(TAG, "closed the room mid-negotiation in ${trigger.fired.get()} of $RUNS joins; the app is still running")
            assertTrue(
                "the close never landed: ${trigger.fired.get()} of $RUNS joins (is LiveKit's log line still \"received ice candidate\"?)",
                trigger.fired.get() >= RUNS / 2,
            )
        } finally {
            LKLog.logger = logger
            LKLog.loggingLevel = level
            runCatching { scenario.close() }
            runBlocking { SemaphoreHost.shutdownForTest() }
        }
    }

    private companion object {
        const val TAG = "SemaphoreTeardown"

        /** Joins per run: enough to cross the window often, few enough to keep the suite quick. */
        val RUNS = InstrumentationRegistry.getArguments().getString("teardownRuns")?.toIntOrNull() ?: 12

        /** How long a join has to reach its first candidate. */
        const val JOIN_WAIT_MS = 10_000L
    }
}
