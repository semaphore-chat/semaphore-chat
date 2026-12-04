// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import app.semaphorechat.android.screens.ChatFace
import app.semaphorechat.android.screens.ChatMessage
import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.MessageState
import app.semaphorechat.android.screens.Route
import java.net.HttpURLConnection
import java.net.URI
import java.nio.file.Files
import java.util.concurrent.ConcurrentHashMap
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import uniffi.semaphore.Conversation
import uniffi.semaphore.MessageLink
import uniffi.semaphore.NotificationKind
import uniffi.semaphore.NotifySound
import uniffi.semaphore.OsNotification
import uniffi.semaphore.SearchScope
import uniffi.semaphore.SemaphoreCore
import uniffi.semaphore.WallClock
import uniffi.semaphore_mobile.MobileConfig
import uniffi.semaphore_mobile.SecretStore
import uniffi.semaphore_mobile.start

/**
 * The thread flow (AppModel, ConversationStore and the thread composer over the generated
 * bindings and a host build of libsemaphore_mobile.so) against semaphore-fake-server's showcase:
 * opening a thread from its channel's "N replies", the parent and the replies oldest first, a
 * reply sent from the thread's composer, another member's reply landing live, the parent's count
 * following in the channel, Follow/Unfollow, a tapped thread-reply notification, and a mention
 * row that was a thread reply.
 * native/scripts/android.sh passes the fake server.
 */
class ThreadFlowJvmTest {
    private val server: String? = System.getProperty("semaphore.fakeServer")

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

    private class MemoryLastCommunity : LastCommunity {
        val values = ConcurrentHashMap<String, String>()
        override fun get(server: String): String? = values[server]
        override fun set(server: String, communityId: String) {
            values[server] = communityId
        }
    }

    private object Clock : WallClock {
        override fun nowMs(): ULong = System.currentTimeMillis().toULong()
    }

    private val timeoutMs: Long = if (System.getenv("CI") == "true") 60_000 else 15_000

    private fun until(what: String, condition: () -> Boolean) {
        val deadline = System.nanoTime() + timeoutMs * 1_000_000
        while (!condition()) {
            check(System.nanoTime() < deadline) { "timed out waiting for $what" }
            Thread.sleep(10)
        }
    }

    private fun control(name: String, body: String): String {
        val connection = URI("$server/__control/$name").toURL().openConnection() as HttpURLConnection
        connection.requestMethod = "POST"
        connection.doOutput = true
        connection.setRequestProperty("Content-Type", "application/json")
        connection.outputStream.use { it.write(body.toByteArray()) }
        assertEquals("$name answered", 200, connection.responseCode)
        val answer = connection.inputStream.bufferedReader().readText()
        connection.disconnect()
        return answer
    }

    private fun words(message: ChatMessage) = message.pieces.joinToString("") { it.text }

    @Test
    fun aThreadOpensFromItsChannelSendsAndFollowsRepliesLiveAndRoutesNotificationTaps() {
        assumeTrue("android.sh passes the fake server", server != null)
        val url = server!!
        val pipe = EventPipe()
        val host = runBlocking {
            start(
                MobileConfig(Files.createTempDirectory("semaphore-thread").toFile().path, "Semaphore-Android/0.0.0 (JVM test)", "JVM thread test", "0.0.0"),
                MemorySecrets(),
                Clock,
                pipe,
                null,
            )
        }
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
        val core = host.core()
        val store = CoreStore(core, scope, pipe.events)
        val model = AppModel(core, store, scope, MemoryLastCommunity(), host.lastServer())
        try {
            runBlocking { core.signIn(url, "me", "pw") }
            until("the signed-in Lounge") { (model.navigator.top as? Route.Community)?.id != null }
            val community = (store.communities.value as Load.Ready).value.first { it.id.isNotEmpty() }
            model.openCommunity(community.id)
            val channels = store.watch(community.id)
            until("the community's channels") { channels.value is Load.Ready }
            val general = (channels.value as Load.Ready).value.text.first { it.name == "general" }
            model.openChannel(general.id)
            assertEquals(listOf(Route.Community(community.id), Route.Channel(community.id, general.id)), model.navigator.stack.value)

            // The parent is the message the showcase replies to; other tests may have pushed the
            // live edge past it, so the channel is opened around it (the mention jump's path).
            val hits = runBlocking {
                core.searchMessages(SearchScope.Channel(general.id), "are we doing friday or not", 5u)
            }
            val parentId = checkNotNull(hits.firstOrNull()?.row?.id) { "the showcase's thread parent is not found" }
            val channelChat = model.chat(general.id, community.id)
            channelChat.focus(parentId)
            until("the parent message") {
                val state = channelChat.state.value
                state.face == ChatFace.Ready && state.messages.any { it.id == parentId }
            }
            val parent = channelChat.state.value.messages.first { it.id == parentId }
            assertEquals(5, parent.replyCount)

            // Opened from the row's "5 replies": the thread sits over its channel.
            model.openThread(community.id, general.id, parentId)
            assertEquals(
                listOf(Route.Community(community.id), Route.Channel(community.id, general.id), Route.Thread(parentId, community.id, general.id)),
                model.navigator.stack.value,
            )
            val thread = model.threadChat(parentId)
            thread.open()
            until("the thread's replies") { thread.state.value.face == ChatFace.Ready && thread.state.value.messages.size == 5 }
            val replies = thread.state.value.messages
            assertEquals("can't til 9", words(replies.first()))
            assertEquals("👍", words(replies.last()))
            assertEquals("oldest first", replies.sortedBy { it.sentAtMs }, replies)
            until("the thread's header") {
                val header = thread.state.value.thread
                header != null && !header.loading && header.replyCount == 5
            }
            assertTrue("the reader wrote a reply, so follows it", thread.state.value.thread!!.following)

            // Follow/Unfollow: core shows the change at once and the header reads it back.
            thread.toggleFollow()
            until("unfollowed") { thread.state.value.thread?.following == false }
            thread.toggleFollow()
            until("followed again") { thread.state.value.thread?.following == true }

            // A reply from the thread's composer.
            val composer = model.threadComposer(parentId, community.id)
            composer.onDraftChange(TextFieldValue("On it, thread reply", TextRange(19)))
            composer.send()
            until("the reply sent") {
                thread.state.value.messages.lastOrNull()?.let { words(it) == "On it, thread reply" && it.state == MessageState.Sent } == true
            }

            // Another member replies live: it joins the thread, and the parent's count follows in
            // the channel behind it.
            control("advance_clock", """{"ms":1}""")
            control("post_thread_reply_as", """{"parentMessageId":"${parentId}","authorId":"${parent.authorId}","text":"9:15 works for me"}""")
            until("the live reply") { thread.state.value.messages.lastOrNull()?.let { words(it) == "9:15 works for me" } == true }
            until("the parent's count in the channel") {
                channelChat.state.value.messages.firstOrNull { it.id == parentId }?.replyCount == 7
            }

            // A thread-reply notification's tap opens the thread, over its channel.
            val notification = OsNotification(
                id = "n-thread",
                tag = "channel:${general.id}",
                kind = NotificationKind.THREAD_REPLY,
                title = "Priya replied in a thread in #general",
                body = "9:15 works for me",
                link = MessageLink(community.id, Conversation.Channel(general.id), null),
                parentMessageId = parentId,
                sound = NotifySound.MENTION,
            )
            val tap = checkNotNull(TapExtras.tapOf { NotificationPlan.of(notification).extras[it] })
            model.openCommunity(community.id)
            assertEquals(listOf<Route>(Route.Community(community.id)), model.navigator.stack.value)
            model.openLink(tap.link, tap.parentMessageId)
            until("the thread a notification opened") {
                model.navigator.top == Route.Thread(parentId, community.id, general.id)
            }
            assertEquals(
                listOf(Route.Community(community.id), Route.Channel(community.id, general.id), Route.Thread(parentId, community.id, general.id)),
                model.navigator.stack.value,
            )

            // A mention row that was a thread reply opens the thread, scrolled to the reply, over
            // the channel; Back returns to the inbox.
            model.openInbox()
            until("the inbox's mentions") { store.inbox.state.value.mentions is Load.Ready }
            val mentions = (store.inbox.state.value.mentions as Load.Ready).value
            val threadMention = mentions.first { it.title.contains("replied in #general") }
            model.openMention(threadMention.id)
            assertEquals(listOf(Route.Inbox, Route.Channel(community.id, general.id), Route.Thread(parentId, community.id, general.id)), model.navigator.stack.value)
            val mentionThread = model.threadChat(parentId)
            until("the mentioned reply") {
                val state = mentionThread.state.value
                state.face == ChatFace.Ready && state.focusKey != null
            }
            assertEquals(
                "ok 9. hop in voice a bit before",
                words(mentionThread.state.value.messages.first { it.key == mentionThread.state.value.focusKey!! }),
            )
            mentionThread.clearFocus()
            assertFalse(mentionThread.state.value.focusKey != null)
        } finally {
            assertTrue(host.flush(2_000u))
            pipe.close()
            scope.cancel()
            host.shutdown()
        }
    }
}
