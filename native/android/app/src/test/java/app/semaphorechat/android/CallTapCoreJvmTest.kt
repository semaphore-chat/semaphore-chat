// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.screens.Route
import java.nio.file.Files
import java.util.concurrent.ConcurrentHashMap
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import uniffi.semaphore.SemaphoreCore
import uniffi.semaphore.WallClock
import uniffi.semaphore_mobile.MobileConfig
import uniffi.semaphore_mobile.SecretStore
import uniffi.semaphore_mobile.start

/**
 * A call tap over the real core (and semaphore-fake-server, which android.sh passes): Answer stops
 * core's own ring (the in-app ringtone), and a ring a push held with no session rings in the app
 * once signed in (unless it is over).
 */
class CallTapCoreJvmTest {
    private val server: String? = System.getProperty("semaphore.fakeServer")
    private val dm = "dm-answered"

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

    private class MemoryLastCommunity : LastCommunity {
        val values = ConcurrentHashMap<String, String>()
        override fun get(server: String): String? = values[server]
        override fun set(server: String, communityId: String) {
            values[server] = communityId
        }
    }

    private object Clock : WallClock {
        override fun nowMs(): ULong = System.currentTimeMillis().toULong()
    }

    private fun ring(expiresInMs: Long): Ring {
        val now = System.currentTimeMillis()
        return Ring(dm, "Priya", "u-priya", "Priya", false, now, now + expiresInMs, null)
    }

    private fun session(body: (SemaphoreCore, AppModel) -> Unit) {
        val pipe = EventPipe()
        val host = runBlocking {
            start(
                MobileConfig(Files.createTempDirectory("semaphore-tap").toFile().path, "Semaphore-Android/0.0.0 (JVM test)", "JVM tap test", "0.0.0"),
                MemorySecrets(),
                Clock,
                pipe,
                null,
            )
        }
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
        val core = host.core()
        val store = CoreStore(core, scope, pipe.events)
        val model = AppModel(core, store, scope, MemoryLastCommunity(), host.lastServer())
        try {
            body(core, model)
        } finally {
            LastPushedRing.clear()
            assertTrue(host.flush(2_000u))
            pipe.close()
            scope.cancel()
            host.shutdown()
        }
    }

    private fun until(what: String, condition: () -> Boolean) {
        val deadline = System.nanoTime() + 15_000L * 1_000_000
        while (!condition()) {
            check(System.nanoTime() < deadline) { "timed out waiting for $what" }
            Thread.sleep(10)
        }
    }

    @Test
    fun answeringStopsTheRingInCoreWithoutDeclining() {
        assumeTrue("android.sh passes the fake server", server != null)
        session { core, model ->
            runBlocking { core.signIn(server!!, "me", "pw") }
            until("signed in") { model.server != null }
            core.pushIncomingCall(ring(30_000).toPushed())
            assertNotNull("core rings", core.incomingCall())
            model.callTapped(CallTap(ring(30_000), answer = true))
            // A tap in the moment sign-in completes is held and replayed by the session collector
            // (#1313): wait for the answer it ends in, then check the ring stopped.
            until("the answer request") { model.answerRequest.value != null }
            assertNull("the ringtone stopped", core.incomingCall())
            assertEquals(AnswerRequest(dm, "Priya"), model.answerRequest.value)
        }
    }

    /** Signed in, taps Answer for [ring] after [before], and expects no join: the notice instead. */
    private fun lateAnswer(ring: Ring, before: (SemaphoreCore) -> Unit = {}) {
        assumeTrue("android.sh passes the fake server", server != null)
        session { core, model ->
            runBlocking { core.signIn(server!!, "me", "pw") }
            until("signed in") { model.server != null }
            before(core)
            model.callTapped(CallTap(ring, answer = true))
            until("the notice") { model.linkNotice.value == CALL_OVER }
            assertNull("nothing to join", model.answerRequest.value)
            assertNull("and nothing rings", core.incomingCall())
            assertEquals("the DM opens", Route.Dm(dm), model.navigator.top)
        }
    }

    /** Signed in, taps Answer for [ring] after [before], and expects the join to be asked for. */
    private fun answered(ring: Ring, before: (SemaphoreCore) -> Unit = {}) {
        assumeTrue("android.sh passes the fake server", server != null)
        session { core, model ->
            runBlocking { core.signIn(server!!, "me", "pw") }
            until("signed in") { model.server != null }
            before(core)
            model.callTapped(CallTap(ring, answer = true))
            until("an outcome") { model.answerRequest.value != null || model.linkNotice.value != null }
            assertNull("not over", model.linkNotice.value)
            assertEquals(AnswerRequest(dm, "Priya"), model.answerRequest.value)
            assertNull("its ringtone stops", core.incomingCall())
        }
    }

    /** Tapped in time, but the app took longer to start than the ring had left: the join asks the server. */
    @Test
    fun anAnswerToARingThatRanOutMeanwhileIsStillAnswered() = answered(ring(-1_000))

    /** Tapped with no network: the session came back long after, and the mic must not open by itself. */
    @Test
    fun anAnswerThatWaitedLongerThanARingOnlyOpensTheDm() {
        assumeTrue("android.sh passes the fake server", server != null)
        session { core, model ->
            runBlocking { core.signIn(server!!, "me", "pw") }
            until("signed in") { model.server != null }
            val tap = CallTap(ring(-1_000), answer = true).apply { tappedAtMs -= RING_MS + 1_000 }
            model.callTapped(tap)
            until("the DM") { model.navigator.top == Route.Dm(dm) }
            assertNull("nothing to join", model.answerRequest.value)
            assertNull("nor is the call said to be over", model.linkNotice.value)
        }
    }

    @Test
    fun anAnswerToARingThatRanOutAndWasCancelledJoinsNothing() {
        val ring = ring(-1_000)
        try {
            lateAnswer(ring) { CancelledRings.add(dm, ring.startedAtMs) }
        } finally {
            CancelledRings.clear()
        }
    }

    /** The caller rings again within the push cooldown: the ring comes by socket alone, the cancel by push. */
    @Test
    fun anAnswerToARedialAfterACancelledCallIsAnswered() {
        for (named in listOf(true, false)) {
            val first = ring(30_000).let { it.copy(startedAtMs = it.startedAtMs - 5_000, expiresAtMs = it.expiresAtMs - 5_000) }
            val second = ring(30_000)
            try {
                answered(second) { core ->
                    core.pushIncomingCall(first.toPushed())
                    core.pushCallCancelled(dm, if (named) first.startedAtMs.toULong() else null)
                    CancelledRings.add(dm, first.startedAtMs.takeIf { named })
                    core.pushIncomingCall(second.toPushed())
                    assertNotNull("core rings the second call", core.incomingCall())
                }
            } finally {
                CancelledRings.clear()
            }
        }
    }

    @Test
    fun anAnswerToARingCoreStoppedJoinsNothing() {
        val ring = ring(30_000)
        lateAnswer(ring) { core ->
            core.pushIncomingCall(ring.toPushed())
            core.pushCallCancelled(dm, null)
        }
    }

    @Test
    fun anAnswerAfterACancelThatCameWithNoCoreJoinsNothing() {
        try {
            for (named in listOf(true, false)) {
                val ring = ring(30_000)
                CancelledRings.clear()
                lateAnswer(ring) { CancelledRings.add(dm, ring.startedAtMs.takeIf { named }) }
            }
        } finally {
            CancelledRings.clear()
        }
    }

    @Test
    fun aHeldPushRingRingsOnceSignedIn() {
        assumeTrue("android.sh passes the fake server", server != null)
        session { core, _ ->
            LastPushedRing.put(ring(30_000))
            runBlocking { core.signIn(server!!, "me", "pw") }
            until("the held ring in core") { core.incomingCall()?.dmGroupId == dm }
            assertNull("taken once", LastPushedRing.take())
        }
    }

    @Test
    fun aHeldPushRingThatIsOverIsDropped() {
        assumeTrue("android.sh passes the fake server", server != null)
        session { core, model ->
            LastPushedRing.put(ring(-1_000))
            runBlocking { core.signIn(server!!, "me", "pw") }
            until("signed in") { model.server != null }
            // The session takes the held ring at the end of its sign-in handling, on its own
            // coroutine, after `server` is set: wait for that, then it must not have rung.
            until("the held ring handled") { LastPushedRing.held == null }
            assertNull("an old ring is dropped", core.incomingCall())
        }
    }
}
