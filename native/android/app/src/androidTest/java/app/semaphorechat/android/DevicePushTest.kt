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
import android.util.Base64
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createEmptyComposeRule
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextInput
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import androidx.test.runner.lifecycle.ActivityLifecycleMonitorRegistry
import androidx.test.runner.lifecycle.Stage
import app.semaphorechat.android.screens.ConnectText
import app.semaphorechat.android.screens.INSECURE_WARNING
import app.semaphorechat.android.screens.SignInText
import java.io.File
import java.net.InetSocketAddress
import java.net.Socket
import java.net.URI
import java.util.UUID
import kotlinx.coroutines.runBlocking
import org.json.JSONObject
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.unifiedpush.android.connector.INSTANCE_DEFAULT
import org.unifiedpush.android.connector.UnifiedPush

/**
 * UnifiedPush on the emulator, end to end: the app signs in, registers with the fake distributor
 * in this test APK, hands its Web Push public key to the fake server, and the server's real
 * `aes128gcm` (RFC 8291) payload is delivered as the distributor would deliver it. The connector
 * decrypts it, [SemaphorePushService] posts it, and ConnectionService is not running: push, not
 * the socket, is the delivery.
 *
 * The fake distributor is a receiver in the androidTest APK (FakeDistributor). It answers a
 * REGISTER only while the test has told it to, so the other device tests see a distributor that
 * never registers and keep the socket service they assert on. The REGISTER broadcast the app
 * sends may not reach a test package Android has not started yet; the test re-sends the same
 * intent with FLAG_INCLUDE_STOPPED_PACKAGES, so it is the protocol's own token and reply either
 * way.
 */
@OptIn(ExperimentalTestApi::class)
@RunWith(AndroidJUnit4::class)
class DevicePushTest {
    @get:Rule
    val compose = createEmptyComposeRule()

    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val context = instrumentation.targetContext
    private val testContext = instrumentation.context
    private val manager = context.getSystemService(NotificationManager::class.java)
    private val fakePackage = testContext.packageName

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

    /** The fake distributor answers only while this is on; the receiver writes its own marker. */
    private fun setRespond(respond: Boolean) {
        send(
            Intent(FakeDistributor.ACTION_SET_RESPOND)
                .setPackage(fakePackage)
                .putExtra(FakeDistributor.EXTRA_RESPOND, respond),
        )
    }

    private fun argument(name: String): String {
        val value = InstrumentationRegistry.getArguments().getString(name)
        assumeTrue("native/scripts/android-device-test.sh passes -e $name", value != null)
        return value!!
    }

    private fun waitFor(matcher: SemanticsMatcher, timeoutMs: Long = 30_000) {
        DeviceUi.waitUntilAtLeastOneExists(compose, matcher, timeoutMs)
    }

    private fun until(what: String, timeoutMs: Long = 30_000, condition: () -> Boolean) {
        val deadline = System.nanoTime() + timeoutMs * 1_000_000
        while (!condition()) {
            if (System.nanoTime() >= deadline) throw DeviceUi.timedOut(compose, "timed out waiting for $what")
            Thread.sleep(50)
        }
    }

    /** The connector's token for the instance the app registered; its key is connector-internal. */
    private fun connectorToken(): String? =
        context.getSharedPreferences("unifiedpush.connector", Context.MODE_PRIVATE)
            .getString("$INSTANCE_DEFAULT/unifiedpush.connector", null)

    private fun send(intent: Intent) {
        intent.addFlags(Intent.FLAG_INCLUDE_STOPPED_PACKAGES)
        if (Build.VERSION.SDK_INT >= 34) {
            val options = BroadcastOptions.makeBasic().setShareIdentityEnabled(true)
            context.sendBroadcast(intent, null, options.toBundle())
        } else {
            context.sendBroadcast(intent)
        }
    }

    /** The REGISTER the connector's UnifiedPush.register sends, for a test package it may not start. */
    private fun requestRegistration(token: String) {
        send(
            Intent(FakeDistributor.ACTION_REGISTER)
                .setPackage(fakePackage)
                .putExtra(FakeDistributor.EXTRA_TOKEN, token)
                .putExtra(FakeDistributor.EXTRA_APPLICATION, context.packageName),
        )
    }

    /** The MESSAGE a distributor's push service sends with the bytes it received. */
    private fun deliverMessage(token: String, ciphertext: ByteArray) {
        send(
            Intent("org.unifiedpush.android.connector.MESSAGE")
                .setPackage(context.packageName)
                .putExtra("token", token)
                .putExtra("bytesMessage", ciphertext)
                .putExtra("id", "fake-message-1"),
        )
    }

    /** The fake server's control API; its response body. */
    private fun controlFor(server: String, name: String, json: String): String {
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
            val status = response.substringBefore("\r\n")
            assertTrue("the fake server refused $name: $status", status.contains(" 200 "))
            return response.substringAfter("\r\n\r\n")
        }
    }

    private fun activitiesIn(stage: Stage): Int {
        var count = 0
        instrumentation.runOnMainSync { count = ActivityLifecycleMonitorRegistry.getInstance().getActivitiesInStage(stage).size }
        return count
    }

    private fun posted(tag: String) = manager.activeNotifications.firstOrNull { it.tag == tag }?.notification

    @Test
    fun aDistributorPushNotifiesAndTheSocketServiceIsNotRunning() {
        val server = argument("server")
        val channel = argument("channel")
        runBlocking { SemaphoreHost.shutdownForTest() }
        // A previous test's service, if any, goes before this test's state does.
        ConnectionService.stop(context)
        until("the previous service stopped") { !ConnectionService.running }
        listOf("core", "secrets", "last-community").forEach { File(context.noBackupFilesDir, it).deleteRecursively() }
        context.getSharedPreferences("unifiedpush.connector", Context.MODE_PRIVATE).edit().clear().commit()
        PrefsPushStore(context).clear()
        manager.cancelAll()
        if (Build.VERSION.SDK_INT >= 33) {
            instrumentation.uiAutomation.grantRuntimePermission(context.packageName, Manifest.permission.POST_NOTIFICATIONS)
        }
        assertTrue("notifications are allowed", manager.areNotificationsEnabled())

        // The only distributor on the device is the one in this test APK; the marker makes it
        // answer this test's registration only.
        setRespond(true)
        assertTrue("the fake distributor is installed", UnifiedPush.getDistributors(context).contains(fakePackage))
        UnifiedPush.saveDistributor(context, fakePackage)

        val scenario = ActivityScenario.launch(MainActivity::class.java)
        try {
            waitFor(hasText(ConnectText.TITLE))
            compose.onNode(hasSetTextAction()).performTextInput(server)
            compose.onNode(hasText(ConnectText.CONNECT) and hasClickAction()).whenStill(compose).performClick()
            waitFor(hasText(INSECURE_WARNING))
            compose.onNode(hasText(ConnectText.CONTINUE) and hasClickAction()).whenStill(compose).performClick()
            waitFor(hasText(SignInText.USERNAME))
            val fields = compose.onAllNodes(hasSetTextAction())
            fields[0].performTextInput("me")
            fields[1].performTextInput("pw")
            compose.onNode(hasText(SignInText.SIGN_IN) and hasClickAction()).whenStill(compose).performClick()
            waitFor(hasText("Couch Co-op"))

            // Signed in with notifications allowed: the app registered with the distributor.
            until("the connector's registration") { connectorToken() != null }
            val token = checkNotNull(connectorToken())
            // If that broadcast could not start a stopped test package, ask again in the same form.
            requestRegistration(token)

            // The endpoint the distributor handed over is the one the server accepted.
            until("the push subscription") {
                val store = PrefsPushStore(context)
                store.endpoint == FakeDistributor.ENDPOINT && store.acceptedFor(server)
            }
            // Accepted: the socket service has nothing left to bridge, and stops.
            until("the connection service stopped") { !ConnectionService.running }
            until("core no longer kept connected") { !SemaphoreHost.keepsConnected }

            // The fake server encrypts a real push to the keys the connector gave it.
            val body = controlFor(
                server,
                "push_message",
                """{"notificationId":"${UUID.randomUUID()}","channelId":"$channel",
                    "communityId":"${UUID.randomUUID()}","type":"USER_MENTION",
                    "title":"Push mention","body":"a push from the distributor",
                    "messageId":"${UUID.randomUUID()}"}""",
            )
            val ciphertext = Base64.decode(
                JSONObject(body).getString("ciphertext"),
                Base64.URL_SAFE or Base64.NO_PADDING or Base64.NO_WRAP,
            )
            deliverMessage(token, ciphertext)

            until("the push notification") { posted("channel:$channel") != null }
            val shown = checkNotNull(posted("channel:$channel"))
            assertEquals(NotifyChannels.MENTIONS, shown.channelId)
            assertEquals(Notification.VISIBILITY_PRIVATE, shown.visibility)
            assertEquals("Push mention", shown.extras.getString(Notification.EXTRA_TITLE))
            assertEquals("a push from the distributor", shown.extras.getCharSequence(Notification.EXTRA_TEXT).toString())
            val public = checkNotNull(shown.publicVersion) { "no public version" }
            assertEquals("Semaphore", public.extras.getString(Notification.EXTRA_TITLE))
            assertEquals("New mention", public.extras.getCharSequence(Notification.EXTRA_TEXT).toString())
            // Push mode: no foreground service is keeping a socket open.
            assertFalse("the connection service is not running in push mode", ConnectionService.running)
        } finally {
            ConnectionService.stop(context)
            until("the service stopped") { !ConnectionService.running }
            // A tapped activity is one ActivityScenario no longer tracks: closing it may refuse.
            runCatching { scenario.close() }
            instrumentation.runOnMainSync {
                val registry = ActivityLifecycleMonitorRegistry.getInstance()
                listOf(Stage.RESUMED, Stage.PAUSED, Stage.STARTED, Stage.STOPPED, Stage.CREATED)
                    .flatMap { registry.getActivitiesInStage(it) }
                    .forEach { it.finish() }
            }
            until("every activity gone", 30_000) {
                listOf(Stage.RESUMED, Stage.PAUSED, Stage.STARTED, Stage.STOPPED, Stage.CREATED).sumOf(::activitiesIn) == 0
            }
            manager.cancelAll()
            runBlocking { SemaphoreHost.shutdownForTest() }
            runCatching { UnifiedPush.unregister(context) }
        }
    }
}
