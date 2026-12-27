// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.screens.CommunitySection
import app.semaphorechat.android.screens.CustomLinkCardState
import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.Route
import java.util.concurrent.Callable
import java.util.concurrent.ExecutorService
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicReference
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.asCoroutineDispatcher
import kotlinx.coroutines.cancel
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotSame
import org.junit.Assert.assertSame
import org.junit.Test
import uniffi.semaphore.CommunityPermissionsView
import uniffi.semaphore.CommunityRow
import uniffi.semaphore.CoreEvent
import uniffi.semaphore.CoreListener
import uniffi.semaphore.CustomLinkView
import uniffi.semaphore.InvitesView
import uniffi.semaphore.LoadState
import uniffi.semaphore.RemovalCause
import uniffi.semaphore.SemaphoreCore
import uniffi.semaphore.SemaphoreCoreInterface
import uniffi.semaphore.SessionState
import uniffi.semaphore.UserView
import uniffi.semaphore.ViewKey
import uniffi.semaphore.WallClock

/** A community's settings when the community goes away, or only seems to for a burst. */
class CommunitySettingsNavJvmTest {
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

    private inner class Harness(dispatcher: CoroutineDispatcher = Dispatchers.Default) {
        val pipe = EventPipe()
        val scope = CoroutineScope(SupervisorJob() + dispatcher)
        val rows = AtomicReference(listOf(row("c-lumen"), row("c-trail")))
        val listState = AtomicReference<LoadState>(LoadState.Ready)
        val session = AtomicReference<SessionState>(SessionState.SignedOut)
        /** Lumen's custom link; while set, this user may also edit it. */
        val link = AtomicReference<CustomLinkView?>(null)
        private val real = SemaphoreCore(Clock, Quiet)
        val core = object : SemaphoreCoreInterface by real {
            override fun communityPermissions(communityId: String): CommunityPermissionsView {
                val view = real.communityPermissions(communityId)
                if (link.get() == null) return view
                return view.copy(state = LoadState.Ready, caps = view.caps.copy(createInvite = true, updateCommunity = true))
            }
            override fun communityInvites(communityId: String): InvitesView {
                val view = real.communityInvites(communityId)
                return link.get()?.let { view.copy(custom = it) } ?: view
            }
            override fun session(): SessionState = session.get()
            override fun loadState(view: ViewKey): LoadState = if (view == ViewKey.Communities) listState.get() else LoadState.Ready
            override fun communities(): List<CommunityRow> = rows.get()
        }
        val model = AppModel(core, CoreStore(core, scope, pipe.events), scope, NoLastCommunity, null)
        val navigator get() = model.navigator

        /** Polls [condition]; a timeout says where the stack and the list were, not only what didn't come. */
        fun until(what: String, timeoutMs: Long = 15_000, condition: () -> Boolean) {
            val deadline = System.nanoTime() + timeoutMs * 1_000_000
            while (!condition()) {
                check(System.nanoTime() < deadline) {
                    "timed out waiting for $what: stack ${navigator.stack.value}, communities ${model.store.communities.value}"
                }
                Thread.sleep(10)
            }
        }

        /** Signed in, at Lumen's home (the Lounge's pick). */
        fun inLumen() {
            // Signed in only now, after AppModel's init has put up its first screen (Connect: no
            // server was saved): its reset can't land after the Lounge's.
            session.set(SessionState.SignedIn(UserView("u-me", "me", null, null)))
            pipe.onEvent(CoreEvent.ViewChanged(ViewKey.Session))
            until("the Lounge's pick") { navigator.top == Route.Community("c-lumen") }
            model.openCommunity("c-lumen")
        }

        /** Lumen's settings, at its Invites page, over its home. */
        fun inLumensInvites() {
            inLumen()
            navigator.openCommunitySettings("c-lumen")
            navigator.openCommunitySection("c-lumen", CommunitySection.Invites)
            assertEquals(Route.CommunitySettings("c-lumen", CommunitySection.Invites), navigator.top)
        }

        fun lumenGone() {
            rows.set(listOf(row("c-trail")))
            pipe.onEvent(CoreEvent.ViewChanged(ViewKey.Communities))
        }

        fun close() {
            pipe.close()
            scope.cancel()
        }
    }

    private fun withHarness(dispatcher: CoroutineDispatcher = Dispatchers.Default, block: Harness.() -> Unit) {
        val run = Harness(dispatcher)
        try {
            run.block()
        } finally {
            run.close()
        }
    }

    /** Runs [block] on [thread], AppModel's only one, after all it was given before; returns what [block] does. */
    private fun <T> on(thread: ExecutorService, block: () -> T): T = thread.submit(Callable { block() }).get(15, TimeUnit.SECONDS)

    @Test
    fun theListLosingTheCommunityFirstLeavesItsSettingsForTheNextCommunity() = withHarness {
        inLumensInvites()
        // Left from another device: no notice, only the list.
        lumenGone()
        until("Trailheads") { navigator.stack.value == listOf(Route.Community("c-trail")) }
        // The kick's notice arriving after it changes nothing.
        navigator.closeCommunitySettings("c-lumen")
        assertEquals(listOf(Route.Community("c-trail")), navigator.stack.value)
    }

    @Test
    fun theNoticeClosingTheSettingsFirstStillEndsOnTheNextCommunity() = withHarness {
        inLumensInvites()
        // The notice's handler first: the settings close to Lumen's home...
        navigator.closeCommunitySettings("c-lumen")
        assertEquals(listOf(Route.Community("c-lumen")), navigator.stack.value)
        // ...and the list without Lumen moves on from it.
        lumenGone()
        until("Trailheads") { navigator.stack.value == listOf(Route.Community("c-trail")) }
    }

    // Both handlers run at once, on two of AppModel's threads: the settings' close must not undo
    // the list's move (it did, now and then on CI, when the Navigator wrote a stack computed from
    // the one before the move; NavigatorConcurrencyTest pins that).
    @Test
    fun aKickWithBothHandlersEndsOnTheNextCommunity() = withHarness {
        inLumensInvites()
        rows.set(listOf(row("c-trail")))
        pipe.onEvent(CoreEvent.CommunityRemoved("c-lumen", "Lumen", RemovalCause.Kicked(null)))
        pipe.onEvent(CoreEvent.ViewChanged(ViewKey.Communities))
        until("Trailheads") { navigator.stack.value == listOf(Route.Community("c-trail")) }
    }

    @Test
    fun aListThatIsntReadyForABurstKeepsTheSettings() = withHarness {
        inLumensInvites()
        val before = navigator.stack.value
        rows.set(emptyList())
        listState.set(LoadState.Loading)
        pipe.onEvent(CoreEvent.ViewChanged(ViewKey.Communities))
        until("the list re-reading") { model.store.communities.value == Load.Loading }
        assertEquals(before, navigator.stack.value)
        rows.set(listOf(row("c-lumen"), row("c-trail")))
        listState.set(LoadState.Ready)
        pipe.onEvent(CoreEvent.ViewChanged(ViewKey.Communities))
        until("the list back") { (model.store.communities.value as? Load.Ready)?.value?.size == 2 }
        assertEquals(before, navigator.stack.value)
    }

    @Test
    fun aBurstForTheInvitesReachesTheCustomLinkCard() = withHarness {
        link.set(CustomLinkView(LoadState.Loading, true, null, null, 0u, false))
        inLumensInvites()
        val store = model.store.customLink("c-lumen")
        store.open()
        assertEquals(CustomLinkCardState.Loading, store.model.value.model.card)
        link.set(CustomLinkView(LoadState.Ready, true, "lumen", null, 0u, false))
        pipe.onEvent(CoreEvent.ViewChanged(ViewKey.Invites("c-lumen")))
        until("the link on the card") { (store.model.value.model.card as? CustomLinkCardState.Shown)?.name == "lumen" }
    }

    @Test
    fun theCustomLinkCardLivesWhileItsSettingsAreOpen() = withHarness {
        inLumensInvites()
        val card = model.store.customLink("c-lumen")
        navigator.closeCommunitySettings("c-lumen", CommunitySection.Invites)
        assertSame(card, model.store.customLink("c-lumen"))
        navigator.closeCommunitySettings("c-lumen")
        until("a fresh card") { model.store.customLink("c-lumen") !== card }
    }

    @Test
    fun overviewsFormLivesWhileItsSettingsAreOpen() = withHarness {
        inLumensInvites()
        // A recreated activity asks again: the same form, with its draft.
        val form = model.store.communityOverview("c-lumen")
        assertSame(form, model.store.communityOverview("c-lumen"))
        navigator.closeCommunitySettings("c-lumen", CommunitySection.Invites)
        until("the form kept") { model.store.communityOverview("c-lumen") === form }
        // The settings close: the form goes, and the next visit starts afresh.
        navigator.closeCommunitySettings("c-lumen")
        until("a fresh form") { model.store.communityOverview("c-lumen") !== form }
    }

    // The settings opened and closed again before the pruning collector ran once: the stack is the
    // very list it last saw, a value navigator.stack doesn't send again. The form must still go
    // (it stayed, and the next visit got the closed settings' draft; on CI, now and then, the
    // test above timed out on it).
    @Test
    fun settingsOpenedAndClosedBetweenTwoPrunesStillDropTheForm() {
        val thread = Executors.newSingleThreadExecutor()
        val dispatcher = thread.asCoroutineDispatcher()
        try {
            withHarness(dispatcher) {
                inLumen()
                // Everything given to AppModel's thread so far has run: pruning has seen Lumen's home.
                on(thread) {}
                val form = on(thread) {
                    navigator.openCommunitySettings("c-lumen")
                    navigator.openCommunitySection("c-lumen", CommunitySection.Invites)
                    model.store.communityOverview("c-lumen").also { navigator.closeCommunitySettings("c-lumen") }
                }
                assertEquals(listOf(Route.Community("c-lumen")), navigator.stack.value)
                // Pruning's turn for those changes, if it got one, has run.
                on(thread) {}
                assertNotSame(form, on(thread) { model.store.communityOverview("c-lumen") })
            }
        } finally {
            dispatcher.close()
        }
    }

    private companion object {
        fun row(id: String) = CommunityRow(id, id, null, 0u, 0u)
    }
}
