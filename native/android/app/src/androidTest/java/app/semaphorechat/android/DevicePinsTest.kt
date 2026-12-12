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
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.junit4.createEmptyComposeRule
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTouchInput
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import app.semaphorechat.android.screens.ChannelMenuText
import app.semaphorechat.android.screens.MessageActionText
import app.semaphorechat.android.screens.PinsText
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
 * A channel's pinned messages on the emulator (#1161), against the fake server
 * android-device-test.sh runs: a message pinned from its actions shows in the sheet the channel
 * sheet's "Pinned messages" opens; once newer messages have pushed it off the screen, tapping it
 * closes the sheet and scrolls the chat back to it; Unpin from the sheet takes it away, leaving
 * the empty state.
 */
@OptIn(ExperimentalTestApi::class)
@RunWith(AndroidJUnit4::class)
class DevicePinsTest {
    private companion object {
        /** Enough newer messages to push the pinned one off a phone screen. */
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

    private fun openPins() {
        waitFor(hasContentDescription(ChannelMenuText.OPEN))
        compose.onNode(hasContentDescription(ChannelMenuText.OPEN)).whenStill(compose).performClick()
        waitFor(hasText(ChannelMenuText.PINNED, substring = true) and hasClickAction())
        compose.onNode(hasText(ChannelMenuText.PINNED, substring = true) and hasClickAction()).whenStill(compose).performClick()
        waitFor(hasTestTag(PinsText.SHEET_TAG))
    }

    @Test
    fun aPinShowsInTheSheetJumpsAndUnpins() {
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
        control(server, "post_as", """{"channelId":"$channel","authorId":"$author","text":"pin this on the device","broadcast":true}""")
        waitFor(hasText("pin this on the device"))

        // Pinned from the message's actions.
        compose.onNode(hasText("pin this on the device")).whenStill(compose).performTouchInput { longClick() }
        waitFor(hasText(MessageActionText.PIN) and hasClickAction())
        compose.onNode(hasText(MessageActionText.PIN) and hasClickAction()).whenStill(compose).performClick()
        DeviceUi.waitUntilDoesNotExist(compose, hasText(MessageActionText.PIN), DeviceSignIn.timeoutMs)

        // Newer messages push it off the screen: only the jump can bring it back.
        repeat(FILLER) { index ->
            control(server, "advance_clock", """{"ms":1}""")
            control(server, "post_as", """{"channelId":"$channel","authorId":"$author","text":"filler $index","broadcast":true}""")
        }
        waitFor(hasText("filler ${FILLER - 1}"))
        DeviceUi.waitUntilDoesNotExist(compose, hasText("pin this on the device"), DeviceSignIn.timeoutMs)

        // The sheet lists it; a tap closes the sheet and scrolls the chat back to the message.
        openPins()
        val row = hasText("pin this on the device") and hasClickAction() and hasAnyAncestor(hasTestTag(PinsText.SHEET_TAG))
        waitFor(row)
        compose.onNode(row).whenStill(compose).performClick()
        DeviceUi.waitUntilDoesNotExist(compose, hasTestTag(PinsText.SHEET_TAG), DeviceSignIn.timeoutMs)
        waitFor(hasText("pin this on the device"))

        // Unpin from the sheet: the row goes, and with no other pin the empty state shows.
        openPins()
        waitFor(row)
        val unpin = hasContentDescription("Unpin the message from", substring = true)
        compose.onNode(unpin).whenStill(compose).performClick()
        DeviceUi.waitUntilDoesNotExist(compose, row, DeviceSignIn.timeoutMs)
        waitFor(hasText(PinsText.EMPTY))
        closeAndAwaitDetach(scenario)
        runBlocking { SemaphoreHost.shutdownForTest() }
    }
}
