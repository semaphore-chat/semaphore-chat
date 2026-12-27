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
import android.app.KeyguardManager
import android.app.Notification
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.os.Build
import android.os.PowerManager
import android.util.Base64
import android.util.Log
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.performClick
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import androidx.test.runner.lifecycle.ActivityLifecycleMonitorRegistry
import androidx.test.runner.lifecycle.Stage
import app.semaphorechat.android.fakecontrol.fakeControl
import app.semaphorechat.android.kit.voice.IncomingCallText
import app.semaphorechat.android.screens.CallStatus
import app.semaphorechat.android.screens.DmCallText
import app.semaphorechat.android.screens.Route
import java.io.File
import kotlinx.coroutines.runBlocking
import org.json.JSONObject
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.unifiedpush.android.connector.INSTANCE_DEFAULT
import org.unifiedpush.android.connector.UnifiedPush

/**
 * DM calls on the emulator, against the fake server and the real LiveKit stack of
 * native/scripts/android-device-test.sh, with push delivered through the fake distributor (as
 * DevicePushTest does):
 *
 * 1. a socket ring in the foreground shows in the DM's prompt, and Decline reaches the server;
 * 2. the DM header's call button joins the DM's call in LiveKit and opens the call screen;
 * 3. in the background a ring push is the call notification (call style, full-screen ring, the
 *    ringing channel), and its Answer joins the call; from a locked phone too, with the screen off
 *    again before the server says the call is still on;
 * 4. with no core running (the process the push would start), the ring is posted from the
 *    payload alone and its Decline reaches the server with the push's decline token; an Answer
 *    tapped there after the caller hung up opens the DM, says so and joins nothing;
 * 5. a cancel push for a call that ended leaves "Missed call";
 * 6. with the full-screen intent permission denied (Android 14's rule), the ring still posts; the
 *    log says whether it kept the call style (`SemaphoreDmCall`).
 *
 * The test runs in the app's process, so "killed" is a shut-down core, not a dead process.
 */
@OptIn(ExperimentalTestApi::class)
@RunWith(AndroidJUnit4::class)
class DeviceDmCallTest {
    @get:Rule
    val compose = deviceComposeRule()

    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val context = instrumentation.targetContext
    private val testContext = instrumentation.context
    private val manager = context.getSystemService(NotificationManager::class.java)
    private val fakePackage = testContext.packageName
    private val timeoutMs = DeviceSignIn.timeoutMs

    @Before
    fun initNativeLib() {
        NativeLib.init(context)
    }

    @After
    fun leaveNothingBehind() {
        setRespond(false)
        wakeAndUnlock()
        shell("appops set ${context.packageName} USE_FULL_SCREEN_INTENT allow")
        context.getSharedPreferences("unifiedpush.connector", Context.MODE_PRIVATE).edit().clear().commit()
        PrefsPushStore(context).clear()
    }

    private fun argument(name: String): String {
        val value = InstrumentationRegistry.getArguments().getString(name)
        assumeTrue("native/scripts/android-device-test.sh passes -e $name", value != null)
        return value!!
    }

    /**
     * Waits for something the app's screens drive (an Answer the screen carries out, a join a button
     * started). The compose rule's clock moves only while the test waits through it, so this pumps
     * frames; [until] would leave the composition still.
     */
    private fun untilShown(what: String, condition: () -> Boolean) {
        try {
            compose.waitUntil(timeoutMs) { condition() }
        } catch (timeout: androidx.compose.ui.test.ComposeTimeoutException) {
            throw DeviceUi.timedOut(compose, "timed out waiting for $what", timeout)
        }
    }

    private fun until(what: String, timeout: Long = timeoutMs, condition: () -> Boolean) {
        val deadline = System.nanoTime() + timeout * 1_000_000
        while (!condition()) {
            if (System.nanoTime() >= deadline) throw DeviceUi.timedOut(compose, "timed out waiting for $what")
            Thread.sleep(50)
        }
    }

    /**
     * After an Answer tapped with the app off screen: waits for the activity to start, without
     * pumping frames. The compose rule runs the app's effects even while its activity is stopped (a
     * phone's recomposer is paused then), so a frame pumped too early joins the call before the app
     * counts as on screen, and the call gets no service.
     */
    private fun untilOnScreen() = until("the app on screen") { SemaphoreHost.inForeground }

    private fun shell(command: String): String =
        instrumentation.uiAutomation.executeShellCommand(command).use { fd ->
            android.os.ParcelFileDescriptor.AutoCloseInputStream(fd).readBytes().toString(Charsets.UTF_8)
        }

    private fun setRespond(respond: Boolean) {
        send(Intent(FakeDistributor.ACTION_SET_RESPOND).setPackage(fakePackage).putExtra(FakeDistributor.EXTRA_RESPOND, respond))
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

    private fun deliver(token: String, ciphertext: ByteArray) {
        send(
            Intent("org.unifiedpush.android.connector.MESSAGE")
                .setPackage(context.packageName)
                .putExtra("token", token)
                .putExtra("bytesMessage", ciphertext)
                .putExtra("id", "fake-call-${++messages}"),
        )
    }

    private fun control(server: String, name: String, json: String): JSONObject {
        val text = fakeControl(server, name, json).trim()
        return if (text.startsWith("{")) JSONObject(text) else JSONObject()
    }

    /** Pushes a DM call payload the fake server builds and encrypts, through the fake distributor. */
    private var calls = 0

    /**
     * When the next call of the test started, on the fake server's clock (the host's): each call is
     * later than the last, as a caller's second call is. Core drops a ring push for a call it just
     * stopped, and tells that call's late push from a new call by its expiry.
     */
    private fun laterCall(): Long = System.currentTimeMillis() + 10_000L * ++calls

    private fun pushCall(server: String, token: String, json: String): JSONObject {
        val answer = control(server, "push_dm_call", json)
        deliver(token, Base64.decode(answer.getString("ciphertext"), Base64.URL_SAFE or Base64.NO_PADDING or Base64.NO_WRAP))
        return answer
    }

    private fun declines(server: String, key: String): List<Pair<String, String>> {
        val list = control(server, "dm_call_declines", "{}").getJSONArray(key)
        return (0 until list.length()).map { list.getJSONObject(it).let { d -> d.getString("dmGroupId") to d.getString("userId") } }
    }

    private fun posted(tag: String) = manager.activeNotifications.firstOrNull { it.tag == tag }?.notification

    private fun action(notification: Notification, extra: String, label: String): PendingIntent {
        @Suppress("DEPRECATION")
        val fromStyle = notification.extras.getParcelable<PendingIntent>(extra)
        return fromStyle ?: checkNotNull(notification.actions?.firstOrNull { it.title.toString() == label }?.actionIntent) {
            "no $label action"
        }
    }

    /**
     * Sends a notification action as the system would on a tap. The app is in the background, so
     * an activity start is opted in to the sender's privileges (the instrumented process has them,
     * as the system UI does for a real tap).
     */
    private fun tap(intent: PendingIntent) {
        if (Build.VERSION.SDK_INT >= 34) {
            val options = android.app.ActivityOptions.makeBasic()
                .setPendingIntentBackgroundActivityStartMode(android.app.ActivityOptions.MODE_BACKGROUND_ACTIVITY_START_ALLOWED)
            intent.send(context, 0, null, null, null, null, options.toBundle())
        } else {
            intent.send()
        }
    }

    private fun session() = checkNotNull(SemaphoreHost.current()) { "no session" }

    private fun activitiesIn(stage: Stage): Int {
        var count = 0
        instrumentation.runOnMainSync { count = ActivityLifecycleMonitorRegistry.getInstance().getActivitiesInStage(stage).size }
        return count
    }

    /**
     * Leaves the call, then tells the fake server I left, as LiveKit's `participant_left` webhook
     * does on a real server (a DM call has no presence leave of its own).
     */
    private fun leaveCall(server: String, dm: String, me: String) {
        session().voice.leave()
        until("the call ended") { session().voice.call.value == null }
        control(server, "dm_call_leave", """{"dmGroupId":"$dm","userId":"$me"}""")
    }

    /**
     * 3b. Locked, screen off: Answer on the full-screen ring, and the screen goes off again while the
     * server is still being asked whether the call is on. The call service, up from the press, keeps
     * core connected, and the call is joined under it.
     */
    private fun answersFromALockedPhoneOverASlowNetwork(server: String, token: String, dm: String, me: String, priya: String) {
        val power = context.getSystemService(PowerManager::class.java)
        val keyguard = context.getSystemService(KeyguardManager::class.java)
        instrumentation.uiAutomation.performGlobalAction(AccessibilityService.GLOBAL_ACTION_HOME)
        until("in the background again") { !SemaphoreHost.inForeground }
        until("the last call's service gone") { !CallService.running }
        // The emulator may come with no lock screen at all.
        val lockScreenOff = shell("locksettings get-disabled").trim() == "true"
        if (lockScreenOff) shell("locksettings set-disabled false")
        Log.i(TAG, "lock screen disabled on this device: $lockScreenOff")
        try {
            until("the screen off") { (!power.isInteractive).also { off -> if (!off) shell("input keyevent KEYCODE_SLEEP") } }
            until("the phone locked") { keyguard.isKeyguardLocked }
            answerWithTheScreenOffAgain(server, token, dm, priya, keyguard)
        } finally {
            control(server, "hold_route", """{"operationId":"$PRESENCE_READ","on":false}""")
            session().voice.answerCheckMs = ANSWER_CHECK_MS
            wakeAndUnlock()
            if (lockScreenOff) shell("locksettings set-disabled true")
        }
        until("unlocked") { power.isInteractive && !keyguard.isKeyguardLocked }
        leaveCall(server, dm, me)
        control(server, "dm_call_leave", """{"dmGroupId":"$dm","userId":"$priya"}""")
    }

    private fun wakeAndUnlock() {
        shell("input keyevent KEYCODE_WAKEUP")
        shell("wm dismiss-keyguard")
    }

    private fun answerWithTheScreenOffAgain(server: String, token: String, dm: String, priya: String, keyguard: KeyguardManager) {
        control(server, "dm_call_join", """{"dmGroupId":"$dm","userId":"$priya"}""")
        pushCall(server, token, """{"dmGroupId":"$dm","callerId":"$priya","callerName":"Priya","startedAt":${laterCall()}}""")
        val answer = hasText(IncomingCallText.ANSWER) and hasClickAction()
        DeviceUi.waitUntilAtLeastOneExists(compose, answer, timeoutMs)
        assertTrue("the ring is over the lock screen", keyguard.isKeyguardLocked)
        // The server answers when this test says so; the app must not give up on it first.
        session().voice.answerCheckMs = HELD_ANSWER_MS
        control(server, "hold_route", """{"operationId":"$PRESENCE_READ"}""")
        compose.onNode(answer).whenStill(compose).performClick()
        untilOnScreen()
        untilShown("connecting, with the call service up") {
            CallService.running && session().voice.call.value?.status == CallStatus.Connecting
        }
        shell("input keyevent KEYCODE_SLEEP")
        until("off screen") { !SemaphoreHost.inForeground }
        assertTrue("the server has not answered yet", session().voice.currentRoom() == null)
        assertTrue("the service runs", CallService.running)
        assertFalse("and is all that keeps core connected", ConnectionService.running)
        control(server, "hold_route", """{"operationId":"$PRESENCE_READ","on":false}""")
        until("joined with the screen off") {
            session().voice.call.value?.status == CallStatus.Connected && session().voice.currentRoom() == DmCallRef(dm)
        }
        assertFalse("still off screen", SemaphoreHost.inForeground)
        assertTrue("under its service", CallService.running)
        assertFalse("which has the microphone", CallService.micDowngraded.value)
        val service = shell("dumpsys activity services ${context.packageName}/.CallService")
        Log.i(TAG, "answered from the lock screen: ${service.lines().filter { "isForeground" in it }.joinToString(" | ") { it.trim() }}")
        assertTrue("in the foreground", "isForeground=true" in service)
    }

    @Test
    fun ringsAnswersDeclinesAndMissesADmCall() {
        val server = argument("server")
        val dm = argument("dmGroup")
        val priya = argument("author")
        val me = argument("voiceIdentity")
        runBlocking { SemaphoreHost.shutdownForTest() }
        ConnectionService.stop(context)
        until("the previous service stopped") { !ConnectionService.running }
        listOf("core", "secrets", "e2ee-secrets", "last-community").forEach { File(context.noBackupFilesDir, it).deleteRecursively() }
        context.getSharedPreferences("unifiedpush.connector", Context.MODE_PRIVATE).edit().clear().commit()
        PrefsPushStore(context).clear()
        manager.cancelAll()
        if (Build.VERSION.SDK_INT >= 33) {
            instrumentation.uiAutomation.grantRuntimePermission(context.packageName, Manifest.permission.POST_NOTIFICATIONS)
        }
        shell("appops set ${context.packageName} USE_FULL_SCREEN_INTENT allow")
        setRespond(true)
        UnifiedPush.saveDistributor(context, fakePackage)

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

            // 1. The DM, and a socket ring while it is on screen: the prompt, then Decline.
            instrumentation.runOnMainSync { session().model.openDm(dm) }
            DeviceUi.waitUntilAtLeastOneExists(compose, hasContentDescription(DmCallText.VOICE), timeoutMs)
            control(server, "dm_call_join", """{"dmGroupId":"$dm","userId":"$priya"}""")
            DeviceUi.waitUntilAtLeastOneExists(compose, hasText(IncomingCallText.DECLINE) and hasClickAction(), timeoutMs)
            assertTrue("in the app: no call notification", posted(scoped(IncomingCallNotification.tag(dm))) == null)
            compose.onNode(hasText(IncomingCallText.DECLINE) and hasClickAction()).whenStill(compose).performClick()
            compose.waitForIdle()
            until("the server heard the decline") { (dm to me) in declines(server, "declines") }
            until("the ring stopped") { session().incoming.ring.value == null }
            control(server, "dm_call_leave", """{"dmGroupId":"$dm","userId":"$priya"}""")

            // 2. The header's call button: the DM's call in LiveKit, on its own screen.
            compose.onNode(hasContentDescription(DmCallText.VOICE)).whenStill(compose).performClick()
            untilShown("connected to the DM call") {
                session().voice.call.value?.status == CallStatus.Connected && session().voice.currentRoom() == DmCallRef(dm)
            }
            untilShown("the call screen") { session().model.navigator.top == Route.DmCall(dm) }
            DeviceUi.waitUntilAtLeastOneExists(compose, hasText("Calling", substring = true), timeoutMs)
            leaveCall(server, dm, me)

            // 3. In the background, a ring push is the call notification; Answer joins.
            instrumentation.uiAutomation.performGlobalAction(AccessibilityService.GLOBAL_ACTION_HOME)
            until("in the background") { !SemaphoreHost.inForeground }
            control(server, "dm_call_join", """{"dmGroupId":"$dm","userId":"$priya"}""")
            pushCall(server, token, """{"dmGroupId":"$dm","callerId":"$priya","callerName":"Priya","startedAt":${laterCall()}}""")
            until("the call notification") { posted(scoped(IncomingCallNotification.tag(dm))) != null }
            val ringing = checkNotNull(posted(scoped(IncomingCallNotification.tag(dm))))
            assertTrue("call style", IncomingCallNotification.isCallStyle(ringing))
            assertEquals(NotifyChannels.INCOMING_CALLS, ringing.channelId)
            assertEquals(Notification.CATEGORY_CALL, ringing.category)
            assertNotNull("the full-screen ring", ringing.fullScreenIntent)
            tap(action(ringing, Notification.EXTRA_ANSWER_INTENT, "Answer"))
            untilOnScreen()
            untilShown("answered into the DM call") {
                session().voice.call.value?.status == CallStatus.Connected && session().voice.currentRoom() == DmCallRef(dm)
            }
            until("the ring stopped") { posted(scoped(IncomingCallNotification.tag(dm))) == null }
            assertTrue("under its service", CallService.running)
            leaveCall(server, dm, me)
            control(server, "dm_call_leave", """{"dmGroupId":"$dm","userId":"$priya"}""")

            answersFromALockedPhoneOverASlowNetwork(server, token, dm, me, priya)

            // 4. No core running: the ring from the payload alone; Decline with the push's token.
            runCatching { scenario.close() }
            instrumentation.runOnMainSync {
                val registry = ActivityLifecycleMonitorRegistry.getInstance()
                listOf(Stage.RESUMED, Stage.PAUSED, Stage.STARTED, Stage.STOPPED, Stage.CREATED)
                    .flatMap { registry.getActivitiesInStage(it) }
                    .forEach { it.finish() }
            }
            until("every activity gone") {
                listOf(Stage.RESUMED, Stage.PAUSED, Stage.STARTED, Stage.STOPPED, Stage.CREATED).sumOf(::activitiesIn) == 0
            }
            runBlocking { SemaphoreHost.shutdownForTest() }
            assertTrue(SemaphoreHost.current() == null)

            // A late Answer: the caller hangs up with no cancel reaching this phone.
            control(server, "dm_call_join", """{"dmGroupId":"$dm","userId":"$priya"}""")
            pushCall(server, token, """{"dmGroupId":"$dm","callerId":"$priya","callerName":"Priya","startedAt":${laterCall()}}""")
            until("the ring to answer late") { posted(scoped(IncomingCallNotification.tag(dm))) != null }
            val late = action(checkNotNull(posted(scoped(IncomingCallNotification.tag(dm)))), Notification.EXTRA_ANSWER_INTENT, "Answer")
            control(server, "dm_call_leave", """{"dmGroupId":"$dm","userId":"$priya"}""")
            tap(late)
            DeviceUi.waitUntilAtLeastOneExists(compose, hasText(CALL_OVER), timeoutMs)
            assertTrue("no call", session().voice.call.value == null && session().voice.currentRoom() == null)
            assertEquals("the DM is open", Route.Dm(dm), session().model.navigator.top)
            instrumentation.runOnMainSync {
                val registry = ActivityLifecycleMonitorRegistry.getInstance()
                listOf(Stage.RESUMED, Stage.PAUSED, Stage.STARTED, Stage.STOPPED, Stage.CREATED)
                    .flatMap { registry.getActivitiesInStage(it) }
                    .forEach { it.finish() }
            }
            until("every activity gone again") {
                listOf(Stage.RESUMED, Stage.PAUSED, Stage.STARTED, Stage.STOPPED, Stage.CREATED).sumOf(::activitiesIn) == 0
            }
            runBlocking { SemaphoreHost.shutdownForTest() }
            control(server, "dm_call_join", """{"dmGroupId":"$dm","userId":"$priya"}""")
            val cold = pushCall(server, token, """{"dmGroupId":"$dm","callerId":"$priya","callerName":"Priya","startedAt":${laterCall()}}""")
            until("the cold call notification") { posted(scoped(IncomingCallNotification.tag(dm))) != null }
            tap(action(checkNotNull(posted(scoped(IncomingCallNotification.tag(dm)))), Notification.EXTRA_DECLINE_INTENT, "Decline"))
            until("the ring stopped") { posted(scoped(IncomingCallNotification.tag(dm))) == null }
            until("the server heard the token decline") { (dm to me) in declines(server, "byToken") }
            assertTrue(cold.getString("declineToken").isNotEmpty())

            // 5. A cancel for a call that ended: the ring goes and "Missed call" stays.
            pushCall(server, token, """{"dmGroupId":"$dm","callerId":"$priya","callerName":"Priya","startedAt":${laterCall()}}""")
            until("the ring") { posted(scoped(IncomingCallNotification.tag(dm))) != null }
            pushCall(server, token, """{"kind":"cancel","dmGroupId":"$dm","reason":"ended","callerName":"Priya"}""")
            until("the missed call") { posted(scoped(IncomingCallNotification.missedTag(dm))) != null }
            assertTrue(posted(scoped(IncomingCallNotification.tag(dm))) == null)
            control(server, "dm_call_leave", """{"dmGroupId":"$dm","userId":"$priya"}""")

            // 6. Android 14 with the full-screen intent denied: the ring still posts.
            shell("appops set ${context.packageName} USE_FULL_SCREEN_INTENT deny")
            until("the permission denied") {
                !androidx.core.app.NotificationManagerCompat.from(context).canUseFullScreenIntent()
            }
            pushCall(server, token, """{"dmGroupId":"$dm","callerId":"$priya","callerName":"Priya","startedAt":${laterCall()}}""")
            until("the ring without the full-screen intent") { posted(scoped(IncomingCallNotification.tag(dm))) != null }
            val denied = checkNotNull(posted(scoped(IncomingCallNotification.tag(dm))))
            Log.i(TAG, "full-screen intent denied: call style ${if (IncomingCallNotification.isCallStyle(denied)) "kept" else "refused, plain heads-up"}")
            assertEquals(NotifyChannels.INCOMING_CALLS, denied.channelId)
            IncomingCallNotification.withdraw(context, dm, deviceServerId())
            assertFalse(scoped(dm) in ActiveRings.shown.value)
        } finally {
            runCatching { scenario.close() }
            manager.cancelAll()
            runBlocking { SemaphoreHost.shutdownForTest() }
            runCatching { UnifiedPush.unregister(context) }
        }
    }

    companion object {
        private const val TAG = "SemaphoreDmCall"

        /** `GET /dm-groups/{id}/voice-presence`, which an answer asks before it joins. */
        private const val PRESENCE_READ = "DmVoicePresenceController_getDmPresence"

        /** The fake server's own limit on a hold. */
        private const val HELD_ANSWER_MS = 60_000L
    }
}
