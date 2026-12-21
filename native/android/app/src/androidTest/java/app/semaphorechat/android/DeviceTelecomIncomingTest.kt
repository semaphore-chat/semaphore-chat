// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.Manifest
import android.accessibilityservice.AccessibilityService
import android.app.BroadcastOptions
import android.app.NotificationManager
import android.content.Context
import android.content.Intent
import android.os.Build
import android.util.Base64
import android.util.Log
import androidx.compose.ui.test.junit4.createEmptyComposeRule
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import androidx.test.runner.lifecycle.ActivityLifecycleCallback
import androidx.test.runner.lifecycle.ActivityLifecycleMonitorRegistry
import androidx.test.runner.lifecycle.Stage
import app.semaphorechat.android.screens.CallStatus
import app.semaphorechat.android.telecom.TelecomRuntime
import java.io.File
import java.net.InetSocketAddress
import java.net.Socket
import java.net.URI
import java.util.concurrent.atomic.AtomicInteger
import kotlinx.coroutines.runBlocking
import org.json.JSONObject
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.unifiedpush.android.connector.INSTANCE_DEFAULT
import org.unifiedpush.android.connector.UnifiedPush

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
class DeviceTelecomIncomingTest {
    @get:Rule
    val compose = createEmptyComposeRule()

    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val context = instrumentation.targetContext
    private val testContext = instrumentation.context
    private val manager = context.getSystemService(NotificationManager::class.java)
    private val fakePackage = testContext.packageName
    private val timeoutMs = DeviceSignIn.timeoutMs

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
        send(Intent(FakeDistributor.ACTION_SET_RESPOND).setPackage(fakePackage).putExtra(FakeDistributor.EXTRA_RESPOND, false))
        shell("input keyevent KEYCODE_WAKEUP")
        context.getSharedPreferences("unifiedpush.connector", Context.MODE_PRIVATE).edit().clear().commit()
        PrefsPushStore(context).clear()
    }

    private fun argument(name: String): String {
        val value = InstrumentationRegistry.getArguments().getString(name)
        assumeTrue("native/scripts/android-device-test.sh passes -e $name", value != null)
        return value!!
    }

    private fun until(what: String, timeout: Long = timeoutMs, condition: () -> Boolean) {
        val deadline = System.nanoTime() + timeout * 1_000_000
        while (!condition()) {
            if (System.nanoTime() >= deadline) throw DeviceUi.timedOut(compose, "timed out waiting for $what")
            Thread.sleep(50)
        }
    }

    private fun shell(command: String): String =
        instrumentation.uiAutomation.executeShellCommand(command).use { fd ->
            android.os.ParcelFileDescriptor.AutoCloseInputStream(fd).readBytes().toString(Charsets.UTF_8)
        }

    private fun connectorToken(): String? =
        context.getSharedPreferences("unifiedpush.connector", Context.MODE_PRIVATE)
            .getString("$INSTANCE_DEFAULT/unifiedpush.connector", null)

    private fun send(intent: Intent) {
        intent.addFlags(Intent.FLAG_INCLUDE_STOPPED_PACKAGES)
        if (Build.VERSION.SDK_INT >= 34) {
            context.sendBroadcast(intent, null, BroadcastOptions.makeBasic().setShareIdentityEnabled(true).toBundle())
        } else {
            context.sendBroadcast(intent)
        }
    }

    private var messages = 0
    private var calls = 0

    private fun laterCall(): Long = System.currentTimeMillis() + 10_000L * ++calls

    private fun control(server: String, name: String, json: String): JSONObject {
        val url = URI(server)
        val body = json.toByteArray(Charsets.UTF_8)
        Socket().use { socket ->
            socket.connect(InetSocketAddress(url.host, url.port), 10_000)
            val head = "POST /__control/$name HTTP/1.1\r\nHost: ${url.host}\r\nContent-Type: application/json\r\n" +
                "Content-Length: ${body.size}\r\nConnection: close\r\n\r\n"
            socket.getOutputStream().apply {
                write(head.toByteArray(Charsets.UTF_8))
                write(body)
                flush()
            }
            val response = socket.getInputStream().readBytes().toString(Charsets.UTF_8)
            assertTrue("the fake server refused $name", response.substringBefore("\r\n").contains(" 200 "))
            val text = response.substringAfter("\r\n\r\n").trim()
            return if (text.startsWith("{")) JSONObject(text) else JSONObject()
        }
    }

    private fun pushCall(server: String, token: String, json: String) {
        val answer = control(server, "push_dm_call", json)
        send(
            Intent("org.unifiedpush.android.connector.MESSAGE")
                .setPackage(context.packageName)
                .putExtra("token", token)
                .putExtra("bytesMessage", Base64.decode(answer.getString("ciphertext"), Base64.URL_SAFE or Base64.NO_PADDING or Base64.NO_WRAP))
                .putExtra("id", "fake-telecom-${++messages}"),
        )
    }

    private fun declines(server: String, key: String): List<Pair<String, String>> {
        val list = control(server, "dm_call_declines", "{}").getJSONArray(key)
        return (0 until list.length()).map { list.getJSONObject(it).let { d -> d.getString("dmGroupId") to d.getString("userId") } }
    }

    private fun session() = checkNotNull(SemaphoreHost.current()) { "no session" }

    /** What `dumpsys telecom` says about our calls: the lines naming the app's call and its state. */
    private fun telecomCalls(): List<String> =
        shell("dumpsys telecom").lines().filter { it.contains("SelfMgd Call") || it.contains(" - SET_") || it.contains(" - DESTROYED") }.takeLast(12)

    /**
     * The state of the app's latest call, from `dumpsys telecom`'s call history (it redacts the
     * address, and a self-managed call is not under the audio manager's lists): the last of the
     * call's own events. Null: no call of ours, or it was disconnected or destroyed.
     */
    private fun ourCallState(@Suppress("UNUSED_PARAMETER") dm: String): String? {
        val lines = shell("dumpsys telecom").lines()
        val start = lines.indexOfLast { it.trim().startsWith("SelfMgd Call") && it.contains("MT - incoming") }
        if (start < 0) return null
        val block = lines.drop(start + 1).takeWhile { !it.trim().startsWith("SelfMgd Call") && !it.trim().startsWith("Call") }
        val events = block.mapNotNull { Regex("""\d\d:\d\d:\d\d\.\d+ - (SET_\w+|DESTROYED)""").find(it)?.groupValues?.get(1) }
        return when (events.lastOrNull()) {
            "SET_RINGING" -> "RINGING"
            "SET_ACTIVE" -> "ACTIVE"
            "SET_ON_HOLD", "SET_HOLD" -> "ON_HOLD"
            else -> null
        }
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

    private fun evidence(label: String) {
        val log = shell("logcat -d -s SemaphoreTelecom:* SemaphoreRing:* SemaphoreCall:* SemaphoreVoice:* Telecom:W")
            .lines().filter { it.isNotBlank() }.takeLast(40)
        Log.i(TAG, "== $label")
        log.forEach { Log.i(TAG, "log: $it") }
    }

    @Test
    fun aHeadsetAnswersAndDeclinesADmCallThroughTelecom() {
        val server = argument("server")
        val dm = argument("dmGroup")
        val priya = argument("author")
        val me = argument("voiceIdentity")
        runBlocking { SemaphoreHost.shutdownForTest() }
        ConnectionService.stop(context)
        until("the previous service stopped") { !ConnectionService.running }
        listOf("core", "secrets", "last-community").forEach { File(context.noBackupFilesDir, it).deleteRecursively() }
        context.getSharedPreferences("unifiedpush.connector", Context.MODE_PRIVATE).edit().clear().commit()
        PrefsPushStore(context).clear()
        manager.cancelAll()
        instrumentation.uiAutomation.grantRuntimePermission(context.packageName, Manifest.permission.RECORD_AUDIO)
        if (Build.VERSION.SDK_INT >= 33) {
            instrumentation.uiAutomation.grantRuntimePermission(context.packageName, Manifest.permission.POST_NOTIFICATIONS)
        }
        shell("appops set ${context.packageName} USE_FULL_SCREEN_INTENT allow")
        send(Intent(FakeDistributor.ACTION_SET_RESPOND).setPackage(fakePackage).putExtra(FakeDistributor.EXTRA_RESPOND, true))
        UnifiedPush.saveDistributor(context, fakePackage)
        // Off by default (#1008): on for this test, before its session is made.
        instrumentation.runOnMainSync { TelecomRuntime.switchForTest(context, on = true) }
        assertTrue("registered with telecom", TelecomRuntime.registered)

        val scenario = ActivityScenario.launch(MainActivity::class.java)
        try {
            DeviceSignIn.signIn(compose, server)
            until("the connector's registration") { connectorToken() != null }
            val token = checkNotNull(connectorToken())
            send(
                Intent(FakeDistributor.ACTION_REGISTER).setPackage(fakePackage)
                    .putExtra(FakeDistributor.EXTRA_TOKEN, token)
                    .putExtra(FakeDistributor.EXTRA_APPLICATION, context.packageName),
            )
            until("the push subscription") { PrefsPushStore(context).acceptedFor(server) }
            until("a telecom controller on the session") { TelecomRuntime.controller != null }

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
            runCatching { scenario.close() }
            manager.cancelAll()
            runBlocking { SemaphoreHost.shutdownForTest() }
            // Off stores false, which counts as offered: take the stored key away.
            instrumentation.runOnMainSync {
                TelecomRuntime.switchForTest(context, on = false)
                TelecomRuntime.forgetForTest(context)
            }
            runCatching { UnifiedPush.unregister(context) }
        }
    }

    companion object {
        private const val TAG = "SemaphoreTelecomTest"
    }
}
