// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.screens.LeavePhase
import java.util.concurrent.atomic.AtomicInteger
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.semaphore.CoreEvent
import uniffi.semaphore.CoreException
import uniffi.semaphore.CoreListener
import uniffi.semaphore.SemaphoreCore
import uniffi.semaphore.SemaphoreCoreInterface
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
        val pipe = EventPipe()
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
        val core = object : SemaphoreCoreInterface by SemaphoreCore(Clock, Quiet) {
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
    fun theOwnersRefusalStaysInTheQuestionInTheServersWords() {
        val answer = CompletableDeferred<Unit>()
        val run = Harness(answer)
        try {
            val model = run.model
            model.askLeaveCommunity()
            assertEquals(LeavePhase.Confirming, model.communityLeave.value)
            model.confirmLeaveCommunity("c-lumen")
            until("working") { model.communityLeave.value == LeavePhase.Working }
            // A second tap and a cancel while it is on its way do nothing.
            model.confirmLeaveCommunity("c-lumen")
            model.cancelLeaveCommunity()
            assertEquals(LeavePhase.Working, model.communityLeave.value)
            answer.completeExceptionally(CoreException.Refused("FORBIDDEN", OWNER))
            until("the refusal") { model.communityLeave.value == LeavePhase.Failed(OWNER) }
            assertEquals(1, run.calls.get())
            model.cancelLeaveCommunity()
            assertEquals(LeavePhase.Idle, model.communityLeave.value)
        } finally {
            run.close()
        }
    }

    @Test
    fun leavingClosesTheQuestionAndAFailureWithoutWordsSaysSo() {
        val done = CompletableDeferred<Unit>()
        val run = Harness(done)
        try {
            run.model.askLeaveCommunity()
            run.model.confirmLeaveCommunity("c-lumen")
            done.complete(Unit)
            until("closed") { run.model.communityLeave.value == LeavePhase.Idle }
        } finally {
            run.close()
        }
        val failed = CompletableDeferred<Unit>().apply { completeExceptionally(CoreException.Unavailable("the server")) }
        val second = Harness(failed)
        try {
            second.model.askLeaveCommunity()
            second.model.confirmLeaveCommunity("c-lumen")
            until("the fallback") { second.model.communityLeave.value == LeavePhase.Failed(LEAVE_COMMUNITY_FAILED) }
        } finally {
            second.close()
        }
        assertEquals(null, coreErrorText(CoreException.Refused("X", " ")))
        assertEquals("nope", coreErrorText(CoreException.Failed("nope")))
    }

    private companion object {
        const val OWNER = "The owner can't leave the community. Transfer ownership first, or delete the community."
    }
}
