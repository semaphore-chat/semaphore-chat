// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.view.View
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.isEnabled
import androidx.compose.ui.test.junit4.createEmptyComposeRule
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTouchInput
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import app.semaphorechat.android.screens.ChannelMenuText
import java.io.File
import java.net.InetSocketAddress
import java.net.Socket
import java.net.URI
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/**
 * The channel sheet on the emulator, against the fake server android-device-test.sh runs: a long
 * press on an unread channel row and Mark as read clears its mark; the header's Channel options
 * sets the channel's level to Nothing, which a restarted app reads back from the server.
 */
@OptIn(ExperimentalTestApi::class)
@RunWith(AndroidJUnit4::class)
class DeviceChannelMenuTest {
    @get:Rule
    val compose = createEmptyComposeRule()

    private val context = InstrumentationRegistry.getInstrumentation().targetContext
    private val arguments = InstrumentationRegistry.getArguments()

    @Before
    fun initNativeLib() {
        NativeLib.init(context)
    }

    /** The permission prompt would cover the screens this drives: it counts as asked already. */
    @Before
    fun noNotificationPrompt() {
        context.getSharedPreferences(NotificationPermission.PREFS, android.content.Context.MODE_PRIVATE)
            .edit().putBoolean(NotificationPermission.ASKED, true).commit()
    }

    private fun argument(name: String): String {
        val value = arguments.getString(name)
        assumeTrue("native/scripts/android-device-test.sh passes -e $name", value != null)
        return value!!
    }

    private fun waitFor(matcher: SemanticsMatcher, timeoutMs: Long = DeviceSignIn.timeoutMs) {
        DeviceUi.waitUntilAtLeastOneExists(compose, matcher, timeoutMs)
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

    private fun closeAndAwaitDetach(scenario: ActivityScenario<MainActivity>) {
        val detached = CountDownLatch(1)
        scenario.onActivity { activity ->
            activity.window.decorView.addOnAttachStateChangeListener(object : View.OnAttachStateChangeListener {
                override fun onViewAttachedToWindow(v: View) = Unit
                override fun onViewDetachedFromWindow(v: View) = detached.countDown()
            })
        }
        scenario.close()
        check(detached.await(30, TimeUnit.SECONDS)) { "the closed activity's window was never detached" }
    }

    /** The community home's #general row, read or unread. */
    private fun generalRow(unread: Boolean) = hasText("general") and hasClickAction() and SemanticsMatcher("unread is $unread") { node ->
        (node.config.getOrNull(SemanticsProperties.StateDescription)?.contains("unread") == true) == unread
    }

    private fun openGeneralOptions() {
        waitFor(hasText("general") and hasClickAction())
        compose.onNode(hasText("general") and hasClickAction()).whenStill(compose).performClick()
        waitFor(hasContentDescription(ChannelMenuText.OPEN))
        compose.onNode(hasContentDescription(ChannelMenuText.OPEN)).whenStill(compose).performClick()
        waitFor(hasText(ChannelMenuText.title("general")))
    }

    @Test
    fun markAsReadFromALongPressAndALevelThatSurvivesARestart() {
        val server = argument("server")
        val channel = argument("channel")
        val author = argument("author")
        runBlocking { SemaphoreHost.shutdownForTest() }
        listOf("core", "secrets", "last-community").forEach { File(context.noBackupFilesDir, it).deleteRecursively() }

        val first = ActivityScenario.launch(MainActivity::class.java)
        DeviceSignIn.signIn(compose, server)

        // A new message while the reader is on the community home: #general is unread.
        waitFor(hasText("general") and hasClickAction())
        control(server, "advance_clock", """{"ms":1}""")
        control(server, "post_as", """{"channelId":"$channel","authorId":"$author","text":"channel sheet test","broadcast":true}""")
        waitFor(generalRow(unread = true))

        // Long press: the channel sheet; Mark as read closes it and the row's mark goes.
        compose.onNode(generalRow(unread = true)).whenStill(compose).performTouchInput { longClick() }
        waitFor(hasText(ChannelMenuText.MARK_READ) and isEnabled())
        compose.onNode(hasText(ChannelMenuText.MARK_READ)).whenStill(compose).performClick()
        DeviceUi.waitUntilDoesNotExist(compose, hasText(ChannelMenuText.MARK_READ), DeviceSignIn.timeoutMs)
        waitFor(generalRow(unread = false))

        // The header's Channel options: Notifications, then Nothing.
        openGeneralOptions()
        waitFor(hasText(ChannelMenuText.NOTIFICATIONS) and isEnabled())
        compose.onNode(hasText(ChannelMenuText.NOTIFICATIONS) and hasClickAction()).whenStill(compose).performClick()
        waitFor(hasText("Nothing"))
        compose.onNode(hasText("Nothing") and hasClickAction()).whenStill(compose).performClick()
        DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) {
            compose.onAllNodes(hasText("Nothing") and SemanticsMatcher.expectValue(SemanticsProperties.Selected, true))
                .fetchSemanticsNodes().isNotEmpty()
        }
        closeAndAwaitDetach(first)
        runBlocking { SemaphoreHost.shutdownForTest() }

        // A new core over the kept session: the level comes back from the server.
        val second = ActivityScenario.launch(MainActivity::class.java)
        openGeneralOptions()
        waitFor(hasText("Nothing"))
        // Leave the shared fake server as it was: back to the default.
        compose.onNode(hasText(ChannelMenuText.NOTIFICATIONS) and hasClickAction()).whenStill(compose).performClick()
        waitFor(hasText("Default (", substring = true))
        compose.onNode(hasText("Default (", substring = true) and hasClickAction()).whenStill(compose).performClick()
        DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) {
            compose.onAllNodes(hasText("Default (", substring = true) and SemanticsMatcher.expectValue(SemanticsProperties.Selected, true))
                .fetchSemanticsNodes().isNotEmpty()
        }
        closeAndAwaitDetach(second)
        runBlocking { SemaphoreHost.shutdownForTest() }
    }
}
