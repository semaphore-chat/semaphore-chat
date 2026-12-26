// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.accessibilityservice.AccessibilityService
import android.app.PendingIntent
import android.os.Handler
import android.os.Looper
import android.os.PowerManager
import android.os.SystemClock
import android.util.Log
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.runner.lifecycle.ActivityLifecycleCallback
import androidx.test.runner.lifecycle.ActivityLifecycleMonitorRegistry
import androidx.test.runner.lifecycle.Stage
import app.semaphorechat.android.screens.CallStatus
import app.semaphorechat.android.telecom.AnswerEvent
import app.semaphorechat.android.telecom.AnswerStep
import app.semaphorechat.android.telecom.Answers
import app.semaphorechat.android.telecom.CoreTelecomPlatform
import app.semaphorechat.android.telecom.TelecomCallSpec
import app.semaphorechat.android.telecom.TelecomCallbacks
import app.semaphorechat.android.telecom.TelecomPlatform
import app.semaphorechat.android.telecom.TelecomRuntime
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicInteger
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.filterNotNull
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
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
                untilRinging(dm)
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
                untilActive(dm = dm)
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
            untilRinging(dm)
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

    /**
     * The button while the ring's own screen is still opening, the main thread held until the answer
     * is recorded and the ring withdrawn: the screen must not close itself under the answer (#1539).
     */
    @Test
    fun aHeadsetAnswerWhileTheRingScreenOpensKeepsTheScreen() {
        val server = argument("server")
        val dm = argument("dmGroup")
        val priya = argument("author")
        val me = argument("voiceIdentity")
        val created = CountDownLatch(1)
        val heldToTheEnd = AtomicBoolean()
        val closedUnderAnswer = AtomicBoolean()
        val hold = ActivityLifecycleCallback { activity, stage ->
            if (activity !is IncomingCallActivity) return@ActivityLifecycleCallback
            if (stage == Stage.CREATED && created.count > 0) {
                created.countDown()
                val end = SystemClock.uptimeMillis() + HOLD_MS
                fun answered() = Answers.answer.value != null && scoped(dm) !in ActiveRings.shown.value
                while (!answered() && SystemClock.uptimeMillis() < end) Thread.sleep(1)
                heldToTheEnd.set(!answered())
            }
            if (stage == Stage.STOPPED && activity.isFinishing && Answers.answer.value != null) closedUnderAnswer.set(true)
        }
        val scenario = prepareSession(server, telecomOn = true)
        try {
            ActivityLifecycleMonitorRegistry.getInstance().addLifecycleCallback(hold)
            val token = checkNotNull(connectorToken())
            instrumentation.uiAutomation.performGlobalAction(AccessibilityService.GLOBAL_ACTION_HOME)
            until("in the background") { !SemaphoreHost.inForeground }
            sleepTheScreen()

            control(server, "dm_call_join", """{"dmGroupId":"$dm","userId":"$priya"}""")
            pushCall(server, token, """{"dmGroupId":"$dm","callerId":"$priya","callerName":"Priya","startedAt":${laterCall()}}""")
            assertTrue("the ring's own screen never opened", created.await(timeoutMs, TimeUnit.MILLISECONDS))
            untilRinging(dm)
            shell("input keyevent KEYCODE_HEADSETHOOK")

            until("joined the DM call") {
                session().voice.call.value?.status == CallStatus.Connected && session().voice.currentRoom() == DmCallRef(dm)
            }
            // Leaving while the answer is still on its way ends it as a failed one.
            untilActive("the answer is over, the call ACTIVE", dm) { Answers.answer.value == null }
            evidence("answered while opening")
            assertFalse("the ring screen closed itself under the answer", closedUnderAnswer.get())
            assertFalse("the answer never came while the main thread was held", heldToTheEnd.get())

            session().voice.leave()
            until("the call ended") { session().voice.call.value == null }
            until("no call left in telecom") { ourCallState(dm) == null }
        } finally {
            ActivityLifecycleMonitorRegistry.getInstance().removeLifecycleCallback(hold)
            cleanupDmCall(server, dm, me, priya)
            endSession(scenario)
        }
    }

    /**
     * Telecom gives up on an answer it hears of too late, and drops the call: we go on without it.
     * The ring's own screen is open, so the answer joins at once and the drop comes after. A slow
     * machine may still turn that round, and nothing here minds; the test below makes the other
     * order certain.
     */
    @Test
    fun aCallTelecomDropsAfterItsAnswerGoesOnWithoutIt() {
        val dm = argument("dmGroup")
        answeredFromAHeadset(onAnswer = { answer -> answer().also { delay(TELECOM_LIMIT_MS + 1_000) } }) {
            goesOnWithoutTelecom(dm)
        }
    }

    /**
     * The same when the drop comes first: the main thread is held from before the app hears of the
     * answer until Telecom has dropped the call, so no screen can say that it is there, and nothing
     * is joined. (Not earlier: the system delivers no button while a screen of ours is opening.)
     */
    @Test
    fun aCallTelecomDropsBeforeItIsJoinedIsStillJoined() {
        val dm = argument("dmGroup")
        val dropped = CountDownLatch(1)
        try {
            answeredFromAHeadset(
                onAnswer = { answer ->
                    val held = CompletableDeferred<Unit>()
                    Handler(Looper.getMainLooper()).post {
                        held.complete(Unit)
                        dropped.await(timeoutMs, TimeUnit.MILLISECONDS)
                    }
                    held.await()
                    answer().also { delay(TELECOM_LIMIT_MS + 1_000) }
                },
                afterPress = {
                    until("the answer waiting for its screen") { Answers.answer.value?.step == AnswerStep.WaitingForScreen }
                    until("Telecom dropped the call") { ourCallState(dm) == null }
                    assertEquals("dropped before the join", AnswerStep.WaitingForScreen, Answers.answer.value?.step)
                    assertEquals("nothing joined yet", null, session().voice.call.value)
                    dropped.countDown()
                },
            ) {
                goesOnWithoutTelecom(dm)
            }
        } finally {
            dropped.countDown()
        }
    }

    /** The joined call of [dm] is one Telecom drops or has dropped: it goes on, and can be muted and hung up. */
    private fun goesOnWithoutTelecom(dm: String) {
        until("Telecom dropped the call") { ourCallState(dm) == null }
        until("the app let go of it") { checkNotNull(TelecomRuntime.controller).let { it.tracked.value.isEmpty() && it.audio.isEmpty() } }
        evidence("dropped by telecom")

        assertEquals("the call goes on", CallStatus.Connected, session().voice.call.value?.status)
        assertTrue("the call service", CallService.running)
        assertNotNull("the call notification", callNotification())
        // Mute, unmute and hang up, each on the call notification.
        tapCallAction(R.string.call_mute)
        until("mute works") { session().voice.call.value?.muted == true }
        tapCallAction(R.string.call_unmute)
        until("unmute works") { session().voice.call.value?.muted == false }
        @Suppress("DEPRECATION")
        val hangUp = callNotification()?.extras?.getParcelable<PendingIntent>("android.hangUpIntent")
        checkNotNull(hangUp) { "no hang-up on the call notification" }.send()
        until("the call ended") { session().voice.call.value == null }
        until("the call service stopped") { !CallService.running }
        until("the call notification is gone") { callNotification() == null }
    }

    /** Presses the call notification's [label] once it is there. */
    private fun tapCallAction(label: Int) {
        val title = context.getString(label)
        fun action() = callNotification()?.actions?.firstOrNull { it.title?.toString() == title }
        until("$title on the call notification") { action() != null }
        checkNotNull(action()).actionIntent.send()
    }

    /**
     * A ring answered with the headset button once its own screen is open (the system opens none
     * while Telecom waits for us), [onAnswer] standing between Telecom and the app's answer.
     * [afterPress] runs before the join is waited for and [connected] after it.
     */
    private fun answeredFromAHeadset(
        onAnswer: suspend (suspend () -> Boolean) -> Boolean,
        afterPress: () -> Unit = {},
        connected: () -> Unit,
    ) {
        val server = argument("server")
        val dm = argument("dmGroup")
        val priya = argument("author")
        val me = argument("voiceIdentity")
        val scenario = prepareSession(server, telecomOn = true) { app ->
            val real = CoreTelecomPlatform(app, TelecomRuntime.scope)
            object : TelecomPlatform by real {
                override suspend fun add(call: TelecomCallSpec, callbacks: TelecomCallbacks) = real.add(
                    call,
                    object : TelecomCallbacks by callbacks {
                        override suspend fun onAnswer(video: Boolean): Boolean = onAnswer { callbacks.onAnswer(video) }
                    },
                )
            }
        }
        try {
            val token = checkNotNull(connectorToken())
            instrumentation.uiAutomation.performGlobalAction(AccessibilityService.GLOBAL_ACTION_HOME)
            until("in the background") { !SemaphoreHost.inForeground }
            sleepTheScreen()
            val screensBefore = callScreens.get()
            control(server, "dm_call_join", """{"dmGroupId":"$dm","userId":"$priya"}""")
            pushCall(server, token, """{"dmGroupId":"$dm","callerId":"$priya","callerName":"Priya","startedAt":${laterCall()}}""")
            untilRinging(dm)
            untilScreen("the ring's own screen") { callScreens.get() > screensBefore }
            shell("input keyevent KEYCODE_HEADSETHOOK")
            afterPress()
            until("joined the DM call") {
                session().voice.call.value?.status == CallStatus.Connected && session().voice.currentRoom() == DmCallRef(dm)
            }
            connected()
        } finally {
            cleanupDmCall(server, dm, me, priya)
            endSession(scenario)
        }
    }

    /** An answer whose join fails must not leave the call up in Telecom (#1570). */
    @Test
    fun anAnsweredCallThatFailsToJoinLeavesTelecom() {
        val server = argument("server")
        val dm = argument("dmGroup")
        val priya = argument("author")
        val me = argument("voiceIdentity")
        val failed = AtomicBoolean()
        var watch: Job? = null
        val scenario = prepareSession(server, telecomOn = true)
        try {
            val token = checkNotNull(connectorToken())
            instrumentation.uiAutomation.performGlobalAction(AccessibilityService.GLOBAL_ACTION_HOME)
            until("in the background") { !SemaphoreHost.inForeground }
            sleepTheScreen()

            control(server, "dm_call_join", """{"dmGroupId":"$dm","userId":"$priya"}""")
            pushCall(server, token, """{"dmGroupId":"$dm","callerId":"$priya","callerName":"Priya","startedAt":${laterCall()}}""")
            untilRinging(dm)
            // The join takes far longer than this: the answer hears it failed while it is on its way.
            watch = CoroutineScope(Dispatchers.Default).launch {
                val joining = Answers.answer.filterNotNull().first { it.step is AnswerStep.Joining }
                Answers.driver?.send(AnswerEvent.JoinEnded(joining.ring, AnsweredJoin.Failed))
                failed.set(true)
            }
            shell("input keyevent KEYCODE_HEADSETHOOK")

            until("the join failed") { failed.get() && Answers.answer.value == null }
            until("no call left in telecom") { ourCallState(dm) == null }
            until("no call in the app") { session().voice.call.value == null }
            evidence("answered, then failed")
        } finally {
            watch?.cancel()
            cleanupDmCall(server, dm, me, priya)
            endSession(scenario)
        }
    }

    /**
     * Turns the screen off and waits for it to stay off: a ring on a lit screen is a heads-up
     * notification, and no screen opens.
     */
    private fun sleepTheScreen() {
        val power = context.getSystemService(PowerManager::class.java)
        var offSince = 0L
        until("the screen stays off", timeout = 20_000) {
            if (power.isInteractive) {
                offSince = 0L
                shell("input keyevent KEYCODE_SLEEP")
                false
            } else {
                if (offSince == 0L) offSince = SystemClock.uptimeMillis()
                SystemClock.uptimeMillis() - offSince >= 1_000
            }
        }
    }

    companion object {
        private const val HOLD_MS = 3_000L

        /** How long Telecom waits for an answer to return. */
        private const val TELECOM_LIMIT_MS = 5_000L
        private const val TAG = DeviceTelecom.TAG
    }
}
