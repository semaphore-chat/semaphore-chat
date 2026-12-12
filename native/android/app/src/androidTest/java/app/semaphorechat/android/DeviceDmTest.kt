// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.Manifest
import android.app.ActivityOptions
import android.app.NotificationManager
import android.os.Build
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createEmptyComposeRule
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollToNode
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTextReplacement
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import androidx.test.runner.lifecycle.ActivityLifecycleMonitorRegistry
import androidx.test.runner.lifecycle.Stage
import app.semaphorechat.android.kit.chat.ComposerText
import app.semaphorechat.android.screens.InboxText
import app.semaphorechat.android.screens.PeopleText
import app.semaphorechat.android.screens.PickerMode
import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.MessageState
import app.semaphorechat.android.screens.Route
import java.io.File
import java.net.InetSocketAddress
import java.net.Socket
import java.net.URI
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/**
 * The inbox and a direct message on the emulator, through the real activity, screens and the
 * system's NotificationManager, against the fake server native/scripts/android-device-test.sh
 * runs: the dock's Inbox with its count, a live DM arriving in the list, opening the
 * conversation, replying from its composer, Back to the inbox, and a DM's notification whose tap
 * opens its conversation over the inbox.
 */
@OptIn(ExperimentalTestApi::class)
@RunWith(AndroidJUnit4::class)
class DeviceDmTest {
    @get:Rule
    val compose = createEmptyComposeRule()

    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val context = instrumentation.targetContext
    private val arguments = InstrumentationRegistry.getArguments()
    private val manager = context.getSystemService(NotificationManager::class.java)

    @Before
    fun initNativeLib() {
        NativeLib.init(context)
    }

    private fun argument(name: String): String {
        val value = arguments.getString(name)
        assumeTrue("native/scripts/android-device-test.sh passes -e $name", value != null)
        return value!!
    }

    private fun waitFor(matcher: SemanticsMatcher, timeoutMs: Long = DeviceSignIn.timeoutMs) {
        DeviceUi.waitUntilAtLeastOneExists(compose, matcher, timeoutMs)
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
            android.os.ParcelFileDescriptor.AutoCloseInputStream(fd).use { it.readBytes().toString(Charsets.UTF_8) }
        }

    /** The fake server's control API, over a plain socket (Android's cleartext policy is the platform stacks'). */
    private fun control(server: String, name: String, json: String) {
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
            assertTrue("the fake server refused $name: $response", response.startsWith("HTTP/1.1 200") || response.startsWith("HTTP/1.0 200"))
        }
    }

    private fun postDm(server: String, dm: String, author: String, text: String) {
        control(server, "advance_clock", """{"ms":1}""")
        control(server, "post_dm_as", """{"dmGroupId":"$dm","authorId":"$author","text":"$text","broadcast":true}""")
    }

    private fun activitiesIn(stage: Stage): Int {
        var count = 0
        instrumentation.runOnMainSync { count = ActivityLifecycleMonitorRegistry.getInstance().getActivitiesInStage(stage).size }
        return count
    }

    /** A signed-in app on a clean slate: [block] drives it; the activity, service and core are torn down after. */
    private fun runApp(server: String, block: (ActivityScenario<MainActivity>, AppModel) -> Unit) {
        runBlocking { SemaphoreHost.shutdownForTest() }
        listOf("core", "secrets", "last-community").forEach { File(context.noBackupFilesDir, it).deleteRecursively() }
        manager.cancelAll()
        if (Build.VERSION.SDK_INT >= 33) {
            instrumentation.uiAutomation.grantRuntimePermission(context.packageName, Manifest.permission.POST_NOTIFICATIONS)
        }

        val scenario = ActivityScenario.launch(MainActivity::class.java)
        try {
            DeviceSignIn.signIn(compose, server)
            val session = checkNotNull(SemaphoreHost.current())
            block(scenario, session.model)
        } finally {
            ConnectionService.stop(context)
            until("the service stopped") { !ConnectionService.running }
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
        }
    }

    @Test
    fun theInboxOpensADmThatIsAnsweredAndADmNotificationOpensItsConversation() {
        val server = argument("server")
        runApp(server) { scenario, model ->
            // The dock's Inbox, with the count in its name, opens the inbox.
            until("the inbox count") { model.store.inbox.counts.value.total > 0 }
            val inboxButton = hasContentDescription(InboxText.TITLE, substring = true) and hasClickAction()
            waitFor(inboxButton)
            compose.onNode(inboxButton).whenStill(compose).performClick()
            waitFor(hasText("Launch crew 🚀", substring = true))
            assertEquals(Route.Inbox, model.navigator.top)

            val dms = (model.store.inbox.state.value.dms as Load.Ready).value
            val kwame = dms.first { !it.isGroup && it.people.single().name == "kwam3" }
            val priya = dms.first { !it.isGroup && it.people.single().name == "pri" }

            // A live DM lands in the list.
            postDm(server, kwame.id, kwame.people.single().id, "a DM from the device test")
            waitFor(hasText("a DM from the device test"))

            // Its row opens the conversation, with the message in it; a reply goes from its composer.
            compose.onNode(hasText("kwam3") and hasClickAction()).whenStill(compose).performClick()
            until("the conversation on top") { model.navigator.top == Route.Dm(kwame.id) }
            waitFor(hasText("a DM from the device test"))
            waitFor(hasSetTextAction())
            compose.onNode(hasSetTextAction()).performTextInput("a reply from the device")
            compose.onNode(hasContentDescription(ComposerText.SEND) and hasClickAction()).whenStill(compose).performClick()
            until("the reply sent") {
                model.dmChat(kwame.id).state.value.messages.lastOrNull()
                    ?.let { it.state == MessageState.Sent && it.pieces.joinToString("") { p -> p.text } == "a reply from the device" } == true
            }
            waitFor(hasText("a reply from the device"))

            // Back returns to the inbox, where the conversation was read.
            scenario.onActivity { it.onBackPressedDispatcher.onBackPressed() }
            until("the inbox again") { model.navigator.top == Route.Inbox }
            until("kwame's conversation read") {
                (model.store.inbox.state.value.dms as? Load.Ready)?.value?.first { it.id == kwame.id }?.unread == 0
            }

            // In the background, a DM is posted to the shade; its tap opens that conversation.
            until("the connection service") { ConnectionService.running && SemaphoreHost.keepsConnected }
            shell("input keyevent KEYCODE_HOME")
            until("the activity stopped") { activitiesIn(Stage.STOPPED) == 1 && activitiesIn(Stage.RESUMED) == 0 }
            postDm(server, priya.id, priya.people.single().id, "a DM in the background")
            val tag = "dm:${priya.id}"
            until("the DM in the shade") { manager.activeNotifications.any { it.tag == tag } }
            val shown = manager.activeNotifications.first { it.tag == tag }.notification
            assertEquals(NotifyChannels.DIRECT_MESSAGES, shown.channelId)
            instrumentation.uiAutomation.adoptShellPermissionIdentity()
            try {
                val options = ActivityOptions.makeBasic()
                if (Build.VERSION.SDK_INT >= 34) {
                    options.setPendingIntentBackgroundActivityStartMode(ActivityOptions.MODE_BACKGROUND_ACTIVITY_START_ALLOWED)
                }
                shown.contentIntent.send(context, 0, null, null, null, null, options.toBundle())
            } finally {
                instrumentation.uiAutomation.dropShellPermissionIdentity()
            }
            until("the activity back") { activitiesIn(Stage.RESUMED) == 1 }
            until("the tapped conversation over the inbox") {
                model.navigator.stack.value == listOf(Route.Inbox, Route.Dm(priya.id))
            }
            waitFor(hasText("a DM in the background"))
        }
    }

    @Test
    fun newMessageFindsSomeoneStartsTheConversationAndItsDetailsOpen() {
        val server = argument("server")
        runApp(server) { scenario, model ->
            until("the inbox count") { model.store.inbox.counts.value.total > 0 }
            val inboxButton = hasContentDescription(InboxText.TITLE, substring = true) and hasClickAction()
            waitFor(inboxButton)
            compose.onNode(inboxButton).whenStill(compose).performClick()
            waitFor(hasText("Launch crew 🚀", substring = true))
            until("the inbox's DMs") { (model.store.inbox.state.value.dms as? Load.Ready)?.value?.size == 5 }

            // The header's button opens the picker: a name that finds no one says so.
            compose.onNode(hasContentDescription(PeopleText.NEW_MESSAGE) and hasClickAction()).whenStill(compose).performClick()
            waitFor(hasText(PeopleText.idle(PickerMode.NewMessage)))
            waitFor(hasSetTextAction())
            compose.onNode(hasSetTextAction()).performTextInput("zzzz")
            waitFor(hasText(PeopleText.NO_ONE_FOUND))

            // A name that finds someone: the row picks them, the button makes the conversation.
            compose.onNode(hasSetTextAction()).performTextReplacement("noah")
            waitFor(hasText("noahbody") and hasClickAction())
            compose.onNode(hasText("noahbody") and hasClickAction()).whenStill(compose).performClick()
            waitFor(hasContentDescription(PeopleText.removeChip("noahbody")))
            compose.onNode(hasText("Message") and hasClickAction()).whenStill(compose).performClick()

            // It opens over the inbox, with its (empty) composer.
            until("the new conversation over the inbox") {
                val stack = model.navigator.stack.value
                stack.size == 2 && stack.first() == Route.Inbox && stack.last() is Route.Dm
            }
            waitFor(hasSetTextAction())

            // Its details: the person; Back closes the sheet, then leaves the conversation.
            compose.onNode(hasContentDescription(PeopleText.DETAILS) and hasClickAction()).whenStill(compose).performClick()
            waitFor(hasText("@noahbody"))
            scenario.onActivity { it.onBackPressedDispatcher.onBackPressed() }
            until("the sheet closed") { compose.onAllNodes(hasText("@noahbody")).fetchSemanticsNodes().isEmpty() }
            assertTrue("the conversation is still open", model.navigator.top is Route.Dm)
            scenario.onActivity { it.onBackPressedDispatcher.onBackPressed() }
            until("the inbox again") { model.navigator.top == Route.Inbox }
            // On the All tab a conversation with no messages yet sorts after everything dated, below
            // the fold under the Friends entry: scrolled to, not assumed on screen.
            waitFor(hasTestTag(InboxText.LIST_TAG))
            compose.onNode(hasTestTag(InboxText.LIST_TAG)).performScrollToNode(hasText("noahbody"))
            waitFor(hasText("noahbody") and hasClickAction())
        }
    }
}
