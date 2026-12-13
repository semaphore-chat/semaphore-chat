// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.screens.Blocked
import app.semaphorechat.android.screens.CommunityRights
import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.MemberRoleRow
import app.semaphorechat.android.screens.MemberRolesInfo
import app.semaphorechat.android.screens.MemberRolesModel
import app.semaphorechat.android.screens.PersonRow
import app.semaphorechat.android.screens.RoleAssignText
import app.semaphorechat.android.screens.RoleBlock
import app.semaphorechat.android.screens.RoleChange
import app.semaphorechat.android.screens.RoleHolderRow
import app.semaphorechat.android.screens.RoleMembersModel
import app.semaphorechat.android.screens.RolesInfo
import app.semaphorechat.android.screens.errorText
import app.semaphorechat.android.screens.matchPeople
import app.semaphorechat.android.screens.memberRoleRows
import app.semaphorechat.android.screens.personRow
import app.semaphorechat.android.screens.roleBlockReason
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import uniffi.semaphore.AdminActionKind
import uniffi.semaphore.AdminOp
import uniffi.semaphore.CoreException
import uniffi.semaphore.LoadState
import uniffi.semaphore.MemberRolesView
import uniffi.semaphore.NotAllowed
import uniffi.semaphore.RoleMembersView
import uniffi.semaphore.SemaphoreCoreInterface
import uniffi.semaphore.ViewKey

/** The calls Manage roles and a role's Members make on core; a fake in the unit tests. */
interface RoleAssignBackend {
    /** The user's rights in the community, or null until core knows them. */
    fun rights(communityId: String): CommunityRights?
    fun roles(communityId: String): RolesRead
    fun memberRoles(communityId: String, userId: String): MemberRolesRead
    fun roleMembers(communityId: String, roleId: String): HoldersRead
    /** The community's members: whose page it is, and who can be given a role. */
    fun community(communityId: String): CommunityPeople
    suspend fun assignRole(communityId: String, userId: String, roleId: String)
    suspend fun unassignRole(communityId: String, userId: String, roleId: String)
}

/** A read of one member's roles, and core's last read failing ([failure]) even with roles still shown. */
data class MemberRolesRead(val info: Load<MemberRolesInfo>, val failure: String? = null)

/** A read of a role's holders, and core's last read failing ([failure]) even with people still shown. */
data class HoldersRead(val people: Load<List<PersonRow>>, val failure: String? = null)

private fun failed(state: LoadState): String? = (state as? LoadState.Failed)?.error?.let { errorText(it.code, it.message) }

private fun <T> shown(state: LoadState, value: T, empty: Boolean): Load<T> = when (state) {
    LoadState.Ready -> Load.Ready(value)
    is LoadState.Failed -> if (empty) Load.Failed(errorText(state.error.code, state.error.message)) else Load.Ready(value)
    LoadState.Loading -> if (empty) Load.Loading else Load.Ready(value)
}

private fun notAllowed(reason: NotAllowed?): Blocked? = when (reason) {
    NotAllowed.MISSING -> Blocked.Missing
    NotAllowed.RANK -> Blocked.Rank
    NotAllowed.SELF_TARGET -> Blocked.SelfTarget
    null -> null
}

/**
 * The gives (true) and takes (false) core has running on a member's roles, by role: core keeps
 * them on the member's view however the change was started, and after this app's store for the
 * page has gone.
 */
fun runningRoles(op: AdminOp): Map<String, Boolean> = op.actions
    .filter { it.busy }
    .mapNotNull { state ->
        val role = state.action.targetId ?: return@mapNotNull null
        when (state.action.kind) {
            AdminActionKind.ASSIGN_ROLE -> role to true
            AdminActionKind.UNASSIGN_ROLE -> role to false
            else -> null
        }
    }
    .toMap()

/** Core's member roles as Manage roles names them (a member always holds Member once known). */
fun memberRolesRead(view: MemberRolesView) = MemberRolesRead(
    shown(
        view.state,
        MemberRolesInfo(view.held.toSet(), view.changeable.toSet(), notAllowed(view.notAllowed), runningRoles(view.op)),
        empty = view.held.isEmpty(),
    ),
    failed(view.state),
)

/** Core's holders of a role as a role's Members names them, each once. */
fun holdersRead(view: RoleMembersView): HoldersRead {
    val people = view.users.distinctBy { it.id }.map { personRow(it.id, it.username, it.displayName, it.avatarFileId) }
    return HoldersRead(shown(view.state, people, empty = people.isEmpty() && view.state != LoadState.Ready), failed(view.state))
}

/** [RoleAssignBackend] over core. */
class CoreRoleAssign(private val core: SemaphoreCoreInterface) : RoleAssignBackend {
    private val roles = CoreRoles(core)
    private val access = CoreChannelAccess(core)

    override fun rights(communityId: String) = roles.rights(communityId)
    override fun roles(communityId: String) = roles.roles(communityId)
    override fun memberRoles(communityId: String, userId: String) = memberRolesRead(core.memberRoles(communityId, userId))
    override fun roleMembers(communityId: String, roleId: String) = holdersRead(core.roleMembers(communityId, roleId))
    override fun community(communityId: String) = access.communityMembers(communityId)
    override suspend fun assignRole(communityId: String, userId: String, roleId: String) = core.assignRole(communityId, userId, roleId)
    override suspend fun unassignRole(communityId: String, userId: String, roleId: String) = core.unassignRole(communityId, userId, roleId)
}

/** One give or take: [userId] and [roleId]. */
data class AssignKey(val userId: String, val roleId: String)

/** A give ([give]) or take on its way; [answered] once the server took it, until core's lists show it. */
data class PendingAssign(val give: Boolean, val answered: Boolean = false)

/** What the store holds: the open pages' reads and every give or take. */
data class RoleAssignState(
    val rights: CommunityRights? = null,
    val roles: RolesRead = RolesRead(Load.Loading),
    val community: CommunityPeople = CommunityPeople(Load.Loading),
    /** The open Manage roles pages' reads, by member. */
    val members: Map<String, MemberRolesRead> = emptyMap(),
    /** The open role Members pages' reads, by role. */
    val holders: Map<String, HoldersRead> = emptyMap(),
    val pending: Map<AssignKey, PendingAssign> = emptyMap(),
    /** The server's words (or core's failed re-read) for each give or take that didn't land. */
    val errors: Map<AssignKey, String> = emptyMap(),
    /** A role's Members search, by role. */
    val queries: Map<String, String> = emptyMap(),
) {
    private val info: RolesInfo? get() = (roles.list as? Load.Ready)?.value

    private val people: List<PersonRow>? get() = (community.people as? Load.Ready)?.value

    /** [roleId] is gone for good: the roles are known and don't have it. */
    fun roleGone(roleId: String): Boolean = info != null && info?.role(roleId) == null

    /** [userId] isn't a member here any more: the whole list is known and doesn't have them. */
    fun memberGone(userId: String): Boolean = !community.truncated && people?.none { it.id == userId } == true

    /** Manage roles for [userId]. */
    fun memberPage(userId: String): MemberRolesModel {
        val person = people?.firstOrNull { it.id == userId }
        val read = members[userId]?.info ?: Load.Loading
        val rows: Load<List<MemberRoleRow>> = when {
            roles.list is Load.Failed -> roles.list
            read is Load.Failed -> read
            info == null || read !is Load.Ready -> Load.Loading
            else -> {
                val mine = pending.filterKeys { it.userId == userId }.mapKeys { it.key.roleId }.mapValues { it.value.give }
                val errs = errors.filterKeys { it.userId == userId }.mapKeys { it.key.roleId }
                Load.Ready(memberRoleRows(info!!.roles, read.value, mine, errs))
            }
        }
        val locked = (read as? Load.Ready)?.value?.notAllowed?.let(RoleAssignText::memberBlock)
        return MemberRolesModel(person, rows, locked)
    }

    /** A role's Members for [roleId]. */
    fun rolePage(roleId: String): RoleMembersModel {
        val role = info?.role(roleId)
        val query = queries[roleId].orEmpty()
        val read = holders[roleId]?.people ?: Load.Loading
        val held = (read as? Load.Ready)?.value
        val heldIds = held?.mapTo(HashSet()) { it.id }.orEmpty()
        val avatars = people?.associateBy { it.id }.orEmpty()
        // Core's holders carry no changes on their way; an open Manage roles read does.
        val running = members.mapNotNull { (userId, read) ->
            (read.info as? Load.Ready)?.value?.running?.get(roleId)?.let { userId to it }
        }.toMap()
        val rows: Load<List<RoleHolderRow>> = when (read) {
            is Load.Ready -> Load.Ready(
                matchPeople(read.value, query).map { person ->
                    val key = AssignKey(person.id, roleId)
                    RoleHolderRow(
                        // Core's holders carry no picture: the community's row has it.
                        person.copy(avatarFileId = person.avatarFileId ?: avatars[person.id]?.avatarFileId),
                        removing = (pending[key]?.give ?: running[person.id]) == false,
                        error = errors[key],
                    )
                },
            )
            is Load.Failed -> read
            Load.Loading -> Load.Loading
        }
        val candidates = when {
            community.people is Load.Failed -> community.people
            held == null || people == null -> Load.Loading
            else -> Load.Ready(matchPeople(people!!.filter { it.id !in heldIds }, query))
        }
        val locked = when {
            role == null -> null
            rights?.assignRoles == false -> roleBlockReason(RoleBlock.Missing, RoleChange.Assign)
            !role.assignable -> roleBlockReason(role.assignBlocked, RoleChange.Assign)
            else -> null
        }
        return RoleMembersModel(
            role = role,
            holders = rows,
            total = held?.size ?: 0,
            candidates = candidates,
            truncated = community.truncated,
            query = query,
            adding = pending.filter { it.key.roleId == roleId && it.value.give }.keys.mapTo(HashSet()) { it.userId } +
                running.filterValues { it }.keys,
            addErrors = errors.filter { it.key.roleId == roleId && it.key.userId !in heldIds }.mapKeys { it.key.userId },
            locked = locked,
        )
    }
}

/**
 * Giving and taking a community's roles (#1188, part B): each open member's Manage roles and
 * each open role's Members, one store per community while one of those pages is on the stack
 * ([CoreStore.roleAssign]), so a rotation keeps a give on its way. Read now and on core's bursts
 * that name the community's roles, members or permissions ([refresh]).
 *
 * Core changes nothing before the server answers, and reads the member's roles and the role's
 * holders again after: so a give or take spins until the server answers, then until core's lists
 * show it (or core fails to read them again: the failure shows); a refusal shows the server's
 * words and the box goes back. Each role and each person is its own: several can be on their way.
 */
class RoleAssignStore(
    val communityId: String,
    private val backend: RoleAssignBackend,
    private val scope: CoroutineScope,
) {
    private val state = MutableStateFlow(RoleAssignState())

    /** Reads run on a change's coroutine and on core's update thread: the newest one written wins. */
    private val reads = Any()
    private var readsStarted = 0L
    private var readWritten = 0L

    val model: StateFlow<RoleAssignState> = state

    /** Manage roles for [userId] is on the stack: read it. */
    fun openMember(userId: String) {
        state.update { if (userId in it.members) it else it.copy(members = it.members + (userId to MemberRolesRead(Load.Loading))) }
        read()
    }

    /** A role's Members for [roleId] is on the stack: read it. */
    fun openRole(roleId: String) {
        state.update { if (roleId in it.holders) it else it.copy(holders = it.holders + (roleId to HoldersRead(Load.Loading))) }
        read()
    }

    /**
     * Only the pages still on the stack ([users], [roles]) keep their reads, searches and errors; a
     * give or take on its way stays until its answer.
     */
    fun keep(users: Set<String>, roles: Set<String>) = state.update { current ->
        val open = { key: AssignKey -> key.userId in users || key.roleId in roles }
        current.copy(
            members = current.members.filterKeys { it in users },
            holders = current.holders.filterKeys { it in roles },
            pending = current.pending.filter { (key, pending) -> !pending.answered || open(key) },
            errors = current.errors.filterKeys(open),
            queries = current.queries.filterKeys { it in roles },
        )
    }

    /**
     * Reads everything the open pages show. A read that finishes after a newer one was written is
     * dropped: what it read is older.
     */
    fun read() {
        val seq = synchronized(reads) { ++readsStarted }
        val current = state.value
        val rights = backend.rights(communityId)
        val roles = backend.roles(communityId)
        val community = backend.community(communityId)
        val members = current.members.keys.associateWith { backend.memberRoles(communityId, it) }
        val holders = current.holders.keys.associateWith { backend.roleMembers(communityId, it) }
        synchronized(reads) {
            if (seq < readWritten) return
            readWritten = seq
            write(rights, roles, community, members, holders)
        }
    }

    private fun write(
        rights: CommunityRights?,
        roles: RolesRead,
        community: CommunityPeople,
        members: Map<String, MemberRolesRead>,
        holders: Map<String, HoldersRead>,
    ) {
        state.update {
            landed(
                it.copy(
                    rights = rights,
                    roles = roles,
                    community = community,
                    // A page closed while reading stays closed; one opened meanwhile keeps its own read.
                    members = it.members.mapValues { (id, old) -> members[id] ?: old },
                    holders = it.holders.mapValues { (id, old) -> holders[id] ?: old },
                ),
            )
        }
    }

    /**
     * What core's lists now show lets go of: an answered give or take ends once every open list
     * that names it shows it, or once one of them failed to read again (with that failure).
     */
    private fun landed(current: RoleAssignState): RoleAssignState {
        var errors = current.errors
        val pending = current.pending.filter { (key, pending) ->
            if (!pending.answered) return@filter true
            val member = current.members[key.userId]
            val holders = current.holders[key.roleId]
            val failure = member?.failure ?: holders?.failure
            val memberShows = when (val info = member?.info) {
                null -> true
                is Load.Ready -> (key.roleId in info.value.held) == pending.give
                else -> false
            }
            val holdersShow = when (val people = holders?.people) {
                null -> true
                is Load.Ready -> people.value.any { it.id == key.userId } == pending.give
                else -> false
            }
            when {
                memberShows && holdersShow -> false
                failure != null -> false.also { errors = errors + (key to RoleAssignText.recheckFailed(failure)) }
                else -> true
            }
        }
        return current.copy(pending = pending, errors = errors)
    }

    /** Core's burst named [views] ([requested]: a refresh asks for everything). */
    fun refresh(views: Set<ViewKey>, requested: Boolean) {
        val mine = views.any {
            (it is ViewKey.Roles && it.communityId == communityId) ||
                (it is ViewKey.CommunityPermissions && it.communityId == communityId) ||
                (it is ViewKey.Members && it.communityId == communityId) ||
                (it is ViewKey.RoleMembers && it.communityId == communityId) ||
                (it is ViewKey.MemberRoles && it.communityId == communityId)
        }
        if (requested || mine || ViewKey.Session in views || ViewKey.InstancePermissions in views) read()
    }

    fun setQuery(roleId: String, query: String) = state.update { it.copy(queries = it.queries + (roleId to query)) }

    /**
     * Gives [roleId] to [userId] ([give]) or takes it away: nothing while that same one is on its
     * way. A refusal keeps the server's words for it.
     */
    fun change(userId: String, roleId: String, give: Boolean) {
        val key = AssignKey(userId, roleId)
        var started = false
        state.update { current ->
            if (key in current.pending) return@update current
            // Core already has this one on its way (started before this store was made).
            val read = (current.members[userId]?.info as? Load.Ready)?.value
            if (read != null && roleId in read.running) return@update current
            started = true
            current.copy(pending = current.pending + (key to PendingAssign(give)), errors = current.errors - key)
        }
        if (!started) return
        scope.launch {
            val error = try {
                if (give) backend.assignRole(communityId, userId, roleId) else backend.unassignRole(communityId, userId, roleId)
                null
            } catch (failure: CoreException) {
                failureText(failure, if (give) RoleAssignText.GIVE_FAILED else RoleAssignText.TAKE_FAILED)
            }
            state.update { current ->
                val pending = current.pending[key] ?: return@update current
                if (error != null) {
                    current.copy(pending = current.pending - key, errors = current.errors + (key to error))
                } else {
                    current.copy(pending = current.pending + (key to pending.copy(answered = true)))
                }
            }
            read()
        }
    }
}

/** A failed call's line: core's (the server's words), else [fallback]. */
private fun failureText(failure: CoreException, fallback: String): String =
    (failure as? CoreException.Failed)?.failureMessage?.takeIf { it.isNotBlank() } ?: fallback
