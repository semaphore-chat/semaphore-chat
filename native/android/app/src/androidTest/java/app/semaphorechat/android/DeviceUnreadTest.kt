// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createEmptyComposeRule
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.swipe
import androidx.compose.ui.geometry.Offset
import androidx.lifecycle.Lifecycle
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import app.semaphorechat.android.kit.chat.UNREAD_BAR_MARK_READ
import app.semaphorechat.android.screens.ChatText
import app.semaphorechat.android.screens.MessageActionText
import app.semaphorechat.android.screens.Route
import app.semaphorechat.android.screens.ThreadText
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
 * The unread divider on the emulator (#1173), through the real activity against the fake server
 * native/scripts/android-device-test.sh runs: #lfg with 40 unread opens at the "New" divider,
 * reading on below it brings the "new messages" bar, whose tap goes back to the divider, and its
 * "Mark as read" takes the bar and the divider away. The place read at then stays through a
 * recreated activity, the app in the background, and a thread or settings over the channel (#1415);
 * after another visit to the channel list it lands at the new first unread.
 */
@OptIn(ExperimentalTestApi::class)
@RunWith(AndroidJUnit4::class)
class DeviceUnreadTest {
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

    private fun none(matcher: SemanticsMatcher) = compose.onAllNodes(matcher).fetchSemanticsNodes().isEmpty()

    /** The fake server's control API, over a plain socket (Android's cleartext policy is the platform stacks'). */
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

    /** The first "device unread N" on screen: where the reader is. */
    private fun rowOnScreen(): String = checkNotNull(
        (0 until 45).map { "device unread $it" }.firstOrNull { text ->
            compose.onAllNodes(hasText(text)).fetchSemanticsNodes().isNotEmpty() && runCatching { compose.onNode(hasText(text)).assertIsDisplayed() }.isSuccess
        },
    ) { "no row on screen" }

    private fun assertStillAt(row: String, after: String) {
        waitFor(hasText(row))
        compose.waitForIdle()
        assertTrue("the place moved after $after: $row", runCatching { compose.onNode(hasText(row)).assertIsDisplayed() }.isSuccess)
    }

    private fun toNewest() {
        repeat(12) { readOn() }
    }

    /** A slow swipe of a third of the list toward the newest rows, so no fling skips past. */
    private fun readOn() {
        compose.onNode(hasTestTag(ChatText.LIST_TAG)).whenStill(compose).performTouchInput {
            swipe(Offset(centerX, centerY + height / 6f), Offset(centerX, centerY - height / 6f), durationMillis = 400)
        }
        compose.waitForIdle()
    }

    @Test
    fun manyUnreadOpenAtTheDividerAndTheBarJumpsBackAndMarksRead() {
        val server = argument("server")
        val channel = argument("bulkChannel")
        val author = argument("author")
        runBlocking { SemaphoreHost.shutdownForTest() }
        listOf("core", "secrets", "last-community").forEach { File(context.noBackupFilesDir, it).deleteRecursively() }
        // 45 new rows, the newest 40 of them unread: more than the newest page holds.
        repeat(45) {
            control(server, "advance_clock", """{"ms":1}""")
            control(server, "post_as", """{"channelId":"$channel","authorId":"$author","text":"device unread $it","broadcast":false}""")
        }
        control(server, "set_unread", """{"contextId":"$channel","unreadCount":40}""")

        val scenario = ActivityScenario.launch(MainActivity::class.java)
        try {
            DeviceSignIn.signIn(compose, server)
            waitFor(hasText("lfg") and hasClickAction())
            compose.onNode(hasText("lfg") and hasClickAction()).whenStill(compose).performClick()

            // Opened at the divider, the first unread under it, no bar yet.
            val divider = hasText(ChatText.UNREAD)
            waitFor(divider)
            waitFor(hasText("device unread 5"))
            compose.onNode(divider).assertIsDisplayed()
            compose.onNode(hasText("device unread 5")).assertIsDisplayed()
            assertTrue("no bar with the divider on screen", none(hasText(UNREAD_BAR_MARK_READ)))

            // Reading on below the divider: the bar.
            val bar = hasText("40 new messages", substring = true) and hasClickAction()
            var swipes = 0
            while (none(bar)) {
                readOn()
                check(++swipes < 20) { "the bar never showed" }
            }
            compose.onNode(bar).whenStill(compose).performClick()
            waitFor(divider)
            compose.onNode(divider).assertIsDisplayed()

            // Again below it, then "Mark as read": the bar and the divider go.
            swipes = 0
            while (none(bar)) {
                readOn()
                check(++swipes < 20) { "the bar never came back" }
            }
            compose.onNode(hasText(UNREAD_BAR_MARK_READ) and hasClickAction()).whenStill(compose).performClick()
            compose.waitUntil(DeviceSignIn.timeoutMs) { none(bar) && none(divider) }

            // Reading older rows: the place stays through everything Back or the app returns from.
            repeat(3) {
                compose.onNode(hasTestTag(ChatText.LIST_TAG)).whenStill(compose).performTouchInput {
                    swipe(Offset(centerX, centerY - height / 6f), Offset(centerX, centerY + height / 6f), durationMillis = 400)
                }
                compose.waitForIdle()
            }
            val row = rowOnScreen()
            scenario.recreate()
            assertStillAt(row, "a recreated activity")
            scenario.moveToState(Lifecycle.State.CREATED)
            scenario.moveToState(Lifecycle.State.RESUMED)
            assertStillAt(row, "the background")

            val session = checkNotNull(SemaphoreHost.current())
            val community = checkNotNull((session.model.navigator.top as? Route.Channel)?.communityId)
            session.model.openSettings()
            waitFor(hasText("Settings"))
            scenario.onActivity { it.onBackPressedDispatcher.onBackPressed() }
            assertStillAt(row, "settings")
            // From its row, a few below the first on screen, as a reader opens it. Where that row
            // is drawn is compared too: a jump to the parent would leave the rows above it in view.
            val parent = "device unread ${row.substringAfterLast(' ').toInt() + 3}"
            fun top() = compose.onNode(hasText(parent)).whenStill(compose).fetchSemanticsNode().boundsInRoot.top
            val before = top()
            compose.onNode(hasText(parent)).whenStill(compose).performTouchInput { longClick() }
            waitFor(hasText(MessageActionText.REPLY_IN_THREAD) and hasClickAction())
            compose.onNode(hasText(MessageActionText.REPLY_IN_THREAD) and hasClickAction()).whenStill(compose).performClick()
            waitFor(hasText(ThreadText.TITLE))
            scenario.onActivity { it.onBackPressedDispatcher.onBackPressed() }
            assertStillAt(row, "a thread")
            assertEquals("the list moved under the thread", before, top(), 1f)

            // At the newest, then settings, or friends, over the channel: what arrives is not read.
            fun readMarks() = Regex("\"event\":\"markAsRead\"[^{}]*\"payload\":\\{[^{}]*\"$channel\"")
                .findAll(control(server, "requests", "{}")).count()
            fun unreadNow() = session.host.core().let { core -> core.communities().flatMap { core.channels(it.id) } }
                .firstOrNull { it.id == channel }?.unreadCount ?: 0u
            fun arrivesUnread(cover: () -> Unit, uncover: () -> Unit) {
                toNewest()
                compose.waitUntil(DeviceSignIn.timeoutMs) { unreadNow() == 0u }
                cover()
                compose.waitForIdle()
                val marks = readMarks()
                control(server, "advance_clock", """{"ms":1}""")
                control(server, "post_as", """{"channelId":"$channel","authorId":"$author","text":"device covered","broadcast":true}""")
                compose.waitUntil(DeviceSignIn.timeoutMs) { unreadNow() >= 1u }
                assertTrue("read while covered", readMarks() == marks)
                uncover()
                compose.waitUntil(DeviceSignIn.timeoutMs) { readMarks() > marks && unreadNow() == 0u }
            }
            fun back() = scenario.onActivity { it.onBackPressedDispatcher.onBackPressed() }
            arrivesUnread({ session.model.openSettings() }, ::back)
            // Friends is a place of its own: the channel is left, and coming back is another visit.
            arrivesUnread({ session.model.openFriends() }) {
                session.model.openCommunity(community)
                waitFor(hasText("lfg") and hasClickAction())
                compose.onNode(hasText("lfg") and hasClickAction()).whenStill(compose).performClick()
            }

            // Read to the newest, then more than a screenful arrives under a cover: back at the
            // first of them, and none read. Under settings the list is composed again; under a
            // message's sheet it stays composed.
            fun returnsToTheDivider(name: String, cover: () -> Unit) {
                toNewest()
                compose.waitUntil(DeviceSignIn.timeoutMs) { unreadNow() == 0u }
                cover()
                compose.waitForIdle()
                val marks = readMarks()
                repeat(30) {
                    control(server, "advance_clock", """{"ms":1}""")
                    control(server, "post_as", """{"channelId":"$channel","authorId":"$author","text":"$name $it","broadcast":true}""")
                }
                compose.waitUntil(DeviceSignIn.timeoutMs) { unreadNow() >= 30u }
                assertTrue("read while covered", readMarks() == marks)
                back()
                waitFor(divider)
                waitFor(hasText("$name 0"))
                compose.waitForIdle()
                compose.onNode(divider).assertIsDisplayed()
                compose.onNode(hasText("$name 0")).assertIsDisplayed()
                assertTrue("read unseen after $name", readMarks() == marks && unreadNow() >= 30u)
                toNewest()
                compose.waitUntil(DeviceSignIn.timeoutMs) { readMarks() > marks && unreadNow() == 0u }
            }
            returnsToTheDivider("device flood settings") {
                session.model.openSettings()
                waitFor(hasText("Settings"))
            }
            returnsToTheDivider("device flood sheet") {
                val newest = hasText("device flood settings 29")
                waitFor(newest)
                compose.onNode(newest).whenStill(compose).performTouchInput { longClick() }
                waitFor(hasText(MessageActionText.REPLY_IN_THREAD) and hasClickAction())
            }

            // Back to the channels; 30 more arrive meanwhile. Opened again, the list lands at the
            // first of them, not at the last visit's divider.
            scenario.onActivity { it.onBackPressedDispatcher.onBackPressed() }
            compose.waitForIdle()
            repeat(30) {
                control(server, "advance_clock", """{"ms":1}""")
                control(server, "post_as", """{"channelId":"$channel","authorId":"$author","text":"device again $it","broadcast":true}""")
            }
            val core = checkNotNull(SemaphoreHost.current()).host.core()
            fun unread() = core.communities().flatMap { core.channels(it.id) }.firstOrNull { it.id == channel }?.unreadCount ?: 0u
            compose.waitUntil(DeviceSignIn.timeoutMs) { unread() >= 30u }
            waitFor(hasText("lfg") and hasClickAction())
            compose.onNode(hasText("lfg") and hasClickAction()).whenStill(compose).performClick()
            waitFor(divider)
            waitFor(hasText("device again 0"))
            compose.onNode(divider).assertIsDisplayed()
            compose.onNode(hasText("device again 0")).assertIsDisplayed()
        } finally {
            control(server, "set_unread", """{"contextId":"$channel","unreadCount":0}""")
            scenario.close()
            runBlocking { SemaphoreHost.shutdownForTest() }
        }
    }
}
