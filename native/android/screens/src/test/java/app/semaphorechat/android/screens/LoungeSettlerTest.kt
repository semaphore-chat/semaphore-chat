// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import app.semaphorechat.android.kit.layout.WidthRange
import java.util.concurrent.atomic.AtomicInteger
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalForInheritanceCoroutinesApi
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.FlowCollector
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import org.junit.Assert.assertEquals
import org.junit.Test

/** The production settle loop: last-viewed memory, removed channels and a list that lost the open channel. */
class LoungeSettlerTest {
    private fun until(what: String, condition: () -> Boolean) {
        val deadline = System.nanoTime() + 5_000_000_000L
        while (!condition()) {
            check(System.nanoTime() < deadline) { "timed out waiting for $what" }
            Thread.sleep(5)
        }
    }

    private val channelsA = CommunityChannels(
        listOf(TextChannelItem("a", "a"), TextChannelItem("b", "b")),
        emptyList(),
    )

    @Test
    fun settleOpensTheDefaultAndNeverReopensARemovedChannel() {
        val navigator = Navigator(Route.Community("c1"))
        val width = MutableStateFlow(WidthRange.Wide)
        val channels = MutableStateFlow<Load<CommunityChannels>>(Load.Ready(channelsA))
        val settler = LoungeSettler(navigator, width) { channels }
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
        val job = scope.launch { settler.run() }
        try {
            until("the first channel") { navigator.stack.value == listOf(Route.Community("c1"), Route.Channel("c1", "a")) }
            // a was viewed last; then it is removed while the list still holds it.
            settler.channelRemoved("c1", "a")
            navigator.reset(Route.Community("c1"))
            until("another channel") { navigator.stack.value == listOf(Route.Community("c1"), Route.Channel("c1", "b")) }
            // The Ready list no longer has the open channel: it closes and settle picks a channel still there.
            channels.value = Load.Ready(CommunityChannels(listOf(TextChannelItem("c", "c")), emptyList()))
            until("the surviving channel") { navigator.stack.value == listOf(Route.Community("c1"), Route.Channel("c1", "c")) }
        } finally {
            job.cancel()
            scope.cancel()
        }
    }

    @Test
    fun aChannelRemovedBeforeTheSettlerSawItOpenStillSettlesOnAnother() {
        val navigator = Navigator(Route.Community("c1"))
        val settler = LoungeSettler(navigator, MutableStateFlow(WidthRange.Wide)) { MutableStateFlow(Load.Ready(channelsA)) }
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
        // Runs inside the settler's own push, so the stack is back before the settler can see the change.
        scope.launch(Dispatchers.Unconfined) {
            navigator.stack.first { it.lastOrNull() == Route.Channel("c1", "a") }
            settler.channelRemoved("c1", "a")
            navigator.reset(Route.Community("c1"))
        }
        scope.launch { settler.run() }
        try {
            until("another channel") { navigator.stack.value == listOf(Route.Community("c1"), Route.Channel("c1", "b")) }
        } finally {
            scope.cancel()
        }
    }

    @Test
    fun aChannelOpenedBeforeTheListHasItStaysOpenUntilTheListLosesIt() {
        val navigator = Navigator(Route.Community("c1"))
        val width = MutableStateFlow(WidthRange.Wide)
        val channels = MutableStateFlow<Load<CommunityChannels>>(Load.Ready(channelsA))
        val settler = LoungeSettler(navigator, width) { channels }
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
        val job = scope.launch { settler.run() }
        val created = listOf(Route.Community("c1"), Route.Channel("c1", "a"), Route.Channel("c1", "new"))
        try {
            until("the first channel") { navigator.stack.value == created.take(2) }
            // Just created: open before the list was read again.
            navigator.push(created.last())
            Thread.sleep(100)
            assertEquals(created, navigator.stack.value)
            channels.value = Load.Ready(channelsA.copy(text = channelsA.text + TextChannelItem("new", "new")))
            Thread.sleep(100)
            assertEquals(created, navigator.stack.value)
            // Then it is deleted: back to the channel under it.
            channels.value = Load.Ready(channelsA)
            until("the channel under it") { navigator.stack.value == created.take(2) }
        } finally {
            job.cancel()
            scope.cancel()
        }
    }

    @Test
    fun aPhoneNeverClosesAChannelWhenTheListChanges() {
        val navigator = Navigator(Route.Community("c1"))
        navigator.push(Route.Channel("c1", "a"))
        val width = MutableStateFlow(WidthRange.Phone)
        val channels = MutableStateFlow<Load<CommunityChannels>>(Load.Ready(channelsA))
        val settler = LoungeSettler(navigator, width) { channels }
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
        val job = scope.launch { settler.run() }
        try {
            channels.value = Load.Ready(CommunityChannels(listOf(TextChannelItem("b", "b")), emptyList()))
            Thread.sleep(100)
            assertEquals(listOf(Route.Community("c1"), Route.Channel("c1", "a")), navigator.stack.value)
        } finally {
            job.cancel()
            scope.cancel()
        }
    }

    /** A window that became a phone, whose new width hasn't reached the settler yet. */
    @OptIn(ExperimentalForInheritanceCoroutinesApi::class)
    private class LateWidth : StateFlow<WidthRange> {
        override val value = WidthRange.Phone
        override val replayCache = listOf(value)

        override suspend fun collect(collector: FlowCollector<WidthRange>): Nothing {
            collector.emit(WidthRange.Wide)
            awaitCancellation()
        }
    }

    @Test
    fun aWindowThatJustBecameAPhoneOpensNoChannel() {
        val navigator = Navigator(Route.Community("c1"))
        val settler = LoungeSettler(navigator, LateWidth()) { MutableStateFlow(Load.Ready(channelsA)) }
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
        scope.launch { settler.run() }
        try {
            Thread.sleep(200)
            assertEquals(listOf<Route>(Route.Community("c1")), navigator.stack.value)
        } finally {
            scope.cancel()
        }
    }

    /** [onRead] runs when the settler checks the width: what another thread does right after that check. */
    @OptIn(ExperimentalForInheritanceCoroutinesApi::class)
    private class WidthReadOnce(private val onRead: () -> Unit) : StateFlow<WidthRange> {
        val reads = AtomicInteger()

        override val value: WidthRange
            get() {
                if (reads.incrementAndGet() > 1) return WidthRange.Phone
                onRead()
                return WidthRange.Wide
            }
        override val replayCache = listOf(WidthRange.Wide)

        override suspend fun collect(collector: FlowCollector<WidthRange>): Nothing {
            collector.emit(WidthRange.Wide)
            awaitCancellation()
        }
    }

    @Test
    fun aStackThatChangedAndCameBackGetsNoChannelFromBefore() {
        val home = Route.Community("c1")
        val navigator = Navigator(home)
        val width = WidthReadOnce {
            navigator.push(Route.Channel("c1", "b"))
            navigator.reset(home)
        }
        val settler = LoungeSettler(navigator, width) { MutableStateFlow(Load.Ready(channelsA)) }
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
        scope.launch { settler.run() }
        try {
            // The second look comes after the first one finished.
            until("the settler to look again") { width.reads.get() >= 2 }
            assertEquals(listOf<Route>(home), navigator.stack.value)
        } finally {
            scope.cancel()
        }
    }
}
