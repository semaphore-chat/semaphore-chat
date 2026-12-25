// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import app.semaphorechat.android.kit.chat.ChatPiece
import app.semaphorechat.android.screens.BlockedKind
import app.semaphorechat.android.screens.ChatFace
import app.semaphorechat.android.screens.ChatMessage
import app.semaphorechat.android.screens.ComposerAccess
import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.MessageRights
import app.semaphorechat.android.screens.MessageState
import app.semaphorechat.android.screens.Route
import app.semaphorechat.android.screens.messageActions
import java.net.HttpURLConnection
import java.net.URI
import java.nio.file.Files
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.CopyOnWriteArrayList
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
import uniffi.semaphore.ChannelRow
import uniffi.semaphore.ConnectionState
import uniffi.semaphore.Conversation
import uniffi.semaphore.MessageLink
import uniffi.semaphore.NotificationKind
import uniffi.semaphore.NotificationList
import uniffi.semaphore.NotificationRow
import uniffi.semaphore.NotifySound
import uniffi.semaphore.OsNotification
import uniffi.semaphore.SearchScope
import uniffi.semaphore.SemaphoreCore
import uniffi.semaphore.SemaphoreCoreInterface
import uniffi.semaphore.SessionState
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
    private val authorId: String? = System.getProperty("semaphore.authorId")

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

    /** What CoreStore handed on. */
    private class FakeNotifier : Notifier {
        val shown = CopyOnWriteArrayList<OsNotification>()
        override fun show(notification: OsNotification) {
            shown += notification
        }
        override fun withdraw(tag: String) = Unit
        override fun withdrawRead(tag: String?, readUpToMs: Long?) = Unit
        override fun withdrawAll() = Unit
        override fun clearAll() = Unit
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
            // The fake server's events reach only sockets already open: one sent before core's has
            // joined is lost, so nothing here drives one before then.
            until("the socket") { core.connection() == ConnectionState.CONNECTED }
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
            val thread = model.threadChat(parentId, community.id, general.id)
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

            // Follow/Unfollow: core shows the change at once and the header reads it back. Core
            // shows it before the server has answered, and the header's toggle stays busy (the
            // screen's button disabled) until then: a second tap only counts once it is free.
            thread.toggleFollow()
            until("unfollowed") { thread.state.value.thread?.let { !it.following && !it.toggling } == true }
            thread.toggleFollow()
            until("followed again") { thread.state.value.thread?.let { it.following && !it.toggling } == true }

            // A reply from the thread's composer.
            val composer = model.threadComposer(parentId, community.id, general.id)
            composer.onDraftChange(TextFieldValue("On it, thread reply", TextRange(19)))
            composer.send()
            until("the reply sent") {
                thread.state.value.messages.lastOrNull()?.let { words(it) == "On it, thread reply" && it.state == MessageState.Sent } == true
            }
            assertEquals("the reply added one row, not a duplicate", 6, thread.state.value.messages.size)

            // Another member replies live: it joins the thread, and the parent's count follows in
            // the channel behind it.
            control("advance_clock", """{"ms":1}""")
            control("post_thread_reply_as", """{"parentMessageId":"${parentId}","authorId":"${parent.authorId}","text":"9:15 works for me"}""")
            until("the live reply") { thread.state.value.messages.lastOrNull()?.let { words(it) == "9:15 works for me" } == true }
            assertEquals("the live reply added one row, not a duplicate", 7, thread.state.value.messages.size)
            val liveReply = thread.state.value.messages.last { words(it) == "9:15 works for me" }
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
                link = MessageLink(community.id, Conversation.Channel(general.id), liveReply.id),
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
            // The notification named the reply: the thread is scrolled to that row, not the parent.
            until("the reply the notification named") {
                val state = thread.state.value
                state.focusKey != null && state.messages.any { it.key == state.focusKey && it.id == liveReply.id }
            }
            thread.clearFocus()

            // A moderator removes another member's reply: the thread's rights are the channel's.
            until("the thread's moderation rights") { thread.state.value.rights.removeAny }
            val offered = messageActions(liveReply, thread.state.value.rights, inThread = true)
            assertTrue("a moderator may remove another member's reply: ${thread.state.value.rights}", offered!!.canDelete)
            thread.delete(liveReply.id!!)
            until("the removed reply") {
                thread.state.value.messages.firstOrNull { it.id == liveReply.id }?.let { it.removed } ?: true
            }

            // A mention row that was a thread reply opens the thread, scrolled to the reply, over
            // the channel; Back returns to the inbox.
            model.openInbox()
            until("the inbox's mentions") { store.inbox.state.value.mentions is Load.Ready }
            val mentions = (store.inbox.state.value.mentions as Load.Ready).value
            val threadMention = mentions.first { it.title.contains("replied in #general") }
            model.openMention(threadMention.id)
            assertEquals(listOf(Route.Inbox, Route.Channel(community.id, general.id), Route.Thread(parentId, community.id, general.id)), model.navigator.stack.value)
            val mentionThread = model.threadChat(parentId, community.id, general.id)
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

    @Test
    fun aThreadComposerFollowsItsChannelsTimeoutAndReadOnlyRights() {
        assumeTrue("android.sh passes the fake server", server != null)
        val pipe = EventPipe()
        val host = runBlocking {
            start(
                MobileConfig(Files.createTempDirectory("semaphore-thread-rights").toFile().path, "Semaphore-Android/0.0.0 (JVM test)", "JVM thread rights test", "0.0.0"),
                MemorySecrets(),
                Clock,
                pipe,
                null,
            )
        }
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
        try {
            val core = host.core()
            runBlocking { core.signIn(server!!, "me", "pw") }
            // The fake server's userTimedOut reaches only sockets already open: one sent before core's
            // has joined is lost, and the timeout never shows.
            until("sign-in and the socket") { core.session() is SessionState.SignedIn && core.connection() == ConnectionState.CONNECTED }
            until("the channel listed") { core.communities().any { c -> core.channels(c.id).any { it.name == "general" } } }
            val community = core.communities().first { c -> core.channels(c.id).any { it.name == "general" } }
            val general = core.channels(community.id).first { it.name == "general" }
            val me = (core.session() as SessionState.SignedIn).me.id
            var readOnly = false
            val gated = object : SemaphoreCoreInterface by core {
                override fun channels(communityId: String): List<ChannelRow> = core.channels(communityId).map { row ->
                    if (readOnly && row.id == general.id) {
                        row.copy(permissions = row.permissions?.copy(threadReply = false, postingRoleNames = listOf("Moderator")))
                    } else {
                        row
                    }
                }
            }
            val store = CoreStore(gated, scope, pipe.events)
            val composer = store.threadComposer("thread-parent", community.id, general.id)
            until("the thread's composer open") { composer.state.value.access == ComposerAccess.Open }
            // The channel's own composer says whether its messages offer "Reply in thread".
            val channelBox = store.composer(community.id, general.id)
            channelBox.refresh()
            assertTrue("a thread may be replied in", channelBox.state.value.canReplyInThread)

            // A timeout in the channel gates the thread's composer as the channel's own is gated.
            // The scenario's clock starts in September 2026, so a long timeout still runs on the
            // composer's wall clock.
            control("time_out", """{"communityId":"${community.id}","userId":"$me","seconds":315360000}""")
            until("the timeout in core") { core.channels(community.id).first { it.id == general.id }.permissions?.timedOutUntilMs != null }
            composer.refresh()
            assertEquals(BlockedKind.TimedOut, (composer.state.value.access as? ComposerAccess.Blocked)?.kind)
            val own = ChatMessage(1, "m1", me, "You", System.currentTimeMillis(), listOf(ChatPiece("hi")), mine = true, copyText = "hi")
            val blocked = messageActions(own, MessageRights(), canPost = composer.state.value.access == ComposerAccess.Open, inThread = true)!!
            assertFalse("no Reply while timed out", blocked.canReply)
            channelBox.refresh()
            assertFalse("no Reply in thread while timed out", channelBox.state.value.canReplyInThread)
            assertFalse("no Edit while timed out", blocked.canEdit)

            control("time_out", """{"communityId":"${community.id}","userId":"$me","seconds":0}""")
            until("the timeout over") { core.channels(community.id).first { it.id == general.id }.permissions?.timedOutUntilMs == null }
            composer.refresh()
            assertEquals("the composer is back", ComposerAccess.Open, composer.state.value.access)

            // A channel whose threads the reader may not reply in gates it too.
            readOnly = true
            composer.refresh()
            val readOnlyAccess = composer.state.value.access as? ComposerAccess.Blocked
            assertEquals(BlockedKind.ReadOnly, readOnlyAccess?.kind)
            channelBox.refresh()
            assertEquals("posting is still allowed", ComposerAccess.Open, channelBox.state.value.access)
            assertFalse("but no Reply in thread", channelBox.state.value.canReplyInThread)
            assertTrue(readOnlyAccess!!.text, "read-only" in readOnlyAccess.text && "Moderator" in readOnlyAccess.text)
            readOnly = false
            composer.refresh()
            assertEquals(ComposerAccess.Open, composer.state.value.access)
            composer.close()
        } finally {
            assertTrue(host.flush(2_000u))
            pipe.close()
            scope.cancel()
            host.shutdown()
        }
    }

    @Test
    fun aThreadLeftByTheDockClosesItsChannelAndItNotifiesAgain() {
        assumeTrue("android.sh passes the fake server", server != null && authorId != null)
        val pipe = EventPipe()
        val host = runBlocking {
            start(
                MobileConfig(Files.createTempDirectory("semaphore-thread-leave").toFile().path, "Semaphore-Android/0.0.0 (JVM test)", "JVM thread leave test", "0.0.0"),
                MemorySecrets(),
                Clock,
                pipe,
                null,
            )
        }
        val notifier = FakeNotifier()
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
        try {
            val core = host.core()
            val store = CoreStore(core, scope, pipe.events, notifier = notifier)
            val model = AppModel(core, store, scope, MemoryLastCommunity(), host.lastServer())
            runBlocking { core.signIn(server!!, "me", "pw") }
            until("the signed-in Lounge") { (model.navigator.top as? Route.Community)?.id != null }
            // The fake server's events reach only sockets already open: one sent before core's has
            // joined is lost, so nothing here drives one before then.
            until("the socket") { core.connection() == ConnectionState.CONNECTED }
            val community = (store.communities.value as Load.Ready).value.first { it.id.isNotEmpty() }
            model.openCommunity(community.id)
            val channels = store.watch(community.id)
            until("the community's channels") { channels.value is Load.Ready }
            val general = (channels.value as Load.Ready).value.text.first { it.name == "general" }
            val me = (core.session() as SessionState.SignedIn).me.id
            val hits = runBlocking {
                core.searchMessages(SearchScope.Channel(general.id), "are we doing friday or not", 5u)
            }
            val parentId = checkNotNull(hits.firstOrNull()?.row?.id) { "the showcase's thread parent is not found" }
            val channelChat = model.chat(general.id, community.id)
            model.openThread(community.id, general.id, parentId)
            until("the channel's parent") { channelChat.state.value.messages.any { it.id == parentId } }
            val thread = model.threadChat(parentId, community.id, general.id)
            thread.open()
            until("the thread's replies") { thread.state.value.face == ChatFace.Ready }
            thread.setShown(true)

            fun mention(text: String) {
                control("advance_clock", """{"ms":1}""")
                control("post_as", """{"channelId":"${general.id}","authorId":"$authorId","text":"$text","broadcast":true,"mentionUserId":"$me"}""")
            }
            mention("while the thread is open")

            // The dock replaces the thread. The channel the thread opened around must be closed in
            // core (not left on screen, which would skip its notifications), so the next mention
            // there notifies.
            model.openCommunity(community.id)
            thread.leave()
            mention("after the thread")
            until("the channel's notification after the thread") {
                notifier.shown.any { it.tag == "channel:${general.id}" && it.body.startsWith("after the thread") }
            }
        } finally {
            assertTrue(host.flush(2_000u))
            pipe.close()
            scope.cancel()
            host.shutdown()
        }
    }

    @Test
    fun aMentionWithNoMessageIdStillOpensItsChannel() {
        assumeTrue("android.sh passes the fake server", server != null && authorId != null)
        val pipe = EventPipe()
        val host = runBlocking {
            start(
                MobileConfig(Files.createTempDirectory("semaphore-thread-mention").toFile().path, "Semaphore-Android/0.0.0 (JVM test)", "JVM thread mention test", "0.0.0"),
                MemorySecrets(),
                Clock,
                pipe,
                null,
            )
        }
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
        try {
            val core = host.core()
            var synthetic: NotificationRow? = null
            val gated = object : SemaphoreCoreInterface by core {
                override fun notifications(): NotificationList {
                    val list = core.notifications()
                    return synthetic?.let { list.copy(rows = listOf(it) + list.rows) } ?: list
                }
            }
            val store = CoreStore(gated, scope, pipe.events)
            // The lists and the inbox read the gated core; the model's own calls don't.
            val model = AppModel(core, store, scope, MemoryLastCommunity(), host.lastServer())
            runBlocking { core.signIn(server!!, "me", "pw") }
            until("the signed-in Lounge") { (model.navigator.top as? Route.Community)?.id != null }
            // The fake server's events reach only sockets already open: one sent before core's has
            // joined is lost, so nothing here drives one before then.
            until("the socket") { core.connection() == ConnectionState.CONNECTED }
            val community = (store.communities.value as Load.Ready).value.first { it.id.isNotEmpty() }
            val channels = store.watch(community.id)
            until("the community's channels") { channels.value is Load.Ready }
            // #1224: this once found a ready list with no "general" (every showcase community has
            // one). No wait here: the message says what the list held, for the next failure.
            val listed = (channels.value as Load.Ready).value
            val general = listed.text.firstOrNull { it.name == "general" } ?: error(
                "#1224: no text channel \"general\" in the ready list of ${community.id} (${community.name}); " +
                    "text=${listed.text.map { it.name }} voice=${listed.voice.map { it.name }} " +
                    "communities=${(store.communities.value as? Load.Ready)?.value?.map { "${it.id}:${it.name}" }} " +
                    "top=${model.navigator.top} core rows=${core.channels(community.id).map { "${it.name}:${it.kind}" }} " +
                    "core state=${core.loadState(uniffi.semaphore.ViewKey.Channels(community.id))}",
            )
            val me = (core.session() as SessionState.SignedIn).me.id
            control("advance_clock", """{"ms":1}""")
            control("post_as", """{"channelId":"${general.id}","authorId":"$authorId","text":"a mention with nothing to show","broadcast":true,"mentionUserId":"$me"}""")
            until("the mention") { core.notifications().rows.any { it.link.conversation == Conversation.Channel(general.id) } }
            val template = core.notifications().rows.first { it.link.conversation == Conversation.Channel(general.id) }
            synthetic = template.copy(
                id = "mention-without-message",
                link = MessageLink(community.id, Conversation.Channel(general.id), null),
                parentMessageId = null,
            )
            model.openMention("mention-without-message")
            assertEquals(Route.Channel(community.id, general.id), model.navigator.top)

            // A thread reply in a DM: the conversation over the inbox, its thread on it.
            synthetic = template.copy(
                id = "dm-thread-reply",
                kind = NotificationKind.THREAD_REPLY,
                link = MessageLink(null, Conversation.DirectMessage("dm-a"), "reply-1"),
                parentMessageId = "p-1",
            )
            model.openInbox()
            model.openMention("dm-thread-reply")
            assertEquals(listOf(Route.Inbox, Route.Dm("dm-a"), Route.Thread("p-1", dmId = "dm-a")), model.navigator.stack.value)
        } finally {
            assertTrue(host.flush(2_000u))
            pipe.close()
            scope.cancel()
            host.shutdown()
        }
    }
}
