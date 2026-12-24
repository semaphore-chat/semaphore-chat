// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.screens.LeavePhase
import app.semaphorechat.android.screens.Load
import java.util.concurrent.atomic.AtomicInteger
import java.util.concurrent.atomic.AtomicReference
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.semaphore.CommunityRow
import uniffi.semaphore.CoreEvent
import uniffi.semaphore.CoreException
import uniffi.semaphore.CoreListener
import uniffi.semaphore.LoadState
import uniffi.semaphore.SemaphoreCore
import uniffi.semaphore.SemaphoreCoreInterface
import uniffi.semaphore.SessionState
import uniffi.semaphore.UserView
import uniffi.semaphore.ViewKey
import uniffi.semaphore.WallClock

/** Leave community through AppModel: asked, sent once, and refused in the server's words. */
class CommunityLeaveJvmTest {
    private object Clock : WallClock {
        override fun nowMs(): ULong = System.currentTimeMillis().toULong()
    }

    private object Quiet : CoreListener {
        override fun onEvent(event: CoreEvent) = Unit
    }

    private fun until(what: String, timeoutMs: Long = 15_000, condition: () -> Boolean) {
        val deadline = System.nanoTime() + timeoutMs * 1_000_000
        while (!condition()) {
            check(System.nanoTime() < deadline) { "timed out waiting for $what" }
            Thread.sleep(10)
        }
    }

    private object NoLastCommunity : LastCommunity {
        override fun get(server: String): String? = null
        override fun set(server: String, communityId: String) = Unit
    }

    private class Harness(val answer: CompletableDeferred<Unit>) {
        val calls = AtomicInteger()
        val marked = AtomicReference(emptyList<String>())
        /** What Mark all as read throws, when set. */
        val markFailure = AtomicReference<CoreException?>(null)
        val pipe = EventPipe()
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
        val rows = AtomicReference(listOf(row("c-lumen", "Lumen Studio"), row("c-trail", "Trailheads")))
        val core = object : SemaphoreCoreInterface by SemaphoreCore(Clock, Quiet) {
            override fun session(): SessionState = SessionState.SignedIn(UserView("u-me", "me", null, null))
            override fun loadState(view: ViewKey): LoadState = LoadState.Ready
            override fun communities(): List<CommunityRow> = rows.get()
            override suspend fun markCommunityRead(communityId: String) {
                marked.set(marked.get() + communityId)
                markFailure.get()?.let { throw it }
            }
            override suspend fun leaveCommunity(communityId: String) {
                calls.incrementAndGet()
                answer.await()
            }
        }
        val model = AppModel(core, CoreStore(core, scope, pipe.events), scope, NoLastCommunity, null)

        fun close() {
            pipe.close()
            scope.cancel()
        }
    }

    @Test
    fun aRemovedCommunitysQuestionNeverShowsOverTheNextOne() {
        val run = Harness(CompletableDeferred())
        try {
            val model = run.model
            until("the list") { run.model.store.communities.value is Load.Ready }
            // A's question is open; A goes away (kicked, deleted, left elsewhere).
            model.askLeaveCommunity("c-lumen")
            assertEquals(LeavePhase.Confirming, model.leavePhase("c-lumen"))
            run.rows.set(listOf(row("c-trail", "Trailheads")))
            run.pipe.onEvent(CoreEvent.ViewChanged(ViewKey.Communities))
            until("A's question closed") { model.communityLeave.value == null }
            // B opens: no question there.
            model.openCommunity("c-trail")
            assertEquals(LeavePhase.Idle, model.leavePhase("c-trail"))

            // Opening another community closes an open question too.
            model.askLeaveCommunity("c-trail")
            model.openCommunity("c-other")
            assertEquals(null, model.communityLeave.value)
            // Another community's question never reads as this one's.
            model.askLeaveCommunity("c-trail")
            assertEquals(LeavePhase.Idle, model.leavePhase("c-other"))
        } finally {
            run.close()
        }
    }

    @Test
    fun theOwnersRefusalStaysInTheQuestionInTheServersWords() {
        val answer = CompletableDeferred<Unit>()
        val run = Harness(answer)
        try {
            val model = run.model
            model.askLeaveCommunity("c-lumen")
            assertEquals(LeavePhase.Confirming, model.leavePhase("c-lumen"))
            model.confirmLeaveCommunity("c-lumen")
            until("working") { model.leavePhase("c-lumen") == LeavePhase.Working }
            // A second tap and a cancel while it is on its way do nothing.
            model.confirmLeaveCommunity("c-lumen")
            model.cancelLeaveCommunity()
            assertEquals(LeavePhase.Working, model.leavePhase("c-lumen"))
            answer.completeExceptionally(CoreException.Refused("FORBIDDEN", OWNER))
            until("the refusal") { model.leavePhase("c-lumen") == LeavePhase.Failed(OWNER) }
            assertEquals(1, run.calls.get())
            model.cancelLeaveCommunity()
            assertEquals(LeavePhase.Idle, model.leavePhase("c-lumen"))
        } finally {
            run.close()
        }
    }

    @Test
    fun leavingClosesTheQuestionAndAFailureWithoutWordsSaysSo() {
        val done = CompletableDeferred<Unit>()
        val run = Harness(done)
        try {
            run.model.askLeaveCommunity("c-lumen")
            run.model.confirmLeaveCommunity("c-lumen")
            done.complete(Unit)
            until("closed") { run.model.leavePhase("c-lumen") == LeavePhase.Idle }
        } finally {
            run.close()
        }
        val failed = CompletableDeferred<Unit>().apply { completeExceptionally(CoreException.Unavailable("the server")) }
        val second = Harness(failed)
        try {
            second.model.askLeaveCommunity("c-lumen")
            second.model.confirmLeaveCommunity("c-lumen")
            until("the fallback") { second.model.leavePhase("c-lumen") == LeavePhase.Failed(LEAVE_COMMUNITY_FAILED) }
        } finally {
            second.close()
        }
        assertEquals(null, coreErrorText(CoreException.Refused("X", " ")))
        // Only a refusal's words show; a technical failure keeps the friendly fallback.
        assertEquals(null, coreErrorText(CoreException.Server("CLIENT_UNREACHABLE", 0u, "error sending request", false, null)))
        assertEquals("nope", coreErrorText(CoreException.Refused("X", "nope")))
    }

    @Test
    fun markAllAsReadAsksCoreAndTellsOnlyOfAFailure() {
        val run = Harness(CompletableDeferred())
        try {
            val failures = AtomicReference(emptyList<String>())
            val failed = { text: String -> failures.set(failures.get() + text) }
            run.model.markCommunityRead("c-lumen", failed)
            until("asked") { run.marked.get() == listOf("c-lumen") }
            run.markFailure.set(CoreException.Refused("FORBIDDEN", "No."))
            run.model.markCommunityRead("c-trail", failed)
            until("told") { failures.get() == listOf("No.") }
            run.markFailure.set(CoreException.Unavailable("read marks"))
            run.model.markCommunityRead("c-trail", failed)
            until("told twice") {
                failures.get() == listOf("No.", "Couldn't mark this community as read. Try again.")
            }
            assertEquals(listOf("c-lumen", "c-trail", "c-trail"), run.marked.get())
        } finally {
            run.close()
        }
    }

    private companion object {
        fun row(id: String, name: String) = CommunityRow(id, name, null, 0u, 0u)

        const val OWNER = "The owner can't leave the community. Transfer ownership first, or delete the community."
    }
}
