// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.screens.DmDetailsModel
import app.semaphorechat.android.screens.DmMember
import app.semaphorechat.android.screens.LeavePhase
import app.semaphorechat.android.screens.MessagePhase
import app.semaphorechat.android.screens.PeoplePickerModel
import app.semaphorechat.android.screens.PeopleText
import app.semaphorechat.android.screens.PickPerson
import app.semaphorechat.android.screens.PickerMode
import app.semaphorechat.android.screens.SearchStatus
import app.semaphorechat.android.screens.dmName
import app.semaphorechat.android.screens.errorText
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import uniffi.semaphore.CoreException
import uniffi.semaphore.DmRow
import uniffi.semaphore.SemaphoreCoreInterface
import uniffi.semaphore.UserView

/** The web's `NEW_DM_SEARCH_DELAY_MS`: the search waits for the typing to pause. */
const val SEARCH_DEBOUNCE_MS = 300L

/** The web's `NEW_DM_SEARCH_LIMIT`. */
private const val SEARCH_LIMIT = 25u

/** The four calls the people pickers and the details make on core; a fake in the unit tests. */
interface PeopleDirectory {
    suspend fun search(query: String, limit: UInt): List<UserView>
    suspend fun createDm(userIds: List<String>): String
    suspend fun addMembers(dmId: String, userIds: List<String>)
    suspend fun leave(dmId: String)
}

/** [PeopleDirectory] over core (`search_users`, `create_dm`, `add_dm_members`, `leave_dm`). */
class CorePeople(private val core: SemaphoreCoreInterface) : PeopleDirectory {
    override suspend fun search(query: String, limit: UInt): List<UserView> = core.searchUsers(query, limit)

    // The server decides 1:1 or group from the count, and a 1:1 that exists comes back as itself.
    override suspend fun createDm(userIds: List<String>): String = core.createDm(userIds, null)

    override suspend fun addMembers(dmId: String, userIds: List<String>) = core.addDmMembers(dmId, userIds)

    override suspend fun leave(dmId: String) = core.leaveDm(dmId)
}

/** A person found by the search, as the picker shows them. */
fun pickPerson(user: UserView): PickPerson = PickPerson(user.id, personName(user), user.username, user.avatarFileId)

/**
 * The New message picker's (or Add people's) state: a debounced search of the instance's people
 * (the reader and [exclude] left out, the web's `useNewDm`), the picks, and the create call.
 *
 * - Typing sets Loading at once and searches after [debounceMs] of quiet; each keystroke cancels
 *   the search before it, and an answer for an older query is dropped.
 * - The picks outlive the search: they stay while the query changes.
 * - [submit] makes the conversation ([PickerMode.NewMessage]; one pick a 1:1, several a group) or
 *   adds the picks to [dmId]. It resolves with the conversation's id; a failure keeps the picks and
 *   says so in `error`, for the same press to try again.
 *
 * [close] ends the search and the call in flight; the store is not used afterwards.
 */
class PeoplePickerStore(
    private val directory: PeopleDirectory,
    parent: CoroutineScope,
    val mode: PickerMode,
    private val dmId: String? = null,
    private val exclude: Set<String> = emptySet(),
    private val debounceMs: Long = SEARCH_DEBOUNCE_MS,
) {
    private val scope = CoroutineScope(parent.coroutineContext + SupervisorJob(parent.coroutineContext[Job]))
    private val state = MutableStateFlow(PeoplePickerModel())
    private var search: Job? = null

    init {
        require(mode == PickerMode.NewMessage || dmId != null) { "adding people needs the conversation" }
    }

    val model: StateFlow<PeoplePickerModel> = state

    fun setQuery(text: String) {
        search?.cancel()
        val query = text.trim()
        if (query.isEmpty()) {
            state.update { it.copy(query = text, status = SearchStatus.Idle, people = emptyList()) }
            return
        }
        state.update { it.copy(query = text, status = SearchStatus.Loading) }
        search = scope.launch {
            delay(debounceMs)
            runSearch(query)
        }
    }

    /** "Try again" after a failed search. */
    fun retry() {
        val query = state.value.query.trim()
        if (query.isEmpty()) return
        search?.cancel()
        state.update { it.copy(status = SearchStatus.Loading) }
        search = scope.launch { runSearch(query) }
    }

    private suspend fun runSearch(query: String) {
        val found = try {
            directory.search(query, SEARCH_LIMIT)
        } catch (_: CoreException) {
            state.update { if (it.query.trim() == query) it.copy(status = SearchStatus.Error, people = emptyList()) else it }
            return
        }
        val people = found.filter { it.id !in exclude }.map(::pickPerson)
        state.update { if (it.query.trim() == query) it.copy(status = SearchStatus.Ready, people = people) else it }
    }

    /** A row or a chip was tapped: picked, or taken out again. Nothing while the call is on its way. */
    fun toggle(person: PickPerson) = state.update {
        when {
            it.submitting -> it
            it.isSelected(person.id) -> it.copy(selected = it.selected.filter { picked -> picked.id != person.id }, error = null)
            else -> it.copy(selected = it.selected + person, error = null)
        }
    }

    /** The primary button: [onDone] gets the conversation's id once the server has it. */
    fun submit(onDone: (String) -> Unit) {
        val picks = state.value
        if (picks.selected.isEmpty() || picks.submitting) return
        state.update { it.copy(submitting = true, error = null) }
        scope.launch {
            val ids = picks.selected.map { it.id }
            val id = try {
                when (mode) {
                    PickerMode.NewMessage -> directory.createDm(ids)
                    PickerMode.AddPeople -> checkNotNull(dmId).also { directory.addMembers(it, ids) }
                }
            } catch (_: CoreException) {
                val message = if (mode == PickerMode.NewMessage) PeopleText.CREATE_FAILED else PeopleText.ADD_FAILED
                state.update { it.copy(submitting = false, error = message) }
                return@launch
            }
            state.update { it.copy(submitting = false) }
            onDone(id)
        }
    }

    fun close() {
        scope.cancel()
    }
}

/** A conversation's details, from its row and the reader (the web's `DmMembersIsland`): the reader last. */
fun dmDetails(row: DmRow, me: UserView?): DmDetailsModel {
    val others = row.members.map { DmMember(it.id, personName(it), it.username, avatarFileId = it.avatarFileId) }
    val members = others + listOfNotNull(me?.let { DmMember(it.id, personName(it), it.username, you = true, avatarFileId = it.avatarFileId) })
    return DmDetailsModel(
        name = dmName(row.name, row.isGroup, others.map { it.name }),
        isGroup = row.isGroup,
        members = members,
        online = if (row.isGroup) null else row.online,
        idle = if (row.isGroup) false else row.idle,
    )
}

/** Leaving a group, behind its confirm. */
class LeaveStore(private val directory: PeopleDirectory, private val scope: CoroutineScope) {
    private val state = MutableStateFlow<LeavePhase>(LeavePhase.Idle)

    val phase: StateFlow<LeavePhase> = state

    /** "Leave group" was pressed: the dialog asks. */
    fun ask() = state.update { if (it is LeavePhase.Working) it else LeavePhase.Confirming }

    /** Cancel: nothing while the request is on its way. */
    fun cancel() = state.update { if (it is LeavePhase.Working) it else LeavePhase.Idle }

    /** The dialog's button: [onLeft] runs once the server has agreed (core has dropped the row). */
    fun confirm(dmId: String, onLeft: () -> Unit) {
        if (state.value is LeavePhase.Working) return
        state.value = LeavePhase.Working
        scope.launch {
            try {
                directory.leave(dmId)
            } catch (_: CoreException) {
                state.value = LeavePhase.Failed(PeopleText.LEAVE_FAILED)
                return@launch
            }
            state.value = LeavePhase.Idle
            onLeft()
        }
    }
}

/**
 * A profile's Message: opens the 1:1 with that person, made first when there is none (the server
 * hands back the one that exists). Busy while it runs; a failure says so on the sheet.
 */
class MessagePersonStore(private val directory: PeopleDirectory, private val scope: CoroutineScope) {
    private val state = MutableStateFlow<MessagePhase>(MessagePhase.Idle)

    val phase: StateFlow<MessagePhase> = state

    /**
     * Message on the profile of [userId]. Already in the 1:1 with them ([inTheirDm]): only
     * [onClose], with no server call. Else [message].
     */
    fun open(userId: String, inTheirDm: Boolean, onClose: () -> Unit, onOpen: (String) -> Unit) {
        if (inTheirDm) onClose() else message(userId, onOpen)
    }

    /**
     * [onOpen] gets the conversation's id once the server has answered, on this store's scope
     * (the app's): it runs even when the sheet that asked has gone.
     */
    fun message(userId: String, onOpen: (String) -> Unit) {
        if (state.value is MessagePhase.Working) return
        state.value = MessagePhase.Working
        scope.launch {
            val id = try {
                directory.createDm(listOf(userId))
            } catch (error: CoreException) {
                state.value = MessagePhase.Failed(errorText("", error.message.orEmpty()))
                return@launch
            }
            state.value = MessagePhase.Idle
            onOpen(id)
        }
    }
}
