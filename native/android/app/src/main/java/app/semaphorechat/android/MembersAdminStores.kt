// Semaphore Chat's Android app. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.screens.CommunityRights
import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.MemberAdminRow
import app.semaphorechat.android.screens.MemberSearch
import app.semaphorechat.android.screens.MembersPageModel
import app.semaphorechat.android.screens.MembersSettingsText
import app.semaphorechat.android.screens.MentionGroupDetail
import app.semaphorechat.android.screens.MentionGroupForm
import app.semaphorechat.android.screens.MentionGroupItem
import app.semaphorechat.android.screens.MentionGroupRights
import app.semaphorechat.android.screens.MentionGroupText
import app.semaphorechat.android.screens.MentionGroupsPageModel
import app.semaphorechat.android.screens.PersonRow
import app.semaphorechat.android.screens.errorText
import app.semaphorechat.android.screens.groupCandidates
import app.semaphorechat.android.screens.mentionGroupNameError
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import uniffi.semaphore.CoreException
import uniffi.semaphore.LoadState
import uniffi.semaphore.MemberList
import uniffi.semaphore.SemaphoreCoreInterface
import uniffi.semaphore.ViewKey

/** The calls Settings > Members and Settings > Mention groups make on core; a fake in the unit tests. */
interface MembersAdminBackend {
    /** The user's rights in the community, or null until core knows them. */
    fun rights(communityId: String): CommunityRights?
    /** This user's id, for their own row. */
    fun meId(): String?
    fun members(communityId: String): Load<List<MemberAdminRow>>
    fun truncated(communityId: String): Boolean
    /** Users who could be added, by username (never this user). */
    suspend fun searchUsersToAdd(communityId: String, query: String): List<PersonRow>
    suspend fun addMember(communityId: String, userId: String)

    fun groups(communityId: String): Load<List<MentionGroupItem>>
    fun group(groupId: String): Load<MentionGroupDetail>
    /** The new group's id. */
    suspend fun createGroup(communityId: String, name: String, memberIds: List<String>): String
    suspend fun renameGroup(groupId: String, name: String)
    suspend fun deleteGroup(groupId: String)
    suspend fun setGroupMembers(groupId: String, memberIds: List<String>)
}

/**
 * Core's members as Settings > Members lists them, each once: core never merges the lists it
 * reads, so this only guards against a server that lists someone twice.
 */
fun memberAdminRows(list: MemberList, meId: String?): List<MemberAdminRow> = list.members.distinctBy { it.user.id }.map { member ->
    MemberAdminRow(
        person = userPersonRow(member.user),
        role = member.displayRole?.name,
        joinedAtMs = member.joinedAtMs,
        me = member.user.id == meId,
    )
}

/** [MembersAdminBackend] over core. */
class CoreMembersAdmin(private val core: SemaphoreCoreInterface, private val me: () -> String?) : MembersAdminBackend {
    override fun rights(communityId: String) = communityRights(core.communityPermissions(communityId))
    override fun meId() = me()

    override fun members(communityId: String): Load<List<MemberAdminRow>> {
        // The load state first: a list landing between the reads must not be an empty Ready.
        val state = core.loadState(ViewKey.Members(communityId))
        val list = core.members(communityId)
        return loaded(state, list?.let { memberAdminRows(it, me()) }.orEmpty(), empty = list == null)
    }

    override fun truncated(communityId: String) = core.members(communityId)?.truncated == true

    override suspend fun searchUsersToAdd(communityId: String, query: String) = core.searchUsersToAdd(communityId, query).map(::userPersonRow)
    override suspend fun addMember(communityId: String, userId: String) = core.addMember(communityId, userId)

    override fun groups(communityId: String): Load<List<MentionGroupItem>> {
        val view = core.aliasGroups(communityId)
        return loaded(view.state, view.groups.map { MentionGroupItem(it.id, it.name, it.memberCount.toInt()) })
    }

    override fun group(groupId: String): Load<MentionGroupDetail> {
        val view = core.aliasGroup(groupId)
        return when (val state = view.state) {
            LoadState.Ready -> Load.Ready(MentionGroupDetail(view.groupId, view.name, view.members.map(::userPersonRow)))
            is LoadState.Failed -> Load.Failed(errorText(state.error.code, state.error.message))
            LoadState.Loading -> Load.Loading
        }
    }

    override suspend fun createGroup(communityId: String, name: String, memberIds: List<String>) = core.createAliasGroup(communityId, name, memberIds)
    override suspend fun renameGroup(groupId: String, name: String) = core.renameAliasGroup(groupId, name)
    override suspend fun deleteGroup(groupId: String) = core.deleteAliasGroup(groupId)
    override suspend fun setGroupMembers(groupId: String, memberIds: List<String>) = core.setAliasGroupMembers(groupId, memberIds)
}

/** How long Add members waits after the last key before it searches (the desktop's and the web's). */
const val MEMBER_SEARCH_DEBOUNCE_MS = 300L

// ----- Settings > Members --------------------------------------------------------------------------

data class MembersAdminState(
    val rights: CommunityRights? = null,
    val members: Load<List<MemberAdminRow>> = Load.Loading,
    val truncated: Boolean = false,
    val filter: String = "",
    val search: MemberSearch = MemberSearch(),
    val adding: Set<String> = emptySet(),
    val added: Set<String> = emptySet(),
    val addError: String? = null,
) {
    fun page() = MembersPageModel(
        members = members,
        truncated = truncated,
        filter = filter,
        canAdd = rights?.addMembers == true,
        canModerate = rights?.moderate == true,
        canAssignRoles = rights?.assignRoles == true,
        search = search,
        adding = adding,
        added = added,
        addError = addError,
    )
}

/**
 * Settings > Members for one community: the members, the page's filter, and Add members' search
 * and adds. It lives in [CoreStore] while the page is on the stack (a rotation keeps the search
 * and an add on its way). Read now and on core's bursts naming the community's members or rights.
 */
class MembersAdminStore(
    val communityId: String,
    private val backend: MembersAdminBackend,
    private val scope: CoroutineScope,
) {
    /** A read's snapshot and its store must not interleave with another read's. */
    private val readLock = Any()
    private val state = MutableStateFlow(MembersAdminState())
    private var searching: Job? = null

    val model: StateFlow<MembersAdminState> = state

    fun read() {
        synchronized(readLock) {
            readRights()
            readMembers()
        }
    }

    private fun readRights() {
        synchronized(readLock) {
            val rights = backend.rights(communityId)
            state.update { it.copy(rights = rights) }
        }
    }

    private fun readMembers() {
        synchronized(readLock) {
            val members = backend.members(communityId)
            val truncated = backend.truncated(communityId)
            state.update { current ->
                // Someone added here is "Added" until the list has them; then the list says so.
                val listed = (members as? Load.Ready)?.value?.mapTo(HashSet()) { it.person.id }.orEmpty()
                current.copy(members = members, truncated = truncated, added = current.added - listed)
            }
        }
    }

    fun refresh(views: Set<ViewKey>, requested: Boolean) {
        val all = requested || ViewKey.Session in views
        if (all || ViewKey.InstancePermissions in views || views.any { it is ViewKey.CommunityPermissions && it.communityId == communityId }) readRights()
        if (all || views.any { it is ViewKey.Members && it.communityId == communityId }) readMembers()
    }

    fun setFilter(filter: String) = state.update { it.copy(filter = filter) }

    /** Add members' field: searched [MEMBER_SEARCH_DEBOUNCE_MS] after the last key; an older query's answer never lands. */
    fun setSearch(query: String) {
        searching?.cancel()
        if (query.isBlank()) {
            state.update { it.copy(search = MemberSearch(query, null)) }
            return
        }
        state.update { it.copy(search = MemberSearch(query, Load.Loading)) }
        searching = scope.launch {
            delay(MEMBER_SEARCH_DEBOUNCE_MS)
            val result = try {
                Load.Ready(backend.searchUsersToAdd(communityId, query.trim()))
            } catch (failure: CoreException) {
                Load.Failed(failureText(failure, MembersSettingsText.SEARCH_FAILED))
            }
            state.update { if (it.search.query == query) it.copy(search = MemberSearch(query, result)) else it }
        }
    }

    /** Adds [person]; one add per person at a time. Core reads the members again once the server has them. */
    fun add(person: PersonRow) {
        var started = false
        state.update { current ->
            if (current.rights?.addMembers != true || person.id in current.adding || person.id in current.added) return@update current
            started = true
            current.copy(adding = current.adding + person.id, addError = null)
        }
        if (!started) return
        scope.launch {
            val error = try {
                backend.addMember(communityId, person.id)
                null
            } catch (failure: CoreException) {
                failureText(failure, MembersSettingsText.ADD_FAILED)
            }
            state.update {
                it.copy(
                    adding = it.adding - person.id,
                    added = if (error == null) it.added + person.id else it.added,
                    addError = error,
                )
            }
            if (error == null) readMembers()
        }
    }

    fun dismissError() = state.update { it.copy(addError = null) }

    /** The page left the stack: the next visit starts with an empty search and filter. */
    fun leavePage() {
        searching?.cancel()
        state.update { it.copy(filter = "", search = MemberSearch(), addError = null) }
    }
}

// ----- Settings > Mention groups -------------------------------------------------------------------

/** A group's editor ([groupId] null: a new group) over what the server has. */
data class MentionGroupEditor(
    val groupId: String?,
    /** Null follows the saved name. */
    val name: String? = null,
    /** Null follows the saved members. */
    val selected: Set<String>? = null,
    val query: String = "",
    val tried: Boolean = false,
    val saving: Boolean = false,
    val saveError: String? = null,
    val flagged: Boolean = false,
    val confirmDelete: Boolean = false,
    val deleting: Boolean = false,
    val deleteError: String? = null,
    /** Saved or deleted: its page leaves the stack. */
    val done: Boolean = false,
)

data class MentionGroupsState(
    val rights: CommunityRights? = null,
    val groups: Load<List<MentionGroupItem>> = Load.Loading,
    /** The community's members, whom the editor offers. */
    val people: Load<List<PersonRow>> = Load.Loading,
    val truncated: Boolean = false,
    val editor: MentionGroupEditor? = null,
    /** The editor's group, as core has it (null for a new group). */
    val group: Load<MentionGroupDetail>? = null,
) {
    fun page() = MentionGroupsPageModel(groups = groups, rights = MentionGroupRights.of(rights))

    /**
     * The group is gone for good: the list is in, doesn't have it, and no delete of it from here
     * is on its way (core takes the row out first and puts it back on a refusal).
     */
    fun gone(groupId: String): Boolean {
        val editor = editor?.takeIf { it.groupId == groupId }
        if (editor?.deleting == true) return false
        return (groups as? Load.Ready)?.value?.none { it.id == groupId } == true
    }

    /** The editor's form, for [groupId] (null: a new group). */
    fun form(groupId: String?): Load<MentionGroupForm> {
        val editor = editor?.takeIf { it.groupId == groupId } ?: MentionGroupEditor(groupId)
        val rights = MentionGroupRights.of(this.rights)
        val detail: MentionGroupDetail? = if (groupId == null) {
            null
        } else {
            when (val group = group) {
                is Load.Ready -> group.value.takeIf { it.id == groupId } ?: return Load.Loading
                is Load.Failed -> return group
                else -> return Load.Loading
            }
        }
        val savedName = detail?.name.orEmpty()
        val savedSelected = detail?.members?.mapTo(HashSet()) { it.id }.orEmpty()
        val name = editor.name ?: savedName
        val selected = editor.selected ?: savedSelected
        val canRename = if (groupId == null) rights.create else rights.rename
        val canPick = if (groupId == null) rights.create else rights.members
        val renamed = groupId != null && canRename && name.trim() != savedName
        val repicked = groupId != null && canPick && selected != savedSelected
        val nameError = if (editor.tried) mentionGroupNameError(name) else null
        val people = when (val all = people) {
            is Load.Ready -> Load.Ready(groupCandidates(all.value, detail?.members.orEmpty(), editor.query))
            is Load.Failed -> all
            Load.Loading -> Load.Loading
        }
        val noMembers = (this.people as? Load.Ready)?.value?.isEmpty() == true && detail?.members.isNullOrEmpty()
        return Load.Ready(
            MentionGroupForm(
                groupId = groupId,
                savedName = savedName,
                name = name,
                selected = selected,
                query = editor.query,
                people = people,
                truncated = truncated,
                noMembers = noMembers,
                canRename = canRename,
                canPick = canPick,
                canDelete = groupId != null && rights.delete,
                nameError = if (groupId == null || renamed) nameError else null,
                changes = (if (renamed) 1 else 0) + (if (repicked) 1 else 0),
                saving = editor.saving,
                saveError = editor.saveError,
                flagged = editor.flagged,
                confirmDelete = editor.confirmDelete,
                deleting = editor.deleting,
                deleteError = editor.deleteError,
            ),
        )
    }
}

/**
 * Settings > Mention groups for one community: the list, and one editor's draft over its group.
 * It lives in [CoreStore] while those pages are on the stack, so a rotation keeps a draft and a
 * call on its way. Read now and on core's bursts naming the groups, the community's members or
 * the rights. The server sends no event for groups (#681): core reads them again on its own.
 */
class MentionGroupsStore(
    val communityId: String,
    private val backend: MembersAdminBackend,
    private val scope: CoroutineScope,
) {
    /** A read's snapshot and its store must not interleave with another read's. */
    private val readLock = Any()
    private val state = MutableStateFlow(MentionGroupsState())

    val model: StateFlow<MentionGroupsState> = state

    fun read() {
        synchronized(readLock) {
            readRights()
            readGroups()
            readPeople()
            readGroup()
        }
    }

    private fun readRights() {
        synchronized(readLock) {
            val rights = backend.rights(communityId)
            state.update { it.copy(rights = rights) }
        }
    }

    private fun readGroups() {
        synchronized(readLock) {
            val groups = backend.groups(communityId)
            state.update { it.copy(groups = groups) }
        }
    }

    private fun readPeople() {
        synchronized(readLock) {
            val people = backend.members(communityId)
            val truncated = backend.truncated(communityId)
            state.update { it.copy(people = mapLoad(people) { rows -> rows.map { it.person } }, truncated = truncated) }
        }
    }

    private fun readGroup() {
        synchronized(readLock) {
            val editor = state.value.editor ?: return
            // A delete has core drop the group; reading it again would ask the server for a gone one.
            if (editor.deleting || editor.done) return
            val id = editor.groupId ?: return
            val group = backend.group(id)
            state.update { if (it.editor?.groupId == id) it.copy(group = group) else it }
        }
    }

    fun refresh(views: Set<ViewKey>, requested: Boolean) {
        val all = requested || ViewKey.Session in views
        if (all || ViewKey.InstancePermissions in views || views.any { it is ViewKey.CommunityPermissions && it.communityId == communityId }) readRights()
        if (all || views.any { it is ViewKey.AliasGroups && it.communityId == communityId }) readGroups()
        if (all || views.any { it is ViewKey.Members && it.communityId == communityId }) readPeople()
        val open = state.value.editor?.groupId
        if (open != null && (all || views.any { it is ViewKey.AliasGroup && it.groupId == open })) readGroup()
    }

    // ----- the editor ------------------------------------------------------------------------------

    /** The editor for [groupId] (null: a new group) is on screen: another's draft goes, its own stays. */
    fun openEditor(groupId: String?) {
        var opened = false
        state.update {
            if (it.editor != null && it.editor.groupId == groupId && !it.editor.done) {
                it
            } else {
                opened = true
                it.copy(editor = MentionGroupEditor(groupId), group = null)
            }
        }
        if (opened) readGroup()
    }

    /** No editor for the groups in [keep] (null: a new one) is on the stack any more: its draft goes. */
    fun forgetEditor(keep: Set<String?>) = state.update { current ->
        val editor = current.editor
        if (editor != null && editor.groupId !in keep && !editor.saving && !editor.deleting) current.copy(editor = null, group = null) else current
    }

    /**
     * [change] to the editor on screen, while it is still [groupId]'s: a call's late answer never
     * replaces another group's draft, and a stale action never opens one.
     */
    private fun edit(groupId: String?, change: (MentionGroupEditor) -> MentionGroupEditor) = state.update { current ->
        val editor = current.editor?.takeIf { it.groupId == groupId } ?: return@update current
        current.copy(editor = change(editor))
    }

    fun setName(groupId: String?, name: String) = edit(groupId) { if (it.saving) it else it.copy(name = name, saveError = null, flagged = false) }

    fun setQuery(groupId: String?, query: String) = edit(groupId) { it.copy(query = query) }

    private fun selectedNow(groupId: String?): Set<String> {
        val form = (state.value.form(groupId) as? Load.Ready)?.value ?: return emptySet()
        return form.selected
    }

    fun toggle(groupId: String?, userId: String) {
        val form = (state.value.form(groupId) as? Load.Ready)?.value ?: return
        if (!form.canPick || form.saving) return
        val now = selectedNow(groupId)
        val next = if (userId in now) now - userId else now + userId
        edit(groupId) { it.copy(selected = next, saveError = null, flagged = false) }
    }

    /** Select all ([on]) or none of the people the editor shows now. */
    fun selectAll(groupId: String?, on: Boolean) {
        val form = (state.value.form(groupId) as? Load.Ready)?.value ?: return
        if (!form.canPick || form.saving) return
        val shown = (form.people as? Load.Ready)?.value?.mapTo(HashSet()) { it.id } ?: return
        val next = if (on) form.selected + shown else form.selected - shown
        edit(groupId) { it.copy(selected = next, saveError = null, flagged = false) }
    }

    fun reset(groupId: String?) = edit(groupId) { if (it.saving) it else MentionGroupEditor(groupId, query = it.query) }

    /** Back with unsaved changes: the bar says so. */
    fun flag(groupId: String?) = edit(groupId) { it.copy(flagged = true) }

    /**
     * Create group, or Save: a new group with its name and members; an edited one's rename (when
     * changed and allowed), then its members (likewise). The editor stays busy until the server
     * has answered each, and closes once all are in; a refusal keeps the draft with the server's words.
     */
    fun save(groupId: String?) {
        val form = (state.value.form(groupId) as? Load.Ready)?.value ?: return
        if (form.saving) return
        val error = mentionGroupNameError(form.name)
        val renamed = groupId != null && form.canRename && form.name.trim() != form.savedName
        // A name typed before the rename right went: it can't be sent, and the save must say so.
        val lostRename = groupId != null && !form.canRename && form.name.trim() != form.savedName
        val selection = form.selected.toList()
        val repick = groupId != null && form.canPick && form.changes > (if (renamed) 1 else 0)
        if (groupId == null) {
            if (!form.canRename) return
            if (error != null) {
                edit(null) { it.copy(tried = true) }
                return
            }
        } else {
            if (renamed && error != null) {
                edit(groupId) { it.copy(tried = true) }
                return
            }
            if (!renamed && !repick) return
        }
        edit(groupId) { it.copy(tried = true, saving = true, saveError = null, flagged = false) }
        scope.launch {
            val failure = try {
                if (groupId == null) {
                    backend.createGroup(communityId, form.name.trim(), selection)
                } else {
                    if (renamed) {
                        backend.renameGroup(groupId, form.name.trim())
                        // In: a retry after a later refusal doesn't rename again.
                        readGroup()
                        edit(groupId) { it.copy(name = null) }
                    }
                    if (repick) backend.setGroupMembers(groupId, selection)
                }
                null
            } catch (failure: CoreException) {
                failureText(failure, if (groupId == null) MentionGroupText.CREATE_FAILED else MentionGroupText.SAVE_FAILED)
            }
            readGroups()
            if (groupId != null) readGroup()
            edit(groupId) {
                when {
                    failure != null -> it.copy(saving = false, saveError = failure)
                    // The members are in; the name stays unsaved, and the form says why.
                    lostRename -> it.copy(name = null, saving = false, saveError = MentionGroupText.NO_LONGER_RENAME)
                    else -> it.copy(saving = false, done = true)
                }
            }
        }
    }

    fun askDelete(groupId: String) = edit(groupId) { if (it.deleting || it.saving) it else it.copy(confirmDelete = true, deleteError = null) }

    fun cancelDelete(groupId: String) = edit(groupId) { if (it.deleting) it else it.copy(confirmDelete = false, deleteError = null) }

    /**
     * Deletes the group: core takes it out of the list at once and puts it back if the server
     * refuses. The question stays, busy, until the answer: gone, the editor closes; refused, the
     * question shows the server's words.
     */
    fun confirmDelete(groupId: String) {
        var started = false
        edit(groupId) {
            if (it.deleting || !it.confirmDelete) {
                it
            } else {
                started = true
                it.copy(deleting = true, deleteError = null)
            }
        }
        if (!started) return
        scope.launch {
            val failure = try {
                backend.deleteGroup(groupId)
                null
            } catch (failure: CoreException) {
                failureText(failure, MentionGroupText.DELETE_FAILED)
            }
            readGroups()
            edit(groupId) {
                if (failure == null) it.copy(deleting = false, confirmDelete = false, done = true) else it.copy(deleting = false, deleteError = failure)
            }
        }
    }

    /** The editor's page has acted on [MentionGroupEditor.done] (it left the stack). */
    fun closed(groupId: String?) = state.update { if (it.editor?.groupId == groupId && it.editor?.done == true) it.copy(editor = null, group = null) else it }
}

private inline fun <T, R> mapLoad(load: Load<T>, map: (T) -> R): Load<R> = when (load) {
    is Load.Ready -> Load.Ready(map(load.value))
    is Load.Failed -> load
    Load.Loading -> Load.Loading
}
