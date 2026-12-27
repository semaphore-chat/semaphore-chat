// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.async
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.semaphore.CoreEvent
import uniffi.semaphore.CoreListener
import uniffi.semaphore.SemaphoreCore
import uniffi.semaphore.WallClock

/** What [CoreStore] passes on from core's events as [CoreNotice]s. */
class CoreStoreNoticesJvmTest {
    private object Clock : WallClock {
        override fun nowMs(): ULong = System.currentTimeMillis().toULong()
    }

    private object Quiet : CoreListener {
        override fun onEvent(event: CoreEvent) = Unit
    }

    @Test
    fun aDesktopSignInIsANotice(): Unit = runBlocking {
        val pipe = EventPipe()
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
        val store = CoreStore(SemaphoreCore(Clock, Quiet), scope, pipe.events)
        try {
            val notice = async(start = CoroutineStart.UNDISPATCHED) { store.notices.first() }
            pipe.onEvent(CoreEvent.DesktopSignedIn("u-me", "203.0.113.7", 1_000, true))
            assertEquals(CoreNotice.DesktopSignedIn("u-me", "203.0.113.7", 1_000, true), withTimeout(15_000) { notice.await() })
        } finally {
            pipe.close()
            scope.cancel()
        }
    }
}
