// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import app.semaphorechat.android.screens.Blocked
import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.ModerationDialogKind
import app.semaphorechat.android.screens.ModerationTarget
import app.semaphorechat.android.screens.REASON_MAX
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import uniffi.semaphore.AdminOp
import uniffi.semaphore.CoreException
import uniffi.semaphore.LoadState
import uniffi.semaphore.ModerationTargetView
import uniffi.semaphore.NotAllowed
import uniffi.semaphore.ViewKey

/**
 * Moderating a member over a fake core (the store's coroutines run in backgroundScope, which
 * advanceUntilIdle does not wait for: runCurrent runs them): what is read when, the dialog's calls, and the timeout timer, in virtual time.
 */
@OptIn(ExperimentalCoroutinesApi::class)
class ModerationStoreTest {
    private val start = 1_800_000_000_000L
    private val bo = TargetKey("c1", "u-bo")

    @Test
    fun eachActionKeepsItsOwnReason() {
        assumeTrue("needs semaphore.hostLibDir (native/scripts/android.sh)", System.getProperty("semaphore.hostLibDir") != null)
        val idle = AdminOp(false, null, null, null, emptyList(), emptyList())
        val view = ModerationTargetView(
            state = LoadState.Ready, userId = "u-bo",
            canBan = true, canKick = false, canTimeout = false, canRemoveTimeout = false, canChangeRoles = false,
            notAllowed = null, banNotAllowed = null, kickNotAllowed = NotAllowed.RANK,
            timeoutNotAllowed = NotAllowed.SELF_TARGET, rolesNotAllowed = NotAllowed.MISSING,
            op = idle, timedOutUntilMs = start,
        )
        assertEquals(
            Load.Ready(
                ModerationTarget(
                    kick = Blocked.Rank, timeout = Blocked.SelfTarget, removeTimeout = Blocked.Missing,
                    ban = null, changeRoles = Blocked.Missing, timedOutUntilMs = start,
                ),
            ),
            moderationTarget(view),
        )
        assertEquals(
            Load.Ready(
                ModerationTarget(
                    kick = null, timeout = Blocked.Missing, removeTimeout = null,
                    ban = Blocked.Rank, changeRoles = Blocked.SelfTarget, timedOutUntilMs = null,
                ),
            ),
            moderationTarget(
                view.copy(
                    canBan = false, canKick = true, canRemoveTimeout = true,
                    banNotAllowed = NotAllowed.RANK, kickNotAllowed = null, timeoutNotAllowed = null,
                    rolesNotAllowed = NotAllowed.SELF_TARGET, timedOutUntilMs = null,
                ),
            ),
        )
    }

    private class Fake(private val scope: TestScope, private val start: Long) : ModerationBackend {
        var target: Load<ModerationTarget> = Load.Ready(ModerationTarget(kick = null, timeout = null, ban = null))
        var reads = 0
        val calls = mutableListOf<String>()
        var fails: String? = null
        var gate: CompletableDeferred<Unit>? = null
        val elapsed = mutableListOf<Pair<String, Long>>()

        override fun target(communityId: String, userId: String): Load<ModerationTarget> {
            reads++
            return target
        }
        private suspend fun call(what: String) {
            gate?.await()
            fails?.let { throw CoreException.Failed(it) }
            calls += what
        }
        override suspend fun kick(communityId: String, userId: String, reason: String?) = call("kick $userId $reason")
        override suspend fun ban(communityId: String, userId: String, seconds: Int?, reason: String?) = call("ban $userId $seconds $reason")
        override suspend fun timeout(communityId: String, userId: String, seconds: Int, reason: String?) = call("timeout $userId $seconds $reason")
        override suspend fun removeTimeout(communityId: String, userId: String, reason: String?) = call("untimeout $userId $reason")
        override suspend fun unban(communityId: String, userId: String, reason: String?) = call("unban $userId $reason")
        override fun timeoutPresets() = listOf(60, 300, 600, 3_600)
        override fun banPresets() = listOf(3_600, 86_400, 604_800)
        /** What core does after [timeoutElapsed]: reads again, and the store hears of it. */
        var onElapsed: () -> Unit = {}

        override fun timeoutElapsed(communityId: String) {
            elapsed += communityId to now()
            onElapsed()
        }
        override fun now() = start + scope.testScheduler.currentTime
    }

    @Test
    fun aWatchedMemberIsReadNowAndOnItsOwnViewsOnly() = runTest {
        val core = Fake(this, start)
        val store = ModerationStore(core, backgroundScope)
        store.watch(bo)
        assertEquals(1, core.reads)
        assertTrue(store.targets.value[bo] is Load.Ready)
        store.refresh(setOf(ViewKey.ModerationTarget("c1", "u-other")), requested = false, signedIn = true)
        store.refresh(setOf(ViewKey.CommunityPermissions("c2")), requested = false, signedIn = true)
        assertEquals(1, core.reads)
        store.refresh(setOf(ViewKey.ModerationTarget("c1", "u-bo")), requested = false, signedIn = true)
        store.refresh(setOf(ViewKey.CommunityPermissions("c1")), requested = false, signedIn = true)
        store.refresh(emptySet(), requested = true, signedIn = true)
        assertEquals(4, core.reads)
        store.unwatch(bo)
        assertNull(store.targets.value[bo])
        store.refresh(emptySet(), requested = true, signedIn = true)
        assertEquals(4, core.reads)
    }

    @Test
    fun twoWatchersKeepItUntilTheLastLetsGo() = runTest {
        val core = Fake(this, start)
        val store = ModerationStore(core, backgroundScope)
        store.watch(bo)
        store.watch(bo)
        store.unwatch(bo)
        assertTrue(store.targets.value[bo] is Load.Ready)
        store.unwatch(bo)
        assertNull(store.targets.value[bo])
    }

    @Test
    fun aTimeoutsEndAsksCoreToReadItAgainAtThatMoment() = runTest {
        val core = Fake(this, start)
        core.target = Load.Ready(ModerationTarget(removeTimeout = null, timedOutUntilMs = start + 10 * 60_000))
        val store = ModerationStore(core, backgroundScope)
        store.watch(bo)
        advanceTimeBy(10 * 60_000 - 1)
        runCurrent()
        assertTrue("not before it ends", core.elapsed.isEmpty())
        advanceTimeBy(2)
        runCurrent()
        assertEquals(listOf("c1" to start + 10 * 60_000), core.elapsed)
    }

    @Test
    fun closingTheSheetCancelsTheTimer() = runTest {
        val core = Fake(this, start)
        core.target = Load.Ready(ModerationTarget(timedOutUntilMs = start + 60_000))
        val store = ModerationStore(core, backgroundScope)
        store.watch(bo)
        advanceTimeBy(30_000)
        store.unwatch(bo)
        advanceTimeBy(10 * 60_000)
        runCurrent()
        assertTrue(core.elapsed.isEmpty())
    }

    @Test
    fun aChangedEndMovesTheTimerAndALiftedTimeoutStopsIt() = runTest {
        val core = Fake(this, start)
        core.target = Load.Ready(ModerationTarget(timedOutUntilMs = start + 60_000))
        val store = ModerationStore(core, backgroundScope)
        store.watch(bo)
        // Someone made it longer elsewhere: core's burst names the member.
        core.target = Load.Ready(ModerationTarget(timedOutUntilMs = start + 120_000))
        store.refresh(setOf(ViewKey.ModerationTarget("c1", "u-bo")), requested = false, signedIn = true)
        advanceTimeBy(90_000)
        runCurrent()
        assertTrue("the first end no longer counts", core.elapsed.isEmpty())
        // Then lifted: no timer at all.
        core.target = Load.Ready(ModerationTarget())
        store.refresh(setOf(ViewKey.ModerationTarget("c1", "u-bo")), requested = false, signedIn = true)
        advanceTimeBy(10 * 60_000)
        runCurrent()
        assertTrue(core.elapsed.isEmpty())
    }

    @Test
    fun anEndThisClockHasPassedIsAskedAboutAFewTimesThenNoMore() = runTest {
        val core = Fake(this, start)
        core.target = Load.Ready(ModerationTarget(timedOutUntilMs = start - 5))
        val store = ModerationStore(core, backgroundScope)
        core.onElapsed = { store.refresh(setOf(ViewKey.ModerationTarget("c1", "u-bo")), requested = false, signedIn = true) }
        store.watch(bo)
        runCurrent()
        assertTrue("not at once", core.elapsed.isEmpty())
        advanceTimeBy(60 * 60_000)
        runCurrent()
        assertEquals(listOf(30_000L, 150_000L, 450_000L).map { "c1" to start + it }, core.elapsed)
    }

    @Test
    fun aClockAheadOfTheServersAsksAgainAfterTheEndThenStops() = runTest {
        val core = Fake(this, start)
        val end = start + 10 * 60_000
        // The server still reports the same end after this device's clock passes it.
        core.target = Load.Ready(ModerationTarget(removeTimeout = null, timedOutUntilMs = end))
        val store = ModerationStore(core, backgroundScope)
        core.onElapsed = { store.refresh(setOf(ViewKey.ModerationTarget("c1", "u-bo")), requested = false, signedIn = true) }
        store.watch(bo)
        // An unrelated burst while waiting doesn't move or add a timer.
        store.refresh(emptySet(), requested = true, signedIn = true)
        advanceTimeBy(10 * 60_000 + 30_000 + 1)
        runCurrent()
        assertEquals(listOf("c1" to end, "c1" to end + 30_000), core.elapsed)
        // The server catches up: no timeout, no more asks.
        core.target = Load.Ready(ModerationTarget(timeout = null))
        advanceTimeBy(60 * 60_000)
        runCurrent()
        assertEquals(listOf("c1" to end, "c1" to end + 30_000, "c1" to end + 150_000), core.elapsed)
        assertTrue(store.targets.value[bo].let { it is Load.Ready && it.value.timedOutUntilMs == null })
    }

    @Test
    fun aServerThatNeverCatchesUpIsAskedThreeTimesAfterTheEnd() = runTest {
        val core = Fake(this, start)
        val end = start + 60_000
        core.target = Load.Ready(ModerationTarget(timedOutUntilMs = end))
        val store = ModerationStore(core, backgroundScope)
        core.onElapsed = { store.refresh(setOf(ViewKey.ModerationTarget("c1", "u-bo")), requested = false, signedIn = true) }
        store.watch(bo)
        advanceTimeBy(24 * 60 * 60_000L)
        runCurrent()
        assertEquals(listOf(0L, 30_000L, 150_000L, 450_000L).map { "c1" to end + it }, core.elapsed)
        // A new end from the server starts over.
        core.target = Load.Ready(ModerationTarget(timedOutUntilMs = core.now() + 60_000))
        store.refresh(setOf(ViewKey.ModerationTarget("c1", "u-bo")), requested = false, signedIn = true)
        advanceTimeBy(60_001)
        runCurrent()
        assertEquals(5, core.elapsed.size)
    }

    @Test
    fun aBanGoesWithItsLengthAndTrimmedReasonThenClosesAndSaysTheyLeft() = runTest {
        val core = Fake(this, start)
        val store = ModerationStore(core, backgroundScope)
        store.watch(bo)
        val removed = backgroundScope.launch { store.removed.first() }
        runCurrent()
        store.openMenu(bo, "Bo")
        store.open(ModerationDialogKind.Ban, bo, "Bo")
        assertNull("the long-press sheet gives way to the dialog", store.menu.value)
        assertEquals(86_400, store.dialog.value!!.model.seconds)
        store.setPermanent(false)
        store.setSeconds(604_800)
        store.setSeconds(42) // not a preset: ignored
        store.setReason("  raids  ")
        store.confirm()
        runCurrent()
        assertEquals(listOf("ban u-bo 604800 raids"), core.calls)
        assertNull(store.dialog.value)
        assertTrue(removed.isCompleted)
    }

    @Test
    fun aPermanentBanSendsNoLengthAndABlankReasonNone() = runTest {
        val core = Fake(this, start)
        val store = ModerationStore(core, backgroundScope)
        store.open(ModerationDialogKind.Ban, bo, "Bo")
        store.setReason("   ")
        store.confirm()
        runCurrent()
        assertEquals(listOf("ban u-bo null null"), core.calls)
    }

    @Test
    fun whileBusyNothingChangesOrClosesAndAFailureStaysToBeRead() = runTest {
        val core = Fake(this, start)
        core.gate = CompletableDeferred()
        val store = ModerationStore(core, backgroundScope)
        store.open(ModerationDialogKind.Timeout, bo, "Bo")
        assertEquals(600, store.dialog.value!!.model.seconds)
        store.confirm()
        runCurrent()
        assertTrue(store.dialog.value!!.model.busy)
        store.cancel()
        store.setReason("late")
        store.confirm()
        assertEquals("", store.dialog.value!!.model.reason)
        core.fails = "Missing permissions"
        core.gate!!.complete(Unit)
        runCurrent()
        val failed = store.dialog.value!!.model
        assertEquals("Missing permissions", failed.error)
        assertTrue(!failed.busy)
        // The same button tries again.
        core.fails = null
        store.confirm()
        runCurrent()
        assertEquals(listOf("timeout u-bo 600 null"), core.calls)
        assertNull(store.dialog.value)
    }

    @Test
    fun aReasonOverTheCapIsNotSent() = runTest {
        val core = Fake(this, start)
        val store = ModerationStore(core, backgroundScope)
        store.open(ModerationDialogKind.Kick, bo, "Bo")
        store.setReason("a".repeat(REASON_MAX + 1))
        store.confirm()
        runCurrent()
        assertTrue(core.calls.isEmpty())
        assertTrue(!store.dialog.value!!.model.busy)
    }

    @Test
    fun aTimeoutOrItsRemovalDoesNotCloseTheProfile() = runTest {
        val core = Fake(this, start)
        val store = ModerationStore(core, backgroundScope)
        store.watch(bo)
        val removed = backgroundScope.launch { store.removed.first() }
        runCurrent()
        store.open(ModerationDialogKind.RemoveTimeout, bo, "Bo")
        store.confirm()
        runCurrent()
        assertEquals(listOf("untimeout u-bo null"), core.calls)
        assertTrue(!removed.isCompleted)
        // Read again after it, so the group shows Timeout at once.
        assertEquals(2, core.reads)
    }

    @Test
    fun signingOutForgetsEverything() = runTest {
        val core = Fake(this, start)
        core.target = Load.Ready(ModerationTarget(timedOutUntilMs = start + 60_000))
        val store = ModerationStore(core, backgroundScope)
        store.watch(bo)
        store.openMenu(bo, "Bo")
        store.refresh(emptySet(), requested = false, signedIn = false)
        assertTrue(store.targets.value.isEmpty())
        assertNull(store.menu.value)
        advanceTimeBy(120_000)
        runCurrent()
        assertTrue(core.elapsed.isEmpty())
    }
}
