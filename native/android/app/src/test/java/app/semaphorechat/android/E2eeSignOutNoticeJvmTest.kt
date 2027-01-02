// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import app.semaphorechat.android.screens.Route
import app.semaphorechat.android.screens.SignOutPhase
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import org.junit.Assert.assertEquals
import org.junit.Assume.assumeTrue
import org.junit.Test
import uniffi.semaphore.CoreEvent
import uniffi.semaphore.CoreListener
import uniffi.semaphore.E2eeAnswer
import uniffi.semaphore.E2eePhase
import uniffi.semaphore.E2eeSignOut
import uniffi.semaphore.SemaphoreCore
import uniffi.semaphore.SemaphoreCoreInterface
import uniffi.semaphore.SessionState
import uniffi.semaphore.SignOutReason
import uniffi.semaphore.UserView
import uniffi.semaphore.ViewKey
import uniffi.semaphore.WallClock
import uniffi.semaphore.signOutNotice

/**
 * What the sign-in screen says when a session ends while core takes this device off the list. A
 * fake core, so that the session is over before the app has heard of it.
 */
class E2eeSignOutNoticeJvmTest {
    private val server: String? = System.getProperty("semaphore.fakeServer")

    private object Clock : WallClock {
        override fun nowMs(): ULong = 1_000u
    }

    private object Quiet : CoreListener {
        override fun onEvent(event: CoreEvent) = Unit
    }

    private object NoLastCommunity : LastCommunity {
        override fun get(server: String): String? = null
        override fun set(server: String, communityId: String) = Unit
    }

    private class Ending(private val real: SemaphoreCore) : SemaphoreCoreInterface by real {
        @Volatile
        var session: SessionState = SessionState.SignedOut

        @Volatile
        var reason: SignOutReason? = null

        @Volatile
        var asked = false
        val answer = CompletableDeferred<E2eeAnswer>()

        override fun session() = session
        override fun lastSignOut() = reason
        override fun e2ee() = real.e2ee().copy(phase = E2eePhase.Listed)
        override suspend fun e2eeSignOut(choice: E2eeSignOut): E2eeAnswer {
            asked = true
            return answer.await()
        }
        override suspend fun probeServer(serverUrl: String) = throw uniffi.semaphore.CoreException.Unavailable("no server")
    }

    private fun until(what: String, condition: () -> Boolean) {
        val deadline = System.nanoTime() + 15_000L * 1_000_000
        while (!condition()) {
            check(System.nanoTime() < deadline) { "timed out waiting for $what" }
            Thread.sleep(10)
        }
    }

    private fun noticeAfter(reason: SignOutReason): String? {
        val core = Ending(SemaphoreCore(Clock, Quiet))
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
        val pipe = EventPipe()
        try {
            val model = AppModel(core, CoreStore(core, scope, pipe.events), scope, NoLastCommunity, lastServer = null)
            fun changed() = pipe.onEvent(CoreEvent.ViewChanged(ViewKey.Session))
            // Once the app has started: its first screen is not drawn over the signed-in one.
            core.session = SessionState.SignedIn(UserView("u-me", "me", null, null))
            changed()
            until("signed in") { model.navigator.stack.value.last() is Route.Community }
            model.signOut.ask()
            model.signOut.confirm()
            until("core is asked") { core.asked }
            core.reason = reason
            core.session = SessionState.SignedOut
            core.answer.complete(E2eeAnswer.Taken)
            until("the answer is taken") { model.signOut.phase.value == SignOutPhase.Idle }
            // Only now does the app hear of the end.
            changed()
            until("signed out") { model.navigator.stack.value.last() == Route.Connect }
            return model.connect.value.notice
        } finally {
            pipe.close()
            scope.cancel()
        }
    }

    @Test
    fun onlyWhatSigningOutItselfDoesIsLeftUnsaid() {
        assumeTrue("android.sh builds the library", server != null)
        assertEquals(null, noticeAfter(SignOutReason.SIGNED_OUT_ELSEWHERE))
        assertEquals(null, noticeAfter(SignOutReason.EXPIRED))
        for (reason in listOf(SignOutReason.BANNED, SignOutReason.DELETED, SignOutReason.PASSWORD_CHANGED)) {
            assertEquals(signOutNotice(reason), noticeAfter(reason))
        }
    }
}
