// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.screens.AddFriendModel
import app.semaphorechat.android.screens.BlockedDmText
import app.semaphorechat.android.screens.BlockedItem
import app.semaphorechat.android.screens.FriendConfirm
import app.semaphorechat.android.screens.FriendItem
import app.semaphorechat.android.screens.FriendPerson
import app.semaphorechat.android.screens.FriendsData
import app.semaphorechat.android.screens.FriendsModel
import app.semaphorechat.android.screens.Relation
import app.semaphorechat.android.screens.FriendsSummary
import app.semaphorechat.android.screens.FriendsTab
import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.RequestItem
import app.semaphorechat.android.screens.SearchStatus
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicInteger
import uniffi.semaphore.CoreException
import uniffi.semaphore.FriendsView
import uniffi.semaphore.BlockedRow
import uniffi.semaphore.FriendRequestRow
import uniffi.semaphore.FriendRow
import uniffi.semaphore.FriendsTab as CoreFriendsTab
import uniffi.semaphore.FriendshipState
import uniffi.semaphore.Tie
import uniffi.semaphore.friendTies
import uniffi.semaphore.friendsEmptyFace
import uniffi.semaphore.friendsList
import uniffi.semaphore.friendsOnlineCount
import uniffi.semaphore.LoadState
import uniffi.semaphore.SemaphoreCoreInterface
import uniffi.semaphore.UserView

/** The add search's page size, the desktop's (`search_users(query, 25)`). */
private const val ADD_SEARCH_LIMIT = 25u

/** The calls the friends make on core; a fake in the unit tests. */
interface FriendsBackend {
    fun friends(): FriendsView
    suspend fun search(query: String, limit: UInt): List<UserView>
    suspend fun send(userId: String)
    suspend fun accept(friendshipId: String)
    suspend fun decline(friendshipId: String)
    suspend fun cancel(friendshipId: String)
    suspend fun remove(friendshipId: String)
    suspend fun block(userId: String)
    suspend fun unblock(userId: String)
}

/** [FriendsBackend] over core (`semaphore-ffi/src/social.rs`, and `search_users`). */
class CoreFriends(private val core: SemaphoreCoreInterface) : FriendsBackend {
    override fun friends(): FriendsView = core.friends()
    override suspend fun search(query: String, limit: UInt): List<UserView> = core.searchUsers(query, limit)
    override suspend fun send(userId: String) = core.sendFriendRequest(userId)
    override suspend fun accept(friendshipId: String) = core.acceptFriendRequest(friendshipId)
    override suspend fun decline(friendshipId: String) = core.declineFriendRequest(friendshipId)
    override suspend fun cancel(friendshipId: String) = core.cancelFriendRequest(friendshipId)
    override suspend fun remove(friendshipId: String) = core.removeFriend(friendshipId)
    override suspend fun block(userId: String) = core.blockUser(userId)
    override suspend fun unblock(userId: String) = core.unblockUser(userId)
}

fun friendPerson(user: UserView): FriendPerson = FriendPerson(user.id, personName(user), user.username, user.avatarFileId)

private fun friendItem(row: FriendRow) =
    FriendItem(row.friendshipId, friendPerson(row.user), row.online, row.status, row.busy, idle = row.idle)

private fun requestItem(row: FriendRequestRow) = RequestItem(row.friendshipId, friendPerson(row.user), row.busy)

private fun blockedItem(row: BlockedRow) = BlockedItem(friendPerson(row.user), row.busy)

/** Core's tie with someone as their profile and the add search offer it. */
private fun relation(tie: Tie): Relation = if (tie.blocked) {
    Relation.Blocked
} else {
    when (val state = tie.friendship) {
        FriendshipState.None -> Relation.None
        is FriendshipState.Friends -> Relation.Friends(state.friendshipId)
        is FriendshipState.RequestSent -> Relation.Sent(state.friendshipId)
        is FriendshipState.RequestReceived -> Relation.Received(state.friendshipId)
    }
}

private fun coreTab(tab: FriendsTab) = when (tab) {
    FriendsTab.Online -> CoreFriendsTab.ONLINE
    FriendsTab.All -> CoreFriendsTab.ALL
    FriendsTab.Pending -> CoreFriendsTab.PENDING
    FriendsTab.Blocked -> CoreFriendsTab.BLOCKED
}

/** The tab whose empty state [tab] shows of [view] (core's `friends_empty_face`). */
fun emptyFace(view: FriendsView, tab: FriendsTab): FriendsTab =
    when (friendsEmptyFace(coreTab(tab), view.friends.isNotEmpty())) {
        CoreFriendsTab.ONLINE -> FriendsTab.Online
        CoreFriendsTab.ALL -> FriendsTab.All
        CoreFriendsTab.PENDING -> FriendsTab.Pending
        CoreFriendsTab.BLOCKED -> FriendsTab.Blocked
    }

/** What [tab] lists of [view] with [query] applied, in core's order. */
fun shownData(view: FriendsView, tab: FriendsTab, query: String): FriendsData {
    val list = friendsList(view, coreTab(tab), query)
    return FriendsData(
        friends = list.friends.map(::friendItem),
        incoming = list.incoming.map(::requestItem),
        outgoing = list.outgoing.map(::requestItem),
        blocked = list.blocked.map(::blockedItem),
    )
}

/** Core's friends view as the screen's lists: what it has wins over a reload or a failure, as the inbox's lists. */
fun friendsData(view: FriendsView): Load<FriendsData> {
    val data = FriendsData(
        friends = view.friends.map(::friendItem),
        incoming = view.incoming.map(::requestItem),
        outgoing = view.outgoing.map(::requestItem),
        blocked = view.blocked.map(::blockedItem),
        relations = friendTies(view).associate { it.userId to relation(it) },
        summary = FriendsSummary(online = friendsOnlineCount(view).toInt(), incoming = view.incoming.size),
    )
    val nothing = data.friends.isEmpty() && data.incoming.isEmpty() && data.outgoing.isEmpty() && data.blocked.isEmpty()
    return when (val state = view.state) {
        is LoadState.Failed -> if (nothing) Load.Failed(viewErrorText(state.error)) else Load.Ready(data)
        LoadState.Loading -> if (nothing) Load.Loading else Load.Ready(data)
        LoadState.Ready -> Load.Ready(data)
    }
}

/** A change refused on [userId]'s profile: shown on that profile only, never on another's or on the Friends screen. */
data class ProfileFriendError(val userId: String, val text: String)

/** A confirm and how it is going. */
data class FriendConfirmState(val confirm: FriendConfirm? = null, val working: Boolean = false, val error: String? = null)

/**
 * Friends as Compose state (#1174): the lists, read once something shows them ([watch]: the
 * inbox's entry, the Friends screen, a profile) and again whenever core says the friends view
 * changed (a change here, the other person's, presence); the Friends screen's tab and search; the
 * Add friend search; and the confirm before Remove friend or Block. Each action's busy state is
 * core's (the rows' `busy`); a refused one says so where it was asked: the Friends screen's
 * [FriendsModel.error], or [profileError] for the profile it was about.
 *
 * [refresh] runs on CoreStore's collector; the actions run on [scope]. Signing out cancels the
 * actions on their way, and whatever one still answers is dropped, so nothing reaches the next
 * session.
 */
class FriendsStore(
    private val backend: FriendsBackend,
    private val scope: CoroutineScope,
    private val debounceMs: Long = SEARCH_DEBOUNCE_MS,
) {
    private val modelState = MutableStateFlow(FriendsModel())
    private val addState = MutableStateFlow(AddFriendModel())
    private val confirmState = MutableStateFlow(FriendConfirmState())
    private val profileErrorState = MutableStateFlow<ProfileFriendError?>(null)
    private var search: Job? = null

    /** Held by everything that changes what is listed: the tab, the search, the lists. */
    private val listing = Any()

    /** Bumped at sign-out: an action started before then writes nothing. */
    private val session = AtomicInteger()
    private val running = ConcurrentHashMap.newKeySet<Job>()

    @Volatile
    private var watched = false

    /** The lists last read, which the tab and the search are applied to. */
    @Volatile
    private var view: FriendsView? = null

    val model: StateFlow<FriendsModel> = modelState
    val add: StateFlow<AddFriendModel> = addState
    val confirm: StateFlow<FriendConfirmState> = confirmState
    val profileError: StateFlow<ProfileFriendError?> = profileErrorState

    /** The lists once loaded, else nothing: the inbox entry's line and badge. */
    val summary: FriendsSummary? get() = (modelState.value.data as? Load.Ready)?.value?.summary

    /** Something shows friends: they are read from now on. `true` the first time, when the caller asks for a read. */
    fun watch(): Boolean {
        if (watched) return false
        watched = true
        return true
    }

    /** On the collector: re-reads the lists when watched and [changed]; signed out clears everything. */
    fun refresh(signedIn: Boolean, changed: Boolean) {
        if (!signedIn) {
            watched = false
            view = null
            session.incrementAndGet()
            search?.cancel()
            running.forEach { it.cancel() }
            synchronized(listing) { modelState.value = FriendsModel() }
            addState.value = AddFriendModel()
            confirmState.value = FriendConfirmState()
            profileErrorState.value = null
            return
        }
        if (!watched || !changed) return
        val read = backend.friends()
        view = read
        val data = friendsData(read)
        relist { it.copy(data = data) }
    }

    /**
     * Applies [change] to the tab, the search or the lists and works out once what they list: the
     * whole view goes over to core for it, so not inside [update], which may run again.
     */
    private fun relist(change: (FriendsModel) -> FriendsModel) = synchronized(listing) {
        val next = change(modelState.value)
        val read = view
        val shown = read?.let { shownData(it, next.tab, next.query) } ?: FriendsData()
        val face = read?.let { emptyFace(it, next.tab) } ?: next.tab
        modelState.update { it.copy(tab = next.tab, query = next.query, data = next.data, shown = shown, emptyFace = face) }
    }

    fun setTab(tab: FriendsTab) = relist { it.copy(tab = tab) }

    fun setQuery(query: String) = relist { it.copy(query = query) }

    fun dismissError() = modelState.update { it.copy(error = null) }

    /** [userId]'s profile opened: an earlier refusal there is old news. */
    fun clearProfileError(userId: String) = profileErrorState.update { if (it?.userId == userId) null else it }

    /**
     * Starts an action of this session. [block] gets a check that is true while the session it
     * started in lasts: every write after the call guards on it. Signing out cancels the job too.
     */
    private fun launchAction(block: suspend (current: () -> Boolean) -> Unit): Job {
        val started = session.get()
        val current = { session.get() == started }
        val job = scope.launch { block(current) }
        running += job
        job.invokeOnCompletion { running -= job }
        return job
    }

    /** A refusal, where it was asked: [profile]'s sheet, or the Friends screen when null. */
    private fun refused(profile: String?, error: CoreException) {
        val text = failureText(error, SERVER_ERROR_FALLBACK)
        if (profile == null) {
            modelState.update { it.copy(error = text) }
        } else {
            profileErrorState.value = ProfileFriendError(profile, text)
        }
    }

    private fun clearError(profile: String?) {
        if (profile == null) modelState.update { it.copy(error = null) } else profileErrorState.value = null
    }

    /**
     * Runs one change asked on [profile]'s sheet, or on the Friends screen when null; a refusal
     * says so there (the rows come back from core as they were).
     */
    private fun change(profile: String?, onRefused: ((String) -> Unit)? = null, call: suspend () -> Unit): Job {
        if (onRefused == null) clearError(profile)
        return launchAction { current ->
            try {
                call()
            } catch (error: CoreException) {
                when {
                    !current() -> Unit
                    onRefused != null -> onRefused(failureText(error, SERVER_ERROR_FALLBACK))
                    else -> refused(profile, error)
                }
            }
        }
    }

    /** [profile]: the user whose profile asked (they are who the change is about), or null for the Friends screen. */
    fun accept(friendshipId: String, profile: String? = null) = change(profile) { backend.accept(friendshipId) }
    fun decline(friendshipId: String, profile: String? = null) = change(profile) { backend.decline(friendshipId) }
    fun cancel(friendshipId: String, profile: String? = null) = change(profile) { backend.cancel(friendshipId) }
    /**
     * Unblock [userId], from their profile ([fromProfile]), the Friends screen, or the notice in
     * their DM, whose refusal goes to [onRefused] (the chat's problem line) instead (#1259): the
     * notice's own words, about the unblock, as desktop says them.
     */
    fun unblock(userId: String, fromProfile: Boolean = false, onRefused: ((String) -> Unit)? = null) =
        change(
            userId.takeIf { fromProfile },
            onRefused?.let { line -> { _: String -> line(BlockedDmText.UNBLOCK_FAILED) } },
        ) { backend.unblock(userId) }

    /**
     * Add friend, from [userId]'s profile ([fromProfile]) or a search row: the row spins until
     * the server answers. A refusal shows on that profile, or on the search and the Friends screen.
     */
    fun send(userId: String, fromProfile: Boolean = false) {
        if (userId in addState.value.sending) return
        val profile = userId.takeIf { fromProfile }
        addState.update { it.copy(sending = it.sending + userId, error = if (fromProfile) it.error else null) }
        clearError(profile)
        launchAction { current ->
            try {
                backend.send(userId)
            } catch (error: CoreException) {
                if (current()) {
                    refused(profile, error)
                    if (!fromProfile) addState.update { it.copy(error = failureText(error, SERVER_ERROR_FALLBACK)) }
                }
            } finally {
                if (current()) addState.update { it.copy(sending = it.sending - userId) }
            }
        }
    }

    /** Remove friend or Block was pressed: the dialog asks. */
    fun ask(confirm: FriendConfirm) = confirmState.update { if (it.working) it else FriendConfirmState(confirm) }

    /** Cancel: nothing while the change is on its way. */
    fun cancelConfirm() = confirmState.update { if (it.working) it else FriendConfirmState() }

    /** The dialog's button: closes once the server agreed; a refusal stays on the dialog. */
    fun confirm() {
        val asked = confirmState.value
        val confirm = asked.confirm ?: return
        if (asked.working) return
        confirmState.value = asked.copy(working = true, error = null)
        launchAction { current ->
            try {
                when (confirm) {
                    is FriendConfirm.Remove -> backend.remove(confirm.friendshipId)
                    is FriendConfirm.Block -> backend.block(confirm.userId)
                }
            } catch (error: CoreException) {
                if (current()) confirmState.value = FriendConfirmState(confirm, error = failureText(error, SERVER_ERROR_FALLBACK))
                return@launchAction
            }
            if (current()) confirmState.value = FriendConfirmState()
        }
    }

    /** Add friend's field: Loading at once, the search after a pause; an older answer is dropped. */
    fun setAddQuery(text: String) {
        search?.cancel()
        val query = text.trim()
        if (query.isEmpty()) {
            addState.update { it.copy(query = text, status = SearchStatus.Idle, people = emptyList()) }
            return
        }
        addState.update { it.copy(query = text, status = SearchStatus.Loading) }
        search = scope.launch {
            delay(debounceMs)
            runSearch(query)
        }
    }

    fun retryAdd() {
        val query = addState.value.query.trim()
        if (query.isEmpty()) return
        search?.cancel()
        addState.update { it.copy(status = SearchStatus.Loading) }
        search = scope.launch { runSearch(query) }
    }

    private suspend fun runSearch(query: String) {
        val found = try {
            backend.search(query, ADD_SEARCH_LIMIT)
        } catch (_: CoreException) {
            addState.update { if (it.query.trim() == query) it.copy(status = SearchStatus.Error, people = emptyList()) else it }
            return
        }
        val people = found.map(::friendPerson)
        addState.update { if (it.query.trim() == query) it.copy(status = SearchStatus.Ready, people = people) else it }
    }

    /** Add friend closed: the next one starts empty. */
    fun closeAdd() {
        search?.cancel()
        addState.update { AddFriendModel(sending = it.sending) }
    }
}
