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
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import app.semaphorechat.android.voice.LiveKitRoomGateway
import java.util.Base64
import java.util.concurrent.atomic.AtomicBoolean
import javax.crypto.Mac
import javax.crypto.spec.SecretKeySpec
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith

/**
 * A call's first mic on a new audio device module must not abort the app (#1044, #1262).
 *
 * With LiveKit's mic prewarm, WebRTC's `AudioRecordJavaThread` runs before native `InitRecording`
 * and starts delivering once the Java `initRecording` has begun; native code stores
 * `frames_per_buffer_` only after that call returns. A buffer delivered in between, on a module
 * whose `frames_per_buffer_` is still 0, is empty, and WebRTC aborts on the record thread
 * (`span:521 ... index out of range`). The app turns prewarm off (`liveKitAudioOptions`).
 *
 * Each of [RUNS] rounds makes a new [LiveKitRoomGateway] (so a new audio device module), joins the
 * LiveKit stack's room, turns the mic on and waits for its frames to reach the mic processor,
 * then leaves and releases the room. While the mic starts, busy threads above normal priority
 * starve WebRTC's worker thread, as a loaded emulator does, and the record thread, at audio
 * priority, keeps running: that widens the window. A native abort ends the instrumentation ("Process
 * crashed"), which fails the run.
 *
 * It is a stress loop, not a reproduction: with prewarm on, 60 rounds on a 4-core local emulator
 * never crashed (CI's loaded runners hit the race in the voice tests). So the default run skips
 * it; run it with `audioInitRace=true`:
 *
 * ```
 * ANDROID_TEST_CLASS=app.semaphorechat.android.DeviceAudioInitRaceTest \
 *   ANDROID_TEST_ARGS="audioInitRace=true" native/scripts/android-device-test.sh
 * ```
 *
 * `audioInitRaceRuns=<n>` changes the number of rounds.
 */
@RunWith(AndroidJUnit4::class)
class DeviceAudioInitRaceTest {
    private val context: Context = InstrumentationRegistry.getInstrumentation().targetContext
    private val arguments = InstrumentationRegistry.getArguments()

    @Before
    fun noSession() {
        // No session's own room alongside the ones this makes.
        runBlocking { SemaphoreHost.shutdownForTest() }
    }

    @Test
    fun aNewRoomsFirstMicSurvivesAStarvedWorkerThread() {
        assumeTrue("a stress loop: run with ANDROID_TEST_ARGS=\"audioInitRace=true\"", arguments.getString("audioInitRace") == "true")
        val url = arguments.getString("livekitUrl").orEmpty()
        val key = arguments.getString("livekitKey").orEmpty()
        val secret = arguments.getString("livekitSecret").orEmpty()
        val room = arguments.getString("voiceChannel").orEmpty()
        assumeTrue(
            "native/scripts/android-device-test.sh passes the LiveKit stack",
            url.isNotEmpty() && key.isNotEmpty() && secret.isNotEmpty() && room.isNotEmpty(),
        )
        val started = SystemClock.elapsedRealtime()
        var reached = 0
        repeat(RUNS) { run ->
            val gateway = LiveKitRoomGateway(context)
            val hogs = Hogs()
            try {
                runBlocking { gateway.connect(url, token(key, secret, room, "audio-init-race-$run")) }
                hogs.start()
                runBlocking { gateway.setMicrophoneEnabled(true) }
                val deadline = SystemClock.elapsedRealtime() + MIC_WAIT_MS
                while (gateway.micState() == null && SystemClock.elapsedRealtime() < deadline) {
                    SystemClock.sleep(POLL_MS)
                }
                if (gateway.micState() != null) reached++
            } finally {
                hogs.stop()
                runCatching { gateway.disconnect() }
                gateway.release()
            }
        }
        Log.i(TAG, "$reached of $RUNS new rooms' mics delivered frames in ${SystemClock.elapsedRealtime() - started} ms; the app is still running")
        // The mic must really have started in most rounds, or the loop proves nothing.
        assertTrue("the mic delivered frames in only $reached of $RUNS rounds", reached >= RUNS / 2)
    }

    /** Busy threads above normal priority, two per core, until [stop]. */
    private class Hogs {
        private val running = AtomicBoolean(false)
        private val threads = mutableListOf<Thread>()

        fun start() {
            running.set(true)
            repeat(Runtime.getRuntime().availableProcessors() * 2) {
                threads += Thread {
                    // Above WebRTC's worker thread, below its record thread (URGENT_AUDIO).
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

    /** A LiveKit join token for [identity] in [room], signed with the stack's key. */
    private fun token(key: String, secret: String, room: String, identity: String): String {
        val now = System.currentTimeMillis() / 1000
        val header = base64("""{"alg":"HS256","typ":"JWT"}""")
        val claims = base64(
            """{"iss":"$key","sub":"$identity","nbf":${now - 10},"exp":${now + 300},""" +
                """"video":{"room":"$room","roomJoin":true,"canPublish":true,"canSubscribe":true}}""",
        )
        val mac = Mac.getInstance("HmacSHA256").apply { init(SecretKeySpec(secret.toByteArray(), "HmacSHA256")) }
        val signature = Base64.getUrlEncoder().withoutPadding().encodeToString(mac.doFinal("$header.$claims".toByteArray()))
        return "$header.$claims.$signature"
    }

    private fun base64(text: String): String =
        Base64.getUrlEncoder().withoutPadding().encodeToString(text.toByteArray())

    private companion object {
        const val TAG = "SemaphoreAudioInitRace"

        val RUNS = InstrumentationRegistry.getArguments().getString("audioInitRaceRuns")?.toIntOrNull() ?: 20

        /** How long a new room's mic has to deliver its first frames. */
        const val MIC_WAIT_MS = 10_000L

        const val POLL_MS = 20L
    }
}
