// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.graphics.Bitmap
import android.util.Log
import androidx.core.content.FileProvider
import app.semaphorechat.android.kit.chat.AttachmentText
import app.semaphorechat.android.kit.chat.ImageLoad
import app.semaphorechat.android.kit.chat.MediaViewerText
import app.semaphorechat.android.screens.SignInText
import androidx.compose.ui.test.onLast
import app.semaphorechat.android.screens.MessageActionText
import app.semaphorechat.android.screens.MessageState
import java.io.ByteArrayOutputStream
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import android.view.View
import androidx.compose.ui.test.ExperimentalTestApi
import uniffi.semaphore.ProfilePatch
import uniffi.semaphore.ImageChange
import uniffi.semaphore.DraftFile
import androidx.compose.ui.test.onFirst
import androidx.compose.ui.test.isRoot
import androidx.compose.ui.test.captureToImage
import androidx.compose.ui.graphics.asAndroidBitmap
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.assertIsOn
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.isEnabled
import androidx.compose.ui.test.junit4.createEmptyComposeRule
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextClearance
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.swipeDown
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import app.semaphorechat.android.kit.chat.ChatKitText
import app.semaphorechat.android.kit.chat.ComposerText
import app.semaphorechat.android.screens.ChatText
import app.semaphorechat.android.screens.ComposerCaps
import java.io.File
import java.net.InetSocketAddress
import java.net.Socket
import java.net.URI
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import uniffi.semaphore.ConnectionState
import uniffi.semaphore.Conversation
import uniffi.semaphore.CoreEvent
import uniffi.semaphore.CoreListener
import uniffi.semaphore.ListOp
import uniffi.semaphore.SessionState
import uniffi.semaphore.WallClock
import uniffi.semaphore_mobile.MobileConfig
import uniffi.semaphore_mobile.SecretStore
import uniffi.semaphore_mobile.start

/**
 * The chat's read side on the emulator, through the real activity and screens against the fake
 * server native/scripts/android-device-test.sh runs: a channel's newest messages, a live one, the
 * typing line, and scrolling back to the channel's start. Also times a 1000-row reset crossing the
 * FFI into the chat's state, logged under the tag [TIMING_TAG].
 */
@OptIn(ExperimentalTestApi::class)
@RunWith(AndroidJUnit4::class)
class DeviceChatTest {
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

    private fun waitFor(matcher: SemanticsMatcher, timeoutMs: Long = 30_000) {
        DeviceUi.waitUntilAtLeastOneExists(compose, matcher, timeoutMs)
    }

    private fun until(what: String, timeoutMs: Long = DeviceSignIn.timeoutMs, condition: () -> Boolean) {
        val deadline = System.nanoTime() + timeoutMs * 1_000_000
        while (!condition()) {
            if (System.nanoTime() >= deadline) throw DeviceUi.timedOut(compose, "timed out waiting for $what")
            Thread.sleep(20)
        }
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

    /** Another member posts, a millisecond after the last (the fake server's clock stands still otherwise). */
    private fun postAs(server: String, channel: String, author: String, text: String, broadcast: Boolean = true) {
        control(server, "advance_clock", """{"ms":1}""")
        control(server, "post_as", """{"channelId":"$channel","authorId":"$author","text":"$text","broadcast":$broadcast}""")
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
    fun aChannelShowsItsNewestHearsLiveMessagesAndTypingAndScrollsBackToItsStart() {
        val server = argument("server")
        val channel = argument("channel")
        val author = argument("author")
        runBlocking { SemaphoreHost.shutdownForTest() }
        listOf("core", "secrets", "last-community").forEach { File(context.noBackupFilesDir, it).deleteRecursively() }
        // More than a page: the first page stops short of the channel's start.
        repeat(30) { postAs(server, channel, author, "device filler $it", broadcast = false) }

        val scenario = ActivityScenario.launch(MainActivity::class.java)
        DeviceSignIn.signIn(compose, server)

        // Couch Co-op opens first; its #general.
        waitFor(hasText("general") and hasClickAction(), DeviceSignIn.timeoutMs)
        compose.onNode(hasText("general") and hasClickAction()).whenStill(compose).performClick()
        waitFor(hasText("device filler 29"), DeviceSignIn.timeoutMs)

        postAs(server, channel, author, "a live one from the device test")
        waitFor(hasText("a live one from the device test"), DeviceSignIn.timeoutMs)

        control(server, "emit", """{"event":"userTyping","payload":{"channelId":"$channel","userId":"$author","isTyping":true}}""")
        waitFor(hasText("is typing…", substring = true))

        // Back to the start: older pages load above as the list scrolls up.
        val start = hasText(ChatText.start("general"))
        var swipes = 0
        while (compose.onAllNodes(start).fetchSemanticsNodes().isEmpty()) {
            compose.onNode(hasTestTag(ChatText.LIST_TAG)).whenStill(compose).performTouchInput { swipeDown() }
            compose.waitForIdle()
            check(++swipes < 80) { "never reached the channel's start" }
        }
        waitFor(hasText("patch notes are up", substring = true), DeviceSignIn.timeoutMs)
        closeAndAwaitDetach(scenario)
        runBlocking { SemaphoreHost.shutdownForTest() }
    }

    @Test
    fun aLongPressReactsAndTappingTheChipTakesTheReactionBack() {
        val server = argument("server")
        val channel = argument("channel")
        val author = argument("author")
        runBlocking { SemaphoreHost.shutdownForTest() }
        listOf("core", "secrets", "last-community").forEach { File(context.noBackupFilesDir, it).deleteRecursively() }

        val scenario = ActivityScenario.launch(MainActivity::class.java)
        DeviceSignIn.signIn(compose, server)
        waitFor(hasText("general") and hasClickAction(), DeviceSignIn.timeoutMs)
        compose.onNode(hasText("general") and hasClickAction()).whenStill(compose).performClick()
        postAs(server, channel, author, "react to this one")
        waitFor(hasText("react to this one"), DeviceSignIn.timeoutMs)

        // Long press: the actions sheet, with the quick reactions on top.
        compose.onNode(hasText("react to this one")).whenStill(compose).performTouchInput { longClick() }
        waitFor(hasContentDescription("React with thumbs up"), DeviceSignIn.timeoutMs)
        compose.onNode(hasContentDescription("React with thumbs up")).whenStill(compose).performClick()

        // The chip under the message, the reader's own, and the sheet closed.
        val chip = hasContentDescription("thumbs up reaction, 1")
        waitFor(chip, DeviceSignIn.timeoutMs)
        compose.onAllNodes(hasContentDescription("React with thumbs up")).assertCountEquals(0)
        compose.onNode(chip).assertIsOn()

        // A tap on the chip takes it back: no reaction left, so no chip.
        compose.onNode(chip).whenStill(compose).performClick()
        DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) { compose.onAllNodes(chip).fetchSemanticsNodes().isEmpty() }
        closeAndAwaitDetach(scenario)
        runBlocking { SemaphoreHost.shutdownForTest() }
    }

    @Test
    fun moreReactionsOpensThePickerAndAPickReacts() {
        val server = argument("server")
        val channel = argument("channel")
        val author = argument("author")
        runBlocking { SemaphoreHost.shutdownForTest() }
        listOf("core", "secrets", "last-community").forEach { File(context.noBackupFilesDir, it).deleteRecursively() }

        // No recent emoji left from an earlier test: the quick reactions start at the defaults.
        context.getSharedPreferences(PrefsRecentEmoji.FILE, android.content.Context.MODE_PRIVATE).edit().clear().commit()
        val scenario = ActivityScenario.launch(MainActivity::class.java)
        DeviceSignIn.signIn(compose, server)
        waitFor(hasText("general") and hasClickAction(), DeviceSignIn.timeoutMs)
        compose.onNode(hasText("general") and hasClickAction()).whenStill(compose).performClick()
        postAs(server, channel, author, "pick a reaction for this")
        waitFor(hasText("pick a reaction for this"), DeviceSignIn.timeoutMs)

        // Long press, then "More reactions": the picker sheet, with the search field on top.
        compose.onNode(hasText("pick a reaction for this")).whenStill(compose).performTouchInput { longClick() }
        waitFor(hasContentDescription("More reactions"), DeviceSignIn.timeoutMs)
        compose.onNode(hasContentDescription("More reactions")).whenStill(compose).performClick()
        waitFor(hasContentDescription("Search emoji"), DeviceSignIn.timeoutMs)
        compose.onNode(hasContentDescription("Search emoji")).performTextInput("thumbs up")
        // "thumbs up" is in more than one category: any of them reacts.
        DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) { compose.onAllNodes(hasContentDescription("thumbs up") and hasClickAction()).fetchSemanticsNodes().isNotEmpty() }
        compose.onAllNodes(hasContentDescription("thumbs up") and hasClickAction())[0].whenStill(compose).performClick()

        // The picker closed, and the chip is the reader's own.
        val chip = hasContentDescription("thumbs up reaction, 1")
        waitFor(chip, DeviceSignIn.timeoutMs)
        compose.onAllNodes(hasContentDescription("Search emoji")).assertCountEquals(0)
        compose.onNode(chip).assertIsOn()

        // Recently used (#1164): pick fire, not a default quick reaction, through the picker...
        compose.onNode(hasText("pick a reaction for this")).whenStill(compose).performTouchInput { longClick() }
        waitFor(hasContentDescription("More reactions"), DeviceSignIn.timeoutMs)
        compose.onNode(hasContentDescription("More reactions")).whenStill(compose).performClick()
        waitFor(hasContentDescription("Search emoji"), DeviceSignIn.timeoutMs)
        // ...where the blank search opens on "Recently used", the thumbs up in it.
        waitFor(hasText("Recently used"), DeviceSignIn.timeoutMs)
        compose.onNode(hasContentDescription("Search emoji")).performTextInput("fire")
        DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) { compose.onAllNodes(hasContentDescription("fire") and hasClickAction()).fetchSemanticsNodes().isNotEmpty() }
        compose.onAllNodes(hasContentDescription("fire") and hasClickAction())[0].whenStill(compose).performClick()
        waitFor(hasContentDescription("fire reaction, 1"), DeviceSignIn.timeoutMs)
        // ...and it leads the quick reactions the next time the sheet opens.
        compose.onNode(hasText("pick a reaction for this")).whenStill(compose).performTouchInput { longClick() }
        waitFor(hasContentDescription("React with fire"), DeviceSignIn.timeoutMs)
        closeAndAwaitDetach(scenario)
        runBlocking { SemaphoreHost.shutdownForTest() }
    }

    @Test
    fun theComposersGifTabSendsAPickedGif() {
        val server = argument("server")
        runBlocking { SemaphoreHost.shutdownForTest() }
        listOf("core", "secrets", "last-community").forEach { File(context.noBackupFilesDir, it).deleteRecursively() }
        // A server with GIF search: the sign-in probe reads it.
        control(server, "public_settings", """{"gifSearchEnabled":true}""")
        try {
            val scenario = ActivityScenario.launch(MainActivity::class.java)
            DeviceSignIn.signIn(compose, server)
            waitFor(hasText("general") and hasClickAction(), DeviceSignIn.timeoutMs)
            compose.onNode(hasText("general") and hasClickAction()).whenStill(compose).performClick()

            // The emoji button opens the panel on Emoji; its GIFs tab shows the featured list.
            waitFor(hasContentDescription("Add emoji"), DeviceSignIn.timeoutMs)
            compose.onNode(hasContentDescription("Add emoji")).whenStill(compose).performClick()
            waitFor(hasContentDescription("GIFs") and hasClickAction(), DeviceSignIn.timeoutMs)
            compose.onNode(hasContentDescription("GIFs") and hasClickAction()).whenStill(compose).performClick()
            waitFor(hasContentDescription("Fixture GIF 1") and hasClickAction(), DeviceSignIn.timeoutMs)
            compose.onNode(hasContentDescription("Fixture GIF 1") and hasClickAction()).whenStill(compose).performClick()

            // Sent as its medium rendition's address, a message of its own; the panel closed.
            waitFor(hasText("gif-1-medium.gif", substring = true), DeviceSignIn.timeoutMs)
            compose.onAllNodes(hasContentDescription("Search GIFs")).assertCountEquals(0)
            closeAndAwaitDetach(scenario)
        } finally {
            control(server, "public_settings", """{"gifSearchEnabled":false}""")
            runBlocking { SemaphoreHost.shutdownForTest() }
        }
    }

    @Test
    fun replyAndEditFromTheActionsSheetAndBackEndsAReply() {
        val server = argument("server")
        val channel = argument("channel")
        val author = argument("author")
        runBlocking { SemaphoreHost.shutdownForTest() }
        listOf("core", "secrets", "last-community").forEach { File(context.noBackupFilesDir, it).deleteRecursively() }

        val scenario = ActivityScenario.launch(MainActivity::class.java)
        DeviceSignIn.signIn(compose, server)
        waitFor(hasText("general") and hasClickAction(), DeviceSignIn.timeoutMs)
        compose.onNode(hasText("general") and hasClickAction()).whenStill(compose).performClick()
        postAs(server, channel, author, "reply to this one")
        waitFor(hasText("reply to this one"), DeviceSignIn.timeoutMs)
        val field = hasTestTag(ComposerText.FIELD_TAG)
        val send = hasContentDescription(ComposerText.SEND) and hasClickAction()

        // Reply: the bar names the message's author; the sent row quotes the message.
        compose.onNode(hasText("reply to this one")).whenStill(compose).performTouchInput { longClick() }
        waitFor(hasText(MessageActionText.REPLY) and hasClickAction(), DeviceSignIn.timeoutMs)
        compose.onNode(hasText(MessageActionText.REPLY) and hasClickAction()).whenStill(compose).performClick()
        waitFor(hasText("Replying to ", substring = true))
        compose.onNode(field).performTextInput("replied from the device")
        waitFor(send and isEnabled())
        compose.onNode(send).whenStill(compose).performClick()
        DeviceUi.waitUntilDoesNotExist(compose, hasText("Replying to ", substring = true), DeviceSignIn.timeoutMs)
        // The quote is a second "reply to this one", under the reply.
        DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) {
            compose.onAllNodes(hasText("reply to this one"), useUnmergedTree = true).fetchSemanticsNodes().size >= 2 &&
                compose.onAllNodes(hasText(ChatKitText.SENDING)).fetchSemanticsNodes().isEmpty()
        }

        // Edit my reply: its words fill the field, Save stands in for Send, the row says "(edited)".
        compose.onNode(hasText("replied from the device") and !field).whenStill(compose).performTouchInput { longClick() }
        waitFor(hasText(MessageActionText.EDIT) and hasClickAction(), DeviceSignIn.timeoutMs)
        compose.onNode(hasText(MessageActionText.EDIT) and hasClickAction()).whenStill(compose).performClick()
        waitFor(field and hasText("replied from the device"))
        compose.onNode(field).performTextClearance()
        compose.onNode(field).performTextInput("edited on the device")
        val save = hasContentDescription(ComposerText.SAVE) and hasClickAction()
        waitFor(save and isEnabled())
        compose.onNode(save).whenStill(compose).performClick()
        waitFor(hasText("edited on the device") and !field, DeviceSignIn.timeoutMs)
        waitFor(hasText(ChatKitText.EDITED, substring = true), DeviceSignIn.timeoutMs)
        compose.onAllNodes(save).assertCountEquals(0)

        // Back ends a reply before it leaves the channel.
        postAs(server, channel, author, "and reply to this")
        waitFor(hasText("and reply to this"), DeviceSignIn.timeoutMs)
        compose.onNode(hasText("and reply to this")).whenStill(compose).performTouchInput { longClick() }
        waitFor(hasText(MessageActionText.REPLY) and hasClickAction(), DeviceSignIn.timeoutMs)
        compose.onNode(hasText(MessageActionText.REPLY) and hasClickAction()).whenStill(compose).performClick()
        waitFor(hasText("Replying to ", substring = true))
        scenario.onActivity { it.onBackPressedDispatcher.onBackPressed() }
        DeviceUi.waitUntilDoesNotExist(compose, hasText("Replying to ", substring = true), DeviceSignIn.timeoutMs)
        compose.onAllNodes(field).assertCountEquals(1)
        closeAndAwaitDetach(scenario)
        runBlocking { SemaphoreHost.shutdownForTest() }
    }

    @Test
    fun aSentMessageIsConfirmedAndAFailedOneSaysNotSentAndRetrySendsIt() {
        val server = argument("server")
        runBlocking { SemaphoreHost.shutdownForTest() }
        listOf("core", "secrets", "last-community").forEach { File(context.noBackupFilesDir, it).deleteRecursively() }

        val scenario = ActivityScenario.launch(MainActivity::class.java)
        DeviceSignIn.signIn(compose, server)
        waitFor(hasText("general") and hasClickAction(), DeviceSignIn.timeoutMs)
        val field = hasTestTag(ComposerText.FIELD_TAG)
        val send = hasContentDescription(ComposerText.SEND) and hasClickAction()
        // Send stays disabled until the list's first page is there (no row could carry the text
        // yet), and a tap on it then does nothing. The first page is held back a moment so the
        // field is typed into while the list still loads, as on a slow device, every run.
        control(server, "delay_route", """{"operationId":"MessagesController_findAllForChannel","ms":2000}""")
        try {
            compose.onNode(hasText("general") and hasClickAction()).whenStill(compose).performClick()
            waitFor(field)
            compose.onNode(field).performTextInput("sent from the device")
            waitFor(send and isEnabled(), DeviceSignIn.timeoutMs)
        } finally {
            control(server, "delay_route", """{"operationId":"MessagesController_findAllForChannel","ms":0}""")
        }

        // Sent: the field clears at once, and the row is confirmed (no longer "Sending…").
        compose.onNode(send).whenStill(compose).performClick()
        waitFor(hasText("sent from the device") and !field)
        DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) {
            compose.onAllNodes(hasText(ChatKitText.SENDING)).fetchSemanticsNodes().isEmpty() &&
                compose.onAllNodes(field and hasText("sent from the device")).fetchSemanticsNodes().isEmpty()
        }

        // Not sent: the row says so, and Retry sends it.
        control(server, "fail_next_send", """{"code":"UNKNOWN"}""")
        compose.onNode(field).performTextInput("retried from the device")
        waitFor(send and isEnabled())
        compose.onNode(send).whenStill(compose).performClick()
        waitFor(hasText(ChatKitText.NOT_SENT), DeviceSignIn.timeoutMs)
        compose.onNode(hasText(ChatKitText.RETRY) and hasClickAction()).whenStill(compose).performClick()
        DeviceUi.waitUntilDoesNotExist(compose, hasText(ChatKitText.NOT_SENT), DeviceSignIn.timeoutMs)
        DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) { compose.onAllNodes(hasText(ChatKitText.SENDING)).fetchSemanticsNodes().isEmpty() }
        DeviceUi.waitUntilExactlyOneExists(compose, hasText("retried from the device"), DeviceSignIn.timeoutMs)
        closeAndAwaitDetach(scenario)
        runBlocking { SemaphoreHost.shutdownForTest() }
    }

    @Test
    fun aPickedImageIsSentDrawnFromTheServerAndOpensThroughTheProvider() {
        val server = argument("server")
        val channel = argument("channel")
        runBlocking { SemaphoreHost.shutdownForTest() }
        listOf("core", "secrets", "last-community").forEach { File(context.noBackupFilesDir, it).deleteRecursively() }

        val scenario = ActivityScenario.launch(MainActivity::class.java)
        DeviceSignIn.signIn(compose, server)
        waitFor(hasText("general") and hasClickAction(), DeviceSignIn.timeoutMs)
        compose.onNode(hasText("general") and hasClickAction()).whenStill(compose).performClick()
        waitFor(hasContentDescription(AttachmentText.ATTACH) and hasClickAction(), DeviceSignIn.timeoutMs)

        val session = checkNotNull(SemaphoreHost.current())
        val core = session.host.core()
        val communityId = core.communities().first { c -> core.channels(c.id).any { it.id == channel } }.id
        // A real PNG, offered through a content URI as the pickers offer theirs.
        val bitmap = Bitmap.createBitmap(64, 48, Bitmap.Config.ARGB_8888).apply { eraseColor(android.graphics.Color.RED) }
        val png = ByteArrayOutputStream().also { bitmap.compress(Bitmap.CompressFormat.PNG, 100, it) }.toByteArray()
        val source = File(context.cacheDir, "$OPEN_DIR/device-pick/red square.png").apply {
            parentFile!!.mkdirs()
            writeBytes(png)
        }
        val uri = FileProvider.getUriForFile(context, fileAuthority(context), source)
        val picked = pickedFile(context.contentResolver, uri, ComposerCaps.MAX_FILE_BYTES)
        assertEquals("red square.png", picked.name)
        assertEquals(png.size.toLong(), picked.sizeBytes)
        assertEquals("image/png", picked.mimeType)
        session.model.composer(communityId, channel).attach(listOf(picked))
        waitFor(hasContentDescription(AttachmentText.remove("red square.png")))
        val send = hasContentDescription(ComposerText.SEND) and hasClickAction()
        waitFor(send and isEnabled())
        compose.onNode(send).whenStill(compose).performClick()

        val chat = session.model.chat(channel)
        until("the image confirmed") {
            chat.state.value.messages.lastOrNull()?.let { it.state == MessageState.Sent && it.attachments.singleOrNull()?.name == "red square.png" } == true
        }
        val sent = chat.state.value.messages.last().attachments.single()
        waitFor(hasContentDescription("red square.png") or hasText("red square.png"), DeviceSignIn.timeoutMs)
        // Decoded on a real runtime from core's authenticated fetch.
        val full = session.images.image(sent.fileId, false, sent.sizeBytes)
        until("the picture decoded") { full.value !is ImageLoad.Loading }
        val image = (full.value as ImageLoad.Ready).image
        assertEquals(64 to 48, image.width to image.height)
        // Opening writes it where only the provider serves it, and the URI reads back the bytes.
        val staged = runBlocking { session.files.stage(sent.fileId, "../../escape/${sent.name}") }
        assertNotNull("staged", staged)
        assertEquals(fileAuthority(context), staged!!.authority)
        assertArrayEquals(png, context.contentResolver.openInputStream(staged)!!.use { it.readBytes() })
        assertTrue(File(context.cacheDir, OPEN_DIR).walk().none { it.name == "escape" })
        closeAndAwaitDetach(scenario)
    }

    /**
     * A real MP4 sent to the channel opens in the viewer and plays on the platform player (the
     * position under it moves), reading its bytes through core's `file_range`. Close leaves at
     * once and frees the player; opened again, the real sign-out takes the screen and frees it too.
     */
    @Test
    fun aSentVideoPlaysInTheViewerAndSignOutReleasesIt() {
        val server = argument("server")
        val channel = argument("channel")
        runBlocking { SemaphoreHost.shutdownForTest() }
        listOf("core", "secrets", "last-community").forEach { File(context.noBackupFilesDir, it).deleteRecursively() }

        val scenario = ActivityScenario.launch(MainActivity::class.java)
        DeviceSignIn.signIn(compose, server)
        waitFor(hasText("general") and hasClickAction(), DeviceSignIn.timeoutMs)
        compose.onNode(hasText("general") and hasClickAction()).whenStill(compose).performClick()
        waitFor(hasContentDescription(AttachmentText.ATTACH) and hasClickAction(), DeviceSignIn.timeoutMs)

        val session = checkNotNull(SemaphoreHost.current())
        val core = session.host.core()
        val communityId = core.communities().first { c -> core.channels(c.id).any { it.id == channel } }.id
        // 4 s of H.264 baseline, 160x120 (src/androidTest/assets): what a phone's software decoder plays.
        val mp4 = InstrumentationRegistry.getInstrumentation().context.assets.open("viewer-clip.mp4").use { it.readBytes() }
        val source = File(context.cacheDir, "$OPEN_DIR/device-pick/viewer clip.mp4").apply {
            parentFile!!.mkdirs()
            writeBytes(mp4)
        }
        val picked = pickedFile(context.contentResolver, FileProvider.getUriForFile(context, fileAuthority(context), source), ComposerCaps.MAX_FILE_BYTES)
        assertEquals("video/mp4", picked.mimeType)
        session.model.composer(communityId, channel).attach(listOf(picked))
        waitFor(hasContentDescription(AttachmentText.remove("viewer clip.mp4")))
        val send = hasContentDescription(ComposerText.SEND) and hasClickAction()
        waitFor(send and isEnabled())
        compose.onNode(send).whenStill(compose).performClick()
        val chat = session.model.chat(channel)
        until("the video confirmed") {
            chat.state.value.messages.lastOrNull()?.let { it.state == MessageState.Sent && it.attachments.singleOrNull()?.name == "viewer clip.mp4" } == true
        }
        assertEquals(0, MediaPlayerEngine.alive.get())

        val tile = (hasContentDescription("viewer clip.mp4") or hasText("viewer clip.mp4")) and hasClickAction()
        fun openAndPlay() {
            waitFor(tile, DeviceSignIn.timeoutMs)
            compose.onAllNodes(tile).onLast().whenStill(compose).performClick()
            waitFor(hasTestTag("media-viewer"))
            // Playing: the position under it moves past the start (the clip is 0:04 long).
            waitFor(hasText("0:01") or hasText("0:02"), 30_000)
            assertEquals(1, MediaPlayerEngine.alive.get())
        }

        openAndPlay()
        val closing = System.nanoTime()
        compose.onNode(hasContentDescription(MediaViewerText.CLOSE) and hasClickAction()).whenStill(compose).performClick()
        compose.waitForIdle()
        val closedMs = (System.nanoTime() - closing) / 1_000_000
        Log.i("DeviceChatTest", "viewer closed in $closedMs ms")
        assertTrue("Close returns at once (no wait on the player): $closedMs ms", closedMs < 2_000)
        compose.onNode(hasTestTag("media-viewer")).assertDoesNotExist()
        until("the player released after Close", 10_000) { MediaPlayerEngine.alive.get() == 0 }

        openAndPlay()
        runBlocking { core.signOut() }
        waitFor(hasText(SignInText.SIGN_IN) and hasClickAction(), DeviceSignIn.timeoutMs)
        compose.onNode(hasTestTag("media-viewer")).assertDoesNotExist()
        until("the player released after sign-out", 10_000) { MediaPlayerEngine.alive.get() == 0 }
        closeAndAwaitDetach(scenario)
    }

    /**
     * The reader's avatar, set through core, is fetched with the session's auth, decoded and drawn
     * on their message's row on a real runtime: the picture is solid magenta, a colour no palette
     * role uses, so finding it on the screen is finding the picture and not the initials.
     */
    @Test
    fun anAvatarIsFetchedFromTheServerAndDrawnOnTheAuthorsRow() {
        val server = argument("server")
        runBlocking { SemaphoreHost.shutdownForTest() }
        listOf("core", "secrets", "last-community").forEach { File(context.noBackupFilesDir, it).deleteRecursively() }

        val scenario = ActivityScenario.launch(MainActivity::class.java)
        DeviceSignIn.signIn(compose, server)
        waitFor(hasText("general") and hasClickAction(), DeviceSignIn.timeoutMs)
        val session = checkNotNull(SemaphoreHost.current())
        val core = session.host.core()
        val bitmap = Bitmap.createBitmap(96, 96, Bitmap.Config.ARGB_8888).apply { eraseColor(android.graphics.Color.MAGENTA) }
        val png = ByteArrayOutputStream().also { bitmap.compress(Bitmap.CompressFormat.PNG, 100, it) }.toByteArray()
        val avatar = { change: ImageChange? -> ProfilePatch(displayName = null, bio = null, status = null, avatar = change, banner = null) }
        runBlocking { core.updateProfile(avatar(ImageChange.Set(DraftFile("me.png", "image/png", png)))) }
        try {
            compose.onNode(hasText("general") and hasClickAction()).whenStill(compose).performClick()
            val field = hasTestTag(ComposerText.FIELD_TAG)
            val send = hasContentDescription(ComposerText.SEND) and hasClickAction()
            waitFor(field)
            compose.onNode(field).performTextInput("my avatar on the device")
            waitFor(send and isEnabled(), DeviceSignIn.timeoutMs)
            compose.onNode(send).whenStill(compose).performClick()
            waitFor(hasText("my avatar on the device") and !field, DeviceSignIn.timeoutMs)

            var shot: android.graphics.Bitmap? = null
            var pictured = 0
            until("the avatar drawn on the screen") {
                compose.waitForIdle()
                shot = compose.onAllNodes(isRoot()).onFirst().captureToImage().asAndroidBitmap()
                pictured = magentaPixels(shot!!)
                pictured > MIN_AVATAR_PIXELS
            }
            Log.i(AVATAR_TAG, "avatar drawn: $pictured magenta pixels on a ${shot!!.width}x${shot!!.height} screen")
            saveShot(shot!!, "avatar-on-the-authors-row.png")

            // The space under the composer in that shot: the soft keyboard's inset (the field has
            // focus; the keyboard's own window isn't in a capture of the app's), or the chat not
            // filling the screen? With the keyboard put away, the composer sits at the bottom.
            fun imeShown(): Boolean {
                var shown = false
                scenario.onActivity { activity ->
                    shown = androidx.core.view.ViewCompat.getRootWindowInsets(activity.window.decorView)
                        ?.isVisible(androidx.core.view.WindowInsetsCompat.Type.ime()) == true
                }
                return shown
            }
            Log.i(AVATAR_TAG, "keyboard shown while the composer has focus: ${imeShown()}")
            scenario.onActivity { activity ->
                activity.currentFocus?.clearFocus()
                androidx.core.view.WindowCompat.getInsetsController(activity.window, activity.window.decorView)
                    .hide(androidx.core.view.WindowInsetsCompat.Type.ime())
            }
            until("the keyboard put away") { !imeShown() }
            compose.waitForIdle()
            val root = compose.onAllNodes(isRoot()).onFirst().fetchSemanticsNode().boundsInRoot
            val composerBottom = compose.onNode(hasTestTag(ComposerText.FIELD_TAG)).fetchSemanticsNode().boundsInRoot.bottom
            val closed = compose.onAllNodes(isRoot()).onFirst().captureToImage().asAndroidBitmap()
            saveShot(closed, "chat-keyboard-closed.png")
            Log.i(AVATAR_TAG, "keyboard closed: composer bottom at ${composerBottom.toInt()} of ${root.height.toInt()} px")
            assertTrue(
                "with the keyboard away the composer sits at the bottom (${composerBottom.toInt()} of ${root.height.toInt()} px)",
                composerBottom > root.height * 0.85f,
            )
        } finally {
            runCatching { runBlocking { core.updateProfile(avatar(ImageChange.Remove)) } }
            closeAndAwaitDetach(scenario)
            runBlocking { SemaphoreHost.shutdownForTest() }
        }
    }

    private fun magentaPixels(image: Bitmap): Int {
        val pixels = IntArray(image.width * image.height)
        image.getPixels(pixels, 0, image.width, 0, 0, image.width, image.height)
        return pixels.count { (it and 0xFFFFFF) == 0xFF00FF }
    }

    /** Where the run keeps it: the instrumentation's additional output, which Gradle pulls into the build's outputs. */
    private fun saveShot(image: Bitmap, name: String) {
        val dir = arguments.getString("additionalTestOutputDir")?.let(::File) ?: File(context.cacheDir, "device-shots")
        runCatching {
            dir.mkdirs()
            File(dir, name).outputStream().use { image.compress(Bitmap.CompressFormat.PNG, 100, it) }
            Log.i(AVATAR_TAG, "screenshot: ${File(dir, name)}")
        }.onFailure { Log.w(AVATAR_TAG, "screenshot not saved: $it") }
    }

    private class MemorySecrets : SecretStore {
        val values = ConcurrentHashMap<String, String>()
        override fun load(key: String): String? = values[key]
        override fun save(key: String, value: String) {
            values[key] = value
        }
        override fun delete(key: String) {
            values.remove(key)
        }
    }

    private object Clock : WallClock {
        override fun nowMs(): ULong = System.currentTimeMillis().toULong()
    }

    /** Passes core's events on, noting when a reset of [conversation] arrives and how many rows it had. */
    private class TimedPipe(private val conversation: Conversation, val pipe: EventPipe) : CoreListener {
        val resets = CopyOnWriteArrayList<Pair<Long, ListOp.Reset>>()
        override fun onEvent(event: CoreEvent) {
            if (event is CoreEvent.MessagesChanged && event.conversation == conversation) {
                event.ops.filterIsInstance<ListOp.Reset>().forEach { resets += System.nanoTime() to it }
            }
            pipe.onEvent(event)
        }
    }

    @Test
    fun aThousandRowResetReachesTheChatStateWithinTwoSeconds() {
        val server = argument("server")
        val channel = argument("bulkChannel")
        val author = argument("author")
        // In parallel and without moving the clock: this test doesn't read the order, only the count.
        val pool = java.util.concurrent.Executors.newFixedThreadPool(16)
        try {
            (0 until 1_010).map { n ->
                pool.submit {
                    control(server, "post_as", """{"channelId":"$channel","authorId":"$author","text":"bulk $n","broadcast":false}""")
                }
            }.forEach { it.get() }
        } finally {
            pool.shutdown()
        }
        val posted = System.nanoTime()
        val conversation = Conversation.Channel(channel)
        val timed = TimedPipe(conversation, EventPipe())
        val dir = File(context.noBackupFilesDir, "device-test/bulk").apply {
            deleteRecursively()
            mkdirs()
        }
        val host = runBlocking {
            start(MobileConfig(dir.path, "Semaphore-Android/0.0.0 (Android device test)", "Android device test", "0.0.0"), MemorySecrets(), Clock, timed, null)
        }
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
        try {
            val core = host.core()
            val store = CoreStore(core, scope, timed.pipe.events)
            runBlocking { core.signIn(server, "me", "pw") }
            until("sign-in and the socket") { core.session() is SessionState.SignedIn && core.connection() == ConnectionState.CONNECTED }
            val chat = store.conversation(conversation)
            chat.open()
            until("the first page") { chat.state.value.messages.isNotEmpty() }
            // Page back until core's window is full (1000 rows).
            until("a full window", timeoutMs = 180_000) {
                if (!chat.state.value.loadingOlder) chat.loadOlder()
                chat.state.value.messages.size >= 1_000 || chat.state.value.atStart
            }
            val rows = chat.state.value.messages.size
            Log.i(TIMING_TAG, "paged back to $rows rows in %.1f s".format((System.nanoTime() - posted) / 1e9))
            // Left for another channel, then chosen again: core sends the window it kept as one reset.
            runBlocking { core.openConversation(Conversation.Channel(argument("channel"))) }
            val began = System.nanoTime()
            val seen = timed.resets.size
            // A plain open: a screen's open is a new visit, which reads around the unread instead.
            runBlocking { core.openConversation(conversation) }
            until("the reset") { timed.resets.drop(seen).any { it.second.rows.size >= rows } }
            val (crossed, reset) = timed.resets.drop(seen).first { it.second.rows.size >= rows }
            // The store maps it (message_pieces per changed row; unchanged rows come from its cache).
            until("the state") { chat.state.value.messages.size == rows }
            val done = System.nanoTime()
            val ffiMs = (crossed - began) / 1_000_000.0
            val totalMs = (done - began) / 1_000_000.0
            Log.i(TIMING_TAG, "reset of $rows rows: open to the Kotlin event %.1f ms, to the chat state %.1f ms".format(ffiMs, totalMs))
            // The same reset into a store with nothing cached: every row through message_pieces.
            val fresh = ConversationStore(conversation, core, scope)
            val mapStart = System.nanoTime()
            fresh.apply(listOf(reset))
            val mapped = (System.nanoTime() - mapStart) / 1_000_000.0
            Log.i(TIMING_TAG, "the same reset mapped with no cache (every row through message_pieces): %.1f ms".format(mapped))
            assertTrue("$rows rows", rows >= 1_000)
            // Generous: about 45 ms on the x86_64 emulator, and 600 ms uncached. A regression to
            // seconds (a row mapped again for every row, say) fails here.
            assertTrue("the reset took %.1f ms to reach the chat state".format(totalMs), totalMs < 2_000)
            assertTrue("mapping 1000 rows uncached took %.1f ms".format(mapped), mapped < 5_000)
        } finally {
            timed.pipe.close()
            scope.cancel()
            host.shutdown()
        }
    }

    companion object {
        const val AVATAR_TAG = "SemaphoreAvatar"
        /** A 40 dp avatar is thousands of pixels on any emulator screen; a stray pixel is not. */
        const val MIN_AVATAR_PIXELS = 500
        const val TIMING_TAG = "SemaphoreTiming"
    }
}
