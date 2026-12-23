// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.screens.CommunityRights
import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.PermissionGroupItem
import app.semaphorechat.android.screens.RoleBlock
import app.semaphorechat.android.screens.RoleChange
import app.semaphorechat.android.screens.RoleChanges
import app.semaphorechat.android.screens.RoleDraft
import app.semaphorechat.android.screens.RoleEditForm
import app.semaphorechat.android.screens.RoleItem
import app.semaphorechat.android.screens.RoleText
import app.semaphorechat.android.screens.RolesInfo
import app.semaphorechat.android.screens.RolesPageModel
import app.semaphorechat.android.screens.StoredDisplay
import app.semaphorechat.android.screens.errorText
import app.semaphorechat.android.screens.movedRoleOrder
import app.semaphorechat.android.screens.permissionGroups
import app.semaphorechat.android.screens.roleBlockReason
import app.semaphorechat.android.screens.roleChanges
import app.semaphorechat.android.screens.roleNameError
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import uniffi.semaphore.CoreException
import uniffi.semaphore.LoadState
import uniffi.semaphore.ColourChange
import uniffi.semaphore.RolePatch
import uniffi.semaphore.RoleRow
import uniffi.semaphore.RolesView
import uniffi.semaphore.SemaphoreCoreInterface
import uniffi.semaphore.ViewKey
import uniffi.semaphore.RoleBlock as CoreRoleBlock
import uniffi.semaphore.RoleDraft as CoreRoleDraft

/** The calls Settings > Roles makes on core; a fake in the unit tests. */
interface RolesBackend {
    /** The user's rights in the community, or null until core knows them. */
    fun rights(communityId: String): CommunityRights?
    fun roles(communityId: String): RolesRead
    fun catalog(): List<PermissionGroupItem>
    /** The new role's id. */
    suspend fun createRole(communityId: String, name: String, actions: List<String>, colour: String? = null, hoist: Boolean = false): String
    /**
     * Null fields aren't sent. [baseActions] are those the editor opened with, sent with [actions].
     * True when the server kept changes another admin made meanwhile. [display] is the colour and
     * grouping; a save refused because they changed meanwhile is `CoreException.RoleChanged`.
     */
    suspend fun updateRole(
        communityId: String,
        roleId: String,
        name: String?,
        actions: List<String>?,
        baseActions: List<String>?,
        display: DisplayChanges = DisplayChanges(),
    ): Boolean
    suspend fun deleteRole(communityId: String, roleId: String)
    /** Every role but Member, highest first. */
    suspend fun reorderRoles(communityId: String, roleIds: List<String>)
    suspend fun resetDefaultRoles(communityId: String)
}

/** [RolesBackend] over core. */
class CoreRoles(private val core: SemaphoreCoreInterface) : RolesBackend {
    override fun rights(communityId: String) = communityRights(core.communityPermissions(communityId))
    override fun roles(communityId: String) = core.roles(communityId).let { RolesRead(rolesInfo(it), rolesFailure(it)) }
    override fun catalog() = core.permissionCatalog().map { PermissionGroupItem(it.id, it.actions) }
    override suspend fun createRole(communityId: String, name: String, actions: List<String>, colour: String?, hoist: Boolean) =
        core.createRole(communityId, CoreRoleDraft(name, actions, colour = colour, hoist = hoist))
    override suspend fun updateRole(
        communityId: String,
        roleId: String,
        name: String?,
        actions: List<String>?,
        baseActions: List<String>?,
        display: DisplayChanges,
    ) = core.updateRole(
        communityId,
        roleId,
        RolePatch(
            name,
            actions,
            baseActions,
            colour = colourChange(display.colourChanged, display.colour),
            baseColour = colourChange(display.colourChanged, display.baseColour),
            hoist = display.hoist,
            baseHoist = display.baseHoist,
        ),
    )
    override suspend fun deleteRole(communityId: String, roleId: String) = core.deleteRole(communityId, roleId)
    override suspend fun reorderRoles(communityId: String, roleIds: List<String>) = core.reorderRoles(communityId, roleIds)
    override suspend fun resetDefaultRoles(communityId: String) = core.resetDefaultRoles(communityId)
}

/** The colour and grouping a save sends, with what the editor opened with. Nothing changed: nothing sent. */
data class DisplayChanges(
    val colourChanged: Boolean = false,
    val colour: String? = null,
    val baseColour: String? = null,
    val hoist: Boolean? = null,
    val baseHoist: Boolean? = null,
)

private fun colourChange(changed: Boolean, colour: String?): ColourChange = when {
    !changed -> ColourChange.Keep
    colour == null -> ColourChange.Clear
    else -> ColourChange.Set(colour)
}

/**
 * A read of core's roles: the list as shown, and core's last read failing ([failure], its words)
 * even when the list still shows what came before (a change waiting on that read must end).
 */
data class RolesRead(val list: Load<RolesInfo>, val failure: String? = null)

/** Core's failed read of the roles, in words, or null. */
fun rolesFailure(view: RolesView): String? = (view.state as? LoadState.Failed)?.error?.let { errorText(it.code, it.message) }

/** Core's roles as the settings name them: what is known is shown, a failure only with nothing. */
fun rolesInfo(view: RolesView): Load<RolesInfo> {
    val info = RolesInfo(
        roles = view.roles.map(::roleItem),
        grantable = view.grantable.toSet(),
        canCreate = view.canCreate,
        canReorder = view.canReorder,
        canResetDefaults = view.canResetDefaults,
    )
    return when (val state = view.state) {
        is LoadState.Failed -> if (view.roles.isEmpty()) Load.Failed(errorText(state.error.code, state.error.message)) else Load.Ready(info)
        LoadState.Loading -> if (view.roles.isEmpty()) Load.Loading else Load.Ready(info)
        LoadState.Ready -> Load.Ready(info)
    }
}

fun roleItem(row: RoleRow) = RoleItem(
    id = row.id,
    name = row.name,
    actions = row.actions,
    isDefault = row.isDefault,
    fixed = row.fixed,
    editable = row.editable,
    deletable = row.deletable,
    canMoveUp = row.canMoveUp,
    canMoveDown = row.canMoveDown,
    editBlocked = row.editBlocked?.let(::roleBlock),
    deleteBlocked = row.deleteBlocked?.let(::roleBlock),
    assignable = row.assignable,
    assignBlocked = row.assignBlocked?.let(::roleBlock),
    colour = row.colour,
    hoist = row.hoist,
)

private fun roleBlock(block: CoreRoleBlock) = when (block) {
    CoreRoleBlock.MISSING -> RoleBlock.Missing
    CoreRoleBlock.RANK -> RoleBlock.Rank
    CoreRoleBlock.HOLDS_UNGRANTABLE -> RoleBlock.HoldsUngrantable
    CoreRoleBlock.DEFAULT_ROLE -> RoleBlock.DefaultRole
}

/** The role editor's state: [roleId] null makes a new role; [draft] null follows the saved role. */
data class RoleEditState(
    val roleId: String?,
    val draft: RoleDraft? = null,
    /** The role as it was when [draft] was started: what a save's changes are counted from. */
    val base: RoleDraft? = null,
    /** Save was pressed: the name's and the permissions' problems show from then on. */
    val tried: Boolean = false,
    /**
     * The save is on its way, or the server took it and core's list doesn't show it yet (core
     * reads the roles again after a change): the draft stays and the bar spins until it does.
     */
    val saving: Boolean = false,
    val landing: Boolean = false,
    /** The role as it was when the save went: a sent field moving from it is someone else's version. */
    val before: RoleItem? = null,
    /**
     * What the server took and core's list hasn't shown yet: the wait ends when these fields show,
     * whatever else changed. Kept after the wait gave up, so a later read still says it saved.
     */
    val sent: RoleChanges? = null,
    val saveError: String? = null,
    /**
     * A save was refused because the role's colour or grouping changed meanwhile: [base] is what
     * is saved now, and the draft holds the user's own changes over it.
     */
    val stale: Boolean = false,
    /** The hex field holds something that is not a colour. */
    val colourInvalid: Boolean = false,
    /** Counts Reset, so the hex field drops what was typed. */
    val resets: Int = 0,
    val flagged: Boolean = false,
    val notice: String? = null,
    val confirmDelete: Boolean = false,
    val deleting: Boolean = false,
    val deleteError: String? = null,
    /** Create role made this role: its page closes (the host's). */
    val created: String? = null,
)

/** A move the server took, until core's list shows it: [from] the order before, [to] the order sent. */
data class RoleMove(val roleId: String, val from: List<String>, val to: List<String>, val answered: Boolean = false)

/** What the store holds: everything Settings > Roles and the role editor show. */
data class RolesAdminState(
    val rights: CommunityRights? = null,
    /** Core's list, as read (deleted roles still in it until core reads it again). */
    val listed: Load<RolesInfo> = Load.Loading,
    val catalog: List<PermissionGroupItem> = emptyList(),
    val open: String? = null,
    val move: RoleMove? = null,
    val moveError: String? = null,
    /** The role whose deletion is being asked about, held as it was asked: the question stays until the answer. */
    val confirmDelete: RoleItem? = null,
    val deleting: Boolean = false,
    val deleteError: String? = null,
    val confirmReset: Boolean = false,
    val resetting: Boolean = false,
    val resetError: String? = null,
    val edit: RoleEditState? = null,
    /** Roles the server deleted that core's list still has (it reads them again after): hidden. */
    val deleted: Set<String> = emptySet(),
) {
    /** The list as shown: without the roles just deleted. */
    val roles: Load<RolesInfo>
        get() = when (val list = listed) {
            is Load.Ready -> if (deleted.isEmpty()) list else Load.Ready(list.value.copy(roles = list.value.roles.filterNot { it.id in deleted }))
            else -> list
        }

    private val info: RolesInfo? get() = (roles as? Load.Ready)?.value

    fun role(id: String?): RoleItem? = info?.role(id)

    /** [id] is gone for good: the list is known and doesn't have it. */
    fun gone(id: String): Boolean = roles is Load.Ready && role(id) == null

    /** Settings > Roles. */
    fun page() = RolesPageModel(
        roles = roles,
        open = open,
        moving = move?.roleId,
        moveError = moveError,
        confirmDelete = confirmDelete,
        deleting = deleting,
        deleteError = deleteError,
        confirmReset = confirmReset,
        resetting = resetting,
        resetError = resetError,
    )

    /** The editor for [roleId] (null: Create role): Loading while the list is, or once the role is gone (its page closes). */
    fun editForm(roleId: String?): Load<RoleEditForm> {
        (roles as? Load.Failed)?.let { return it }
        val info = info ?: return Load.Loading
        val role = roleId?.let { info.role(it) ?: return Load.Loading }
        val edit = edit?.takeIf { it.roleId == roleId } ?: RoleEditState(roleId)
        val draft = edit.draft ?: role?.let(RoleDraft::of) ?: RoleDraft()
        val others = info.roles.filter { it.id != roleId }.map { it.name }
        val base = edit.base?.takeIf { edit.draft != null }
        val changes = role?.let { roleChanges(it, draft, base ?: RoleDraft.of(it)).count } ?: 0
        val rights = rights ?: CommunityRights()
        val readOnly = when {
            role == null -> null
            !role.editable -> roleBlockReason(role.editBlocked, RoleChange.Edit)
            else -> null
        }
        val deleteBlocked = role?.takeIf { !it.deletable && it.deleteBlocked != null && it.deleteBlocked != RoleBlock.Missing }
            ?.let { roleBlockReason(it.deleteBlocked, RoleChange.Delete) }
        return Load.Ready(
            RoleEditForm(
                role = role,
                draft = draft,
                groups = permissionGroups(catalog, draft.actions),
                grantable = info.grantable,
                readOnly = readOnly,
                nameError = if (edit.tried && role?.isDefault != true) roleNameError(draft.name, others) else null,
                actionsError = if (edit.tried && draft.actions.isEmpty()) RoleText.NO_ACTIONS else null,
                // Member has neither, and an older server would drop both without saying so.
                showDisplay = if (role == null) info.roles.any { it.hoist != null } else !role.fixed && role.hoist != null,
                colourInvalid = edit.colourInvalid,
                resets = edit.resets,
                stale = (edit.base?.takeIf { edit.draft != null && edit.stale })?.let { StoredDisplay(it.colour, it.hoist) },
                changes = changes,
                saving = edit.saving || edit.landing,
                saveError = edit.saveError,
                flagged = edit.flagged,
                notice = edit.notice,
                canDelete = role?.deletable == true && rights.deleteRole,
                deleteBlocked = deleteBlocked,
                confirmDelete = edit.confirmDelete,
                deleting = edit.deleting,
                deleteError = edit.deleteError,
            ),
        )
    }
}

/** How long an accepted save waits for core's list to show it before the editor takes input again. */
private const val LANDING_LIMIT_MS = 10_000L

/**
 * One community's roles as their settings manage them (the web's `RoleManagement` and
 * `RoleEditor`): the list, its row actions (move, delete), Reset default roles, and the editor's
 * draft (Create role too). It lives in [CoreStore] while a Roles page or a role's editor of the
 * community is on the stack, so a rotation keeps a draft, an open sheet and a call on its way.
 * Read now and on core's bursts that name the community's roles or permissions ([refresh]).
 *
 * Core changes nothing before the server answers, and reads the roles again after: so every
 * question stays, busy, until the answer, and a change the server took keeps its spinner (a move)
 * or its draft (a save), or stays hidden (a delete), until core's list shows it.
 */
class CommunityRolesStore(
    val communityId: String,
    private val backend: RolesBackend,
    private val scope: CoroutineScope,
) {
    /** A read's snapshot and its store must not interleave with another read's. */
    private val readLock = Any()
    private val state = MutableStateFlow(RolesAdminState())

    val model: StateFlow<RolesAdminState> = state

    fun read() {
        synchronized(readLock) {
            val rights = backend.rights(communityId)
            val read = backend.roles(communityId)
            val catalog = state.value.catalog.ifEmpty { backend.catalog() }
            state.update { current -> landed(current.copy(rights = rights, listed = read.list, catalog = catalog), read.failure) }
        }
    }

    /**
     * What core's list now shows lets go of: the moved order, the saved draft, the deleted roles.
     * A change the server took waits for core's list to change from what it was; core failing to
     * read the roles ([failure]) ends the wait too, with that failure.
     */
    private fun landed(current: RolesAdminState, failure: String?): RolesAdminState {
        val list = (current.listed as? Load.Ready)?.value
        if (list == null) {
            if (failure == null) return current
            return current.copy(
                move = current.move?.takeUnless { it.answered },
                moveError = if (current.move?.answered == true) RoleText.recheckFailed(failure) else current.moveError,
                edit = current.edit?.let { if (it.landing) it.copy(landing = false, saveError = RoleText.recheckFailed(failure)) else it },
            )
        }
        val order = list.roles.filterNot { it.fixed }.map { it.id }
        var moveError = current.moveError
        val move = current.move?.let { move ->
            when {
                !move.answered -> move
                order == move.to || order != move.from -> null
                failure != null -> null.also { moveError = RoleText.recheckFailed(failure) }
                else -> move
            }
        }
        val ids = list.roles.mapTo(HashSet()) { it.id }
        val edit = current.edit?.let { edit ->
            val role = edit.roleId?.let { id -> list.role(id) }
            val draft = edit.draft
            val before = edit.before
            val sent = edit.sent
            fun saved() = edit.copy(
                landing = false, before = null, sent = null, draft = null, base = null, tried = false,
                saveError = null, notice = RoleText.SAVED,
            )
            when {
                !edit.landing -> when {
                    !edit.saving && role != null && sent != null && sent.shownBy(role) -> saved()
                    // Back to what it started from: nothing is unsaved, and it follows the role again.
                    !edit.saving && draft != null && draft == edit.base -> edit.copy(draft = null, base = null, stale = false)
                    else -> edit
                }
                role == null || draft == null || sent == null || sent.shownBy(role) -> saved()
                // Someone else's version of what was sent landed: the draft stays, unsaved, to check
                // and save again; what the user left alone follows the list.
                before != null && sent.overtakenBy(role, before) ->
                    edit.following(role).copy(landing = false, before = null, sent = null, saveError = RoleText.CHANGED_WHILE_SAVING)
                failure != null -> edit.copy(landing = false, before = null, saveError = RoleText.recheckFailed(failure))
                else -> edit
            }
        }
        return current.copy(move = move, moveError = moveError, edit = edit, deleted = current.deleted.filterTo(HashSet()) { it in ids })
    }

    /** Whether [role] has every field this save sent. */
    private fun RoleChanges.shownBy(role: RoleItem) = (name == null || role.name == name) &&
        (actions.let { it == null || role.actions.toSet() == it.toSet() }) &&
        (!colourChanged || role.colour.equals(colour, ignoreCase = true)) &&
        (hoist == null || (role.hoist == true) == hoist)

    /** Whether a field this save sent moved from [before] to something that wasn't sent. */
    private fun RoleChanges.overtakenBy(role: RoleItem, before: RoleItem) =
        (name != null && role.name != before.name && role.name != name) ||
            actions.let { sent -> sent != null && role.actions.toSet().let { it != before.actions.toSet() && it != sent.toSet() } } ||
            (colourChanged && role.colour != before.colour && !role.colour.equals(colour, ignoreCase = true)) ||
            (hoist != null && role.hoist != before.hoist && (role.hoist == true) != hoist)

    /** The draft and its base with every field the user left alone as [role] now has it. */
    private fun RoleEditState.following(role: RoleItem): RoleEditState {
        val draft = draft ?: return this
        val base = base ?: return this
        val now = RoleDraft.of(role)
        fun <T> pick(field: (RoleDraft) -> T) = if (field(draft) == field(base)) field(now) to field(now) else field(draft) to field(base)
        val (name, baseName) = pick { it.name }
        val (actions, baseActions) = pick { it.actions }
        val (colour, baseColour) = pick { it.colour }
        val (hoist, baseHoist) = pick { it.hoist }
        return copy(draft = RoleDraft(name, actions, colour, hoist), base = RoleDraft(baseName, baseActions, baseColour, baseHoist))
    }

    /** The server took [sent] and the list still doesn't show it: read once more, then stop waiting. */
    private fun giveUp(roleId: String, sent: RoleChanges) {
        fun waiting() = state.value.edit?.let { it.roleId == roleId && it.landing && it.sent === sent } == true
        if (!waiting()) return
        read()
        state.update { current ->
            val edit = current.edit?.takeIf { it.roleId == roleId && it.landing && it.sent === sent } ?: return@update current
            current.copy(edit = edit.copy(landing = false, before = null, saveError = RoleText.NOT_SHOWN))
        }
    }

    /** Core's burst named [views] ([requested]: a refresh asks for everything). */
    fun refresh(views: Set<ViewKey>, requested: Boolean) {
        val mine = views.any {
            (it is ViewKey.Roles && it.communityId == communityId) ||
                (it is ViewKey.CommunityPermissions && it.communityId == communityId)
        }
        if (requested || mine || ViewKey.Session in views || ViewKey.InstancePermissions in views) read()
    }

    /** Settings > Roles left the stack: its sheet, questions and errors go, so the next visit starts clean. */
    fun leavePage() = state.update {
        it.copy(
            open = null,
            moveError = null,
            confirmDelete = if (it.deleting) it.confirmDelete else null,
            deleteError = null,
            confirmReset = it.resetting,
            resetError = null,
        )
    }

    // ----- the list's rows -------------------------------------------------------------------------

    fun openRow(roleId: String?) = state.update { it.copy(open = roleId, moveError = null) }

    /** One place up or down; one move at a time, and the next only once the list shows this one. */
    fun move(roleId: String, up: Boolean) {
        var started: RoleMove? = null
        state.update { current ->
            if (current.move != null) return@update current
            val roles = (current.roles as? Load.Ready)?.value?.roles ?: return@update current
            val to = movedRoleOrder(roles, roleId, up) ?: return@update current
            val move = RoleMove(roleId, roles.filterNot { it.fixed }.map { it.id }, to)
            started = move
            current.copy(move = move, moveError = null)
        }
        val move = started ?: return
        val name = state.value.role(roleId)?.name ?: "the role"
        scope.launch {
            val error = try {
                backend.reorderRoles(communityId, move.to)
                null
            } catch (failure: CoreException) {
                failureText(failure, RoleText.moveFailed(name))
            }
            state.update { current ->
                if (current.move != move) return@update current
                if (error != null) current.copy(move = null, moveError = error) else current.copy(move = move.copy(answered = true))
            }
            read()
        }
    }

    /** Asks about deleting [roleId]; nothing while another delete is on its way. */
    fun askDelete(roleId: String) = state.update { current ->
        val role = current.role(roleId)
        if (current.deleting || role == null) current else current.copy(confirmDelete = role, deleteError = null)
    }

    fun cancelDelete() = state.update { if (it.deleting) it else it.copy(confirmDelete = null, deleteError = null) }

    fun confirmDelete() {
        var target: RoleItem? = null
        state.update { current ->
            val role = current.confirmDelete
            if (current.deleting || role == null) return@update current
            target = role
            current.copy(deleting = true, deleteError = null)
        }
        val role = target ?: return
        scope.launch {
            val error = delete(role.id, role.name)
            state.update {
                if (error == null) it.copy(deleting = false, confirmDelete = null) else it.copy(deleting = false, deleteError = error)
            }
        }
    }

    /** Deletes [roleId]: the server's refusal in its words, or null (and the role is hidden until core's list drops it). */
    private suspend fun delete(roleId: String, name: String): String? {
        val error = try {
            backend.deleteRole(communityId, roleId)
            null
        } catch (failure: CoreException) {
            failureText(failure, RoleText.DELETE_FAILED)
        }
        if (error == null) state.update { it.copy(deleted = it.deleted + roleId, open = if (it.open == roleId) null else it.open) }
        read()
        return error
    }

    fun askReset() = state.update { if (it.resetting) it else it.copy(confirmReset = true, resetError = null) }

    fun cancelReset() = state.update { if (it.resetting) it else it.copy(confirmReset = false, resetError = null) }

    fun confirmReset() {
        var started = false
        state.update { current ->
            if (current.resetting || !current.confirmReset) return@update current
            started = true
            current.copy(resetting = true, resetError = null)
        }
        if (!started) return
        scope.launch {
            val error = try {
                backend.resetDefaultRoles(communityId)
                null
            } catch (failure: CoreException) {
                failureText(failure, RoleText.RESET_FAILED)
            }
            state.update {
                if (error == null) it.copy(resetting = false, confirmReset = false) else it.copy(resetting = false, resetError = error)
            }
            read()
        }
    }

    // ----- the editor ------------------------------------------------------------------------------

    /** The editor for [roleId] (null: Create role) is on screen: a draft for another role goes, its own stays. */
    fun openEditor(roleId: String?) = state.update {
        if (it.edit?.roleId == roleId && it.edit?.created == null) it else it.copy(edit = RoleEditState(roleId))
    }

    /** No editor for a role in [keep] is on the stack any more (null: Create role): its draft goes. */
    fun forgetEditor(keep: Set<String?>) = state.update { current ->
        val edit = current.edit
        if (edit != null && edit.roleId !in keep && !edit.saving && !edit.deleting) current.copy(edit = null) else current
    }

    /**
     * Changes the editor's state for [roleId]. One that isn't there (dropped by a stack change racing
     * the page's opening) starts afresh, so the fields never stop taking input.
     */
    private fun edit(roleId: String?, change: (RoleEditState, RoleDraft) -> RoleEditState) = editWith(roleId) { _, _, edit, draft -> change(edit, draft) }

    /** As [edit], with the state and the saved role (null: Create role) to decide by. */
    private fun editWith(roleId: String?, change: (RolesAdminState, RoleItem?, RoleEditState, RoleDraft) -> RoleEditState) = state.update { current ->
        val saved = roleId?.let { current.role(it) ?: return@update current }
        val edit = current.edit?.takeIf { it.roleId == roleId } ?: RoleEditState(roleId)
        val next = change(current, saved, edit, edit.draft ?: saved?.let(RoleDraft::of) ?: RoleDraft())
        // A first change to an existing role: keep what it was made to.
        current.copy(edit = if (edit.draft == null && next.draft != null) next.copy(base = saved?.let(RoleDraft::of)) else next)
    }

    private fun RoleEditState.edited(draft: RoleDraft) =
        if (saving || landing) this else copy(draft = draft, sent = null, saveError = null, flagged = false, notice = null)

    /** A default role's name never changes (the server refuses it); nor does a role's the user can't edit. */
    fun setName(roleId: String?, name: String) = editWith(roleId) { _, saved, edit, draft ->
        if (saved != null && (saved.isDefault || !saved.editable)) edit else edit.edited(draft.copy(name = name))
    }

    /** Only an action the user may grant turns on or off, on a role they may edit. */
    fun setAction(roleId: String?, action: String, on: Boolean) = editWith(roleId) { current, saved, edit, draft ->
        val grantable = (current.roles as? Load.Ready)?.value?.grantable.orEmpty()
        if (saved != null && !saved.editable) edit else edit.edited(draft.toggle(action, on, grantable))
    }

    fun setColour(roleId: String?, colour: String?) = editWith(roleId) { _, saved, edit, draft ->
        if (saved != null && !saved.editable) edit else edit.edited(draft.copy(colour = colour))
    }

    fun setHoist(roleId: String?, hoist: Boolean) = editWith(roleId) { _, saved, edit, draft ->
        if (saved != null && !saved.editable) edit else edit.edited(draft.copy(hoist = hoist))
    }

    fun setColourInvalid(roleId: String?, invalid: Boolean) = edit(roleId) { edit, _ -> edit.copy(colourInvalid = invalid) }

    /** After a refused save: the user's colour and grouping give way to what is saved now. */
    fun useTheirs(roleId: String?) = edit(roleId) { edit, draft ->
        val base = edit.base
        if (base == null || edit.saving || edit.landing) {
            edit
        } else {
            edit.copy(draft = draft.copy(colour = base.colour, hoist = base.hoist), stale = false, sent = null, saveError = null)
        }
    }

    fun resetEdits(roleId: String?) = edit(roleId) { edit, _ ->
        if (edit.saving || edit.landing) edit else edit.copy(draft = null, base = null, tried = false, sent = null, saveError = null, flagged = false, stale = false, resets = edit.resets + 1)
    }

    /** Back with unsaved changes: the bar says so, and the page stays. */
    fun flag(roleId: String?) = edit(roleId) { edit, _ -> edit.copy(flagged = true) }

    /** Save: Create role makes it; an edit sends what changed in one `update_role`. */
    fun save(roleId: String?) {
        var send: RoleDraft? = null
        var patch: RoleChanges? = null
        var baseActions: List<String>? = null
        var display = DisplayChanges()
        var sentBase: RoleDraft? = null
        state.update { current ->
            val edit = current.edit?.takeIf { it.roleId == roleId } ?: return@update current
            if (edit.saving || edit.landing) return@update current
            val info = (current.roles as? Load.Ready)?.value ?: return@update current
            val saved = roleId?.let { info.role(it) ?: return@update current }
            val draft = edit.draft ?: return@update current
            val others = info.roles.filter { it.id != roleId }.map { it.name }
            val nameOk = saved?.isDefault == true || roleNameError(draft.name, others) == null
            if (!nameOk || draft.actions.isEmpty() || edit.colourInvalid) return@update current.copy(edit = edit.copy(tried = true, flagged = false))
            if (saved != null) {
                val base = edit.base ?: RoleDraft.of(saved)
                val changes = roleChanges(saved, draft, base)
                if (changes.count == 0) return@update current
                patch = changes
                baseActions = changes.actions?.let { base.actions.sorted() }
                display = DisplayChanges(
                    colourChanged = changes.colourChanged,
                    colour = changes.colour,
                    baseColour = base.colour,
                    hoist = changes.hoist,
                    baseHoist = changes.hoist?.let { base.hoist },
                )
                sentBase = base
            }
            send = draft
            current.copy(edit = edit.copy(tried = true, saving = true, saveError = null, stale = false, flagged = false, before = saved, sent = null))
        }
        val draft = send ?: return
        scope.launch {
            var created: String? = null
            var merged = false
            var changed: CoreException.RoleChanged? = null
            val error = try {
                if (roleId == null) {
                    created = backend.createRole(communityId, draft.name.trim(), draft.actions.sorted(), draft.colour, draft.hoist)
                } else {
                    val (name, actions) = patch!!
                    merged = backend.updateRole(communityId, roleId, name, actions, baseActions, display)
                }
                null
            } catch (failure: CoreException) {
                changed = failure as? CoreException.RoleChanged
                failureText(failure, if (roleId == null) RoleText.CREATE_FAILED else RoleText.SAVE_FAILED)
            }
            state.update { current ->
                val edit = current.edit?.takeIf { it.roleId == roleId } ?: return@update current
                current.copy(
                    edit = when {
                        error != null -> overStored(edit, sentBase, changed)
                            ?: edit.copy(saving = false, saveError = error)
                        roleId == null -> edit.copy(saving = false, created = created)
                        // The role isn't what was sent: nothing to wait for, the list's version shows.
                        merged -> edit.copy(saving = false, draft = null, base = null, tried = false, notice = RoleText.MERGED)
                        else -> edit.copy(saving = false, landing = true, sent = patch)
                    },
                )
            }
            read()
            val sent = patch
            if (roleId != null && sent != null) {
                delay(LANDING_LIMIT_MS)
                giveUp(roleId, sent)
            }
        }
    }

    /**
     * The editor after a save refused because the colour or grouping changed meanwhile: what is
     * saved now becomes the base, the user's own changes stay, and what they left alone follows.
     * Null when neither moved from [base]: the refusal is about something else.
     */
    private fun overStored(edit: RoleEditState, base: RoleDraft?, refusal: CoreException.RoleChanged?): RoleEditState? {
        val draft = edit.draft
        if (refusal == null || base == null || draft == null) return null
        val colour = refusal.colour
        val hoist = refusal.hoist ?: base.hoist
        if (colour == base.colour && hoist == base.hoist) return null
        return edit.copy(
            saving = false,
            before = null,
            stale = true,
            base = base.copy(colour = colour, hoist = hoist),
            draft = draft.copy(
                colour = if (draft.colour == base.colour) colour else draft.colour,
                hoist = if (draft.hoist == base.hoist) hoist else draft.hoist,
            ),
        )
    }

    fun askDeleteEdited(roleId: String) = edit(roleId) { edit, _ -> edit.copy(confirmDelete = true, deleteError = null) }

    fun cancelDeleteEdited(roleId: String) = edit(roleId) { edit, _ ->
        if (edit.deleting) edit else edit.copy(confirmDelete = false, deleteError = null)
    }

    /** Deletes the edited role; once it's hidden from the list its page closes (the host's). */
    fun confirmDeleteEdited(roleId: String) {
        var name: String? = null
        state.update { current ->
            val edit = current.edit?.takeIf { it.roleId == roleId } ?: return@update current
            val role = current.role(roleId) ?: return@update current
            if (edit.deleting || !edit.confirmDelete) return@update current
            name = role.name
            current.copy(edit = edit.copy(deleting = true, deleteError = null))
        }
        val roleName = name ?: return
        scope.launch {
            val error = delete(roleId, roleName)
            state.update { current ->
                val edit = current.edit?.takeIf { it.roleId == roleId } ?: return@update current
                current.copy(edit = if (error == null) edit.copy(deleting = false, confirmDelete = false) else edit.copy(deleting = false, deleteError = error))
            }
        }
    }

    /** The opener has closed Create role's page for [created]. */
    fun consumeCreated(created: String) = state.update { current ->
        if (current.edit?.created == created) current.copy(edit = null) else current
    }
}

