// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.Manifest
import android.app.BroadcastOptions
import android.app.Notification
import android.app.NotificationManager
import android.content.Context
import android.content.Intent
import android.os.Build
import android.os.ParcelFileDescriptor
import android.util.Base64
import android.util.Log
import androidx.compose.ui.test.junit4.createEmptyComposeRule
import androidx.test.core.app.ActivityScenario
import androidx.test.platform.app.InstrumentationRegistry
import app.semaphorechat.android.screens.CallStatus
import app.semaphorechat.android.telecom.TelecomRuntime
import java.io.File
import java.net.InetSocketAddress
import java.net.Socket
import java.net.URI
import kotlinx.coroutines.runBlocking
import org.json.JSONObject
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Rule
import org.unifiedpush.android.connector.INSTANCE_DEFAULT
import org.unifiedpush.android.connector.UnifiedPush

/**
 * Shared by the device tests of DM calls through Android's call system
 * (DeviceTelecomIncomingTest, DeviceTelecomCallTest): the fake server's `/__control` API, push
 * delivery through the fake distributor, `dumpsys telecom` readings, sign-in with Telecom's
 * switch, and bounded waits. Evidence goes to the log under [TAG], which
 * native/scripts/android-device-test.sh prints.
 */
abstract class DeviceTelecom {
    @get:Rule
    val compose = createEmptyComposeRule()

    protected val instrumentation = InstrumentationRegistry.getInstrumentation()
    protected val context = instrumentation.targetContext
    protected val testContext = instrumentation.context
    protected val manager = context.getSystemService(NotificationManager::class.java)
    protected val fakePackage = testContext.packageName
    protected val timeoutMs = DeviceSignIn.timeoutMs

    private var messages = 0
    private var calls = 0

    protected fun argument(name: String): String {
        val value = InstrumentationRegistry.getArguments().getString(name)
        assumeTrue("native/scripts/android-device-test.sh passes -e $name", value != null)
        return value!!
    }

    protected fun until(
        what: String,
        timeout: Long = timeoutMs,
        intervalMs: Long = 50,
        condition: () -> Boolean,
    ) {
        val deadline = System.nanoTime() + timeout * 1_000_000
        while (!condition()) {
            if (System.nanoTime() >= deadline) throw DeviceUi.timedOut(compose, "timed out waiting for $what")
            Thread.sleep(intervalMs)
        }
    }

    /** Bounded poll: whether [condition] held before [timeout] ran out. */
    protected fun poll(timeout: Long, condition: () -> Boolean): Boolean {
        val deadline = System.nanoTime() + timeout * 1_000_000
        while (!condition()) {
            if (System.nanoTime() >= deadline) return false
            Thread.sleep(50)
        }
        return true
    }

    protected fun shell(command: String): String =
        instrumentation.uiAutomation.executeShellCommand(command).use { fd ->
            ParcelFileDescriptor.AutoCloseInputStream(fd).readBytes().toString(Charsets.UTF_8)
        }

    protected fun connectorToken(): String? =
        context.getSharedPreferences("unifiedpush.connector", Context.MODE_PRIVATE)
            .getString("$INSTANCE_DEFAULT/unifiedpush.connector", null)

    protected fun send(intent: Intent) {
        intent.addFlags(Intent.FLAG_INCLUDE_STOPPED_PACKAGES)
        if (Build.VERSION.SDK_INT >= 34) {
            context.sendBroadcast(intent, null, BroadcastOptions.makeBasic().setShareIdentityEnabled(true).toBundle())
        } else {
            context.sendBroadcast(intent)
        }
    }

    protected fun setRespond(respond: Boolean) {
        send(
            Intent(FakeDistributor.ACTION_SET_RESPOND).setPackage(fakePackage)
                .putExtra(FakeDistributor.EXTRA_RESPOND, respond),
        )
    }

    protected fun laterCall(): Long = System.currentTimeMillis() + 10_000L * ++calls

    protected fun control(server: String, name: String, json: String): JSONObject {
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

    protected fun pushCall(server: String, token: String, json: String) {
        val answer = control(server, "push_dm_call", json)
        send(
            Intent("org.unifiedpush.android.connector.MESSAGE")
                .setPackage(context.packageName)
                .putExtra("token", token)
                .putExtra("bytesMessage", Base64.decode(answer.getString("ciphertext"), Base64.URL_SAFE or Base64.NO_PADDING or Base64.NO_WRAP))
                .putExtra("id", "fake-telecom-${++messages}"),
        )
    }

    protected fun declines(server: String, key: String): List<Pair<String, String>> {
        val list = control(server, "dm_call_declines", "{}").getJSONArray(key)
        return (0 until list.length()).map { list.getJSONObject(it).let { d -> d.getString("dmGroupId") to d.getString("userId") } }
    }

    protected fun session() = checkNotNull(SemaphoreHost.current()) { "no session" }

    /** What `dumpsys telecom` says about our calls: the lines naming the app's call and its state. */
    protected fun telecomCalls(): List<String> =
        shell("dumpsys telecom").lines().filter { it.contains("SelfMgd Call") || it.contains(" - SET_") || it.contains(" - DESTROYED") }.takeLast(12)

    /**
     * The state of the app's latest call of [incoming]'s direction, from `dumpsys telecom`'s call
     * history (it redacts the address, and a self-managed call is not under the audio manager's
     * lists): the last of the call's own events. Null: no such call, or it was disconnected or
     * destroyed.
     */
    protected fun ourCallState(@Suppress("UNUSED_PARAMETER") dm: String, incoming: Boolean = true): String? {
        val lines = shell("dumpsys telecom").lines()
        val direction = if (incoming) "MT - incoming" else "MO - outgoing"
        val start = lines.indexOfLast { it.trim().startsWith("SelfMgd Call") && it.contains(direction) }
        if (start < 0) return null
        val block = lines.drop(start + 1).takeWhile { !it.trim().startsWith("SelfMgd Call") && !it.trim().startsWith("Call") }
        val events = block.mapNotNull { Regex("""\d\d:\d\d:\d\d\.\d+ - (SET_\w+|DESTROYED)""").find(it)?.groupValues?.get(1) }
        return when (events.lastOrNull()) {
            // Android 14's transactional outgoing call is CONNECTING until set active; that is
            // the dialing state this app puts in Telecom before anyone joins the DM call.
            "SET_CONNECTING", "SET_DIALING" -> "DIALING"
            "SET_RINGING" -> "RINGING"
            "SET_ACTIVE" -> "ACTIVE"
            "SET_ON_HOLD", "SET_HOLD" -> "ON_HOLD"
            else -> null
        }
    }

    protected fun evidence(label: String) {
        val log = shell("logcat -d -s SemaphoreTelecom:* SemaphoreRing:* SemaphoreCall:* SemaphoreVoice:* Telecom:W")
            .lines().filter { it.isNotBlank() }.takeLast(40)
        Log.i(TAG, "== $label")
        log.forEach { Log.i(TAG, "log: $it") }
    }

    protected fun posted(tag: String): Notification? =
        manager.activeNotifications.firstOrNull { it.tag == tag }?.notification

    protected fun callNotification(): Notification? =
        manager.activeNotifications.firstOrNull { it.id == CallService.NOTIFICATION_ID }?.notification

    /**
     * Resets the previous test's process state and signs in with Telecom [on] or off, with the
     * fake distributor registered so a push ring can be delivered. The caller closes the returned
     * scenario through [endSession].
     */
    protected fun prepareSession(server: String, telecomOn: Boolean): ActivityScenario<MainActivity> {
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
        setRespond(true)
        UnifiedPush.saveDistributor(context, fakePackage)
        instrumentation.runOnMainSync { TelecomRuntime.switchForTest(context, on = telecomOn) }
        if (telecomOn) {
            assertTrue("registered with telecom", TelecomRuntime.registered)
        } else {
            assertFalse("telecom registered with the setting off", TelecomRuntime.registered)
        }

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
            if (telecomOn) {
                until("a telecom controller on the session") { TelecomRuntime.controller != null }
            } else {
                assertTrue("no telecom controller with the setting off", TelecomRuntime.controller == null)
            }
            return scenario
        } catch (failed: Throwable) {
            endSession(scenario)
            throw failed
        }
    }

    protected fun endSession(scenario: ActivityScenario<MainActivity>) {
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

    protected fun resetAfterTest() {
        setRespond(false)
        shell("input keyevent KEYCODE_WAKEUP")
        context.getSharedPreferences("unifiedpush.connector", Context.MODE_PRIVATE).edit().clear().commit()
        PrefsPushStore(context).clear()
    }

    /** Joins [dm]'s call from the app (the DM header's Call button's path) and waits for it. */
    protected fun startDmCall(dm: String) {
        val permissions = VoicePermissionState(micGranted = true, bluetoothGranted = true, permanentlyDenied = false)
        session().voice.pressDmJoin(dm, "Priya", video = false, permissions = permissions)
        until("connected to the DM call") {
            session().voice.call.value?.status == CallStatus.Connected && session().voice.currentRoom() == DmCallRef(dm)
        }
        until("the call service") { CallService.running }
    }

    /** Best-effort cleanup of a test that failed while in a DM call. */
    protected fun cleanupDmCall(server: String, dm: String, me: String, priya: String) {
        runCatching { session().voice.leave() }
        runCatching { until("the call ended in cleanup", timeout = 10_000) { session().voice.call.value == null } }
        runCatching { control(server, "dm_call_leave", """{"dmGroupId":"$dm","userId":"$me"}""") }
        runCatching { control(server, "dm_call_leave", """{"dmGroupId":"$dm","userId":"$priya"}""") }
    }

    companion object {
        const val TAG = "SemaphoreTelecomTest"
    }
}
