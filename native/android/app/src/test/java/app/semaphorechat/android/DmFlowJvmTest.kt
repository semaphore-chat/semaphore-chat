// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import app.semaphorechat.android.screens.BlockedDmText
import app.semaphorechat.android.screens.BlockedKind
import app.semaphorechat.android.screens.ChatFace
import app.semaphorechat.android.screens.ChatMessage
import app.semaphorechat.android.screens.ComposerAccess
import app.semaphorechat.android.screens.ComposerMode
import app.semaphorechat.android.screens.InboxCounts
import app.semaphorechat.android.screens.InboxRowItem
import app.semaphorechat.android.screens.InboxTab
import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.MessageState
import app.semaphorechat.android.screens.Route
import app.semaphorechat.android.screens.inboxFace
import java.net.HttpURLConnection
import java.net.URI
import java.nio.file.Files
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicInteger
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import uniffi.semaphore.Conversation
import uniffi.semaphore.CoreEvent
import uniffi.semaphore.DmList
import uniffi.semaphore.MessageLink
import uniffi.semaphore.NotificationList
import uniffi.semaphore.SemaphoreCore
import uniffi.semaphore.SemaphoreCoreInterface
import uniffi.semaphore.SessionState
import uniffi.semaphore.ViewKey
import uniffi.semaphore.WallClock
import uniffi.semaphore_mobile.MobileConfig
import uniffi.semaphore_mobile.SecretStore
import uniffi.semaphore_mobile.start

/**
 * The inbox and a direct message (AppModel and CoreStore over the generated bindings and a host
 * build of libsemaphore_mobile.so) against semaphore-fake-server's showcase, as the screens drive
 * them: the dock's count (a DM counted once), the inbox's lists, a live DM moving its row to the
 * top, opening it, reading it, replying, Back, a tapped DM notification, and a mention row.
 * native/scripts/android.sh passes the fake server.
 */
class DmFlowJvmTest {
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

    /**
     * Core with the inbox's two list reads counted; every other call is core's own. [sessions] is
     * the burst marker: the collector reads the session on every burst it applies, whether or not
     * the burst re-reads the inbox.
     */
    private class CountingCore(private val core: SemaphoreCore) : SemaphoreCoreInterface by core {
        val dmLists = AtomicInteger()
        val notificationLists = AtomicInteger()
        val sessions = AtomicInteger()

        override fun dmList(): DmList {
            dmLists.incrementAndGet()
            return core.dmList()
        }

        override fun notifications(): NotificationList {
            notificationLists.incrementAndGet()
            return core.notifications()
        }

        override fun session(): SessionState {
            sessions.incrementAndGet()
            return core.session()
        }
    }

    private val timeoutMs: Long = if (System.getenv("CI") == "true") 60_000 else 15_000

    private fun until(what: String, condition: () -> Boolean) {
        val deadline = System.nanoTime() + timeoutMs * 1_000_000
        while (!condition()) {
            check(System.nanoTime() < deadline) { "timed out waiting for $what" }
            Thread.sleep(10)
        }
    }

    private fun control(name: String, body: String) {
        val connection = URI("$server/__control/$name").toURL().openConnection() as HttpURLConnection
        connection.requestMethod = "POST"
        connection.doOutput = true
        connection.setRequestProperty("Content-Type", "application/json")
        connection.outputStream.use { it.write(body.toByteArray()) }
        assertEquals("$name answered", 200, connection.responseCode)
        connection.disconnect()
    }

    private fun words(message: ChatMessage) = message.pieces.joinToString("") { it.text }

    @Test
    fun theInboxListsDmsAndMentionsAndADmIsReadAndAnswered() {
        assumeTrue("android.sh passes the fake server", server != null)
        val url = server!!
        val pipe = EventPipe()
        val host = runBlocking {
            start(
                MobileConfig(Files.createTempDirectory("semaphore-dm").toFile().path, "Semaphore-Android/0.0.0 (JVM test)", "JVM DM test", "0.0.0"),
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

            // The dock's count: the showcase's unread DMs (3 in Priya's, 3 in Launch crew) and the
            // one mention in #design. Core's notification count also holds those DMs' unread
            // notifications; the inbox must not add them a second time.
            until("the inbox count") { store.inbox.counts.value == InboxCounts(directMessages = 6, mentions = 1) }
            // Core loads the notification count on its own; wait for it rather than read it once.
            until("the DMs' notifications in core's count") { core.railCounts().notificationsUnread.toInt() > 1 }
            assertEquals(7, store.inbox.counts.value.total)

            // The inbox: every conversation, and the mentions without the DMs' notifications.
            model.openInbox()
            assertEquals(listOf(Route.Inbox), model.navigator.stack.value)
            until("the inbox's lists") {
                val state = store.inbox.state.value
                (state.dms as? Load.Ready)?.value?.size == 5 && state.mentions is Load.Ready
            }
            val inbox = store.inbox.state.value
            val dms = (inbox.dms as Load.Ready).value
            val mentions = (inbox.mentions as Load.Ready).value
            assertTrue("a mention in #design: $mentions", mentions.any { it.title.endsWith(" in #design") && !it.read && it.isMention })
            assertTrue("no DM among the mentions: $mentions", mentions.none { it.title.contains("direct", ignoreCase = true) })
            val launch = dms.first { it.isGroup }
            assertEquals("Launch crew 🚀", launch.name)
            assertEquals(3, launch.unread)
            assertTrue("a group's preview names its author: ${launch.preview}", launch.preview?.contains(": ") == true)
            // All is newest first, conversations and mentions together.
            val all = (inboxFace(inbox) as Load.Ready).value
            assertEquals(all.sortedByDescending { it.atMs }, all)
            model.setInboxTab(InboxTab.Mentions)
            assertTrue((inboxFace(store.inbox.state.value) as Load.Ready).value.all { it is InboxRowItem.Mention })
            model.setInboxTab(InboxTab.All)

            // A live DM from kwame: his conversation comes to the top with the words.
            val kwame = dms.first { !it.isGroup && it.people.single().name == "kwam3" }
            val author = kwame.people.single().id
            control("advance_clock", """{"ms":1}""")
            control("post_dm_as", """{"dmGroupId":"${kwame.id}","authorId":"$author","text":"Are you around later?"}""")
            until("kwame's conversation at the top") {
                val now = (store.inbox.state.value.dms as? Load.Ready)?.value
                now?.firstOrNull()?.id == kwame.id && now.first().preview == "Are you around later?"
            }

            // Opening it: over the inbox, the message there, and once read the count is back.
            model.openDm(kwame.id)
            assertEquals(listOf(Route.Inbox, Route.Dm(kwame.id)), model.navigator.stack.value)
            assertTrue("the header has the conversation", store.inbox.dms.value.containsKey(kwame.id))
            val chat = model.dmChat(kwame.id)
            chat.open()
            until("the conversation's first page") { chat.state.value.face == ChatFace.Ready }
            chat.setShown(true)
            until("the live DM in the conversation") { chat.state.value.messages.lastOrNull()?.let(::words) == "Are you around later?" }
            // The list placed and its newest row seen, as ChatScreen says once it has drawn it.
            chat.markSeen()
            until("the conversation read") {
                (store.inbox.state.value.dms as? Load.Ready)?.value?.first { it.id == kwame.id }?.unread == 0
            }
            until("the count without it") { store.inbox.counts.value.directMessages == 6 }

            // A reply from the DM's composer: no mention suggestions, sent and confirmed.
            val composer = model.dmComposer(kwame.id)
            composer.onDraftChange(TextFieldValue("@pri", TextRange(4)))
            assertTrue("a DM suggests no mentions", composer.state.value.suggestions.isEmpty())
            composer.onDraftChange(TextFieldValue("Yes, after six", TextRange(14)))
            composer.send()
            until("the reply sent") {
                chat.state.value.messages.lastOrNull()?.let { words(it) == "Yes, after six" && it.state == MessageState.Sent } == true
            }
            chat.leave()
            assertTrue(model.back())
            assertEquals(Route.Inbox, model.navigator.top)

            // A tapped DM notification, from a community: its conversation over the inbox.
            val priya = dms.first { !it.isGroup && it.people.single().name == "pri" }
            val community = (store.communities.value as Load.Ready).value.first()
            model.openCommunity(community.id)
            model.openLink(MessageLink(null, Conversation.DirectMessage(priya.id), null))
            until("the tapped conversation") { model.navigator.stack.value == listOf(Route.Inbox, Route.Dm(priya.id)) }

            // A tapped DM the loaded inbox no longer lists (left on another device): the inbox,
            // not a conversation that cannot load.
            model.openInbox()
            model.openLink(MessageLink(null, Conversation.DirectMessage("0f6f0c1e-2f4a-4b31-9d6e-3c1a2b4c5d11"), null))
            until("the inbox for a DM it no longer lists") { model.navigator.stack.value == listOf(Route.Inbox) }

            // A mention row: its channel over the inbox, so Back returns to the list.
            model.openInbox()
            val design = mentions.first { it.title.endsWith(" in #design") }
            model.openMention(design.id)
            until("the mentioned channel") { model.navigator.top is Route.Channel }
            assertEquals(Route.Inbox, model.navigator.stack.value.first())
            until("the mention read") {
                (store.inbox.state.value.mentions as? Load.Ready)?.value?.first { it.id == design.id }?.read == true
            }
            assertTrue(model.back())
            assertEquals(Route.Inbox, model.navigator.top)
        } finally {
            assertTrue(host.flush(2_000u))
            pipe.close()
            scope.cancel()
            host.shutdown()
        }
    }

    /**
     * #1259: in a 1:1 DM with someone the reader blocks, the composer gives way to the notice
     * (BlockedUser, naming them) and a reply being written ends; a group DM keeps its composer;
     * Unblock (through the friends store) brings the composer back.
     */
    @Test
    fun aBlockedOneToOneDmShowsTheNoticeAndUnblockReopensIt() {
        assumeTrue("android.sh passes the fake server", server != null)
        val url = server!!
        val pipe = EventPipe()
        val host = runBlocking {
            start(
                MobileConfig(Files.createTempDirectory("semaphore-dm-blocked").toFile().path, "Semaphore-Android/0.0.0 (JVM test)", "JVM DM blocked test", "0.0.0"),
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
        val blocked = mutableSetOf<String>()
        try {
            runBlocking { core.signIn(url, "me", "pw") }
            until("the signed-in Lounge") { (model.navigator.top as? Route.Community)?.id != null }
            model.openInbox()
            until("the inbox's DMs") { (store.inbox.state.value.dms as? Load.Ready)?.value?.isNotEmpty() == true }
            val dms = (store.inbox.state.value.dms as Load.Ready).value
            val one = dms.last { !it.isGroup }
            val group = dms.first { it.isGroup }
            val partner = one.people.single().id

            model.openDm(one.id)
            val chat = model.dmChat(one.id)
            chat.open()
            until("the conversation's first page") { chat.state.value.face == ChatFace.Ready }
            val composer = model.dmComposer(one.id)
            val groupComposer = model.dmComposer(group.id)
            until("the composer open before any block") { composer.state.value.access == ComposerAccess.Open }

            // A reply on its way when the block lands: it ends with the composer.
            val message = chat.state.value.messages.last { it.id != null }
            composer.reply(message.id!!, message.author, words(message))
            assertTrue(composer.state.value.mode is ComposerMode.Replying)

            runBlocking { core.blockUser(partner) }
            blocked += partner
            until("the notice naming the blocked partner") {
                composer.state.value.access == ComposerAccess.Blocked(BlockedDmText.NOTICE, BlockedKind.BlockedUser(partner))
            }
            until("the reply ended") { composer.state.value.mode == ComposerMode.Normal }
            // A group DM keeps its composer when one of its members is blocked: this 1:1's
            // partner is in no group here, so block a member of dm-launch (samira, aiko, diego).
            val member = group.people.first { it.name == "Samira" }
            runBlocking { core.blockUser(member.id) }
            blocked += member.id
            groupComposer.refresh(blocks = true)
            assertEquals("a group DM with a blocked member", ComposerAccess.Open, groupComposer.state.value.access)
            runBlocking { core.unblockUser(member.id) }
            blocked -= member.id

            // Unblock, as the notice's button does: the composer comes back.
            store.friends.unblock(partner, onRefused = { error("unblock refused: $it") })
            until("the composer open again") { composer.state.value.access == ComposerAccess.Open }
            blocked -= partner
            assertEquals(ComposerAccess.Open, groupComposer.state.value.access)
            chat.leave()
        } finally {
            // Leave the shared fake server as the next test expects it.
            blocked.forEach { runCatching { runBlocking { core.unblockUser(it) } } }
            assertTrue(host.flush(2_000u))
            pipe.close()
            scope.cancel()
            host.shutdown()
        }
    }

    /**
     * After the inbox has its lists, a burst that only changes another view (a typing line) is not
     * a list change: the collector reads no DM list and no notification list for it.
     */
    @Test
    fun aBurstThatOnlyChangesTypingDoesNotReReadTheInboxLists() {
        assumeTrue("android.sh passes the fake server", server != null)
        val url = server!!
        val pipe = EventPipe()
        val host = runBlocking {
            start(
                MobileConfig(Files.createTempDirectory("semaphore-typing").toFile().path, "Semaphore-Android/0.0.0 (JVM test)", "JVM typing test", "0.0.0"),
                MemorySecrets(),
                Clock,
                pipe,
                null,
            )
        }
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
        val core = host.core()
        val counted = CountingCore(core)
        // The store reads core's events through a channel the test can cut off: the inbox is
        // Ready when the DM list arrives, but the unread counts and presence the list shows are
        // fetched beside it and may land later, each a real DM-list change (and a re-read).
        val storeEvents = Channel<CoreEvent>(Channel.UNLIMITED)
        val forward = scope.launch { for (event in pipe.events) storeEvents.send(event) }
        val store = CoreStore(counted, scope, storeEvents)
        val typing = CoreEvent.ViewChanged(ViewKey.Typing(Conversation.Channel("c-not-shown")))
        /** Sends [typing] and waits until the collector has applied the burst it is in. */
        fun applyTyping() {
            val sessionsBefore = counted.sessions.get()
            storeEvents.trySend(typing)
            until("the collector applied the burst") { counted.sessions.get() > sessionsBefore }
        }
        try {
            runBlocking { core.signIn(url, "me", "pw") }
            store.watchInbox()
            until("the inbox's lists") {
                val state = store.inbox.state.value
                (state.dms as? Load.Ready)?.value?.size == 5 && state.mentions is Load.Ready
            }
            // From here on only the test's events reach the store. The first burst also applies
            // whatever was already passed on, and the inbox's own refresh request.
            runBlocking { forward.cancelAndJoin() }
            applyTyping()
            val dmsBefore = counted.dmLists.get()
            val notificationsBefore = counted.notificationLists.get()
            applyTyping()
            assertEquals("a Typing change re-reads no DM list", dmsBefore, counted.dmLists.get())
            assertEquals("a Typing change re-reads no notification list", notificationsBefore, counted.notificationLists.get())
        } finally {
            assertTrue(host.flush(2_000u))
            pipe.close()
            storeEvents.close()
            scope.cancel()
            host.shutdown()
        }
    }
}
