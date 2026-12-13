// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createEmptyComposeRule
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextInput
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import app.semaphorechat.android.kit.chat.ComposerText
import app.semaphorechat.android.kit.chat.SEEN_LINE_TAG
import app.semaphorechat.android.screens.InboxText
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
 * DM "Seen by" on the emulator (#1173), through the real activity against the fake server
 * native/scripts/android-device-test.sh runs: in Launch crew, my message has no line until a
 * member reads it; each read arrives live (`readReceiptUpdated`) and the line names them; with
 * three, a tap lists everyone in a sheet; the list stays where it was as the line grows.
 */
@OptIn(ExperimentalTestApi::class)
@RunWith(AndroidJUnit4::class)
class DeviceSeenByTest {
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

    private fun seenLabel(): String? = compose.onAllNodes(hasTestTag(SEEN_LINE_TAG)).fetchSemanticsNodes()
        .singleOrNull()?.config?.getOrNull(SemanticsProperties.ContentDescription)?.joinToString()

    @Test
    fun readsArriveLiveUnderMyNewestMessageAndAGroupListsEveryone() {
        val server = argument("server")
        runBlocking { SemaphoreHost.shutdownForTest() }
        listOf("core", "secrets", "last-community").forEach { File(context.noBackupFilesDir, it).deleteRecursively() }

        val scenario = ActivityScenario.launch(MainActivity::class.java)
        try {
            DeviceSignIn.signIn(compose, server)
            val model = checkNotNull(SemaphoreHost.current()).model
            val inboxButton = hasContentDescription(InboxText.TITLE, substring = true) and hasClickAction()
            waitFor(inboxButton)
            compose.onNode(inboxButton).whenStill(compose).performClick()
            waitFor(hasText("Launch crew 🚀", substring = true) and hasClickAction())
            val crew = (model.store.inbox.state.value.dms as Load.Ready).value.first { it.isGroup }
            assertTrue("three others in the crew: ${crew.people}", crew.people.size >= 3)
            compose.onNode(hasText("Launch crew 🚀", substring = true) and hasClickAction()).whenStill(compose).performClick()
            DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) { model.navigator.top == Route.Dm(crew.id) }

            // My message: sent, and nobody has read it.
            val text = "seen by from the device"
            waitFor(hasSetTextAction())
            compose.onNode(hasSetTextAction()).performTextInput(text)
            compose.onNode(hasContentDescription(ComposerText.SEND) and hasClickAction()).whenStill(compose).performClick()
            val chat = model.dmChat(crew.id)
            DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) {
                chat.state.value.messages.lastOrNull()?.let { it.state == MessageState.Sent && it.pieces.joinToString("") { p -> p.text } == text } == true
            }
            val mine = chat.state.value.messages.last()
            waitFor(hasText(text))
            assertTrue("no line before anyone reads it", none(hasTestTag(SEEN_LINE_TAG)))

            // One reads it, live: their name under it, and nothing to tap.
            val (first, second, third) = crew.people
            control(server, "advance_clock", """{"ms":1000}""")
            control(server, "read_receipt", """{"userId":"${first.id}","dmGroupId":"${crew.id}","messageId":"${mine.id}","at":"${java.time.Instant.ofEpochMilli(mine.sentAtMs)}"}""")
            DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) { chat.state.value.seen?.count == 1 }
            val one = checkNotNull(chat.state.value.seen).readers.single()
            assertEquals(first.id, one.id)
            DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) { seenLabel() == "Seen by ${one.name}" }
            compose.onNode(hasTestTag(SEEN_LINE_TAG)).assertIsDisplayed()
            compose.onNode(hasText(text)).assertIsDisplayed()
            assertTrue("one reader is not a button", none(hasTestTag(SEEN_LINE_TAG) and hasClickAction()))

            // Two more: two names and "+1", and a tap lists all three.
            control(server, "read_receipt", """{"userId":"${second.id}","dmGroupId":"${crew.id}","messageId":"${mine.id}","at":"${java.time.Instant.ofEpochMilli(mine.sentAtMs)}"}""")
            control(server, "read_receipt", """{"userId":"${third.id}","dmGroupId":"${crew.id}","messageId":"${mine.id}","at":"${java.time.Instant.ofEpochMilli(mine.sentAtMs)}"}""")
            DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) { chat.state.value.seen?.count == 3 }
            val seen = checkNotNull(chat.state.value.seen)
            assertEquals(mine.key, seen.messageKey)
            DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) {
                seenLabel() == "Seen by ${seen.readers[0].name}, ${seen.readers[1].name} and 1 more"
            }
            // The list didn't move off my message as the line grew.
            compose.onNode(hasText(text)).assertIsDisplayed()
            // The sheet lists each reader once more than the screen behind it shows their name
            // (as an author in the conversation, say), so the names counted are the sheet's.
            fun shown(name: String) = compose.onAllNodes(hasText(name)).fetchSemanticsNodes().size
            val before = seen.readers.associate { it.name to shown(it.name) }
            compose.onNode(hasTestTag(SEEN_LINE_TAG) and hasClickAction()).whenStill(compose).performClick()
            waitFor(hasText("Seen by 3"))
            DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) {
                seen.readers.all { shown(it.name) == before.getValue(it.name) + 1 }
            }
        } finally {
            scenario.close()
            runBlocking { SemaphoreHost.shutdownForTest() }
        }
    }
}
