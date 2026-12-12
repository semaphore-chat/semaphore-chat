// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.screens.AddFriendModel
import app.semaphorechat.android.screens.BlockedItem
import app.semaphorechat.android.screens.FriendConfirm
import app.semaphorechat.android.screens.FriendItem
import app.semaphorechat.android.screens.FriendPerson
import app.semaphorechat.android.screens.FriendsData
import app.semaphorechat.android.screens.FriendsModel
import app.semaphorechat.android.screens.FriendsSummary
import app.semaphorechat.android.screens.FriendsTab
import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.RequestItem
import app.semaphorechat.android.screens.SearchStatus
import app.semaphorechat.android.screens.errorText
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import uniffi.semaphore.CoreException
import uniffi.semaphore.FriendsView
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

/** Core's friends view as the screen's lists: what it has wins over a reload or a failure, as the inbox's lists. */
fun friendsData(view: FriendsView): Load<FriendsData> {
    val data = FriendsData(
        friends = view.friends.map { FriendItem(it.friendshipId, friendPerson(it.user), it.online, it.status, it.busy) },
        incoming = view.incoming.map { RequestItem(it.friendshipId, friendPerson(it.user), it.busy) },
        outgoing = view.outgoing.map { RequestItem(it.friendshipId, friendPerson(it.user), it.busy) },
        blocked = view.blocked.map { BlockedItem(friendPerson(it.user), it.busy) },
    )
    val nothing = data.friends.isEmpty() && data.incoming.isEmpty() && data.outgoing.isEmpty() && data.blocked.isEmpty()
    return when (val state = view.state) {
        is LoadState.Failed -> if (nothing) Load.Failed(errorText(state.error.code, state.error.message)) else Load.Ready(data)
        LoadState.Loading -> if (nothing) Load.Loading else Load.Ready(data)
        LoadState.Ready -> Load.Ready(data)
    }
}

/** A confirm and how it is going. */
data class FriendConfirmState(val confirm: FriendConfirm? = null, val working: Boolean = false, val error: String? = null)

/**
 * Friends as Compose state (#1174): the lists, read once something shows them ([watch]: the
 * inbox's entry, the Friends screen, a profile) and again whenever core says the friends view
 * changed (a change here, the other person's, presence); the Friends screen's tab and search; the
 * Add friend search; and the confirm before Remove friend or Block. Each action's busy state is
 * core's (the rows' `busy`); a refused one says so in [FriendsModel.error].
 *
 * [refresh] runs on CoreStore's collector; the actions run on [scope].
 */
class FriendsStore(
    private val backend: FriendsBackend,
    private val scope: CoroutineScope,
    private val debounceMs: Long = SEARCH_DEBOUNCE_MS,
) {
    private val modelState = MutableStateFlow(FriendsModel())
    private val addState = MutableStateFlow(AddFriendModel())
    private val confirmState = MutableStateFlow(FriendConfirmState())
    private var search: Job? = null

    @Volatile
    private var watched = false

    val model: StateFlow<FriendsModel> = modelState
    val add: StateFlow<AddFriendModel> = addState
    val confirm: StateFlow<FriendConfirmState> = confirmState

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
            search?.cancel()
            modelState.value = FriendsModel()
            addState.value = AddFriendModel()
            confirmState.value = FriendConfirmState()
            return
        }
        if (!watched || !changed) return
        val data = friendsData(backend.friends())
        modelState.update { it.copy(data = data) }
    }

    fun setTab(tab: FriendsTab) = modelState.update { it.copy(tab = tab) }

    fun setQuery(query: String) = modelState.update { it.copy(query = query) }

    fun dismissError() = modelState.update { it.copy(error = null) }

    /** Runs one change; a refusal says so on the screen (the rows come back from core as they were). */
    private fun change(call: suspend () -> Unit): Job {
        modelState.update { it.copy(error = null) }
        return scope.launch {
            try {
                call()
            } catch (error: CoreException) {
                modelState.update { it.copy(error = errorText("", error.message.orEmpty())) }
            }
        }
    }

    fun accept(friendshipId: String) = change { backend.accept(friendshipId) }
    fun decline(friendshipId: String) = change { backend.decline(friendshipId) }
    fun cancel(friendshipId: String) = change { backend.cancel(friendshipId) }
    fun unblock(userId: String) = change { backend.unblock(userId) }

    /** Add friend (a profile's, or a search row's): the row spins until the server answers. */
    fun send(userId: String) {
        if (userId in addState.value.sending) return
        addState.update { it.copy(sending = it.sending + userId, error = null) }
        modelState.update { it.copy(error = null) }
        scope.launch {
            try {
                backend.send(userId)
            } catch (error: CoreException) {
                val message = errorText("", error.message.orEmpty())
                addState.update { it.copy(error = message) }
                modelState.update { it.copy(error = message) }
            } finally {
                addState.update { it.copy(sending = it.sending - userId) }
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
        scope.launch {
            try {
                when (confirm) {
                    is FriendConfirm.Remove -> backend.remove(confirm.friendshipId)
                    is FriendConfirm.Block -> backend.block(confirm.userId)
                }
            } catch (error: CoreException) {
                confirmState.value = FriendConfirmState(confirm, error = errorText("", error.message.orEmpty()))
                return@launch
            }
            confirmState.value = FriendConfirmState()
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
