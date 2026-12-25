// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import app.semaphorechat.android.kit.layout.WidthRange
import app.semaphorechat.android.screens.Route
import java.util.concurrent.CopyOnWriteArrayList
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.semaphore.Conversation
import uniffi.semaphore.CoreEvent
import uniffi.semaphore.CoreListener
import uniffi.semaphore.Landing
import uniffi.semaphore.ListOp
import uniffi.semaphore.SemaphoreCore
import uniffi.semaphore.SemaphoreCoreInterface
import uniffi.semaphore.SessionState
import uniffi.semaphore.UserView
import uniffi.semaphore.WallClock

/** Which conversations AppModel tells core are left (#1415): those no longer in the stack. */
class ConversationRoutesJvmTest {
    private object Clock : WallClock {
        override fun nowMs(): ULong = System.currentTimeMillis().toULong()
    }

    private object Quiet : CoreListener {
        override fun onEvent(event: CoreEvent) = Unit
    }

    private object NoLastCommunity : LastCommunity {
        override fun get(server: String): String? = null
        override fun set(server: String, communityId: String) = Unit
    }

    @Test
    fun aConversationIsLeftOnceItIsOutOfTheStack() {
        val closed = CopyOnWriteArrayList<Conversation>()
        val pipe = EventPipe()
        // Unconfined, and opens that return at once: a jump still on its way when its conversation is
        // left closes it once more when it ends (ConversationStore.run), at a moment of its own.
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Unconfined)
        val core = object : SemaphoreCoreInterface by SemaphoreCore(Clock, Quiet) {
            // Signed out, CoreStore drops every conversation's list.
            override fun session(): SessionState = SessionState.SignedIn(UserView("u-me", "me", null, null))
            override suspend fun openConversationUnread(conversation: Conversation) = Unit
            override suspend fun openConversationAt(conversation: Conversation, messageId: String) = Unit
            override fun closeConversation(conversation: Conversation) {
                closed += conversation
            }
        }
        try {
            val model = AppModel(core, CoreStore(core, scope, pipe.events), scope, NoLastCommunity, null)
            fun taken(): List<Conversation> = closed.toList().also { closed.clear() }
            val general = Conversation.Channel("general")
            val thread = Conversation.Thread("p1")
            val home = Route.Community("c1")
            val channel = Route.Channel("c1", "general")
            val threadRoute = Route.Thread("p1", "c1", "general")

            model.navigator.reset(home)
            model.navigator.push(channel)
            model.navigator.push(Route.Search("c1", "general"))
            model.navigator.push(Route.Settings())
            assertEquals("covered, not left", emptyList<Conversation>(), taken())
            assertTrue(model.holds(general))
            model.navigator.popTo(channel)
            model.navigator.push(threadRoute)
            model.navigator.pop()
            assertEquals("Back from a thread leaves it, not its channel", listOf<Conversation>(thread), taken())

            // A thread whose channel is nowhere in the stack takes the channel it opened with it.
            model.navigator.replace(home, threadRoute)
            taken()
            model.navigator.reset(home)
            assertEquals(listOf(thread, general), taken())

            // A notification or a jump to the conversation under settings or friends brings it back.
            model.navigator.reset(home)
            model.navigator.push(channel)
            model.navigator.push(Route.Settings())
            taken()
            model.openMessage("c1", general, "m1")
            assertEquals(channel, model.navigator.top)
            assertEquals(emptyList<Conversation>(), taken())
            model.openDm("dm-a")
            model.navigator.push(Route.Settings())
            taken()
            model.openDm("dm-a")
            assertEquals(Route.Dm("dm-a"), model.navigator.top)
            assertEquals(emptyList<Conversation>(), taken())

            model.navigator.reset(home)
            taken()
            model.navigator.push(channel)
            model.navigator.openChannelFromList("c1", "design")
            assertEquals(listOf<Conversation>(general), taken())
            assertFalse(model.holds(general))
        } finally {
            pipe.close()
            scope.cancel()
        }
    }

    @Test
    fun aThreadOpenedFromItsRowKeepsThePlaceInItsConversation() {
        val opens = CopyOnWriteArrayList<String>()
        val pipe = EventPipe()
        // Unconfined: what the store asks of core is asked at once.
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Unconfined)
        val core = object : SemaphoreCoreInterface by SemaphoreCore(Clock, Quiet) {
            // Signed out, CoreStore drops every conversation's list.
            override fun session(): SessionState = SessionState.SignedIn(UserView("u-me", "me", null, null))
            override suspend fun openConversationUnread(conversation: Conversation) {
                opens += "back"
            }
            override suspend fun openConversationAt(conversation: Conversation, messageId: String) {
                opens += "at $messageId"
            }
        }
        try {
            val model = AppModel(core, CoreStore(core, scope, pipe.events), scope, NoLastCommunity, null)
            val channel = Route.Channel("c1", "general")
            val dm = Route.Dm("dm-a")
            val cases = listOf(
                Triple(listOf(Route.Community("c1"), channel), model.chat("general", "c1"), Route.Thread("id2", "c1", "general")),
                Triple(listOf(Route.Inbox, dm), model.dmChat("dm-a"), Route.Thread("id2", dmId = "dm-a")),
            )
            for ((stack, chat, thread) in cases) {
                model.navigator.replace(*stack.toTypedArray())
                chat.open()
                chat.apply(listOf(ListOp.Reset((1L..3L).map(::testRow))))
                chat.landed(1, Landing.Newest)
                opens.clear()

                model.openThreadFromRow(stack.last(), "id2")
                assertEquals(stack + thread, model.navigator.stack.value)
                assertNull("the list under it scrolls nowhere", chat.state.value.focusKey)
                // A second tap on the row while the thread is already there does nothing.
                model.openThreadFromRow(stack.last(), "id2")
                assertEquals(stack + thread, model.navigator.stack.value)

                // The screen covers the list, and Back opens it again: a return, not a jump.
                chat.cover()
                model.navigator.pop()
                chat.open()
                assertNull("Back scrolls nowhere", chat.state.value.focusKey)
                assertEquals(listOf("back"), opens.toList())

                // A link or a notification to the thread is a jump: the list goes to the parent.
                model.jumpToThread(stack.last(), "id2")
                assertEquals(2L, chat.state.value.focusKey)
            }
        } finally {
            pipe.close()
            scope.cancel()
        }
    }

    @Test
    fun theChatBesideASearchIsStillTheOneBeingRead() {
        val pipe = EventPipe()
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Unconfined)
        val core = object : SemaphoreCoreInterface by SemaphoreCore(Clock, Quiet) {
            override fun session(): SessionState = SessionState.SignedIn(UserView("u-me", "me", null, null))
            override suspend fun openConversationUnread(conversation: Conversation) = Unit
            override suspend fun openConversationAt(conversation: Conversation, messageId: String) = Unit
        }
        try {
            val model = AppModel(core, CoreStore(core, scope, pipe.events), scope, NoLastCommunity, null)
            model.setWidthRange(WidthRange.Wide)
            val channel = listOf(Route.Community("c1"), Route.Channel("c1", "general"), Route.Search("c1", "general"))
            val dm = listOf(Route.Inbox, Route.Dm("dm-a"), Route.Search(dmId = "dm-a"))
            fun on(stack: List<Route>) = model.navigator.replace(*stack.toTypedArray())
            fun stack() = model.navigator.stack.value

            // A thread from a row of the chat: over the search, and Back returns to it.
            for ((beside, thread) in listOf(
                channel to Route.Thread("p1", "c1", "general"),
                dm to Route.Thread("p1", dmId = "dm-a"),
            )) {
                on(beside)
                model.openThreadFromRow(beside[1], "p1")
                assertEquals(beside + thread, stack())
                model.back(WidthRange.Wide)
                assertEquals(beside, stack())
            }

            // A link's or a mention's jump within the same conversation keeps the search too.
            on(channel)
            model.openThread("c1", "general", "p1")
            assertEquals(channel + Route.Thread("p1", "c1", "general"), stack())
            on(dm)
            model.openThreadInDm("dm-a", "p1")
            assertEquals(dm + Route.Thread("p1", dmId = "dm-a"), stack())
            on(dm)
            model.openDm("dm-a")
            assertEquals(dm, stack())
            on(channel)
            model.openMentionedChannel("c1", "general")
            assertEquals("a mention of the channel on screen", channel, stack())

            // Below Wide the search covers the chat: the conversation opens over it, as before.
            model.setWidthRange(WidthRange.Compact)
            on(dm)
            model.openDm("dm-a")
            assertEquals(listOf(Route.Inbox, Route.Dm("dm-a")), stack())
        } finally {
            pipe.close()
            scope.cancel()
        }
    }

    /** The jump to a thread, as a link or a notification makes it. */
    private fun AppModel.jumpToThread(route: Route, parent: String) = when (route) {
        is Route.Channel -> openThread(route.communityId, route.channelId, parent)
        is Route.Dm -> openThreadInDm(route.id, parent)
        else -> error("no list")
    }
}
