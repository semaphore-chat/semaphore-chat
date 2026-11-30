// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.receiveAsFlow
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.semaphore.CoreEvent
import uniffi.semaphore.ViewKey
import uniffi.semaphore.VoiceStatus

/** [VoiceHost]: the pure rule, the 30 s heartbeat, and its stop when the call ends. */
@OptIn(ExperimentalCoroutinesApi::class)
class VoiceHostTest {
    private val beats = mutableListOf<Unit>()

    private fun kotlinx.coroutines.test.TestScope.host() = VoiceHost(
        this,
        VoiceClock { ms -> delay(ms) },
        beat = { beats += Unit },
    )

    @Test
    fun theHeartbeatIsDueOnlyWhileInACall() {
        assertTrue(heartbeatDue(VoiceStatus.CONNECTED))
        assertTrue("a rejoin still needs presence", heartbeatDue(VoiceStatus.RECONNECTING))
        assertFalse(heartbeatDue(VoiceStatus.CONNECTING))
        assertFalse(heartbeatDue(VoiceStatus.DISCONNECTED))
    }

    @Test
    fun heartbeatEvery30sWhileConnected() = runTest {
        val host = host()
        host.onStatus(VoiceStatus.CONNECTED)
        advanceTimeBy(VOICE_HEARTBEAT_MS - 1)
        runCurrent()
        assertTrue("not before 30 s", beats.isEmpty())
        advanceTimeBy(1)
        runCurrent()
        assertTrue("one beat at 30 s", beats.size == 1)
        advanceTimeBy(VOICE_HEARTBEAT_MS)
        runCurrent()
        assertTrue("and one at 60 s", beats.size == 2)
        host.stop()
    }

    @Test
    fun heartbeatStopsWhenDisconnected() = runTest {
        val host = host()
        host.onStatus(VoiceStatus.RECONNECTING)
        advanceTimeBy(VOICE_HEARTBEAT_MS)
        runCurrent()
        assertTrue("a reconnecting call still beats", beats.size == 1)
        host.onStatus(VoiceStatus.DISCONNECTED)
        advanceTimeBy(VOICE_HEARTBEAT_MS * 4)
        runCurrent()
        assertTrue("nothing more once the call is over", beats.size == 1)
    }

    @Test
    fun aSecondConnectedStatusDoesNotStartASecondLoop() = runTest {
        val host = host()
        host.onStatus(VoiceStatus.CONNECTED)
        host.onStatus(VoiceStatus.CONNECTED)
        advanceTimeBy(VOICE_HEARTBEAT_MS)
        runCurrent()
        assertTrue("one beat per interval", beats.size == 1)
        host.stop()
    }

    @Test
    fun followSeesAStatusChangeEmittedRightAfterIt() = runTest {
        var status = VoiceStatus.DISCONNECTED
        // Rendezvous: nothing is buffered, so a send before the collector listens is lost.
        val events = Channel<CoreEvent>(Channel.RENDEZVOUS)
        val host = host()

        host.follow(events.receiveAsFlow()) { status }
        status = VoiceStatus.CONNECTED
        assertTrue(
            "follow subscribes before returning",
            events.trySend(CoreEvent.ViewChanged(ViewKey.Voice)).isSuccess,
        )
        runCurrent()

        advanceTimeBy(VOICE_HEARTBEAT_MS)
        runCurrent()
        assertTrue("a call that started right after follow beats", beats.size == 1)
        host.stop()
        events.close()
    }
}
