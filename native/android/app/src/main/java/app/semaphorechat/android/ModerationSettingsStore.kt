// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.screens.BanItem
import app.semaphorechat.android.screens.CommunityRights
import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.LogItem
import app.semaphorechat.android.screens.LogKind
import app.semaphorechat.android.screens.ModPerson
import app.semaphorechat.android.screens.ModerationLogModel
import app.semaphorechat.android.screens.ModerationPageModel
import app.semaphorechat.android.screens.ModerationSettingsText
import app.semaphorechat.android.screens.ModerationTab
import app.semaphorechat.android.screens.TimeoutItem
import app.semaphorechat.android.screens.errorText
import app.semaphorechat.android.screens.moderationTabs
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import uniffi.semaphore.BanListView
import uniffi.semaphore.CoreException
import uniffi.semaphore.LoadState
import uniffi.semaphore.ModerationActionKind
import uniffi.semaphore.ModerationLogView
import uniffi.semaphore.SemaphoreCoreInterface
import uniffi.semaphore.TimeoutListView
import uniffi.semaphore.UserView
import uniffi.semaphore.ViewKey

/** The log as core has it: its rows, filter, the server's count and whether a page is on its way. */
data class LogRead(
    val rows: Load<List<LogItem>>,
    val filter: LogKind? = null,
    val total: Int = 0,
    val loadingMore: Boolean = false,
)

/** The calls Settings > Moderation makes on core; a fake in the unit tests. */
interface ModerationListsBackend {
    /** The user's rights in the community, or null until core knows them. */
    fun rights(communityId: String): CommunityRights?
    fun bans(communityId: String): Load<List<BanItem>>
    fun timeouts(communityId: String): Load<List<TimeoutItem>>
    fun log(communityId: String): LogRead
    fun setLogFilter(communityId: String, filter: LogKind?)
    suspend fun moreLog(communityId: String)
    /** A listed timeout ran out: the server says nothing, so core reads the list again. */
    fun timeoutElapsed(communityId: String)
    fun now(): Long = System.currentTimeMillis()
}

/** [ModerationListsBackend] over core. */
class CoreModerationLists(private val core: SemaphoreCoreInterface) : ModerationListsBackend {
    override fun rights(communityId: String) = communityRights(core.communityPermissions(communityId))
    override fun bans(communityId: String) = banList(core.bans(communityId))
    override fun timeouts(communityId: String) = timeoutList(core.timeouts(communityId))
    override fun log(communityId: String) = logRead(core.moderationLog(communityId))
    override fun setLogFilter(communityId: String, filter: LogKind?) = core.setModerationLogFilter(communityId, filter?.let(::actionKind))
    override suspend fun moreLog(communityId: String) = core.moreModerationLog(communityId)
    override fun timeoutElapsed(communityId: String) = core.timeoutElapsed(communityId)
}

private fun person(user: UserView) = ModPerson(user.id, user.displayName?.takeIf { it.isNotBlank() } ?: user.username, user.avatarFileId)

/** What is known is shown; a failure only with nothing to show. */
private fun <T> listLoad(state: LoadState, rows: List<T>): Load<List<T>> = when (state) {
    is LoadState.Failed -> if (rows.isEmpty()) Load.Failed(errorText(state.error.code, state.error.message)) else Load.Ready(rows)
    LoadState.Loading -> if (rows.isEmpty()) Load.Loading else Load.Ready(rows)
    LoadState.Ready -> Load.Ready(rows)
}

fun banList(view: BanListView): Load<List<BanItem>> = listLoad(
    view.state,
    view.bans.map { BanItem(person(it.user), person(it.moderator), it.reason, it.createdAtMs, it.expiresAtMs, it.canLift) },
)

fun timeoutList(view: TimeoutListView): Load<List<TimeoutItem>> = listLoad(
    view.state,
    view.timeouts.map { TimeoutItem(person(it.user), person(it.moderator), it.reason, it.createdAtMs, it.expiresAtMs, it.canLift) },
)

fun logKind(kind: ModerationActionKind): LogKind = when (kind) {
    ModerationActionKind.BAN -> LogKind.Ban
    ModerationActionKind.UNBAN -> LogKind.Unban
    ModerationActionKind.KICK -> LogKind.Kick
    ModerationActionKind.TIMEOUT -> LogKind.Timeout
    ModerationActionKind.REMOVE_TIMEOUT -> LogKind.RemoveTimeout
    ModerationActionKind.DELETE_MESSAGE -> LogKind.DeleteMessage
    ModerationActionKind.PIN_MESSAGE -> LogKind.PinMessage
    ModerationActionKind.UNPIN_MESSAGE -> LogKind.UnpinMessage
    ModerationActionKind.UNKNOWN -> LogKind.Unknown
}

fun actionKind(kind: LogKind): ModerationActionKind = when (kind) {
    LogKind.Ban -> ModerationActionKind.BAN
    LogKind.Unban -> ModerationActionKind.UNBAN
    LogKind.Kick -> ModerationActionKind.KICK
    LogKind.Timeout -> ModerationActionKind.TIMEOUT
    LogKind.RemoveTimeout -> ModerationActionKind.REMOVE_TIMEOUT
    LogKind.DeleteMessage -> ModerationActionKind.DELETE_MESSAGE
    LogKind.PinMessage -> ModerationActionKind.PIN_MESSAGE
    LogKind.UnpinMessage -> ModerationActionKind.UNPIN_MESSAGE
    LogKind.Unknown -> ModerationActionKind.UNKNOWN
}

fun logRead(view: ModerationLogView) = LogRead(
    rows = listLoad(
        view.state,
        view.rows.map {
            LogItem(
                id = it.id,
                kind = logKind(it.action),
                moderator = it.moderator?.let(::person),
                target = it.target?.let(::person),
                reason = it.reason,
                createdAtMs = it.createdAtMs,
                durationSeconds = it.durationSeconds?.toInt(),
                targetMessageId = it.targetMessageId,
            )
        },
    ),
    filter = view.filter?.let(::logKind)?.takeIf { it != LogKind.Unknown },
    total = view.total.toInt(),
    loadingMore = view.loadingMore,
)

/**
 * A community's Settings > Moderation, one per community while that page is on the stack
 * ([CoreStore.keepModerationSettings] drops it with its route, and [dispose] stops its timer).
 * It outlives the activity, so a rotation keeps the tab, the filter and a page on its way.
 *
 * Only the shown tab's list is read (each read asks core to fetch it, and a tab the user may not
 * see would only be refused), now and on core's bursts that name it. Lifting a ban or a timeout
 * is [ModerationStore]'s dialog, which holds its member and stays busy until the server answers;
 * core reads the list again after it.
 *
 * While the timeout list is shown, a [TimeoutEndTimer] waits for its soonest end and asks core to
 * read the list again, with the same capped re-asks as a member's profile.
 */
class ModerationSettingsStore(
    val communityId: String,
    private val backend: ModerationListsBackend,
    private val scope: CoroutineScope,
) {
    private val state = MutableStateFlow(ModerationPageModel())
    val model: StateFlow<ModerationPageModel> = state

    private val timer = TimeoutEndTimer(scope, backend::now) { backend.timeoutElapsed(communityId) }

    /** The page left the stack: nothing read after it (nor a timer re-armed). */
    private var disposed = false

    /** The timeout ends whose capped re-asks are used up, so the next soonest is followed instead. */
    private val spentEnds = mutableSetOf<Long>()

    /** The page is shown: its rights, then the tab's list. */
    fun open() {
        readRights()
        readTab()
    }

    fun select(tab: ModerationTab) {
        val tabs = state.value.tabs ?: return
        if (tab !in tabs || tab == state.value.tab) return
        state.update { it.copy(tab = tab) }
        readTab()
    }

    /** Core's burst named [views] ([requested]: a refresh asks for everything). */
    fun refresh(views: Set<ViewKey>, requested: Boolean) {
        if (disposed) return
        val all = requested || ViewKey.Session in views
        val rights = all || ViewKey.InstancePermissions in views ||
            views.any { it is ViewKey.CommunityPermissions && it.communityId == communityId }
        if (rights) readRights()
        val listed = when (state.value.tab) {
            ModerationTab.Bans -> views.any { it is ViewKey.Bans && it.communityId == communityId }
            ModerationTab.Timeouts -> views.any { it is ViewKey.Timeouts && it.communityId == communityId }
            ModerationTab.Log -> views.any { it is ViewKey.ModerationLog && it.communityId == communityId }
        }
        if (all || rights || listed) readTab()
    }

    fun setFilter(filter: LogKind?) {
        if (state.value.tab != ModerationTab.Log || state.value.log.filter == filter) return
        backend.setLogFilter(communityId, filter)
        state.update { it.copy(log = it.log.copy(moreError = null)) }
        readTab()
    }

    /** The log's next page; a failure shows under the list, in the server's words. */
    fun more() {
        val log = state.value.log
        if (!log.hasMore || log.loadingMore) return
        // The filter the page belongs to: a failure from it must not show under another.
        val filter = log.filter
        state.update { it.copy(log = it.log.copy(loadingMore = true, moreError = null)) }
        scope.launch {
            val error = try {
                backend.moreLog(communityId)
                null
            } catch (failure: CoreException) {
                failureText(failure, ModerationSettingsText.MORE_FAILED)
            }
            if (disposed) return@launch
            if (state.value.log.filter == filter) {
                state.update { it.copy(log = it.log.copy(moreError = error)) }
            }
            readTab()
        }
    }

    /** The page left the stack: nothing more to wait for. */
    fun dispose() {
        disposed = true
        cancelTimer()
    }

    private fun readRights() {
        val rights = backend.rights(communityId) ?: return
        val tabs = rights.moderationTabs()
        state.update { current ->
            current.copy(tabs = tabs, tab = current.tab.takeIf { it in tabs } ?: tabs.firstOrNull() ?: current.tab)
        }
    }

    private fun readTab() {
        if (disposed) return
        val current = state.value
        val tabs = current.tabs ?: return
        if (current.tab !in tabs) {
            cancelTimer()
            return
        }
        when (current.tab) {
            ModerationTab.Bans -> {
                cancelTimer()
                val bans = backend.bans(communityId)
                state.update { it.copy(bans = bans) }
            }
            ModerationTab.Timeouts -> {
                val timeouts = backend.timeouts(communityId)
                state.update { it.copy(timeouts = timeouts) }
                followTimeoutEnds((timeouts as? Load.Ready)?.value.orEmpty().map { it.expiresAtMs })
            }
            ModerationTab.Log -> {
                cancelTimer()
                val log = backend.log(communityId)
                state.update {
                    it.copy(
                        log = it.log.copy(
                            rows = log.rows,
                            filter = log.filter,
                            total = log.total,
                            // Core's: a page on its way (Load more sets it at once, before core does).
                            loadingMore = log.loadingMore,
                        ),
                    )
                }
            }
        }
    }

    private fun cancelTimer() {
        spentEnds.clear()
        timer.cancel()
    }

    /** Waits for the soonest timeout end, then the next once one's capped re-asks are gone. */
    private fun followTimeoutEnds(ends: List<Long>) {
        if (ends.isEmpty()) {
            cancelTimer()
            return
        }
        val live = ends.toSet()
        // An end no longer listed has nothing left to ask about: one back later starts over.
        spentEnds.retainAll(live)
        for (end in live.sorted()) {
            if (end in spentEnds) continue
            if (timer.follow(end)) return
            spentEnds += end
        }
    }
}

private fun failureText(failure: CoreException, fallback: String): String =
    (failure as? CoreException.Failed)?.failureMessage?.takeIf { it.isNotBlank() } ?: fallback
