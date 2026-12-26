// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.voice.FakeRoomGateway
import app.semaphorechat.android.voice.LiveKitMediaEngine
import app.semaphorechat.android.voice.MediaEngineCore
import app.semaphorechat.android.voice.SlotMediaCore
import app.semaphorechat.android.voice.VoiceLog
import app.semaphorechat.android.voice.serverMeantIt
import app.semaphorechat.android.voice.rejoinable
import io.livekit.android.events.DisconnectReason
import java.nio.file.Files
import java.util.concurrent.ConcurrentHashMap
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Assume.assumeTrue
import org.junit.Test
import uniffi.semaphore.ChannelKind
import uniffi.semaphore.MediaReport
import uniffi.semaphore.SemaphoreCallSlot
import uniffi.semaphore.VoiceEndReason
import uniffi.semaphore.VoiceJoinOptions
import uniffi.semaphore.VoiceStatus
import uniffi.semaphore.WallClock
import uniffi.semaphore_mobile.MobileConfig
import uniffi.semaphore_mobile.SecretStore
import uniffi.semaphore_mobile.start

/**
 * The names LiveKit's Android SDK gives the ways a server ends a call, through this app's engine
 * into the real core (and semaphore-fake-server, which android.sh passes): each must arrive as its
 * own reason, not as "the call ended".
 */
class CallEndReasonCoreJvmTest {
    private val server: String? = System.getProperty("semaphore.fakeServer")

    private class MemorySecrets : SecretStore {
        val values = ConcurrentHashMap<String, String>()
        override fun load(key: String): String? = values[key]
        override fun save(key: String, value: String) {
            values[key] = value
        }
        override fun delete(key: String) {
            values.remove(key)
        }
    }

    private object Clock : WallClock {
        override fun nowMs(): ULong = System.currentTimeMillis().toULong()
    }

    /** The engine's way into core, which exists only once core has started with the engine. */
    private class LateCore : MediaEngineCore {
        @Volatile
        var slot: MediaEngineCore? = null
        override fun ingestMediaReport(call: ULong, report: MediaReport) {
            slot?.ingestMediaReport(call, report)
        }
        override suspend fun voiceToken(call: ULong): String = slot!!.voiceToken(call)
        override fun roomCloseEndsCall(call: ULong): Boolean = slot!!.roomCloseEndsCall(call)
    }

    private fun until(what: String, condition: () -> Boolean) {
        val deadline = System.nanoTime() + 15_000L * 1_000_000
        while (!condition()) {
            check(System.nanoTime() < deadline) { "timed out waiting for $what" }
            Thread.sleep(10)
        }
    }

    @Test
    fun everyReasonTheServerEndsACallForArrivesByName() {
        assumeTrue("android.sh passes the fake server", server != null)
        val expected = mapOf(
            DisconnectReason.DUPLICATE_IDENTITY to VoiceEndReason.DUPLICATE_IDENTITY,
            DisconnectReason.PARTICIPANT_REMOVED to VoiceEndReason.PARTICIPANT_REMOVED,
            DisconnectReason.ROOM_DELETED to VoiceEndReason.ROOM_DELETED,
        )
        assertEquals(expected.keys, DisconnectReason.entries.filter(::serverMeantIt).toSet())

        val gateway = FakeRoomGateway()
        val late = LateCore()
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
        val engine = LiveKitMediaEngine(gateway, late, scope, VoiceLog { _, _ -> }, clock = { System.nanoTime() / 1_000_000 })
        val pipe = EventPipe()
        val slot = SemaphoreCallSlot(engine)
        late.slot = SlotMediaCore(slot)
        val host = runBlocking {
            start(
                MobileConfig(Files.createTempDirectory("semaphore-ends").toFile().path, "Semaphore-Android/0.0.0 (JVM test)", "JVM end test", "0.0.0"),
                MemorySecrets(),
                Clock,
                pipe,
                slot,
            )
        }
        try {
            val core = host.core()
            runBlocking { core.signIn(server!!, "me", "pw") }
            fun room() = core.communities().flatMap { core.channels(it.id) }.firstOrNull { it.kind == ChannelKind.VOICE }
            until("a voice channel") { room() != null }
            val channel = room()!!.id
            expected.forEach { (reason, ending) ->
                runBlocking { withTimeout(15_000) { core.joinVoiceWith(channel, VoiceJoinOptions(muted = true, deafened = false)) } }
                until("in the call") { core.voice().status == VoiceStatus.CONNECTED }
                gateway.drop(reason.name, rejoinable = rejoinable(reason), serverEnded = serverMeantIt(reason))
                until("the ending of $reason") { core.voice().ended != null }
                assertEquals(reason.name, ending, core.voice().ended!!.reason)
            }
        } finally {
            pipe.close()
            scope.cancel()
            host.shutdown()
        }
    }
}
