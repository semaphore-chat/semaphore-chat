// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.content.Context
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.isToggleable
import androidx.compose.ui.test.junit4.createEmptyComposeRule
import androidx.compose.ui.test.performClick
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import app.semaphorechat.android.kit.chat.RemoteTags
import app.semaphorechat.android.screens.Route
import app.semaphorechat.android.screens.SettingsSection
import app.semaphorechat.android.screens.SettingsText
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
 * Link cards and GIFs on the emulator, through the real activity against the fake server: with
 * pictures from other sites on (the server's default) a GIF message draws its GIF and a link card
 * its picture; Settings > Privacy turns them off, and then the GIF is its link again, the card keeps
 * its words without its picture, and the fake server sees no more picture requests.
 */
@OptIn(ExperimentalTestApi::class)
@RunWith(AndroidJUnit4::class)
class DeviceRemoteContentTest {
    @get:Rule
    val compose = createEmptyComposeRule()

    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val context = instrumentation.targetContext
    private val arguments = InstrumentationRegistry.getArguments()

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
            Thread.sleep(20)
        }
    }

    /** The fake server's control API over a plain socket; the answer's body. */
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
            return response
        }
    }

    /** How many pictures the fake server's stand-in for other sites has served so far. */
    private fun pictureRequests(server: String): Int =
        Regex("\"operation\":\"Fixture_image\"").findAll(control(server, "requests", "{}")).count()

    private fun cardImages(): Int =
        compose.onAllNodes(hasTestTag(RemoteTags.CARD_IMAGE), useUnmergedTree = true).fetchSemanticsNodes().size

    @Test
    fun cardsAndGifsDrawTheirPicturesUntilPrivacyTurnsThemOff() {
        val server = argument("server")
        val channel = argument("channel")
        val author = argument("author")
        runBlocking { SemaphoreHost.shutdownForTest() }
        listOf("core", "secrets", "last-community").forEach { File(context.noBackupFilesDir, it).deleteRecursively() }
        context.getSharedPreferences(PrefsRemoteContent.FILE, Context.MODE_PRIVATE).edit().clear().commit()

        val gif = "$server/__fixtures/device-remote.gif"
        val picture = "$server/__fixtures/device-remote.png"
        control(server, "advance_clock", """{"ms":1}""")
        control(server, "post_as", """{"channelId":"$channel","authorId":"$author","text":"device card ","linkPreview":{"url":"https://example.invalid/device","title":"A device article","description":"Its picture is on another site.","siteName":"Example","imageUrl":"$picture"}}""")
        control(server, "advance_clock", """{"ms":1}""")
        control(server, "post_as", """{"channelId":"$channel","authorId":"$author","text":"$gif"}""")

        val scenario = ActivityScenario.launch(MainActivity::class.java)
        try {
            DeviceSignIn.signIn(compose, server)
            val session = checkNotNull(SemaphoreHost.current())
            // The emulator reaches the fake server at 10.0.2.2, a private address the app's fetcher
            // never asks; the test lets it, as desktop's rig does.
            session.host.allowPrivateMediaForTests()
            val model = session.model
            val remote = checkNotNull(model.remoteContent)

            waitFor(hasText("general") and hasClickAction())
            compose.onNode(hasText("general") and hasClickAction()).whenStill(compose).performClick()
            until("pictures from other sites on") { remote.allowed.value }

            // On: the GIF draws instead of its link, and the card has its picture.
            waitFor(hasTestTag(RemoteTags.GIF))
            // The picture's box is inside the card's merged node: looked for in the unmerged tree.
            until("the card's picture") { cardImages() > 0 }
            waitFor(hasText("A device article"))
            until("both pictures fetched") { pictureRequests(server) >= 2 }

            // Settings > Privacy: the switch off.
            instrumentation.runOnMainSync { model.openSettings() }
            waitFor(hasTestTag("settings-row-Privacy"))
            compose.onNode(hasTestTag("settings-row-Privacy")).whenStill(compose).performClick()
            until("the privacy section") { model.navigator.top == Route.Settings(SettingsSection.Privacy) }
            waitFor(isToggleable() and hasText(SettingsText.REMOTE_CONTENT_LABEL, substring = true))
            compose.onNode(isToggleable() and hasText(SettingsText.REMOTE_CONTENT_LABEL, substring = true)).whenStill(compose).performClick()
            until("pictures off") { !remote.allowed.value }
            until("saved") { remote.privacy.value.let { it.ready && !it.on && !it.saving } }
            val off = pictureRequests(server)

            // Back to the channel: the GIF is its link, the card keeps its words, no picture is asked for.
            scenario.onActivity { it.onBackPressedDispatcher.onBackPressed() }
            until("the settings list") { model.navigator.top == Route.Settings() }
            scenario.onActivity { it.onBackPressedDispatcher.onBackPressed() }
            until("the channel") { model.navigator.top !is Route.Settings }
            waitFor(hasText(gif, substring = true))
            waitFor(hasText("A device article"))
            DeviceUi.waitUntilDoesNotExist(compose, hasTestTag(RemoteTags.GIF), DeviceSignIn.timeoutMs)
            assertEquals("no card picture", 0, cardImages())
            assertEquals("no picture asked for while off", off, pictureRequests(server))

            // The server's default again, for the tests after this one.
            remote.set(true)
            until("pictures on again") { remote.allowed.value }
        } finally {
            runCatching { scenario.close() }
            runBlocking { SemaphoreHost.shutdownForTest() }
        }
    }
}
