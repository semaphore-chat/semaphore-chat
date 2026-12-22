// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import app.semaphorechat.android.screens.Route
import java.util.concurrent.CopyOnWriteArrayList
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.semaphore.Conversation
import uniffi.semaphore.CoreEvent
import uniffi.semaphore.CoreListener
import uniffi.semaphore.SemaphoreCore
import uniffi.semaphore.SemaphoreCoreInterface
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
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
        val core = object : SemaphoreCoreInterface by SemaphoreCore(Clock, Quiet) {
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
}
