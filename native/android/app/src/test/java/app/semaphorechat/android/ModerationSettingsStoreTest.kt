// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import app.semaphorechat.android.screens.BanItem
import app.semaphorechat.android.screens.CommunityRights
import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.LogItem
import app.semaphorechat.android.screens.LogKind
import app.semaphorechat.android.screens.ModPerson
import app.semaphorechat.android.screens.ModerationTab
import app.semaphorechat.android.screens.TimeoutItem
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.semaphore.CoreException
import uniffi.semaphore.ViewKey

/**
 * Settings > Moderation's store over a fake core, in virtual time: only the shown tab's list is
 * read (and only with its right), bursts re-read what they name, the log's filter and Load more,
 * and the timeout list's end timer.
 */
@OptIn(ExperimentalCoroutinesApi::class)
class ModerationSettingsStoreTest {
    private val start = 1_800_000_000_000L
    private val ada = ModPerson("u-ada", "Ada")
    private val bo = ModPerson("u-bo", "Bo")

    private class Fake(private val scope: TestScope, private val start: Long) : ModerationListsBackend {
        var rights: CommunityRights? = CommunityRights(viewBans = true, viewModerationLog = true)
        var bans: Load<List<BanItem>> = Load.Ready(emptyList())
        var timeouts: Load<List<TimeoutItem>> = Load.Ready(emptyList())
        var log = LogRead(Load.Ready(emptyList()))
        val reads = mutableListOf<String>()
        val filters = mutableListOf<LogKind?>()
        var moreGate: CompletableDeferred<Unit>? = null
        var moreFails: String? = null
        var mores = 0
        val elapsed = mutableListOf<Long>()
        var onElapsed: () -> Unit = {}

        override fun rights(communityId: String) = rights
        override fun bans(communityId: String) = bans.also { reads += "bans" }
        override fun timeouts(communityId: String) = timeouts.also { reads += "timeouts" }
        override fun log(communityId: String) = log.also { reads += "log" }
        override fun setLogFilter(communityId: String, filter: LogKind?) {
            filters += filter
            log = log.copy(filter = filter)
        }
        override suspend fun moreLog(communityId: String) {
            mores++
            moreGate?.await()
            moreFails?.let { throw CoreException.Failed(it) }
        }
        override fun timeoutElapsed(communityId: String) {
            elapsed += now()
            onElapsed()
        }
        override fun now() = start + scope.testScheduler.currentTime
    }

    @Test
    fun onlyTheShownTabIsReadAndOnlyWithItsRight() = runTest {
        val core = Fake(this, start)
        core.rights = CommunityRights(viewModerationLog = true)
        val store = ModerationSettingsStore("c1", core, backgroundScope)
        store.open()
        assertEquals(listOf(ModerationTab.Log), store.model.value.tabs)
        assertEquals(ModerationTab.Log, store.model.value.tab)
        assertEquals(listOf("log"), core.reads)
        // A tab the user can't see can't be picked.
        store.select(ModerationTab.Bans)
        assertEquals(listOf("log"), core.reads)
    }

    @Test
    fun timeoutMembersWithoutViewBansOpensOnTimeoutsAndNeverReadsBans() = runTest {
        val core = Fake(this, start)
        core.rights = CommunityRights(timeoutMembers = true, viewModerationLog = true)
        val store = ModerationSettingsStore("c1", core, backgroundScope)
        store.open()
        assertEquals(listOf(ModerationTab.Timeouts, ModerationTab.Log), store.model.value.tabs)
        assertEquals(ModerationTab.Timeouts, store.model.value.tab)
        assertEquals(listOf("timeouts"), core.reads)
        // Neither choosing Bans nor a bans burst reads the ban list.
        store.select(ModerationTab.Bans)
        store.refresh(setOf(ViewKey.Bans("c1")), requested = false)
        assertEquals(listOf("timeouts"), core.reads)
    }

    @Test
    fun nothingIsReadUntilTheRightsAreKnown() = runTest {
        val core = Fake(this, start)
        core.rights = null
        val store = ModerationSettingsStore("c1", core, backgroundScope)
        store.open()
        assertNull(store.model.value.tabs)
        assertTrue(core.reads.isEmpty())
        core.rights = CommunityRights(viewBans = true)
        store.refresh(setOf(ViewKey.CommunityPermissions("c1")), requested = false)
        assertEquals(ModerationTab.Bans, store.model.value.tab)
        assertEquals(listOf("bans"), core.reads)
    }

    @Test
    fun aBurstReReadsTheShownListOnlyWhenItNamesIt() = runTest {
        val core = Fake(this, start)
        val store = ModerationSettingsStore("c1", core, backgroundScope)
        store.open()
        core.reads.clear()
        store.refresh(setOf(ViewKey.Bans("c2"), ViewKey.Timeouts("c1"), ViewKey.ModerationLog("c1")), requested = false)
        assertTrue(core.reads.isEmpty())
        core.bans = Load.Ready(listOf(BanItem(bo, ada, null, start, null, canLift = true)))
        store.refresh(setOf(ViewKey.Bans("c1")), requested = false)
        assertEquals(listOf("bans"), core.reads)
        assertEquals(core.bans, store.model.value.bans)
        store.select(ModerationTab.Timeouts)
        assertEquals(listOf("bans", "timeouts"), core.reads)
        store.refresh(emptySet(), requested = true)
        assertEquals(listOf("bans", "timeouts", "timeouts"), core.reads)
    }

    @Test
    fun losingTheLogsRightMovesToATabStillShown() = runTest {
        val core = Fake(this, start)
        val store = ModerationSettingsStore("c1", core, backgroundScope)
        store.open()
        store.select(ModerationTab.Log)
        core.rights = CommunityRights(viewBans = true)
        store.refresh(setOf(ViewKey.CommunityPermissions("c1")), requested = false)
        assertEquals(ModerationTab.Bans, store.model.value.tab)
        assertEquals(listOf(ModerationTab.Bans, ModerationTab.Timeouts), store.model.value.tabs)
    }

    @Test
    fun theFilterGoesToCoreAndTheLogIsReadAgain() = runTest {
        val core = Fake(this, start)
        val store = ModerationSettingsStore("c1", core, backgroundScope)
        store.open()
        store.setFilter(LogKind.Ban)
        assertTrue("not on the log tab: nothing", core.filters.isEmpty())
        store.select(ModerationTab.Log)
        store.setFilter(LogKind.Ban)
        store.setFilter(LogKind.Ban)
        store.setFilter(null)
        assertEquals(listOf(LogKind.Ban, null), core.filters)
        assertNull(store.model.value.log.filter)
    }

    @Test
    fun loadMoreRunsOnceAtATimeAndAFailureShowsTheServersWords() = runTest {
        val core = Fake(this, start)
        core.log = LogRead(Load.Ready(listOf(LogItem("1", LogKind.Ban, ada, bo, null, start))), total = 3)
        val store = ModerationSettingsStore("c1", core, backgroundScope)
        store.open()
        store.select(ModerationTab.Log)
        core.moreGate = CompletableDeferred()
        core.moreFails = "Too many requests"
        store.more()
        runCurrent()
        assertTrue(store.model.value.log.loadingMore)
        store.more()
        runCurrent()
        assertEquals(1, core.mores)
        core.moreGate!!.complete(Unit)
        runCurrent()
        assertEquals("Too many requests", store.model.value.log.moreError)
        assertFalse(store.model.value.log.loadingMore)
        core.moreFails = null
        store.more()
        runCurrent()
        assertEquals(2, core.mores)
        assertNull(store.model.value.log.moreError)
    }

    @Test
    fun noMoreWhenEverythingIsRead() = runTest {
        val core = Fake(this, start)
        core.log = LogRead(Load.Ready(listOf(LogItem("1", LogKind.Ban, ada, bo, null, start))), total = 1)
        val store = ModerationSettingsStore("c1", core, backgroundScope)
        store.open()
        store.select(ModerationTab.Log)
        store.more()
        runCurrent()
        assertEquals(0, core.mores)
    }

    @Test
    fun theSoonestTimeoutsEndAsksCoreAndAServerBehindGetsCappedReAsks() = runTest {
        val core = Fake(this, start)
        val end = start + 60_000
        val later = start + 10 * 60_000
        core.timeouts = Load.Ready(
            listOf(
                TimeoutItem(bo, ada, null, start, later, canLift = true),
                TimeoutItem(ada, bo, null, start, end, canLift = true),
            ),
        )
        val store = ModerationSettingsStore("c1", core, backgroundScope)
        core.onElapsed = { store.refresh(setOf(ViewKey.Timeouts("c1")), requested = false) }
        store.open()
        store.select(ModerationTab.Timeouts)
        advanceTimeBy(59_999)
        runCurrent()
        assertTrue(core.elapsed.isEmpty())
        // The server never drops it: at its end, then 30 s, 2 min and 5 min later, then no more.
        // Once that end has no re-asks left, the next one is followed instead.
        advanceTimeBy(24 * 60 * 60_000L)
        runCurrent()
        assertEquals(
            listOf(end, end + 30_000, end + 150_000, end + 450_000) +
                listOf(later, later + 30_000, later + 150_000, later + 450_000),
            core.elapsed,
        )
    }

    @Test
    fun nothingIsReadOrTimedOnceThePageIsGone() = runTest {
        val core = Fake(this, start)
        core.timeouts = Load.Ready(listOf(TimeoutItem(bo, ada, null, start, start + 60_000, canLift = true)))
        core.log = LogRead(Load.Ready(listOf(LogItem("1", LogKind.Ban, ada, bo, null, start))), total = 3)
        val store = ModerationSettingsStore("c1", core, backgroundScope)
        core.onElapsed = { store.refresh(setOf(ViewKey.Timeouts("c1")), requested = false) }
        store.open()
        store.select(ModerationTab.Log)
        core.moreGate = CompletableDeferred()
        store.more()
        runCurrent()
        store.select(ModerationTab.Timeouts)
        store.dispose()
        core.reads.clear()
        // A page from before the page closed lands: no read, and no timer armed again.
        core.moreGate!!.complete(Unit)
        runCurrent()
        assertTrue(core.reads.isEmpty())
        advanceTimeBy(24 * 60 * 60_000L)
        runCurrent()
        assertTrue(core.elapsed.isEmpty())
        // Nor does a burst.
        store.refresh(setOf(ViewKey.Timeouts("c1")), requested = false)
        assertTrue(core.reads.isEmpty())
        advanceTimeBy(24 * 60 * 60_000L)
        runCurrent()
        assertTrue(core.elapsed.isEmpty())
    }

    @Test
    fun aFailureFromTheOldFilterIsNotShownUnderTheNewOne() = runTest {
        val core = Fake(this, start)
        core.log = LogRead(Load.Ready(listOf(LogItem("1", LogKind.Ban, ada, bo, null, start))), total = 3)
        val store = ModerationSettingsStore("c1", core, backgroundScope)
        store.open()
        store.select(ModerationTab.Log)
        core.moreGate = CompletableDeferred()
        core.moreFails = "Too many requests"
        store.more()
        runCurrent()
        store.setFilter(LogKind.Ban)
        runCurrent()
        core.moreGate!!.complete(Unit)
        runCurrent()
        assertNull(store.model.value.log.moreError)
    }

    @Test
    fun leavingTheTimeoutsTabOrThePageStopsTheTimer() = runTest {
        val core = Fake(this, start)
        core.timeouts = Load.Ready(listOf(TimeoutItem(bo, ada, null, start, start + 60_000, canLift = true)))
        val store = ModerationSettingsStore("c1", core, backgroundScope)
        store.open()
        store.select(ModerationTab.Timeouts)
        store.select(ModerationTab.Bans)
        advanceTimeBy(10 * 60_000)
        runCurrent()
        assertTrue(core.elapsed.isEmpty())
        store.select(ModerationTab.Timeouts)
        store.dispose()
        advanceTimeBy(10 * 60_000)
        runCurrent()
        assertTrue(core.elapsed.isEmpty())
    }

    @Test
    fun everyLogKindMapsToCoresAndBack() {
        LogKind.entries.forEach { assertEquals(it, logKind(actionKind(it))) }
        assertEquals(LogKind.entries.size, uniffi.semaphore.ModerationActionKind.entries.size)
    }
}
