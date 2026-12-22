// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.screens.ChannelAdminItem
import app.semaphorechat.android.screens.ChannelMembersModel
import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.PrivateMembersText
import app.semaphorechat.android.screens.PersonRow
import app.semaphorechat.android.screens.WebhookDraft
import app.semaphorechat.android.screens.WebhookItem
import app.semaphorechat.android.screens.WebhookSecret
import app.semaphorechat.android.screens.WebhookText
import app.semaphorechat.android.screens.WebhooksModel
import app.semaphorechat.android.screens.addCandidates
import app.semaphorechat.android.screens.errorText
import app.semaphorechat.android.screens.personRow
import app.semaphorechat.android.screens.webhookCreated
import app.semaphorechat.android.screens.webhookNameError
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import uniffi.semaphore.CoreException
import uniffi.semaphore.LoadState
import uniffi.semaphore.SemaphoreCoreInterface
import uniffi.semaphore.UserView
import uniffi.semaphore.ViewKey

/** The calls a private channel's Members and a text channel's Webhooks make on core; a fake in the tests. */
interface ChannelAccessBackend {
    fun privateMembers(channelId: String): Load<List<PersonRow>>
    /** The community's members, who can be added. */
    fun communityMembers(communityId: String): CommunityPeople
    suspend fun addPrivateMember(channelId: String, userId: String)
    suspend fun removePrivateMember(channelId: String, userId: String)
    /** The user's right to remove people from private channels in [communityId]. */
    fun canRemoveMembers(communityId: String): Boolean
    fun webhooks(channelId: String): Load<List<WebhookItem>>
    /** The new webhook's id and URL (the URL is in this answer only). */
    suspend fun createWebhook(channelId: String, name: String, avatarUrl: String?): Pair<String, String>
    suspend fun deleteWebhook(channelId: String, webhookId: String)
}

/** The community's members as core has them; [truncated]: only its first 1000. */
data class CommunityPeople(val people: Load<List<PersonRow>>, val truncated: Boolean = false)

internal fun userPersonRow(user: UserView) = personRow(user.id, user.username, user.displayName, user.avatarFileId)

internal fun <T> loaded(state: LoadState, rows: List<T>, empty: Boolean = rows.isEmpty()): Load<List<T>> = when (state) {
    LoadState.Ready -> Load.Ready(rows)
    is LoadState.Failed -> if (empty) Load.Failed(errorText(state.error.code, state.error.message)) else Load.Ready(rows)
    LoadState.Loading -> if (empty) Load.Loading else Load.Ready(rows)
}

/** [ChannelAccessBackend] over core. */
class CoreChannelAccess(private val core: SemaphoreCoreInterface) : ChannelAccessBackend {
    override fun privateMembers(channelId: String): Load<List<PersonRow>> {
        val view = core.privateMembers(channelId)
        return loaded(view.state, view.members.map { userPersonRow(it.user) })
    }

    override fun communityMembers(communityId: String): CommunityPeople {
        // The load state first: a list landing between the reads must not be an empty Ready.
        val state = core.loadState(ViewKey.Members(communityId))
        val list = core.members(communityId)
        return CommunityPeople(loaded(state, list?.members.orEmpty().map { userPersonRow(it.user) }, empty = list == null), list?.truncated == true)
    }

    override suspend fun addPrivateMember(channelId: String, userId: String) = core.addPrivateMember(channelId, userId)
    override suspend fun removePrivateMember(channelId: String, userId: String) = core.removePrivateMember(channelId, userId)
    override fun canRemoveMembers(communityId: String) = communityRights(core.communityPermissions(communityId))?.removePrivateMembers == true

    override fun webhooks(channelId: String): Load<List<WebhookItem>> {
        val view = core.webhooks(channelId)
        return loaded(view.state, view.webhooks.map { WebhookItem(it.id, it.name, webhookCreated(it.createdAtMs)) })
    }

    override suspend fun createWebhook(channelId: String, name: String, avatarUrl: String?): Pair<String, String> =
        core.createWebhook(channelId, name, avatarUrl).let { it.id to it.url }

    override suspend fun deleteWebhook(channelId: String, webhookId: String) = core.deleteWebhook(channelId, webhookId)
}

// ----- a private channel's members ---------------------------------------------------------------------

data class ChannelMembersState(
    val members: Load<List<PersonRow>> = Load.Loading,
    val community: Load<List<PersonRow>> = Load.Loading,
    val truncated: Boolean = false,
    val query: String = "",
    val adding: Set<String> = emptySet(),
    val addError: String? = null,
    /** Held as asked: core drops the row at once and puts it back if the server refuses. */
    val confirmRemove: PersonRow? = null,
    val removing: Boolean = false,
    val removeError: String? = null,
    /** The right to remove people: the question goes with it, and confirming checks it again. */
    val canRemove: Boolean = true,
) {
    fun page(channel: ChannelAdminItem): ChannelMembersModel {
        val inside = (members as? Load.Ready)?.value
        val candidates = when {
            community is Load.Failed -> community
            inside == null || community !is Load.Ready -> Load.Loading
            else -> Load.Ready(addCandidates(community.value, inside, query))
        }
        return ChannelMembersModel(channel, members, candidates, truncated, query, adding, addError, confirmRemove, removing, removeError)
    }
}

/**
 * A private channel's Members: who is in it, Add (from the community's members) and Remove after
 * a question. Lives in [CoreStore] while the page is on the stack; read on its bursts.
 */
class ChannelMembersStore(
    val channelId: String,
    private val communityId: String,
    private val backend: ChannelAccessBackend,
    private val scope: CoroutineScope,
) {
    /** A read's snapshot and its store must not interleave with another read's. */
    private val readLock = Any()
    private val state = MutableStateFlow(ChannelMembersState())

    val model: StateFlow<ChannelMembersState> = state

    fun read() {
        synchronized(readLock) {
            val members = backend.privateMembers(channelId)
            val community = backend.communityMembers(communityId)
            state.update { it.copy(members = members, community = community.people, truncated = community.truncated) }
            readRights()
        }
    }

    private fun readRights() {
        synchronized(readLock) {
            val can = backend.canRemoveMembers(communityId)
            // A remove already on its way keeps its question until it lands.
            state.update { it.copy(canRemove = can, confirmRemove = if (can || it.removing) it.confirmRemove else null, removeError = if (can || it.removing) it.removeError else null) }
        }
    }

    fun refresh(views: Set<ViewKey>, requested: Boolean) {
        val mine = views.any {
            (it is ViewKey.PrivateMembers && it.channelId == channelId) || (it is ViewKey.Members && it.communityId == communityId)
        }
        if (requested || mine || ViewKey.Session in views) {
            read()
        } else if (views.any { it is ViewKey.CommunityPermissions && it.communityId == communityId }) {
            readRights()
        }
    }

    fun setQuery(query: String) = state.update { it.copy(query = query) }

    /** Adds [person]; several can be on their way at once, each its own. */
    fun add(person: PersonRow) {
        var started = false
        state.update {
            if (person.id in it.adding) return@update it
            started = true
            it.copy(adding = it.adding + person.id, addError = null)
        }
        if (!started) return
        scope.launch {
            val error = try {
                backend.addPrivateMember(channelId, person.id)
                null
            } catch (failure: CoreException) {
                failureText(failure, PrivateMembersText.ADD_FAILED)
            }
            read()
            state.update { it.copy(adding = it.adding - person.id, addError = error ?: it.addError) }
        }
    }

    fun askRemove(person: PersonRow) = state.update { if (it.removing) it else it.copy(confirmRemove = person, removeError = null) }

    fun cancelRemove() = state.update { if (it.removing) it else it.copy(confirmRemove = null, removeError = null) }

    fun confirmRemove() {
        var target: PersonRow? = null
        state.update {
            val person = it.confirmRemove
            if (it.removing || person == null) return@update it
            if (!it.canRemove) return@update it.copy(confirmRemove = null, removeError = null)
            target = person
            it.copy(removing = true, removeError = null)
        }
        val person = target ?: return
        scope.launch {
            val error = try {
                backend.removePrivateMember(channelId, person.id)
                null
            } catch (failure: CoreException) {
                failureText(failure, PrivateMembersText.REMOVE_FAILED)
            }
            read()
            state.update {
                if (error == null) it.copy(removing = false, confirmRemove = null) else it.copy(removing = false, removeError = error)
            }
        }
    }
}

// ----- a text channel's webhooks -----------------------------------------------------------------------

data class WebhooksState(
    val webhooks: Load<List<WebhookItem>> = Load.Loading,
    val draft: WebhookDraft = WebhookDraft(),
    val creating: Boolean = false,
    val createError: String? = null,
    /** The new webhook's URL: in memory only, never saved state, gone with the page. */
    val secret: WebhookSecret? = null,
    val confirmClose: Boolean = false,
    /** The question came from Back: confirming it leaves the page too. */
    val closeLeaves: Boolean = false,
    /** Back while the create was on its way: the question comes once its URL lands. */
    val leaveAsked: Boolean = false,
    /** Held as asked: core drops the row at once and puts it back if the server refuses. */
    val confirmDelete: WebhookItem? = null,
    val deleting: Boolean = false,
    val deleteError: String? = null,
) {
    fun page(channel: ChannelAdminItem) =
        WebhooksModel(channel, webhooks, draft, creating, createError, secret, confirmClose, confirmDelete, deleting, deleteError)
}

/**
 * A text channel's Webhooks: the list, Create webhook (its URL shown once, held here in memory
 * only) and Delete after a question. Lives in [CoreStore] while the page is on the stack, so a
 * rotation keeps the URL; leaving the page drops the store and the URL with it.
 */
class WebhooksStore(
    val channelId: String,
    private val backend: ChannelAccessBackend,
    private val scope: CoroutineScope,
) {
    /** A read's snapshot and its store must not interleave with another read's. */
    private val readLock = Any()
    private val state = MutableStateFlow(WebhooksState())

    val model: StateFlow<WebhooksState> = state

    fun read() {
        synchronized(readLock) {
            val webhooks = backend.webhooks(channelId)
            state.update { it.copy(webhooks = webhooks) }
        }
    }

    fun refresh(views: Set<ViewKey>, requested: Boolean) {
        if (requested || ViewKey.Session in views || views.any { it is ViewKey.Webhooks && it.channelId == channelId }) read()
    }

    fun setName(name: String) = state.update { it.copy(draft = it.draft.copy(name = name), createError = null) }

    fun setAvatarUrl(url: String) = state.update { it.copy(draft = it.draft.copy(avatarUrl = url), createError = null) }

    fun create() {
        var send: WebhookDraft? = null
        state.update {
            if (it.creating) return@update it
            val draft = it.draft.copy(tried = true)
            if (webhookNameError(draft.name) != null) return@update it.copy(draft = draft)
            send = draft
            it.copy(draft = draft, creating = true, createError = null)
        }
        val draft = send ?: return
        val name = draft.name.trim()
        scope.launch {
            try {
                val (id, url) = backend.createWebhook(channelId, name, draft.avatarUrl.trim().ifEmpty { null })
                state.update {
                    // Back was pressed while it was on its way: ask now, and "Close anyway" leaves.
                    it.copy(
                        creating = false,
                        draft = WebhookDraft(),
                        secret = WebhookSecret(id, name, url),
                        confirmClose = it.leaveAsked,
                        closeLeaves = it.leaveAsked,
                        leaveAsked = false,
                    )
                }
            } catch (failure: CoreException) {
                val message = failureText(failure, WebhookText.CREATE_FAILED)
                state.update { it.copy(creating = false, createError = message, leaveAsked = false) }
            }
            read()
        }
    }

    /** The URL is on the clipboard: Done no longer asks. */
    fun copied() = state.update { it.copy(secret = it.secret?.copy(copied = true)) }

    /** Done under the URL: it goes, or, never copied, the question. */
    fun done() = state.update {
        when {
            it.secret == null -> it
            it.secret.copied -> it.copy(secret = null)
            else -> it.copy(confirmClose = true, closeLeaves = false)
        }
    }

    /**
     * Back: true when the page may go now. With a URL never copied, the question instead; with a
     * create on its way, nothing yet (leaving would drop its URL), and the question once it lands.
     */
    fun leave(): Boolean {
        var go = true
        state.update {
            when {
                it.creating -> {
                    go = false
                    it.copy(leaveAsked = true)
                }
                it.secret != null && !it.secret.copied -> {
                    go = false
                    it.copy(confirmClose = true, closeLeaves = true)
                }
                else -> it
            }
        }
        return go
    }

    /** "Close anyway": the URL goes. True when the question came from Back, so the page goes too. */
    fun confirmClose(): Boolean {
        var leaves = false
        state.update {
            leaves = it.closeLeaves
            it.copy(secret = null, confirmClose = false, closeLeaves = false)
        }
        return leaves
    }

    fun cancelClose() = state.update { it.copy(confirmClose = false, closeLeaves = false) }

    fun askDelete(webhook: WebhookItem) = state.update { if (it.deleting) it else it.copy(confirmDelete = webhook, deleteError = null) }

    fun cancelDelete() = state.update { if (it.deleting) it else it.copy(confirmDelete = null, deleteError = null) }

    fun confirmDelete() {
        var target: WebhookItem? = null
        state.update {
            val webhook = it.confirmDelete
            if (it.deleting || webhook == null) return@update it
            target = webhook
            it.copy(deleting = true, deleteError = null)
        }
        val webhook = target ?: return
        scope.launch {
            val error = try {
                backend.deleteWebhook(channelId, webhook.id)
                null
            } catch (failure: CoreException) {
                failureText(failure, WebhookText.DELETE_FAILED)
            }
            read()
            state.update {
                if (error == null) it.copy(deleting = false, confirmDelete = null) else it.copy(deleting = false, deleteError = error)
            }
        }
    }
}
