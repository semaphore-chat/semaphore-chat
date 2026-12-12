// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.view.View
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.junit4.createEmptyComposeRule
import androidx.compose.ui.test.performClick
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import app.semaphorechat.android.screens.ChannelMenuText
import app.semaphorechat.android.screens.SearchText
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
 * Message search on the emulator (#1171), against the fake server android-device-test.sh runs: a
 * message pushed off the screen by newer ones is found from the channel sheet's "Search
 * messages", and tapping the result takes the search away and scrolls the chat back to it.
 */
@OptIn(ExperimentalTestApi::class)
@RunWith(AndroidJUnit4::class)
class DeviceSearchTest {
    private companion object {
        /** Enough newer messages to push the one searched for off a phone screen. */
        const val FILLER = 30
    }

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

    @Test
    fun aResultFromTheChannelSheetScrollsTheChatBackToIt() {
        val server = argument("server")
        val channel = argument("channel")
        val author = argument("author")
        runBlocking { SemaphoreHost.shutdownForTest() }
        listOf("core", "secrets", "last-community").forEach { File(context.noBackupFilesDir, it).deleteRecursively() }

        val scenario = ActivityScenario.launch(MainActivity::class.java)
        DeviceSignIn.signIn(compose, server)
        waitFor(hasText("general") and hasClickAction())
        compose.onNode(hasText("general") and hasClickAction()).whenStill(compose).performClick()
        control(server, "advance_clock", """{"ms":1}""")
        control(server, "post_as", """{"channelId":"$channel","authorId":"$author","text":"kingfisher on the device","broadcast":true}""")
        waitFor(hasText("kingfisher on the device"))
        repeat(FILLER) { index ->
            control(server, "advance_clock", """{"ms":1}""")
            control(server, "post_as", """{"channelId":"$channel","authorId":"$author","text":"filler $index","broadcast":true}""")
        }
        waitFor(hasText("filler ${FILLER - 1}"))
        DeviceUi.waitUntilDoesNotExist(compose, hasText("kingfisher on the device"), DeviceSignIn.timeoutMs)

        // Channel options, Search messages: the screen, its field.
        waitFor(hasContentDescription(ChannelMenuText.OPEN))
        compose.onNode(hasContentDescription(ChannelMenuText.OPEN)).whenStill(compose).performClick()
        waitFor(hasText(ChannelMenuText.SEARCH) and hasClickAction())
        compose.onNode(hasText(ChannelMenuText.SEARCH) and hasClickAction()).whenStill(compose).performClick()
        waitFor(hasSetTextAction())
        compose.onNode(hasSetTextAction()).whenStill(compose).performTextInput("kingfisher")

        // The result; a tap takes the search away and brings the message back on screen.
        val result = hasContentDescription("Show the message from", substring = true) and hasClickAction()
        waitFor(result)
        compose.onNode(result).whenStill(compose).performClick()
        DeviceUi.waitUntilDoesNotExist(compose, hasText(SearchText.HERE), DeviceSignIn.timeoutMs)
        waitFor(hasText("kingfisher on the device"))
        closeAndAwaitDetach(scenario)
        runBlocking { SemaphoreHost.shutdownForTest() }
    }
}
