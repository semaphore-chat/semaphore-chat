// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.accessibilityservice.AccessibilityService
import android.util.Log
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.runner.lifecycle.ActivityLifecycleCallback
import androidx.test.runner.lifecycle.ActivityLifecycleMonitorRegistry
import androidx.test.runner.lifecycle.Stage
import app.semaphorechat.android.screens.CallStatus
import java.util.concurrent.atomic.AtomicInteger
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith

/**
 * DM calls through Android's call system (#1008, incoming), on the emulator, against the fake server
 * and the real LiveKit stack of native/scripts/android-device-test.sh:
 *
 * 1. a ring push in the background, screen off, is a call in `dumpsys telecom`, RINGING;
 * 2. a headset button press (`KEYCODE_HEADSETHOOK`, which Telecom turns into an answer) opens the
 *    "Answering" screen over the lock screen, which joins the call: the call service runs with the
 *    microphone type and the DM's room is connected; the Telecom call is ACTIVE;
 * 3. leaving the call ends the Telecom call;
 * 4. a headset long-press on a new ring declines it: the server hears the decline and Telecom's
 *    call is gone.
 *
 * Evidence goes to the log under `SemaphoreTelecomTest`, which android-device-test.sh prints.
 */
@RunWith(AndroidJUnit4::class)
class DeviceTelecomIncomingTest : DeviceTelecom() {
    /**
     * How often the call screen came up. Counted as it happens: it closes as soon as the call is
     * joined, a tenth of a second after it opened, so a look at what is on screen now can miss it.
     */
    private val callScreens = AtomicInteger()
    private val countCallScreens = ActivityLifecycleCallback { activity, stage ->
        if (activity is IncomingCallActivity && stage == Stage.RESUMED) callScreens.incrementAndGet()
    }

    @Before
    fun initNativeLib() {
        NativeLib.init(context)
        ActivityLifecycleMonitorRegistry.getInstance().addLifecycleCallback(countCallScreens)
    }

    @After
    fun leaveNothingBehind() {
        ActivityLifecycleMonitorRegistry.getInstance().removeLifecycleCallback(countCallScreens)
        resetAfterTest()
    }

    /**
     * [until], for a screen the system opens by itself: it does that only while the phone is asleep
     * or locked, so a timeout says which it was, and what the app did last.
     */
    private fun untilScreen(what: String, condition: () -> Boolean) {
        try {
            until(what, condition = condition)
        } catch (timedOut: AssertionError) {
            val power = shell("dumpsys power").lines().filter { "mWakefulness=" in it }.take(1)
            val keyguard = shell("dumpsys window").lines().filter { "mShowingDream" in it || "isKeyguardShowing" in it || "KeyguardShowing=" in it }.take(3)
            val log = shell("logcat -d -v time -s SemaphoreTelecom:* SemaphoreRing:*").lines().filter { it.isNotBlank() }.takeLast(12)
            val state = (power + keyguard).joinToString("; ") { it.trim() }
            throw AssertionError("${timedOut.message}\nphone: $state\n${log.joinToString("\n")}", timedOut)
        }
    }

    @Test
    fun aHeadsetAnswersAndDeclinesADmCallThroughTelecom() {
        val server = argument("server")
        val dm = argument("dmGroup")
        val priya = argument("author")
        val me = argument("voiceIdentity")
        val scenario = prepareSession(server, telecomOn = true)
        try {
            val token = checkNotNull(connectorToken())

            // Both orders of a headset answer against the ring's own full-screen screen: (a) it
            // opened first (the usual case with the screen off), (b) the button comes at once.
            for (screenFirst in listOf(true, false)) {
                val order = if (screenFirst) "ring screen open first" else "answer at once"
                // Background, screen off.
                instrumentation.uiAutomation.performGlobalAction(AccessibilityService.GLOBAL_ACTION_HOME)
                until("in the background") { !SemaphoreHost.inForeground }
                shell("input keyevent KEYCODE_SLEEP")

                val screensBefore = callScreens.get()

                // 1. A ring: our call is RINGING in Telecom.
                control(server, "dm_call_join", """{"dmGroupId":"$dm","userId":"$priya"}""")
                pushCall(server, token, """{"dmGroupId":"$dm","callerId":"$priya","callerName":"Priya","startedAt":${laterCall()}}""")
                until("our call RINGING in dumpsys telecom") { ourCallState(dm) == "RINGING" }
                Log.i(TAG, "[$order] dumpsys telecom, ringing: ${telecomCalls().joinToString(" | ") { it.trim() }}")
                until("the ring service") { dm in RingService.holding() }
                if (screenFirst) {
                    untilScreen("the ring's own screen") { callScreens.get() > screensBefore }
                    Log.i(TAG, "[$order] the ring's full-screen screen is resumed")
                }
                shell("dumpsys power").lines().filter { it.contains("mWakefulness=") }.take(1).forEach { Log.i(TAG, "[$order] power: ${it.trim()}") }
                evidence("$order: ringing")

                // 2. The headset button answers: the Answering screen joins.
                shell("input keyevent KEYCODE_HEADSETHOOK")
                untilScreen("the answering screen") { callScreens.get() > screensBefore }
                until("joined the DM call") {
                    session().voice.call.value?.status == CallStatus.Connected && session().voice.currentRoom() == DmCallRef(dm)
                }
                until("the call service") { CallService.running }
                val services = shell("dumpsys activity services ${context.packageName}/.CallService")
                Log.i(TAG, "[$order] call service: ${services.lines().filter { it.contains("foregroundServiceType") || it.contains("isForeground") }.joinToString(" | ") { it.trim() }}")
                until("our call ACTIVE in dumpsys telecom") { ourCallState(dm) == "ACTIVE" }
                evidence("$order: answered")

                // 3. Leaving ends the Telecom call.
                session().voice.leave()
                until("the call ended") { session().voice.call.value == null }
                control(server, "dm_call_leave", """{"dmGroupId":"$dm","userId":"$me"}""")
                control(server, "dm_call_leave", """{"dmGroupId":"$dm","userId":"$priya"}""")
                until("no call left in telecom") { ourCallState(dm) == null }
                evidence("$order: left")
            }

            // 4. A long press of the headset button declines a ring.
            control(server, "dm_call_join", """{"dmGroupId":"$dm","userId":"$priya"}""")
            pushCall(server, token, """{"dmGroupId":"$dm","callerId":"$priya","callerName":"Priya","startedAt":${laterCall()}}""")
            until("a second ring RINGING") { ourCallState(dm) == "RINGING" }
            shell("input keyevent --longpress KEYCODE_HEADSETHOOK")
            until("the server heard the decline") {
                (dm to me) in declines(server, "declines") || (dm to me) in declines(server, "byToken")
            }
            until("the declined call is gone from telecom") { ourCallState(dm) == null || ourCallState(dm) == "DISCONNECTED" }
            assertEquals("no call joined", null, session().voice.call.value)
            evidence("declined")
        } catch (failed: Throwable) {
            Log.i(TAG, "FAILED: ${failed.message?.lineSequence()?.firstOrNull()}")
            Log.i(TAG, "dumpsys telecom at failure: ${telecomCalls().joinToString(" | ") { it.trim() }}")
            evidence("failure")
            shell("dumpsys activity activities").lines().filter { it.contains("topResumedActivity") || it.contains("mResumedActivity") || it.contains("IncomingCallActivity") }.take(8)
                .forEach { Log.i(TAG, "activities: ${it.trim()}") }
            shell("logcat -d -s ActivityTaskManager:* WindowManager:W ActivityManager:W").lines().filter { it.contains("IncomingCall") || it.contains("ackground") }.takeLast(15).map { it.take(250) }
                .forEach { Log.i(TAG, "atm: $it") }
            shell("logcat -d").lines().filter { it.contains("FSI") || it.contains("ullScreen") || it.contains("full screen") || it.contains("full-screen") || it.contains("NotificationInterruptStateProvider") }.takeLast(15)
                .forEach { Log.i(TAG, "fsi: ${it.take(300)}") }
            shell("dumpsys notification --noredact").lines().filter { it.contains("importance") && it.contains("incoming_calls") || it.contains("fullScreenIntent") }.take(6)
                .forEach { Log.i(TAG, "notif: ${it.trim().take(300)}") }
            shell("dumpsys power").lines().filter { it.contains("mWakefulness=") || it.contains("Display Power") }.take(3).forEach { Log.i(TAG, "power: ${it.trim()}") }
            shell("dumpsys notification --noredact").lines().filter { it.contains("call:") || it.contains("answering:") }.take(6).forEach { Log.i(TAG, "notif: ${it.trim()}") }
            throw failed
        } finally {
            // A caller still in the call on the fake server would not ring again in the next test.
            cleanupDmCall(server, dm, me, priya)
            endSession(scenario)
        }
    }

    companion object {
        private const val TAG = DeviceTelecom.TAG
    }
}
