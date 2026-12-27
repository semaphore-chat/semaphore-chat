// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.Manifest
import android.app.ActivityOptions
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
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextInput
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import androidx.test.runner.lifecycle.ActivityLifecycleMonitorRegistry
import androidx.test.runner.lifecycle.Stage
import app.semaphorechat.android.fakecontrol.fakeControl
import app.semaphorechat.android.screens.ConnectText
import app.semaphorechat.android.screens.FriendsText
import app.semaphorechat.android.screens.FriendsTab
import app.semaphorechat.android.screens.Route
import app.semaphorechat.android.screens.LoungeTags
import app.semaphorechat.android.screens.LoungeText
import app.semaphorechat.android.screens.PushCheckId
import app.semaphorechat.android.screens.PushHelpTags
import app.semaphorechat.android.screens.PushHelpText
import app.semaphorechat.android.screens.SignInText
import java.io.File
import java.nio.ByteBuffer
import java.security.MessageDigest
import java.util.UUID
import uniffi.semaphore.FriendRequestAlert
import uniffi.semaphore.UserView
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
    val compose = deviceComposeRule()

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

    /** The fake server's control API ([fakeControl]). */
    private fun controlFor(server: String, name: String, json: String): String =
        fakeControl(server, name, json)

    private fun activitiesIn(stage: Stage): Int {
        var count = 0
        instrumentation.runOnMainSync { count = ActivityLifecycleMonitorRegistry.getInstance().getActivitiesInStage(stage).size }
        return count
    }

    private fun posted(tag: String) = manager.activeNotifications.firstOrNull { it.tag == tag }?.notification

    /**
     * Signs in with the fake distributor answering, waits until push is the delivery, then runs
     * [block] with the server and the connector's token; cleans everything up after. With
     * [respond] false the distributor stays silent: the app has asked it to register, nothing
     * came back, and the background connection delivers.
     */
    private fun withPush(respond: Boolean = true, block: (server: String, token: String) -> Unit) {
        val server = argument("server")
        runBlocking { SemaphoreHost.shutdownForTest() }
        // A previous test's service, if any, goes before this test's state does.
        ConnectionService.stop(context)
        until("the previous service stopped") { !ConnectionService.running }
        listOf("core", "secrets", "e2ee-secrets", "last-community").forEach { File(context.noBackupFilesDir, it).deleteRecursively() }
        context.getSharedPreferences("unifiedpush.connector", Context.MODE_PRIVATE).edit().clear().commit()
        PrefsPushStore(context).clear()
        // The fake server counts its ids afresh for each test; the app remembers the ones it alerted.
        context.getSharedPreferences("friend-request-alerts", Context.MODE_PRIVATE).edit().clear().commit()
        manager.cancelAll()
        if (Build.VERSION.SDK_INT >= 33) {
            instrumentation.uiAutomation.grantRuntimePermission(context.packageName, Manifest.permission.POST_NOTIFICATIONS)
        }
        assertTrue("notifications are allowed", manager.areNotificationsEnabled())

        // The only distributor on the device is the one in this test APK; the marker makes it
        // answer this test's registration only.
        setRespond(respond)
        assertTrue("the fake distributor is installed", UnifiedPush.getDistributors(context).contains(fakePackage))
        UnifiedPush.saveDistributor(context, fakePackage)

        val scenario = ActivityScenario.launch(MainActivity::class.java)
        try {
            waitFor(hasText(ConnectText.TITLE))
            compose.onNode(hasSetTextAction()).performTextInput(server)
            compose.onNode(hasText(ConnectText.CONNECT) and hasClickAction()).whenStill(compose).performClick()
            waitFor(hasText(ConnectText.CONTINUE) and hasClickAction())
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
            if (!respond) {
                until("the background connection") { ConnectionService.running }
                block(server, token)
                return
            }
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

            block(server, token)
        } finally {
            stopConnectionForGood(context, compose)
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

    @Test
    fun aDistributorPushNotifiesAndTheSocketServiceIsNotRunning() {
        val channel = argument("channel")
        withPush { server, token ->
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

            until("the push notification") { posted(scoped("channel:$channel")) != null }
            val shown = checkNotNull(posted(scoped("channel:$channel")))
            assertEquals(NotifyChannels.MENTIONS, shown.channelId)
            assertEquals(Notification.VISIBILITY_PRIVATE, shown.visibility)
            assertEquals("Push mention", shown.extras.getString(Notification.EXTRA_TITLE))
            assertEquals("a push from the distributor", shown.extras.getCharSequence(Notification.EXTRA_TEXT).toString())
            val public = checkNotNull(shown.publicVersion) { "no public version" }
            assertEquals("Semaphore", public.extras.getString(Notification.EXTRA_TITLE))
            assertEquals("New mention", public.extras.getCharSequence(Notification.EXTRA_TEXT).toString())
            // Push mode: no foreground service is keeping a socket open.
            assertFalse("the connection service is not running in push mode", ConnectionService.running)
        }
    }

    /**
     * The update from 0.17.0, which stored a `last-server` and unnamed push preferences and had no
     * server list: a push to the registration it had, in a cold process, posts under the server's
     * name, and nothing registers again. A tap on a server's notification is DeviceNotifyTest's.
     */
    @Test
    fun whatZeroSeventeenStoredStillDelivers() {
        val channel = argument("channel")
        withPush { server, token ->
            val accepted = checkNotNull(PrefsPushStore(context).endpoint)
            runBlocking { SemaphoreHost.shutdownForTest() }
            val list = File(Servers.dataDir(context), "servers.json")
            assertTrue("the list was written", list.delete())
            val body = controlFor(
                server,
                "push_message",
                """{"notificationId":"${UUID.randomUUID()}","channelId":"$channel",
                    "communityId":"${UUID.randomUUID()}","type":"USER_MENTION",
                    "title":"Push mention","body":"after the update","messageId":"${UUID.randomUUID()}"}""",
            )
            deliverMessage(token, Base64.decode(JSONObject(body).getString("ciphertext"), Base64.URL_SAFE or Base64.NO_PADDING or Base64.NO_WRAP))
            until("the push notification") { list.exists() && posted(scoped("channel:$channel")) != null }
            assertEquals("the registration it had", accepted, PrefsPushStore(context).endpoint)
        }
    }

    /**
     * The troubleshooter on push: Settings > Notifications says push is on, every check passes,
     * and "Send test" asks the server (POST /api/push/test), whose encrypted test push comes back
     * through the distributor and shows as "Received".
     */
    @Test
    fun theTroubleshootersTestPushArrivesThroughTheDistributor() {
        withPush { server, token ->
            openNotifications()
            // The status card: push through the distributor in this test APK.
            waitFor(hasText(PushHelpText.PUSH_ON_LINE))
            compose.onNode(hasTestTag(PushHelpTags.TROUBLESHOOT_ROW)).whenStill(compose).performClick()
            waitFor(hasText(PushHelpText.REGISTERED))
            waitFor(hasText(PushHelpText.SERVER_PUSH_OK))
            manager.cancelAll()

            compose.onNode(hasTestTag(PushHelpTags.fix(PushCheckId.Test))).performScrollTo()
            compose.onNode(hasTestTag(PushHelpTags.fix(PushCheckId.Test))).whenStill(compose).performClick()
            waitFor(hasText(PushHelpText.TEST_WAITING))
            // The server encrypted the test push to this phone's subscription: deliver it as the
            // distributor's push service would.
            var body = ""
            until("the server's test push") {
                body = runCatching { controlFor(server, "push_last", """{"endpoint":"${FakeDistributor.ENDPOINT}"}""") }.getOrDefault("")
                // The newest kept message, once it is the test push (an earlier test's mention
                // may be kept for the same endpoint).
                body.isNotEmpty() && String(
                    Base64.decode(JSONObject(body).getString("plaintext"), Base64.URL_SAFE or Base64.NO_PADDING or Base64.NO_WRAP),
                ).contains("\"TEST\"")
            }
            val ciphertext = Base64.decode(
                JSONObject(body).getString("ciphertext"),
                Base64.URL_SAFE or Base64.NO_PADDING or Base64.NO_WRAP,
            )
            deliverMessage(token, ciphertext)

            waitFor(hasText("Received through", substring = true))
            val shown = checkNotNull(posted(TestNotification.TAG)) { "the test notification was not posted" }
            assertEquals(NotifyChannels.MENTIONS, shown.channelId)
            assertEquals("Test Push Notification", shown.extras.getString(Notification.EXTRA_TITLE))
        }
    }

    /** Home: the app's screens stop, so a friend request alerts. */
    private fun leave() {
        instrumentation.uiAutomation.executeShellCommand("input keyevent KEYCODE_HOME").close()
        until("the app in the background") { !SemaphoreHost.inForeground }
    }

    private fun friendRequests() = manager.activeNotifications.filter { it.tag?.let(Servers::untagged)?.startsWith("friend-request:") == true }

    /** A friend request's push and the push that withdraws it, through the distributor (#1251). */
    @Test
    fun aFriendRequestPushShowsOnceAndItsWithdrawalRemovesIt() {
        withPush { server, token ->
            val friendship = UUID.randomUUID().toString()
            val tag = scoped("friend-request:$friendship")
            fun push(kind: String) {
                val body = controlFor(
                    server,
                    "push_friend_request",
                    """{"friendshipId":"$friendship","senderId":"${UUID.randomUUID()}","senderName":"Ada",
                        "kind":"$kind","endpoint":"${FakeDistributor.ENDPOINT}"}""",
                )
                deliverMessage(
                    token,
                    Base64.decode(JSONObject(body).getString("ciphertext"), Base64.URL_SAFE or Base64.NO_PADDING or Base64.NO_WRAP),
                )
            }
            leave()
            push("request")
            until("the request's notification") { posted(tag) != null }
            val shown = checkNotNull(posted(tag))
            assertEquals(NotifyChannels.FRIEND_REQUESTS, shown.channelId)
            assertEquals("Ada", shown.extras.getCharSequence(Notification.EXTRA_TITLE).toString())
            assertEquals("New friend request", shown.publicVersion.extras.getCharSequence(Notification.EXTRA_TEXT).toString())
            push("request")
            push("withdrawn")
            until("the withdrawal") { posted(tag) == null }
            assertTrue(friendRequests().isEmpty())
        }
    }

    /**
     * The same request over the background connection: Decline answers it through core, and a
     * second one's tap opens Friends > Pending.
     */
    @Test
    fun aFriendRequestOverTheSocketIsDeclinedFromItsNotificationAndItsTapOpensPending() {
        withPush(respond = false) { server, _ ->
            val sender = entityUuid("u-samira")
            val session = checkNotNull(SemaphoreHost.current())
            var pending = false
            fun send() {
                controlFor(server, "friend_request", """{"senderId":"$sender"}""")
                pending = true
            }
            try {
                leave()
                send()
                until("the request's notification") { friendRequests().size == 1 }
                val shown = friendRequests().single().notification
                assertEquals(NotifyChannels.FRIEND_REQUESTS, shown.channelId)
                checkNotNull(shown.actions.firstOrNull { it.title.toString() == "Decline" }).actionIntent.send()
                until("the declined request's notification gone") { friendRequests().isEmpty() }
                pending = false

                send()
                until("the second request's notification") { friendRequests().size == 1 }
                val second = friendRequests().single().notification
                // Another one's, which only Friends > Pending showing takes down.
                val other = UUID.randomUUID().toString()
                AndroidNotifier(context).friendRequest(
                    FriendRequestAlert(other, "friend-request:$other", "Ada", "Sent you a friend request", UserView(sender, "ada", "Ada", null), 0),
                )
                until("both alerts") { friendRequests().size == 2 }
                instrumentation.uiAutomation.adoptShellPermissionIdentity()
                try {
                    val options = ActivityOptions.makeBasic()
                    if (Build.VERSION.SDK_INT >= 34) {
                        options.setPendingIntentBackgroundActivityStartMode(ActivityOptions.MODE_BACKGROUND_ACTIVITY_START_ALLOWED)
                    }
                    second.contentIntent.send(context, 0, null, null, null, null, options.toBundle())
                } finally {
                    instrumentation.uiAutomation.dropShellPermissionIdentity()
                }
                until("Friends") { session.model.navigator.top == Route.Friends }
                assertEquals(FriendsTab.Pending, session.model.store.friends.model.value.tab)
                // Back on screen, the app re-checks how to deliver, which starts the service again:
                // let that finish before the teardown stops it.
                waitFor(hasText(FriendsText.ADD_FRIEND).or(hasContentDescription(FriendsText.ADD_FRIEND)))
                until("Pending on screen takes every request's alert") { friendRequests().isEmpty() }
                until("the background connection again") { ConnectionService.running }
                compose.waitForIdle()
            } finally {
                if (pending) runCatching { controlFor(server, "friend_request", """{"senderId":"$sender","kind":"cancel"}""") }
            }
        }
    }

    /** The fake server's UUID for a scenario id (its `entity_uuid`, a version 5 UUID). */
    private fun entityUuid(readable: String): String {
        val namespace = UUID.fromString("5e3a9b0e-0000-4000-8000-656e74697479")
        val bytes = ByteBuffer.allocate(16).putLong(namespace.mostSignificantBits).putLong(namespace.leastSignificantBits)
        val hash = MessageDigest.getInstance("SHA-1").apply { update(bytes.array()) }.digest(readable.toByteArray())
        hash[6] = (hash[6].toInt() and 0x0f or 0x50).toByte()
        hash[8] = (hash[8].toInt() and 0x3f or 0x80).toByte()
        val out = ByteBuffer.wrap(hash)
        return UUID(out.long, out.long).toString()
    }

    /** The "All communities" sheet, Settings, then Notifications. */
    private fun openNotifications() {
        waitFor(hasContentDescription(LoungeText.ALL) and hasClickAction())
        compose.onNode(hasContentDescription(LoungeText.ALL) and hasClickAction()).whenStill(compose).performClick()
        waitFor(hasTestTag(LoungeTags.SETTINGS))
        compose.onNode(hasTestTag(LoungeTags.SETTINGS)).whenStill(compose).performClick()
        waitFor(hasTestTag("settings-row-Notifications"))
        compose.onNode(hasTestTag("settings-row-Notifications")).whenStill(compose).performClick()
    }

    /**
     * The setup guide re-checks by itself: with the distributor silent it says it is connecting;
     * once the distributor answers, the server accepts the endpoint and the guide shows done.
     */
    @Test
    fun theSetupGuideMovesToDoneOnceTheDistributorAnswers() {
        withPush(respond = false) { _, token ->
            openNotifications()
            waitFor(hasText(PushHelpText.NOT_FINISHED_LINE))
            compose.onNode(hasTestTag(PushHelpTags.SET_UP_ROW)).whenStill(compose).performClick()
            waitFor(hasText("Connecting to", substring = true))

            setRespond(true)
            requestRegistration(token)
            waitFor(hasTestTag(PushHelpTags.SETUP_DONE))
            until("the connection service stopped") { !ConnectionService.running }
        }
    }

    /**
     * The troubleshooter on the background connection: the distributor never registered, so the
     * registration check fails with "Register again", and the test notification is posted locally
     * on the mention channel (the server cannot send a test over the socket).
     */
    @Test
    fun theTroubleshooterTestsTheBackgroundConnectionLocally() {
        withPush(respond = false) { _, _ ->
            openNotifications()
            compose.onNode(hasTestTag(PushHelpTags.TROUBLESHOOT_ROW)).whenStill(compose).performClick()
            waitFor(hasText(PushHelpText.NOT_REGISTERED))
            manager.cancelAll()

            compose.onNode(hasTestTag(PushHelpTags.fix(PushCheckId.Test))).performScrollTo()
            compose.onNode(hasTestTag(PushHelpTags.fix(PushCheckId.Test))).whenStill(compose).performClick()
            waitFor(hasText(PushHelpText.TEST_LOCAL))
            val shown = checkNotNull(posted(TestNotification.TAG)) { "the local test notification was not posted" }
            assertEquals(NotifyChannels.MENTIONS, shown.channelId)
            assertEquals(PushHelpText.TEST_NOTIFICATION_TITLE, shown.extras.getString(Notification.EXTRA_TITLE))
        }
    }
}
