// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.screens.ChannelAdminItem
import app.semaphorechat.android.screens.ChannelEditForm
import app.semaphorechat.android.screens.ChannelEdits
import app.semaphorechat.android.screens.ChannelRights
import app.semaphorechat.android.screens.ChannelText
import app.semaphorechat.android.screens.ChannelType
import app.semaphorechat.android.screens.ChannelsPageModel
import app.semaphorechat.android.screens.CommunityRights
import app.semaphorechat.android.screens.CreateChannelModel
import app.semaphorechat.android.screens.CreateOrigin
import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.canDeleteChannel
import app.semaphorechat.android.screens.canManageMembers
import app.semaphorechat.android.screens.canManagePermissions
import app.semaphorechat.android.screens.canManageWebhooks
import app.semaphorechat.android.screens.channelChanges
import app.semaphorechat.android.screens.channelLabel
import app.semaphorechat.android.screens.channelNameError
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import uniffi.semaphore.ChannelDraft
import uniffi.semaphore.ChannelKind
import uniffi.semaphore.ChannelMove
import uniffi.semaphore.ChannelRow
import uniffi.semaphore.CoreException
import uniffi.semaphore.LoadState
import uniffi.semaphore.SemaphoreCoreInterface
import uniffi.semaphore.ViewKey
import uniffi.semaphore.slowmodeHelper as coreSlowmodeHelper
import uniffi.semaphore.voiceBitrateHelp as coreBitrateHelp
import uniffi.semaphore.voiceBitrateLabel as coreBitrateLabel
import uniffi.semaphore.voiceBitrateOptions as coreBitrateOptions
import uniffi.semaphore.slowmodeLabel as coreSlowmodeLabel
import uniffi.semaphore.slowmodeOptions as coreSlowmodeOptions

/** The calls Settings > Channels makes on core; a fake in the unit tests. */
interface ChannelAdminBackend {
    /** The user's rights in the community, or null until core knows them. */
    fun rights(communityId: String): CommunityRights?
    fun channels(communityId: String): Load<List<ChannelAdminItem>>
    /** The new channel's id. */
    /** Whether this server's voice channels can set a bitrate. */
    fun takesChannelBitrate(): Boolean = false
    suspend fun createChannel(communityId: String, draft: ChannelDraft): String
    suspend fun updateChannel(channelId: String, draft: ChannelDraft)
    suspend fun deleteChannel(channelId: String)
    suspend fun moveChannel(channelId: String, step: ChannelMove)
}

/** [ChannelAdminBackend] over core. */
class CoreChannelAdmin(private val core: SemaphoreCoreInterface) : ChannelAdminBackend {
    override fun rights(communityId: String) = communityRights(core.communityPermissions(communityId))

    override fun channels(communityId: String): Load<List<ChannelAdminItem>> {
        // The load state first, as CoreStore.readChannels: rows read before a Ready read after
        // would be an empty list called Ready (#1053).
        val state = core.loadState(ViewKey.Channels(communityId))
        return channelAdminList(state, core.channels(communityId))
    }

    override fun takesChannelBitrate() = core.takesChannelBitrate()
    override suspend fun createChannel(communityId: String, draft: ChannelDraft) = core.createChannel(communityId, draft)
    override suspend fun updateChannel(channelId: String, draft: ChannelDraft) = core.updateChannel(channelId, draft)
    override suspend fun deleteChannel(channelId: String) = core.deleteChannel(channelId)
    override suspend fun moveChannel(channelId: String, step: ChannelMove) = core.moveChannel(channelId, step)
}

/** Core's channel list as the settings name it: what is known is shown, a failure only with nothing. */
fun channelAdminList(state: LoadState, rows: List<ChannelRow>): Load<List<ChannelAdminItem>> = when (state) {
    is LoadState.Failed -> if (rows.isEmpty()) Load.Failed(viewErrorText(state.error)) else Load.Ready(rows.map(::channelAdminItem))
    LoadState.Loading -> if (rows.isEmpty()) Load.Loading else Load.Ready(rows.map(::channelAdminItem))
    LoadState.Ready -> Load.Ready(rows.map(::channelAdminItem))
}

fun channelAdminItem(row: ChannelRow) = ChannelAdminItem(
    id = row.id,
    name = row.name,
    type = if (row.kind == ChannelKind.VOICE) ChannelType.Voice else ChannelType.Text,
    isPrivate = row.isPrivate,
    slowmodeSeconds = row.slowmodeSeconds.toInt(),
    slowmodeLabel = row.slowmodeSeconds.takeIf { it > 0u }?.let { coreSlowmodeLabel(it) },
    voiceBitrateKbps = row.voiceBitrateKbps?.toInt(),
    managePermissions = row.permissions?.managePermissions,
)

/**
 * Core's slow mode choices for a channel stored at [stored], plus [chosen] in its place when it is
 * none of them, so neither the stored nor a picked odd value stops being listed.
 */
fun slowmodeChoices(stored: Int, chosen: Int): List<Pair<Int, String>> {
    val choices = coreSlowmodeOptions(stored.toUInt()).map { it.seconds.toInt() to it.label }.toMutableList()
    if (choices.none { it.first == chosen }) {
        val at = choices.indexOfFirst { it.first > chosen }
        choices.add(if (at < 0) choices.size else at, chosen to coreSlowmodeLabel(chosen.toUInt()))
    }
    return choices
}

/** Core's bitrate choices, with the stored and picked rates listed whatever they are. */
private fun bitrateChoices(stored: Int?, chosen: Int?): List<Pair<Int?, String>> =
    coreBitrateOptions(listOf(stored?.toUInt(), chosen?.toUInt())).map { it.kbps?.toInt() to it.label }

private fun ChannelType.kind() = if (this == ChannelType.Voice) ChannelKind.VOICE else ChannelKind.TEXT

/** A channel Create channel made, until its opener has acted on it (it survives a rotation). */
data class CreatedChannel(val id: String, val type: ChannelType, val origin: CreateOrigin)

/** Edit channel's state over the saved channel: [draft] null follows what the server has. */
data class ChannelEditState(
    val channelId: String,
    val draft: ChannelEdits? = null,
    /** Save was pressed: the name's problem shows from then on. */
    val tried: Boolean = false,
    val saving: Boolean = false,
    val saveError: String? = null,
    val flagged: Boolean = false,
    val notice: String? = null,
    val confirmDelete: Boolean = false,
    val deleting: Boolean = false,
    val deleteError: String? = null,
)

/** What the store holds: everything Settings > Channels, Edit channel and Create channel show. */
data class ChannelAdminState(
    val rights: CommunityRights? = null,
    val channels: Load<List<ChannelAdminItem>> = Load.Loading,
    /** The server's voice rooms can set a bitrate: Edit channel offers it only then. */
    val takesBitrate: Boolean = false,
    val create: CreateChannelModel? = null,
    val created: CreatedChannel? = null,
    /** The row whose actions sheet is open. */
    val open: String? = null,
    val moving: String? = null,
    val moveError: String? = null,
    /**
     * The channel whose deletion is being asked about, held as it was asked: core takes the row
     * out of its list before the server answers, and the question must stay until it does.
     */
    val confirmDelete: ChannelAdminItem? = null,
    val deleting: Boolean = false,
    val deleteError: String? = null,
    val edit: ChannelEditState? = null,
    /**
     * Channels whose delete is on its way, as they were: core removes the row at once and puts it
     * back if the server refuses, so until the answer a missing row is not a gone channel.
     */
    val pendingDeletes: Map<String, ChannelAdminItem> = emptyMap(),
    /** The page left while a delete was on its way: its answer closes the question instead of showing. */
    internal val pageLeft: Boolean = false,
) {
    private val ready: List<ChannelAdminItem>? get() = (channels as? Load.Ready)?.value

    /** [id] as listed, or as it was while its delete is on its way. */
    fun channel(id: String?): ChannelAdminItem? = id?.let { ready?.firstOrNull { channel -> channel.id == it } ?: pendingDeletes[it] }

    /** [id] is gone for good: not listed, and no delete of it is waiting on the server. */
    fun gone(id: String): Boolean = channels is Load.Ready && channel(id) == null

    /** Settings > Channels. */
    fun page() = ChannelsPageModel(
        channels = channels,
        rights = ChannelRights.of(rights),
        open = open,
        moving = moving,
        moveError = moveError,
        confirmDelete = confirmDelete,
        deleting = deleting,
        deleteError = deleteError,
    )

    /** Edit channel for [channelId]: Loading while the list is, or once the channel is gone (its page closes). */
    fun editForm(channelId: String): Load<ChannelEditForm> {
        (channels as? Load.Failed)?.let { return it }
        val channel = channel(channelId) ?: return Load.Loading
        val edit = edit?.takeIf { it.channelId == channelId } ?: ChannelEditState(channelId)
        val channelRights = ChannelRights.of(rights)
        val draft = edit.draft ?: ChannelEdits.of(channel)
        val slowmode = channel.type == ChannelType.Text
        val bitrate = channel.type == ChannelType.Voice && takesBitrate
        return Load.Ready(
            ChannelEditForm(
                channel = channel,
                draft = draft,
                canEdit = channelRights.update,
                canDelete = canDeleteChannel(channel, channelRights),
                canMembers = canManageMembers(channel, channelRights),
                canWebhooks = canManageWebhooks(channel, channelRights),
                canPermissions = canManagePermissions(channel),
                nameError = if (edit.tried) channelNameError(draft.name) else null,
                changes = channelChanges(channel, draft),
                saving = edit.saving,
                saveError = edit.saveError,
                flagged = edit.flagged,
                notice = edit.notice,
                confirmDelete = edit.confirmDelete,
                deleting = edit.deleting,
                deleteError = edit.deleteError,
                slowmodeOptions = if (slowmode) slowmodeChoices(channel.slowmodeSeconds, draft.slowmodeSeconds) else emptyList(),
                slowmodeHelper = if (slowmode) coreSlowmodeHelper() else "",
                bitrateOptions = if (bitrate) bitrateChoices(channel.voiceBitrateKbps, draft.bitrateKbps) else emptyList(),
                bitrateHelper = if (bitrate) coreBitrateHelp(draft.bitrateKbps?.toUInt()) else "",
                bitrateLabel = if (bitrate) coreBitrateLabel() else "",
            ),
        )
    }
}

/**
 * One community's channels as their settings manage them (the web's `ChannelsSection`,
 * `CreateChannelDialog` and `EditChannelDialog`'s General): the list, Create channel, the row
 * actions (move, edit, delete) and Edit channel's draft. It lives in [CoreStore] while the
 * community is on the stack, so a rotation keeps a draft, an open sheet and a call on its way.
 * Read now and on core's bursts that name the community's channels or permissions ([refresh]).
 */
class CommunityChannelsStore(
    val communityId: String,
    private val backend: ChannelAdminBackend,
    private val scope: CoroutineScope,
) {
    /** A read's snapshot and its store must not interleave with another read's. */
    private val readLock = Any()
    private val state = MutableStateFlow(ChannelAdminState())

    val model: StateFlow<ChannelAdminState> = state

    fun read() {
        synchronized(readLock) {
            readRights()
            readChannels()
        }
    }

    private fun readRights() {
        synchronized(readLock) {
            val rights = backend.rights(communityId)
            state.update { it.copy(rights = rights) }
        }
    }

    private fun readChannels() {
        synchronized(readLock) {
            val channels = backend.channels(communityId)
            val takesBitrate = backend.takesChannelBitrate()
            state.update { it.copy(channels = channels, takesBitrate = takesBitrate) }
        }
    }

    /**
     * Core's burst named [views] ([requested]: a refresh asks for everything): the list on its
     * channels' key (every message's unread bump names it), the rights only on theirs.
     */
    fun refresh(views: Set<ViewKey>, requested: Boolean) {
        val all = requested || ViewKey.Session in views
        if (all || ViewKey.InstancePermissions in views || views.any { it is ViewKey.CommunityPermissions && it.communityId == communityId }) readRights()
        if (all || views.any { it is ViewKey.Channels && it.communityId == communityId }) readChannels()
    }

    /**
     * Settings > Channels left the stack: its sheet, question and errors go with it, so the next
     * visit starts clean. A delete on its way keeps its question until it lands, then goes too.
     */
    fun leavePage() = state.update {
        it.copy(
            open = null,
            moveError = null,
            confirmDelete = if (it.deleting) it.confirmDelete else null,
            deleteError = null,
            pageLeft = it.deleting,
        )
    }

    // ----- Create channel --------------------------------------------------------------------------

    fun openCreate(origin: CreateOrigin) = state.update { it.copy(create = CreateChannelModel(origin = origin)) }

    /** Closed, unless the server has the channel already (it lands as [ChannelAdminState.created]). */
    fun closeCreate() = state.update { if (it.create?.busy == true) it else it.copy(create = null) }

    fun setCreateName(name: String) = state.update { it.copy(create = it.create?.copy(name = name, error = null)) }

    fun setCreateType(type: ChannelType) = state.update { it.copy(create = it.create?.copy(type = type)) }

    fun setCreatePrivate(isPrivate: Boolean) = state.update { it.copy(create = it.create?.copy(isPrivate = isPrivate)) }

    fun create() {
        var start: CreateChannelModel? = null
        state.update { current ->
            val sheet = current.create ?: return@update current
            if (sheet.busy) return@update current
            val ok = channelNameError(sheet.name) == null
            val next = sheet.copy(tried = true, busy = ok, error = null)
            if (ok) start = next
            current.copy(create = next)
        }
        val sheet = start ?: return
        val draft = ChannelDraft(sheet.name.trim(), sheet.type.kind(), sheet.isPrivate, 0u)
        scope.launch {
            try {
                val id = backend.createChannel(communityId, draft)
                state.update { it.copy(create = null, created = CreatedChannel(id, sheet.type, sheet.origin)) }
                read()
            } catch (failure: CoreException) {
                val message = failureText(failure, ChannelText.CREATE_FAILED)
                state.update { it.copy(create = it.create?.copy(busy = false, error = message)) }
            }
        }
    }

    /** The opener has acted on [created] (opened the channel, or not). */
    fun consumeCreated(created: CreatedChannel) = state.update { if (it.created == created) it.copy(created = null) else it }

    // ----- the list's rows -------------------------------------------------------------------------

    fun openRow(channelId: String?) = state.update { it.copy(open = channelId, moveError = null) }

    /** One place up or down among its own kind; one move at a time. */
    fun move(channelId: String, up: Boolean) {
        var started = false
        state.update { current ->
            if (current.moving != null) return@update current
            started = true
            current.copy(moving = channelId, moveError = null)
        }
        if (!started) return
        val label = state.value.channel(channelId)?.let(::channelLabel) ?: "the channel"
        scope.launch {
            val error = try {
                backend.moveChannel(channelId, if (up) ChannelMove.UP else ChannelMove.DOWN)
                null
            } catch (failure: CoreException) {
                failureText(failure, ChannelText.moveFailed(label))
            }
            // The list first, then the button back: a second tap never moves from a stale place.
            read()
            state.update { it.copy(moving = null, moveError = error) }
        }
    }

    /** Asks about deleting [channelId]; nothing while another delete is on its way. */
    fun askDelete(channelId: String) = state.update { current ->
        val channel = current.channel(channelId)
        if (current.deleting || channel == null) current else current.copy(confirmDelete = channel, deleteError = null, pageLeft = false)
    }

    fun cancelDelete() = state.update { if (it.deleting) it else it.copy(confirmDelete = null, deleteError = null) }

    fun confirmDelete() {
        var target: ChannelAdminItem? = null
        state.update { current ->
            val channel = current.confirmDelete
            if (current.deleting || channel == null) return@update current
            target = channel
            current.copy(deleting = true, deleteError = null, pendingDeletes = current.pendingDeletes + (channel.id to channel))
        }
        val channel = target ?: return
        scope.launch {
            val error = delete(channel.id)
            state.update {
                when {
                    error == null || it.pageLeft -> it.copy(deleting = false, confirmDelete = null, deleteError = null, pageLeft = false)
                    else -> it.copy(deleting = false, deleteError = error)
                }
            }
        }
    }

    /**
     * Deletes [channelId] (listed in [ChannelAdminState.pendingDeletes] by the caller until the
     * answer): the server's refusal in its words, or null. The list is read either way, so a
     * refused channel is back in it.
     */
    private suspend fun delete(channelId: String): String? {
        val error = try {
            backend.deleteChannel(channelId)
            null
        } catch (failure: CoreException) {
            failureText(failure, ChannelText.DELETE_FAILED)
        }
        readChannels()
        state.update { it.copy(pendingDeletes = it.pendingDeletes - channelId) }
        return error
    }

    // ----- Edit channel ----------------------------------------------------------------------------

    /** Edit channel for [channelId] is on screen: a draft for another channel goes, its own stays. */
    fun openEditor(channelId: String) = state.update {
        if (it.edit?.channelId == channelId) it else it.copy(edit = ChannelEditState(channelId))
    }

    /** No Edit channel for [channelId] is on the stack any more: its draft goes. */
    fun forgetEditor(keep: Set<String>) = state.update { current ->
        if (current.edit != null && current.edit.channelId !in keep) current.copy(edit = null) else current
    }

    /**
     * Changes [channelId]'s editor state. One that isn't there (dropped by a stack change racing
     * the page's opening) starts afresh, so the fields never stop taking input.
     */
    private fun edit(channelId: String, change: (ChannelEditState, ChannelEdits) -> ChannelEditState) = state.update { current ->
        val saved = current.channel(channelId) ?: return@update current
        val edit = current.edit?.takeIf { it.channelId == channelId } ?: ChannelEditState(channelId)
        current.copy(edit = change(edit, edit.draft ?: ChannelEdits.of(saved)))
    }

    private fun ChannelEditState.edited(draft: ChannelEdits) = copy(draft = draft, saveError = null, flagged = false, notice = null)

    fun setName(channelId: String, name: String) = edit(channelId) { edit, draft -> edit.edited(draft.copy(name = name)) }

    fun setSlowmode(channelId: String, seconds: Int) = edit(channelId) { edit, draft -> edit.edited(draft.copy(slowmodeSeconds = seconds)) }

    fun setBitrate(channelId: String, kbps: Int?) = edit(channelId) { edit, draft -> edit.edited(draft.copy(bitrateKbps = kbps)) }

    fun resetEdits(channelId: String) = edit(channelId) { edit, _ ->
        if (edit.saving) edit else edit.copy(draft = null, tried = false, saveError = null, flagged = false)
    }

    /** Back with unsaved changes: the bar says so, and the page stays. */
    fun flag(channelId: String) = edit(channelId) { edit, _ -> edit.copy(flagged = true) }

    /** Save: what changed goes in one `update_channel` (core sends only the fields that differ). */
    fun save(channelId: String) {
        var send: ChannelDraft? = null
        state.update { current ->
            val edit = current.edit?.takeIf { it.channelId == channelId } ?: return@update current
            val saved = current.channel(channelId) ?: return@update current
            val draft = edit.draft ?: return@update current
            if (edit.saving) return@update current
            if (channelNameError(draft.name) != null) return@update current.copy(edit = edit.copy(tried = true))
            send = ChannelDraft(draft.name.trim(), saved.type.kind(), saved.isPrivate, draft.slowmodeSeconds.toUInt(), draft.bitrateKbps?.toUInt())
            current.copy(edit = edit.copy(tried = true, saving = true, saveError = null, flagged = false))
        }
        val draft = send ?: return
        scope.launch {
            val error = try {
                backend.updateChannel(channelId, draft)
                read()
                null
            } catch (failure: CoreException) {
                failureText(failure, ChannelText.SAVE_FAILED)
            }
            state.update { current ->
                val edit = current.edit?.takeIf { it.channelId == channelId } ?: return@update current
                current.copy(
                    edit = if (error == null) {
                        edit.copy(draft = null, tried = false, saving = false, notice = ChannelText.SAVED)
                    } else {
                        edit.copy(saving = false, saveError = error)
                    },
                )
            }
        }
    }

    fun askDeleteEdited(channelId: String) = edit(channelId) { edit, _ -> edit.copy(confirmDelete = true, deleteError = null) }

    fun cancelDeleteEdited(channelId: String) = edit(channelId) { edit, _ ->
        if (edit.deleting) edit else edit.copy(confirmDelete = false, deleteError = null)
    }

    /** Deletes the edited channel; once it's gone from the list its page closes (the host's). */
    fun confirmDeleteEdited(channelId: String) {
        var started = false
        state.update { current ->
            val edit = current.edit?.takeIf { it.channelId == channelId } ?: return@update current
            val channel = current.channel(channelId) ?: return@update current
            if (edit.deleting || !edit.confirmDelete) return@update current
            started = true
            current.copy(
                edit = edit.copy(deleting = true, deleteError = null),
                pendingDeletes = current.pendingDeletes + (channelId to channel),
            )
        }
        if (!started) return
        scope.launch {
            val error = delete(channelId)
            state.update { current ->
                val edit = current.edit?.takeIf { it.channelId == channelId } ?: return@update current
                current.copy(edit = if (error == null) edit.copy(deleting = false, confirmDelete = false) else edit.copy(deleting = false, deleteError = error))
            }
        }
    }
}

