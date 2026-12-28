// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.Manifest
import android.app.NotificationManager
import android.app.BroadcastOptions
import android.content.Context
import android.content.Intent
import android.os.Build
import android.os.ParcelFileDescriptor
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import androidx.test.runner.lifecycle.ActivityLifecycleMonitorRegistry
import androidx.test.runner.lifecycle.Stage
import app.semaphorechat.android.fakecontrol.fakeControl
import java.io.File
import java.security.MessageDigest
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
import uniffi.semaphore.ConnectionState
import uniffi.semaphore.Conversation
import uniffi.semaphore.FileBody
import uniffi.semaphore.MessageDraft
import uniffi.semaphore.OutgoingFile
import uniffi.semaphore.OutgoingState

/**
 * An upload that outlives the app leaving the screen (#1622), in push mode, where nothing else
 * would keep the process or core's connection: the upload is held at the fake server, the app is
 * sent home, and [UploadService] runs until the file has arrived. It proves the service and the
 * delivery; an instrumented process is not frozen as an ordinary one is.
 */
@OptIn(ExperimentalTestApi::class)
@RunWith(AndroidJUnit4::class)
class DeviceBackgroundUploadTest {
    @get:Rule
    val compose = deviceComposeRule()

    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val context = instrumentation.targetContext
    private val fakePackage = instrumentation.context.packageName
    private val manager = context.getSystemService(NotificationManager::class.java)
    private val bytes = ByteArray(2 * 1024 * 1024) { (it % 251).toByte() }

    private fun argument(name: String): String {
        val value = InstrumentationRegistry.getArguments().getString(name)
        assumeTrue("native/scripts/android-device-test.sh passes -e $name", value != null)
        return value!!
    }

    @Before
    fun initNativeLib() {
        NativeLib.init(context)
    }

    @After
    fun leaveNothingBehind() {
        setRespond(false)
        context.getSharedPreferences("unifiedpush.connector", Context.MODE_PRIVATE).edit().clear().commit()
        PrefsPushStore(context).clear()
    }

    private fun until(what: String, timeoutMs: Long = DeviceSignIn.timeoutMs, condition: () -> Boolean) {
        val deadline = System.nanoTime() + timeoutMs * 1_000_000
        while (!condition()) {
            if (System.nanoTime() >= deadline) throw DeviceUi.timedOut(compose, "timed out waiting for $what")
            Thread.sleep(50)
        }
    }

    private fun shell(command: String): String =
        instrumentation.uiAutomation.executeShellCommand(command).let { fd ->
            ParcelFileDescriptor.AutoCloseInputStream(fd).use { it.readBytes().toString(Charsets.UTF_8) }
        }

    private fun activitiesIn(stage: Stage): Int {
        var count = 0
        instrumentation.runOnMainSync { count = ActivityLifecycleMonitorRegistry.getInstance().getActivitiesInStage(stage).size }
        return count
    }

    private fun send(intent: Intent) {
        intent.addFlags(Intent.FLAG_INCLUDE_STOPPED_PACKAGES)
        if (Build.VERSION.SDK_INT >= 34) {
            val options = BroadcastOptions.makeBasic().setShareIdentityEnabled(true)
            context.sendBroadcast(intent, null, options.toBundle())
        } else {
            context.sendBroadcast(intent)
        }
    }

    private fun setRespond(respond: Boolean) = send(
        Intent(FakeDistributor.ACTION_SET_RESPOND)
            .setPackage(fakePackage)
            .putExtra(FakeDistributor.EXTRA_RESPOND, respond),
    )

    private fun hold(server: String, on: Boolean) {
        fakeControl(server, "hold_route", """{"operationId":"FileUploadController_uploadFile","on":$on}""")
    }

    private fun arrived(server: String) =
        JSONObject(fakeControl(server, "upload_digests", "{}")).getJSONArray("uploads")

    /** Signs in with push as the delivery (DevicePushTest says how), then runs [block]. */
    private fun inPushMode(block: (server: String) -> Unit) {
        val server = argument("server")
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
        setRespond(true)
        UnifiedPush.saveDistributor(context, fakePackage)
        val scenario = ActivityScenario.launch(MainActivity::class.java)
        try {
            DeviceSignIn.signIn(compose, server)
            val connector = context.getSharedPreferences("unifiedpush.connector", Context.MODE_PRIVATE)
            var token: String? = null
            until("the connector's registration") {
                token = connector.getString("$INSTANCE_DEFAULT/unifiedpush.connector", null)
                token != null
            }
            send(
                Intent(FakeDistributor.ACTION_REGISTER)
                    .setPackage(fakePackage)
                    .putExtra(FakeDistributor.EXTRA_TOKEN, token)
                    .putExtra(FakeDistributor.EXTRA_APPLICATION, context.packageName),
            )
            until("push is the delivery") {
                PrefsPushStore(context).acceptedFor(server) && !ConnectionService.running && !SemaphoreHost.keepsConnected
            }
            fakeControl(server, "count_uploads", "{}")
            block(server)
        } finally {
            hold(server, false)
            fakeControl(server, "count_uploads", """{"count":false}""")
            stopConnectionForGood(context, compose, DeviceSignIn.timeoutMs)
            runCatching { scenario.close() }
            instrumentation.runOnMainSync {
                val registry = ActivityLifecycleMonitorRegistry.getInstance()
                listOf(Stage.RESUMED, Stage.PAUSED, Stage.STARTED, Stage.STOPPED, Stage.CREATED)
                    .flatMap { registry.getActivitiesInStage(it) }
                    .forEach { it.finish() }
            }
            manager.cancelAll()
            runBlocking { SemaphoreHost.shutdownForTest() }
            runCatching { UnifiedPush.unregister(context) }
        }
    }

    /** Sends a file whose upload the server holds, and leaves the app once it is under way. */
    private fun sendAndGoHome(server: String, name: String, body: ByteArray = bytes) {
        hold(server, true)
        val core = checkNotNull(SemaphoreHost.current()).host.core()
        val file = OutgoingFile(name, "application/octet-stream", FileBody.Bytes(body))
        runBlocking { core.sendMessage(Conversation.Channel(argument("channel")), MessageDraft("held", emptyList(), null, listOf(file))) }
        until("the upload under way") { core.outgoing().files.singleOrNull()?.state is OutgoingState.Sending }
        shell("input keyevent KEYCODE_HOME")
        until("the activity stopped") { activitiesIn(Stage.STOPPED) >= 1 && activitiesIn(Stage.RESUMED) == 0 }
        until("the upload service") { UploadService.running }
        val services = shell("dumpsys activity services ${context.packageName}/${UploadService::class.java.name}")
        assertTrue("in the foreground: $services", services.contains("isForeground=true"))
        assertEquals(ConnectionState.CONNECTED, core.connection())
    }

    private fun arrivesAndEverythingStops(server: String, before: Int) {
        val core = checkNotNull(SemaphoreHost.current()).host.core()
        hold(server, false)
        until("the file at the server") { arrived(server).length() > before }
        val got = arrived(server).getJSONObject(before)
        val expected = MessageDigest.getInstance("SHA-256").digest(bytes).joinToString("") { "%02x".format(it) }
        assertEquals(expected, got.getString("sha256"))
        until("the service gone") { !UploadService.running }
        until("core suspended again") { core.connection() != ConnectionState.CONNECTED }
        assertTrue(core.outgoing().files.isEmpty())
        assertTrue("nothing left behind", manager.activeNotifications.none { it.id in UPLOAD_IDS })
    }

    @Test
    fun anUploadFinishesAfterTheAppLeavesTheScreen() = inPushMode { server ->
        val before = arrived(server).length()
        sendAndGoHome(server, "background.bin")
        val shown = checkNotNull(manager.activeNotifications.firstOrNull { it.id == UploadNotification.PROGRESS_ID }).notification
        assertEquals("Sending background.bin", shown.extras.getCharSequence(android.app.Notification.EXTRA_TITLE).toString())
        arrivesAndEverythingStops(server, before)
    }

    /**
     * Send and Home in one breath, with core not told of the send yet: it ends in the file at the
     * server or a notice that it couldn't be sent, never in nothing. The limit is core's 20 s to
     * connect, the 10 s a failure settles, and slack for the emulator.
     */
    @Test
    fun aSendBegunWhileLeavingEndsInTheFileOrANotice() = inPushMode { server ->
        val before = arrived(server).length()
        val session = checkNotNull(SemaphoreHost.current())
        val composer = session.model.store.composer(argument("community"), argument("channel"))
        runBlocking { session.host.core().openConversation(Conversation.Channel(argument("channel"))) }
        instrumentation.runOnMainSync {
            composer.attach(listOf(PickedFile("leaving.bin", bytes.size.toLong(), "application/octet-stream") { bytes }))
            composer.send()
        }
        shell("input keyevent KEYCODE_HOME")
        until("the file or a notice", 90_000) {
            arrived(server).length() > before || manager.activeNotifications.any { it.id == UploadNotification.ALERT_ID }
        }
        until("the service gone", 90_000) { !UploadService.running }
    }

    /**
     * The held server reads nothing of the body, but what fits the sockets' buffers has left the
     * app and is read once the hold ends. So the file is larger than those take.
     */
    @Test
    fun cancelInTheNotificationStopsTheUpload() = inPushMode { server ->
        val before = arrived(server).length()
        sendAndGoHome(server, "canceled.bin", ByteArray(32 * 1024 * 1024))
        val core = checkNotNull(SemaphoreHost.current()).host.core()
        val shown = checkNotNull(manager.activeNotifications.firstOrNull { it.id == UploadNotification.PROGRESS_ID }).notification
        shown.actions.single().actionIntent.send()
        until("the upload cancelled") { core.outgoing().files.isEmpty() }
        until("the service gone") { !UploadService.running }
        until("core suspended again") { core.connection() != ConnectionState.CONNECTED }
        hold(server, false)
        assertEquals(before, arrived(server).length())
    }

    @Test
    fun anUploadFinishesUnderDoze() = inPushMode { server ->
        val before = arrived(server).length()
        sendAndGoHome(server, "doze.bin")
        shell("dumpsys battery unplug")
        shell("dumpsys deviceidle enable deep")
        shell("dumpsys deviceidle force-idle")
        try {
            arrivesAndEverythingStops(server, before)
        } finally {
            shell("dumpsys deviceidle unforce")
            shell("dumpsys deviceidle disable deep")
            shell("dumpsys battery reset")
        }
    }

    private companion object {
        val UPLOAD_IDS = listOf(UploadNotification.PROGRESS_ID, UploadNotification.ALERT_ID)
    }
}
