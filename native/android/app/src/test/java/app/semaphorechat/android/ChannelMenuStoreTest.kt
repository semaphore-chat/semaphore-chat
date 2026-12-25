// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import app.semaphorechat.android.screens.ChannelLevel
import app.semaphorechat.android.screens.ChannelLevelModel
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger
import java.util.concurrent.atomic.AtomicReference
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.advanceUntilIdle
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.semaphore.ChannelNotifyLevelView
import uniffi.semaphore.CoreException
import uniffi.semaphore.ErrorView
import uniffi.semaphore.LoadState
import uniffi.semaphore.NotifyLevel
import uniffi.semaphore.ViewKey

/** The channel sheet's store over a fake core: reads, re-reads, the level change and Mark as read. */
@OptIn(ExperimentalCoroutinesApi::class)
class ChannelMenuStoreTest {
    private class FakeBackend : ChannelMenuBackend {
        var state: LoadState = LoadState.Ready
        var own: NotifyLevel? = null
        var default = NotifyLevel.MENTIONS
        var reads = 0
        val set = mutableListOf<NotifyLevel?>()
        var setFails = false
        /** Levels whose change waits on a gate, and is then refused. */
        val refusedAfter = HashMap<NotifyLevel?, CompletableDeferred<Unit>>()
        var markFails = false
        var gate: CompletableDeferred<Unit>? = null
        var marked = 0
        var held = false
        private val heldCalls = AtomicInteger(0)
        val firstHeld = CountDownLatch(1)
        val releaseHeld = CountDownLatch(1)
        val secondHeld = CountDownLatch(1)

        override fun level(channelId: String): ChannelNotifyLevelView {
            reads++
            if (!held) return ChannelNotifyLevelView(state, own, own ?: default)
            return when (heldCalls.incrementAndGet()) {
                1 -> {
                    firstHeld.countDown()
                    if (!releaseHeld.await(HOLD_RELEASE_SECONDS, TimeUnit.SECONDS)) {
                        throw AssertionError("the held read was never released")
                    }
                    ChannelNotifyLevelView(LoadState.Loading, own, own ?: default)
                }
                2 -> {
                    secondHeld.countDown()
                    ChannelNotifyLevelView(LoadState.Ready, own, own ?: default)
                }
                else -> ChannelNotifyLevelView(state, own, own ?: default)
            }
        }
        override fun defaultLevel() = default
        override suspend fun setLevel(channelId: String, level: NotifyLevel?) {
            set += level
            refusedAfter[level]?.let { gate ->
                gate.await()
                throw CoreException.Server("FORBIDDEN", 403u, "no", false, null)
            }
            if (setFails) throw CoreException.Server("FORBIDDEN", 403u, "no", false, null)
            own = level
        }
        override suspend fun markRead(channelId: String): Boolean {
            gate?.await()
            if (markFails) throw CoreException.Failed("Service Unavailable (503)")
            marked++
            return true
        }
    }

    @Test
    fun mapsBothWays() {
        ChannelLevel.entries.forEach { assertEquals(it, channelLevel(notifyLevel(it))) }
        assertEquals(NotifyLevel.MUTED, notifyLevel(ChannelLevel.Nothing))
    }

    @Test
    fun loadingThenReadyWithTheDefault() = runTest {
        val core = FakeBackend().apply { state = LoadState.Loading }
        val store = ChannelMenuStore("ch-1", core, this)
        store.read()
        assertNull(store.model.value.level)
        core.state = LoadState.Ready
        store.refresh(setOf(ViewKey.ChannelNotifyLevel("ch-1")), requested = false)
        assertEquals(ChannelLevelModel(null, ChannelLevel.Mentions), store.model.value.level)
    }

    @Test
    fun reReadsOnlyForItsChannelOrTheDefault() = runTest {
        val core = FakeBackend()
        val store = ChannelMenuStore("ch-1", core, this)
        store.read()
        val before = core.reads
        store.refresh(setOf(ViewKey.ChannelNotifyLevel("ch-2"), ViewKey.Rail), requested = false)
        assertEquals(before, core.reads)
        core.default = NotifyLevel.ALL
        store.refresh(setOf(ViewKey.NotificationSettings), requested = false)
        assertEquals(ChannelLevel.All, store.model.value.level?.effective)
        store.refresh(emptySet(), requested = true)
        assertEquals(before + 2, core.reads)
    }

    @Test
    fun setsALevelAndBackToTheDefault() = runTest {
        val core = FakeBackend()
        val store = ChannelMenuStore("ch-1", core, this)
        store.setLevel(ChannelLevel.Nothing)
        advanceUntilIdle()
        assertEquals(ChannelLevelModel(ChannelLevel.Nothing, ChannelLevel.Mentions), store.model.value.level)
        store.setLevel(null)
        advanceUntilIdle()
        assertEquals(listOf(NotifyLevel.MUTED, null), core.set)
        assertEquals(ChannelLevelModel(null, ChannelLevel.Mentions), store.model.value.level)
        assertFalse(store.model.value.levelFailed)
    }

    @Test
    fun aRefusedLevelIsReportedAndTheNextTryClearsIt() = runTest {
        val core = FakeBackend().apply { setFails = true }
        val store = ChannelMenuStore("ch-1", core, this)
        store.setLevel(ChannelLevel.All)
        advanceUntilIdle()
        assertTrue(store.model.value.levelFailed)
        assertNull(store.model.value.level?.own)
        core.setFails = false
        store.setLevel(ChannelLevel.All)
        assertFalse(store.model.value.levelFailed)
        advanceUntilIdle()
        assertEquals(ChannelLevel.All, store.model.value.level?.own)
    }

    @Test
    fun anOlderRefusalAfterANewerPickSaysNothing() = runTest {
        val gate = CompletableDeferred<Unit>()
        val core = FakeBackend().apply { refusedAfter[NotifyLevel.MUTED] = gate }
        val store = ChannelMenuStore("ch-1", core, this)
        store.setLevel(ChannelLevel.Nothing)
        runCurrent()
        store.setLevel(ChannelLevel.All)
        advanceUntilIdle()
        assertEquals(ChannelLevel.All, store.model.value.level?.own)
        // The older pick's refusal lands after the newer pick went through.
        gate.complete(Unit)
        advanceUntilIdle()
        assertEquals(listOf(NotifyLevel.MUTED, NotifyLevel.ALL), core.set)
        assertFalse(store.model.value.levelFailed)
    }

    @Test
    fun theNewestRefusalIsReportedEvenAfterAnOlderSuccess() = runTest {
        val gate = CompletableDeferred<Unit>()
        val core = FakeBackend().apply { refusedAfter[NotifyLevel.ALL] = gate }
        val store = ChannelMenuStore("ch-1", core, this)
        store.setLevel(ChannelLevel.Nothing)
        store.setLevel(ChannelLevel.All)
        gate.complete(Unit)
        advanceUntilIdle()
        assertTrue(store.model.value.levelFailed)
    }

    @Test
    fun aFailedLoadIsSaidNotGuessedAndAReadAfterRetryClearsIt() = runTest {
        val core = FakeBackend().apply { state = LoadState.Failed(ErrorView("CLIENT_UNREACHABLE", "x", true, null)) }
        val store = ChannelMenuStore("ch-1", core, this)
        store.read()
        assertNull(store.model.value.level)
        assertTrue(store.model.value.levelLoadFailed)
        core.state = LoadState.Ready
        store.refresh(emptySet(), requested = true)
        assertFalse(store.model.value.levelLoadFailed)
        assertEquals(ChannelLevelModel(null, ChannelLevel.Mentions), store.model.value.level)
    }

    @Test
    fun markReadIsBusyOnceThenDone() = runTest {
        val core = FakeBackend().apply { gate = CompletableDeferred() }
        val store = ChannelMenuStore("ch-1", core, this)
        var done = 0
        store.markRead { done++ }
        runCurrent()
        assertTrue(store.model.value.markingRead)
        store.markRead { done++ }
        core.gate!!.complete(Unit)
        advanceUntilIdle()
        assertEquals(1, core.marked)
        assertEquals(1, done)
        assertFalse(store.model.value.markingRead)
    }

    @Test
    fun aFailedMarkStaysOpenAndSaysSo() = runTest {
        val core = FakeBackend().apply { markFails = true }
        val store = ChannelMenuStore("ch-1", core, this)
        var done = 0
        store.markRead { done++ }
        advanceUntilIdle()
        assertEquals(0, done)
        assertTrue(store.model.value.markFailed)
        store.dismissError()
        assertFalse(store.model.value.markFailed)
    }

    /** Without the read lock the second read stores Ready first, then the stale Loading overwrites it. */
    private fun aLateReadDoesNotOverwriteANewerOne(
        core: FakeBackend,
        snapshotReady: () -> Boolean,
        firstRead: () -> Unit,
        secondRead: () -> Unit,
    ) {
        val firstFailure = AtomicReference<Throwable?>()
        val secondFailure = AtomicReference<Throwable?>()
        val first = Thread({
            try {
                firstRead()
            } catch (failure: Throwable) {
                firstFailure.set(failure)
            }
        }, "menu-first-read")
        val second = Thread({
            try {
                secondRead()
            } catch (failure: Throwable) {
                secondFailure.set(failure)
            }
        }, "menu-second-read")
        try {
            first.start()
            assertTrue(
                "the first read never took its Loading snapshot",
                core.firstHeld.await(HOLD_RELEASE_SECONDS, TimeUnit.SECONDS),
            )
            second.start()
            if (core.secondHeld.await(SECOND_READ_WAIT_MS, TimeUnit.MILLISECONDS)) {
                second.join(HOLD_RELEASE_SECONDS * 1000)
                assertFalse("the second read did not finish", second.isAlive)
            }
        } finally {
            core.releaseHeld.countDown()
        }
        first.join(HOLD_RELEASE_SECONDS * 1000)
        assertFalse("the first read did not finish", first.isAlive)
        second.join(HOLD_RELEASE_SECONDS * 1000)
        assertFalse("the second read did not finish", second.isAlive)
        firstFailure.get()?.let { throw AssertionError("the first read failed", it) }
        secondFailure.get()?.let { throw AssertionError("the second read failed", it) }
        assertTrue("the older Loading snapshot overwrote the newer Ready one", snapshotReady())
    }

    @Test
    fun aLateReadDoesNotOverwriteANewerOne() = runTest {
        val core = FakeBackend().apply { held = true }
        val store = ChannelMenuStore("ch-1", core, this)
        aLateReadDoesNotOverwriteANewerOne(
            core,
            { store.model.value.level != null },
            { store.read() },
            { store.refresh(emptySet(), requested = true) },
        )
    }

    private companion object {
        const val HOLD_RELEASE_SECONDS = 10L
        const val SECOND_READ_WAIT_MS = 500L
    }
}
