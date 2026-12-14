// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.content.Context
import android.os.Process
import android.os.SystemClock
import android.util.Log
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.junit4.createEmptyComposeRule
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import java.io.File
import java.util.concurrent.atomic.AtomicBoolean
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
 * Joins the LiveKit stack's room [RUNS] times on one session, unmuted, and checks every join's
 * microphone reaches LiveKit (#1303).
 *
 * In CI a call sometimes never negotiated its sending (publisher) connection: its first offer went
 * out before the server's first offer to the receiving connection was handled, no answer was ever
 * applied, the connection stayed in `have-local-offer` and every later publish (the camera in
 * `DeviceVoiceTest.cameraPublishesWhenTurnedOn`) waited behind it. This loop joins the way the app
 * does (core's `joinVoiceWith`, one gateway and LiveKit room for the session), and for each join
 * logs under [TAG] whether our MICROPHONE track reached the server, how long it took, which
 * connection changed state first, and what the sending connection was left doing.
 *
 * A stress loop, left out of the default run; run it by naming it:
 *
 * ```
 * ANDROID_TEST_CLASS=app.semaphorechat.android.DevicePublishLoopTest native/scripts/android-device-test.sh
 * ```
 *
 * Busy threads above normal priority run through every other join, as a loaded CI runner starves
 * the app (the hung calls came with UI frames of 10-20 s): the order of the two connections' first
 * changes is a race, and load is what moves it.
 *
 * `ANDROID_TEST_ARGS="publishLoopRuns=<n>"` changes the number of joins (default 100). The
 * LiveKit server's debug log is saved with the results (`livekit-server.log`): a hung join's
 * offer can be looked up there by time.
 */
@OptIn(ExperimentalTestApi::class)
@StressTest
@RunWith(AndroidJUnit4::class)
class DevicePublishLoopTest {
    @get:Rule
    val compose = createEmptyComposeRule()

    private val context: Context = InstrumentationRegistry.getInstrumentation().targetContext
    private val arguments = InstrumentationRegistry.getArguments()
    private val room = arguments.getString("voiceChannel").orEmpty()
    private val identity = arguments.getString("voiceIdentity").orEmpty()
    private val liveKit = LiveKitAdmin(
        arguments.getString("livekitUrl").orEmpty(),
        arguments.getString("livekitKey").orEmpty(),
        arguments.getString("livekitSecret").orEmpty(),
    )

    @Before
    fun freshStart() {
        context.getSharedPreferences(NotificationPermission.PREFS, Context.MODE_PRIVATE)
            .edit().putBoolean(NotificationPermission.ASKED, true).commit()
        runBlocking { SemaphoreHost.shutdownForTest() }
        listOf("core", "secrets", "last-community").forEach { File(context.noBackupFilesDir, it).deleteRecursively() }
        context.getSharedPreferences(PrefsVoiceSettingsStorage.FILE, Context.MODE_PRIVATE).edit().clear().commit()
    }

    @Test
    fun everyJoinsMicReachesLiveKit() {
        val server = arguments.getString("server")
        assumeTrue(
            "native/scripts/android-device-test.sh passes the server and the LiveKit stack",
            server != null && room.isNotEmpty() && identity.isNotEmpty(),
        )
        val scenario = ActivityScenario.launch(MainActivity::class.java)
        val failures = mutableListOf<String>()
        // Each join clears logcat to read its own connections, so the lines are logged again at the end.
        val lines = mutableListOf<String>()
        var publisherFirst = 0
        try {
            DeviceSignIn.signIn(compose, server!!)
            val core = checkNotNull(SemaphoreHost.current()).host.core()
            repeat(RUNS) { run ->
                PeerConnectionLog.clear()
                val loaded = run % 2 == 1
                val hogs = Hogs()
                val started = SystemClock.elapsedRealtime()
                if (loaded) hogs.start()
                val micAfter = try {
                    runBlocking { core.joinVoiceWith(room, VoiceJoinOptions(muted = false, deafened = false)) }
                    DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) { core.voice().status == VoiceStatus.CONNECTED }
                    awaitOurMic()
                } finally {
                    hogs.stop()
                }
                val logcat = PeerConnectionLog.read()
                val connections = PeerConnectionLog.connections(logcat)
                val firstSending = connections.firstOrNull()?.sending == true
                if (firstSending) publisherFirst++
                val line = "join ${run + 1}/$RUNS${if (loaded) " (loaded)" else ""}: mic ${micAfter?.let { "on LiveKit after $it ms" } ?: "NOT on LiveKit in ${MIC_WAIT_MS / 1000}s"}; " +
                    "first change on the ${if (firstSending) "sending" else "receiving"} connection; " +
                    "${PeerConnectionLog.describe(logcat)} (joined ${SystemClock.elapsedRealtime() - started} ms ago)"
                if (micAfter == null) {
                    val full = "$line; LiveKit lists: ${liveKit.describe(room)}"
                    Log.e(TAG, full)
                    failures += full
                    lines += full
                } else {
                    lines += line
                }
                runBlocking { core.leaveVoice() }
                DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) { core.voice().status == VoiceStatus.DISCONNECTED }
                awaitOurLeave()
            }
        } finally {
            runCatching { scenario.close() }
            runBlocking { SemaphoreHost.shutdownForTest() }
        }
        lines.forEach { Log.i(TAG, it) }
        Log.i(TAG, "$RUNS joins: ${RUNS - failures.size} mics reached LiveKit; $publisherFirst joins changed the sending connection first")
        assertTrue(
            "${failures.size} of $RUNS joins' mics never reached LiveKit ($publisherFirst joins changed the sending " +
                "connection first):\n${failures.take(5).joinToString("\n")}",
            failures.isEmpty(),
        )
    }

    /** Milliseconds until our MICROPHONE track is on the server, or null if it is not within [MIC_WAIT_MS]. */
    private fun awaitOurMic(): Long? {
        val started = SystemClock.elapsedRealtime()
        while (SystemClock.elapsedRealtime() - started < MIC_WAIT_MS) {
            val us = liveKit.participants(room).firstOrNull { it.optString("identity") == identity }
            if (LiveKitAdmin.micTrack(us) != null) return SystemClock.elapsedRealtime() - started
            SystemClock.sleep(POLL_MS)
        }
        return null
    }

    /** Waits, bounded, until the server no longer lists us, so the next join is a new participant. */
    private fun awaitOurLeave() {
        val deadline = SystemClock.elapsedRealtime() + DeviceSignIn.timeoutMs
        while (SystemClock.elapsedRealtime() < deadline) {
            if (liveKit.participants(room).none { it.optString("identity") == identity }) return
            SystemClock.sleep(POLL_MS)
        }
    }

    /** Busy threads above normal priority, two per core, until [stop]. */
    private class Hogs {
        private val running = AtomicBoolean(false)
        private val threads = mutableListOf<Thread>()

        fun start() {
            running.set(true)
            repeat(Runtime.getRuntime().availableProcessors() * 2) {
                threads += Thread {
                    Process.setThreadPriority(Process.THREAD_PRIORITY_URGENT_DISPLAY)
                    var x = 0L
                    while (running.get()) x = x * 31 + 7
                    if (x == 42L) Log.v(TAG, "unreachable")
                }.apply {
                    isDaemon = true
                    start()
                }
            }
        }

        fun stop() {
            running.set(false)
            threads.forEach { it.join(1_000) }
            threads.clear()
        }
    }

    private companion object {
        const val TAG = "SemaphorePublishLoop"

        val RUNS = InstrumentationRegistry.getArguments().getString("publishLoopRuns")?.toIntOrNull() ?: 100

        /** How long a join's mic has to reach LiveKit; a healthy join takes well under a second. */
        const val MIC_WAIT_MS = 10_000L

        const val POLL_MS = 100L
    }
}
