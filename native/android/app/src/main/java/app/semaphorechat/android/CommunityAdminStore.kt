// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.screens.CommunityRights
import app.semaphorechat.android.screens.InviteItem
import app.semaphorechat.android.screens.InviteLinkState
import app.semaphorechat.android.screens.InviteOptions
import app.semaphorechat.android.screens.InviteSheetModel
import app.semaphorechat.android.screens.InviteText
import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.OverviewDraft
import app.semaphorechat.android.screens.OverviewField
import app.semaphorechat.android.screens.errorText
import app.semaphorechat.android.screens.reusableInvite
import java.util.concurrent.atomic.AtomicLong
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import uniffi.semaphore.CommunityPatch
import uniffi.semaphore.CommunityPermissionsView
import uniffi.semaphore.CoreException
import uniffi.semaphore.InviteDraft
import uniffi.semaphore.InviteRow
import uniffi.semaphore.InvitesView
import uniffi.semaphore.LoadState
import uniffi.semaphore.SemaphoreCoreInterface
import uniffi.semaphore.ViewKey

/** The calls a community's menu and settings make on core; a fake in the unit tests. */
interface CommunityAdminBackend {
    /** The user's rights there, or null until core knows them. */
    fun rights(communityId: String): CommunityRights?
    fun invites(communityId: String): Load<List<InviteItem>>
    /** The new invite's code. */
    suspend fun createInvite(communityId: String, draft: InviteDraft): String
    suspend fun deleteInvite(communityId: String, code: String)
    /** The invite's web link, or null while the server address isn't known. */
    fun inviteLink(code: String): String?
    fun now(): Long = System.currentTimeMillis()

    /** Overview's saved community. */
    fun overview(communityId: String): Load<SavedOverview>
    /** The picture going up for Overview's save, if one is. */
    fun overviewUpload(communityId: String): OverviewUpload?
    suspend fun updateCommunity(communityId: String, patch: CommunityPatch)
    suspend fun deleteCommunity(communityId: String)
    fun validate(draft: OverviewDraft): Map<OverviewField, String> = validateOverview(draft)
}

/** [CommunityAdminBackend] over core. */
class CoreCommunityAdmin(private val core: SemaphoreCoreInterface) : CommunityAdminBackend {
    override fun rights(communityId: String) = communityRights(core.communityPermissions(communityId))
    override fun invites(communityId: String) = inviteList(core.communityInvites(communityId))
    override suspend fun createInvite(communityId: String, draft: InviteDraft) = core.createInvite(communityId, draft)
    override suspend fun deleteInvite(communityId: String, code: String) = core.deleteInvite(communityId, code)
    override fun inviteLink(code: String) = core.inviteLink(code)
    override fun overview(communityId: String) = savedOverview(core.communitySettings(communityId))
    override fun overviewUpload(communityId: String) = overviewUpload(core.communitySettings(communityId))
    override suspend fun updateCommunity(communityId: String, patch: CommunityPatch) = core.updateCommunity(communityId, patch)
    override suspend fun deleteCommunity(communityId: String) = core.deleteCommunity(communityId)
}

/** Core's caps as the screens name them; null until they are known (a failed read too: core retries). */
fun communityRights(view: CommunityPermissionsView): CommunityRights? =
    if (view.state is LoadState.Ready) {
        CommunityRights(
            createInvite = view.caps.createInvite,
            updateCommunity = view.caps.updateCommunity,
            deleteCommunity = view.caps.deleteCommunity,
            createChannel = view.caps.createChannel,
            updateChannel = view.caps.updateChannel,
            deleteChannel = view.caps.deleteChannel,
            createRole = view.caps.createRole,
            updateRole = view.caps.updateRole,
            deleteRole = view.caps.deleteRole,
            addPrivateMembers = view.caps.addMembers,
            removePrivateMembers = view.caps.removeMembers,
            manageWebhooks = view.caps.manageWebhooks,
            moderate = view.caps.kick || view.caps.timeout || view.caps.ban,
            manageEmoji = view.caps.manageEmoji,
            createSound = view.caps.createSound,
            deleteSound = view.caps.deleteSound,
            assignRoles = view.caps.assignRoles,
            addMembers = view.caps.addMembers,
            createAliasGroup = view.caps.createAliasGroup,
            updateAliasGroup = view.caps.updateAliasGroup,
            manageAliasMembers = view.caps.manageAliasMembers,
            deleteAliasGroup = view.caps.deleteAliasGroup,
            timeoutMembers = view.caps.timeout,
            viewBans = view.caps.viewBans,
            viewModerationLog = view.caps.viewModerationLog,
        )
    } else {
        null
    }

/** Core's invites list as the screens name it. */
fun inviteList(view: InvitesView): Load<List<InviteItem>> = when (val load = view.state) {
    LoadState.Ready -> Load.Ready(view.invites.map(::inviteItem))
    is LoadState.Failed -> Load.Failed(errorText(load.error.code, load.error.message))
    else -> Load.Loading
}

/** Core's invite as the screens name it. */
fun inviteItem(row: InviteRow) = InviteItem(
    code = row.code,
    uses = row.uses.toInt(),
    maxUses = row.maxUses?.toInt(),
    validUntilMs = row.validUntilMs,
    disabled = row.disabled,
    createdAtMs = row.createdAtMs,
    createdBy = row.createdBy,
    mine = row.mine,
    deletable = row.deletable,
)

/** What the store holds: the rights (null until known), the invites, the sheet and a deletion. */
data class CommunityAdminState(
    val rights: CommunityRights? = null,
    /** Read only with CREATE_INVITE: without it the server would refuse the list. */
    val invites: Load<List<InviteItem>> = Load.Loading,
    /** Invite people, while it is open. */
    val sheet: InviteSheetModel? = null,
    val deleting: String? = null,
    val deleteError: String? = null,
    /** Which opening of Invite people [sheet] is: a link made for an earlier one never lands here. */
    internal val sheetOpen: Long = 0,
)

/**
 * One community's menu rights, its invites and the Invite people sheet. Read now and on core's
 * bursts that name the community's permissions or invites ([refresh], from [CoreStore]).
 */
class CommunityAdminStore(
    val communityId: String,
    private val backend: CommunityAdminBackend,
    private val scope: CoroutineScope,
) {
    /** A read's snapshot and its store must not interleave with another read's. */
    private val readLock = Any()
    private val state = MutableStateFlow(CommunityAdminState())

    val model: StateFlow<CommunityAdminState> = state

    fun read() {
        synchronized(readLock) {
            val rights = backend.rights(communityId)
            val invites = if (rights?.createInvite == true) backend.invites(communityId) else Load.Loading
            state.update { it.copy(rights = rights, invites = invites) }
            decideSheet()
        }
    }

    /** Core's burst named [views] ([requested]: a refresh asks for everything). */
    fun refresh(views: Set<ViewKey>, requested: Boolean) {
        val mine = views.any {
            (it is ViewKey.CommunityPermissions && it.communityId == communityId) ||
                (it is ViewKey.Invites && it.communityId == communityId)
        }
        // The instance's roles feed full authority; a session change feeds everything.
        if (requested || mine || ViewKey.Session in views || ViewKey.InstancePermissions in views) read()
    }

    /** The link for [code] on this server. */
    fun link(code: String): String? = backend.inviteLink(code)

    // ----- Invite people -------------------------------------------------------------------------

    /** Opens Invite people: the newest good default link once the list is known, else a new one. */
    fun openSheet(community: String) {
        val open = opens.incrementAndGet()
        state.update { it.copy(sheet = InviteSheetModel(community), sheetOpen = open) }
        decideSheet()
    }

    fun closeSheet() = state.update { it.copy(sheet = null, sheetOpen = 0) }

    fun setOptions(options: InviteOptions) = state.update { it.copy(sheet = it.sheet?.copy(options = options, error = null)) }

    /** Try again after the first link failed. */
    fun retrySheet() {
        state.update { it.copy(sheet = it.sheet?.copy(link = InviteLinkState.Making, error = null)) }
        val current = state.value
        val sheet = current.sheet ?: return
        deciding.set(current.sheetOpen)
        create(current.sheetOpen, sheet.options, replacing = false)
    }

    /** "Create new link": a link with the changed options; the shown one stays until it lands. */
    fun createNew() {
        val current = state.value
        val sheet = current.sheet ?: return
        if (sheet.making) return
        state.update { it.copy(sheet = it.sheet?.copy(making = true, error = null)) }
        create(current.sheetOpen, sheet.options, replacing = true)
    }

    /** Numbers each opening of Invite people. */
    private val opens = AtomicLong(0)

    /**
     * The opening whose first link is being found or made (0: none): [read] on another thread
     * doesn't start a second for it, and a reopened sheet starts its own.
     */
    private val deciding = AtomicLong(0)

    private fun decideSheet() {
        val current = state.value
        val sheet = current.sheet ?: return
        if (sheet.link != InviteLinkState.Making) return
        val invites = current.invites
        // The list read is the server's own: wait for it (or its failure, then just make one).
        if (current.rights?.createInvite == true && invites is Load.Loading) return
        val open = current.sheetOpen
        val before = deciding.get()
        if (before == open || !deciding.compareAndSet(before, open)) return
        val reuse = (invites as? Load.Ready)?.value?.let { reusableInvite(it, backend.now()) }
        if (reuse != null) {
            publish(open, InviteLinkState.Ready(reuse.code, backend.inviteLink(reuse.code), InviteOptions()), replacing = false)
        } else {
            create(open, InviteOptions(), replacing = false)
        }
    }

    /** Makes a link for opening [open]; the result lands only if that opening is still the sheet. */
    private fun create(open: Long, options: InviteOptions, replacing: Boolean) {
        val draft = InviteDraft(maxUses = options.maxUses.count?.toUInt(), validUntilMs = options.validUntil(backend.now()))
        scope.launch {
            val outcome = try {
                val code = backend.createInvite(communityId, draft)
                InviteLinkState.Ready(code, backend.inviteLink(code), options)
            } catch (failure: CoreException) {
                InviteLinkState.Failed(failureText(failure, InviteText.CREATE_FAILED))
            }
            publish(open, outcome, replacing)
        }
    }

    /** [outcome] into opening [open]'s sheet (dropped if it was closed or reopened), then frees it. */
    private fun publish(open: Long, outcome: InviteLinkState, replacing: Boolean) {
        state.update { current ->
            val sheet = current.sheet?.takeIf { current.sheetOpen == open } ?: return@update current
            val next = when {
                outcome is InviteLinkState.Ready -> sheet.copy(link = outcome, making = false, error = null)
                // A new link failed: the shown one still works.
                replacing -> sheet.copy(making = false, error = (outcome as InviteLinkState.Failed).message)
                else -> sheet.copy(link = outcome, making = false)
            }
            current.copy(sheet = next)
        }
        // Only after the link is in: a read between the two would find Making and start another.
        deciding.compareAndSet(open, 0)
    }

    // ----- delete --------------------------------------------------------------------------------

    /** Deletes [code]; [onDone] runs once the server has it. A failure stays to be read. */
    fun delete(code: String, onDone: () -> Unit) {
        if (state.value.deleting != null) return
        state.update { it.copy(deleting = code, deleteError = null) }
        scope.launch {
            val error = try {
                backend.deleteInvite(communityId, code)
                null
            } catch (failure: CoreException) {
                failureText(failure, InviteText.DELETE_FAILED)
            }
            state.update { it.copy(deleting = null, deleteError = error) }
            if (error == null) onDone()
        }
    }

    fun dismissDeleteError() = state.update { it.copy(deleteError = null) }
}

