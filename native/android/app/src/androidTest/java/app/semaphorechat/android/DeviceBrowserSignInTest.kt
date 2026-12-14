// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createEmptyComposeRule
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import androidx.test.runner.lifecycle.ActivityLifecycleMonitorRegistry
import androidx.test.runner.lifecycle.Stage
import app.semaphorechat.android.screens.BrowserSignIn
import app.semaphorechat.android.screens.BrowserSignInText
import app.semaphorechat.android.screens.Route
import java.io.File
import java.net.InetSocketAddress
import java.net.Socket
import java.net.URI
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/**
 * Sign in with browser on the emulator (#1170). The emulator image has no browser, so the test
 * catches the page the app would open in a Custom Tab (SemaphoreHost.browserOpenerForTest), plays
 * the browser's approval on the fake server, and sends the link the page would: a real `VIEW`
 * intent for `app.semaphorechat.android://sign-in?…`, pinned to the app's package as the page's
 * `intent:` URL is, resolved by the manifest to BrowserSignInActivity. A link with another
 * attempt's state changes nothing; the right one signs in and the app is back on top.
 */
@OptIn(ExperimentalTestApi::class)
@RunWith(AndroidJUnit4::class)
class DeviceBrowserSignInTest {
    @get:Rule
    val compose = createEmptyComposeRule()

    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val context = instrumentation.targetContext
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

    @After
    fun noOpener() {
        SemaphoreHost.browserOpenerForTest = null
    }

    private fun argument(name: String): String {
        val value = arguments.getString(name)
        assumeTrue("native/scripts/android-device-test.sh passes -e $name", value != null)
        return value!!
    }

    /** The fake server's control API over a plain socket; its JSON answer. */
    private fun control(server: String, name: String, json: String): String {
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
            return response.substringAfter("\r\n\r\n")
        }
    }

    /** What the browser does with the page's `intent:` URL: a VIEW intent for the app's package. */
    private fun amStart(link: String) {
        // No shell runs this: the `&` and `?` in the link are passed as they are.
        val command = "am start -a android.intent.action.VIEW -c android.intent.category.BROWSABLE -p ${context.packageName} -d $link"
        instrumentation.uiAutomation.executeShellCommand(command).close()
    }

    private fun param(query: String, name: String): String =
        query.split('&').first { it.startsWith("$name=") }.substringAfter('=')

    private fun browser(): BrowserSignIn? = SemaphoreHost.current()?.model?.auth?.browser?.value

    /** For the teardown, where no compose hierarchy may be left to wait through. */
    private fun until(what: String, condition: () -> Boolean) {
        val deadline = System.nanoTime() + 30_000L * 1_000_000
        while (!condition()) {
            check(System.nanoTime() < deadline) { "timed out waiting for $what" }
            Thread.sleep(50)
        }
    }

    private fun activitiesIn(stage: Stage): List<android.app.Activity> {
        var activities = emptyList<android.app.Activity>()
        instrumentation.runOnMainSync {
            activities = ActivityLifecycleMonitorRegistry.getInstance().getActivitiesInStage(stage).toList()
        }
        return activities
    }

    /**
     * The app is back in front: MainActivity resumed, and the sign-in receiver gone. (Not the
     * scenario's state: MainActivity takes the receiver's intent in onNewIntent, after which the
     * scenario no longer follows it.)
     */
    private fun appInFront(): Boolean =
        activitiesIn(Stage.RESUMED).let { resumed -> resumed.size == 1 && resumed[0] is MainActivity }

    @Test
    fun theBrowsersLinkSignsInAndBringsTheAppBack() {
        val server = argument("server")
        runBlocking { SemaphoreHost.shutdownForTest() }
        listOf("core", "secrets", "last-community").forEach { File(context.noBackupFilesDir, it).deleteRecursively() }
        val opened = java.util.concurrent.atomic.AtomicReference<String?>(null)
        SemaphoreHost.browserOpenerForTest = { opened.set(it) }

        // A code that comes back with no session (the process was killed while the browser was
        // open): its attempt is gone, and sign-in says so once the app is up.
        SemaphoreHost.finishBrowserSignIn("$BROWSER_SIGN_IN_LINK?code=c0deC0deC0deC0deC0deC0deC0deC0deC0deC0de_-x&state=gone")

        val scenario = ActivityScenario.launch(MainActivity::class.java)
        try {
            // Connect, past the plain-http step, to the sign-in form.
            val timeout = DeviceSignIn.timeoutMs
            DeviceSignIn.toForm(compose, server)
            DeviceUi.waitUntilAtLeastOneExists(compose, hasText(BrowserSignInText.EXPIRED), timeout)

            // Sign in with browser: the page the Custom Tab would open.
            val button = hasText(BrowserSignInText.BUTTON) and hasClickAction()
            DeviceUi.waitUntilAtLeastOneExists(compose, button, timeout)
            compose.onNode(button).performScrollTo().whenStill(compose).performClick()
            DeviceUi.waitUntil(compose, timeout) { opened.get() != null }
            DeviceUi.waitUntilAtLeastOneExists(compose, hasText(BrowserSignInText.WAITING), timeout)
            val query = opened.get()!!.substringAfter('?')
            assertEquals("android", param(query, "return"))
            val state = param(query, "state")

            // Another attempt's link: nothing happens, and the app still waits.
            amStart("$BROWSER_SIGN_IN_LINK?code=c0deC0deC0deC0deC0deC0deC0deC0deC0deC0de_-x&state=nope")
            compose.waitForIdle()
            DeviceUi.waitUntil(compose, timeout) { appInFront() && browser() == BrowserSignIn.Waiting }

            // The browser approves (the fake server plays it) and comes back with the code.
            val answer = control(server, "approve_desktop", """{"challenge":"${param(query, "challenge")}"}""")
            val code = Regex("\"code\":\"([A-Za-z0-9_-]{43})\"").find(answer)!!.groupValues[1]
            amStart("$BROWSER_SIGN_IN_LINK?code=$code&state=$state")
            DeviceUi.waitUntilAtLeastOneExists(compose, hasText(DeviceSignIn.FIRST_COMMUNITY), timeout)
            DeviceUi.waitUntil(compose, timeout) {
                appInFront() && SemaphoreHost.current()?.model?.navigator?.top is Route.Community
            }
            assertEquals(BrowserSignIn.Idle, browser())
        } finally {
            ConnectionService.stop(context)
            until("the service stopped") { !ConnectionService.running }
            runCatching { scenario.close() }
            val stages = listOf(Stage.RESUMED, Stage.PAUSED, Stage.STARTED, Stage.STOPPED, Stage.CREATED)
            instrumentation.runOnMainSync {
                val registry = ActivityLifecycleMonitorRegistry.getInstance()
                stages.flatMap { registry.getActivitiesInStage(it) }.forEach { it.finish() }
            }
            until("every activity gone") { stages.sumOf { activitiesIn(it).size } == 0 }
            runBlocking { SemaphoreHost.shutdownForTest() }
        }
    }
}
