// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import java.util.concurrent.ConcurrentHashMap
import uniffi.semaphore.CoreEvent

/**
 * Tells a test when [CoreStore]'s collector has finished everything it was given so far. Seeing a
 * read of core only says that a burst has begun: what it still re-reads can land after the test
 * has made its next change. Give it to the store as its notifier.
 */
class CollectorFence : Notifier by Notifier.None {
    private val seen = ConcurrentHashMap.newKeySet<String>()
    private var passes = 0

    override fun withdraw(tag: String) {
        seen += tag
    }

    /**
     * Returns once every event and request already sent is fully applied. The first marker arrives
     * in their burst or a later one; the second is only sent then, so its burst begins after that
     * one ended, and a withdrawal re-reads no list.
     */
    fun pass(send: (CoreEvent) -> Unit) {
        repeat(2) {
            val tag = "fence-${passes++}"
            send(CoreEvent.WithdrawNotifications(tag, null))
            val deadline = System.nanoTime() + 15_000_000_000
            while (tag !in seen) {
                check(System.nanoTime() < deadline) { "timed out waiting for the collector" }
                Thread.sleep(2)
            }
        }
    }
}
