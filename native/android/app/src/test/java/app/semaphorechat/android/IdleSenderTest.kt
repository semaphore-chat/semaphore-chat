// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.HostLifecycle.Action
import java.util.Collections
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** [IdleSender]: always sending the current idle state, serialized across transitions. */
class IdleSenderTest {
    private val lock = Any()
    private val state = HostLifecycle()
    private val sender = IdleSender { synchronized(lock) { state.idle } }

    @Test
    fun sendsTheCurrentIdleForBackgroundForegroundAndACallInTheBackground() {
        val sent = mutableListOf<Boolean>()
        fun sync() = sender.sync { sent += it }

        state.foregrounded()
        state.started()
        state.inCall(true)

        // Background with a call keeping core connected: idle.
        assertEquals(Action.None, state.backgrounded())
        sync()
        // Foreground always sends: not idle.
        assertEquals(Action.None, state.foregrounded())
        sync()
        // Background with the call again: idle.
        assertEquals(Action.None, state.backgrounded())
        sync()
        // A call ending in the background suspends core: nothing is sent.
        assertEquals(Action.Suspend, state.inCall(false))
        // A call starting in the background resumes core and is idle.
        assertEquals(Action.Resume, state.inCall(true))
        sync()
        // And ending it in the background suspends again, sending nothing.
        assertEquals(Action.Suspend, state.inCall(false))

        assertEquals(listOf(true, false, true, true), sent)
    }

    @Test
    fun aLateBackgroundSendAfterForegroundSendsTheCurrentFalseLast() {
        synchronized(lock) {
            state.foregrounded()
            state.started()
            state.keepConnected(true)
            state.backgrounded()
        }
        val sent = Collections.synchronizedList(mutableListOf<Boolean>())
        val backgroundInSend = CountDownLatch(1)
        val foregroundChanged = CountDownLatch(1)
        val releaseBackground = CountDownLatch(1)
        val background = Thread({
            sender.sync { idle ->
                sent += idle
                if (idle) {
                    backgroundInSend.countDown()
                    check(releaseBackground.await(5, TimeUnit.SECONDS))
                }
            }
        })
        val foreground = Thread({
            check(backgroundInSend.await(5, TimeUnit.SECONDS))
            synchronized(lock) { state.foregrounded() }
            foregroundChanged.countDown()
            sender.sync { sent += it }
        })
        background.start()
        foreground.start()
        assertTrue(backgroundInSend.await(5, TimeUnit.SECONDS))
        assertTrue(foregroundChanged.await(5, TimeUnit.SECONDS))
        releaseBackground.countDown()
        background.join(5_000)
        foreground.join(5_000)
        assertFalse(background.isAlive)
        assertFalse(foreground.isAlive)
        assertEquals(listOf(true, false), sent)
    }
}
