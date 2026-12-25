// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.kit.TriStateValue
import app.semaphorechat.android.screens.AccessModel
import app.semaphorechat.android.screens.ChannelAdminItem
import app.semaphorechat.android.screens.ChannelPermissionsInfo
import app.semaphorechat.android.screens.ChannelPermissionsModel
import app.semaphorechat.android.screens.ChannelPermissionsText
import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.MatrixActionGroup
import app.semaphorechat.android.screens.MatrixActionRow
import app.semaphorechat.android.screens.MatrixModel
import app.semaphorechat.android.screens.PresetCard
import app.semaphorechat.android.screens.PresetCardState
import app.semaphorechat.android.screens.PresetChoice
import app.semaphorechat.android.screens.PresetRole
import app.semaphorechat.android.screens.ViewRoleRow
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch
import uniffi.semaphore.AccessBase
import uniffi.semaphore.AccessDraft
import uniffi.semaphore.AccessMatrix
import uniffi.semaphore.AccessPreview
import uniffi.semaphore.AccessTexts
import uniffi.semaphore.ChannelOverwritesView
import uniffi.semaphore.ChannelPreset
import uniffi.semaphore.CoreException
import uniffi.semaphore.LoadState
import uniffi.semaphore.LockReason
import uniffi.semaphore.OverrideState
import uniffi.semaphore.OverwriteRow
import uniffi.semaphore.OverwriteTarget
import uniffi.semaphore.PresetChoice as CorePresetChoice
import uniffi.semaphore.SemaphoreCoreInterface
import uniffi.semaphore.ViewKey
import uniffi.semaphore.allowAboveWarning
import uniffi.semaphore.audienceNow
import uniffi.semaphore.audienceWarning
import uniffi.semaphore.canTurnOffAttach
import uniffi.semaphore.choosePreset
import uniffi.semaphore.keptFor
import uniffi.semaphore.lockText
import uniffi.semaphore.presetBlock
import uniffi.semaphore.presetBuilds
import uniffi.semaphore.presetHasPosters
import uniffi.semaphore.presetsOffered
import uniffi.semaphore.storedSetLines
import uniffi.semaphore.summarizeOverwrites
import uniffi.semaphore.togglePoster

/** The calls a channel's Permissions makes on core; a fake in the unit tests. The rules are core's. */
interface ChannelPermissionsBackend {
    fun read(communityId: String, channelId: String): PermissionsRead
    fun texts(): AccessTexts
    /** Null while core can't judge the draft (a role still loading): it may well have changes. */
    fun preview(draft: AccessDraft): AccessPreview?
    fun matrix(draft: AccessDraft, roleId: String?): AccessMatrix?
    /** The draft moved onto what is stored now: what the user didn't change follows it. */
    fun rebase(draft: AccessDraft): AccessDraft
    fun setOverride(draft: AccessDraft, roleId: String?, action: String, state: OverrideState): AccessDraft
    fun clear(draft: AccessDraft, roleId: String?): AccessDraft
    fun allowAbove(draft: AccessDraft, roleId: String, action: String): AccessDraft
    fun setView(draft: AccessDraft, roleId: String, on: Boolean): AccessDraft
    fun retry(channelId: String)
    /** Saves the privacy and the permissions together. */
    suspend fun save(draft: AccessDraft)
}

/** A read of the channel's permissions. */
data class PermissionsRead(
    val view: Load<ChannelOverwritesView>,
    /** The draft that shows what is stored; null until the set can be edited. */
    val stored: AccessDraft? = null,
    /** A stored row names a role that hasn't arrived. */
    val roleLoading: Boolean = false,
    /** Core is reading the set again: [stored] may be from before the last change. */
    val rereading: Boolean = false,
)

/** [ChannelPermissionsBackend] over core. */
class CoreChannelPermissions(private val core: SemaphoreCoreInterface) : ChannelPermissionsBackend {
    override fun read(communityId: String, channelId: String): PermissionsRead {
        // The overrides' own state covers only them: the roles and the user's standing (which
        // decide `editable` and `below_me`) load apart, so the page waits for all three.
        val others = listOf(core.roles(communityId).state, core.communityPermissions(communityId).state)
        val view = core.channelOverwrites(channelId)
        val states = listOf(view.state) + others
        val failed = states.firstNotNullOfOrNull { it as? LoadState.Failed }
        val load = when {
            failed != null -> Load.Failed(viewErrorText(failed.error))
            states.any { it == LoadState.Loading } -> Load.Loading
            else -> Load.Ready(view)
        }
        return PermissionsRead(load, core.accessDraft(channelId), core.accessRoleLoading(channelId), view.rereading)
    }

    override fun texts() = core.accessTexts()
    override fun preview(draft: AccessDraft) = core.accessPreview(draft)
    override fun matrix(draft: AccessDraft, roleId: String?) = core.accessMatrix(draft, roleId)
    override fun rebase(draft: AccessDraft) = core.rebaseAccessDraft(draft)
    override fun setOverride(draft: AccessDraft, roleId: String?, action: String, state: OverrideState) =
        core.setAccessOverride(draft, roleId, action, state)
    override fun clear(draft: AccessDraft, roleId: String?) = core.clearAccessOverrides(draft, roleId)
    override fun allowAbove(draft: AccessDraft, roleId: String, action: String) = core.allowAbove(draft, roleId, action)
    override fun setView(draft: AccessDraft, roleId: String, on: Boolean) = core.setAccessView(draft, roleId, on)
    override fun retry(channelId: String) = core.retryAccess(channelId)
    override suspend fun save(draft: AccessDraft) = core.saveChannelAccess(draft)
}

/** What the store holds for the two pages. */
data class ChannelPermissionsState(
    val info: Load<ChannelPermissionsInfo> = Load.Loading,
    /** The draft, kept while the set can't be read; it shows what is stored until changed. */
    val draft: AccessDraft? = null,
    val access: AccessModel? = null,
    val matrix: MatrixModel? = null,
    /** The advanced page's target; null is @everyone. */
    val target: String? = null,
    val roleLoading: String? = null,
    val saving: Boolean = false,
    val saveError: String? = null,
    /** The last save was refused because the set changed: core's words, until it is dealt with. */
    val conflict: String? = null,
    /** The last save only half landed (an older server): the draft moves onto what is stored. */
    val halfSaved: Boolean = false,
    /** Core is reading the set again. */
    val rereading: Boolean = false,
    val flagged: Boolean = false,
    val notice: String? = null,
    val changedElsewhere: Boolean = false,
    /** Core's sentence for a refusal after which theirs already has every change. */
    val nothingLeft: String = "",
    /** The kept draft has changes, as core last judged it: it holds even while the page can't show it. */
    val unsaved: Boolean = false,
) {
    fun page(channel: ChannelAdminItem): ChannelPermissionsModel {
        val readingAgain = conflict != null && rereading
        return ChannelPermissionsModel(
            channel = channel,
            info = info,
            access = access,
            matrix = matrix,
            roleLoading = roleLoading,
            saving = saving,
            saveError = saveError,
            flagged = flagged,
            notice = notice,
            conflict = conflict?.let { if (!readingAgain && access?.dirty == false) nothingLeft else it },
            readingAgain = readingAgain,
            // A refused save shows theirs itself; our own save on its way may be what changed it.
            changedElsewhere = changedElsewhere && conflict == null && !saving,
            unsaved = unsaved,
        )
    }
}

/**
 * A channel's Permissions, simple and advanced: one core `AccessDraft` over the stored set, saved
 * as a whole with the unsaved-changes bar. Lives in [CoreStore] while either page is on the stack
 * (a rotation and a move between the pages keep the draft and a save on its way).
 *
 * An untouched draft follows what is stored. A changed one stays as it is while others change the
 * set: the server refuses a save made on an old revision, and the draft then moves onto theirs
 * (core's `rebase`), to check and save again.
 */
class ChannelPermissionsStore(
    val channelId: String,
    private val communityId: String,
    private val backend: ChannelPermissionsBackend,
    private val scope: CoroutineScope,
) {
    private val state = MutableStateFlow(ChannelPermissionsState())

    val model: StateFlow<ChannelPermissionsState> = state

    /** Reads and edits are one at a time: an older read never lands over a newer one, or over an edit. */
    private val lock = Any()

    private val texts by lazy { backend.texts() }

    fun read() = synchronized(lock) {
        val read = backend.read(communityId, channelId)
        state.value = judged(landed(state.value, read))
    }

    private fun landed(before: ChannelPermissionsState, read: PermissionsRead): ChannelPermissionsState {
        val current = before.copy(rereading = read.rereading, nothingLeft = texts.conflictNothingLeft)
        val view = when (val load = read.view) {
            is Load.Ready -> load.value
            is Load.Failed -> return current.copy(info = load)
            // Core reading again keeps what already shows.
            Load.Loading -> return if (current.info is Load.Ready) current else current.copy(info = Load.Loading)
        }
        val next = current.copy(info = Load.Ready(permissionsInfo(view)))
        if (read.roleLoading) return next.copy(roleLoading = texts.roleLoading)
        // It can't be edited just now: the draft is kept for when it can.
        val stored = read.stored ?: return next.copy(info = Load.Loading)
        val shown = next.copy(roleLoading = null)
        val draft = shown.draft ?: return shown.copy(draft = stored, changedElsewhere = false)
        // Core can't judge it just now: it may have changes, so it stays.
        val preview = backend.preview(draft) ?: return shown
        if (!preview.dirty) return shown.copy(draft = stored, changedElsewhere = false)
        val moved = draft.base != stored.base
        return if ((shown.conflict != null || shown.halfSaved) && !read.rereading && moved && !shown.saving) {
            shown.copy(draft = backend.rebase(draft), changedElsewhere = false)
        } else {
            // Not while our own save is on its way: core has the new set before it answers.
            shown.copy(changedElsewhere = !shown.saving && moved && draft.base.permissions() != stored.base.permissions())
        }
    }

    /** [current] with what core makes of its draft. */
    private fun judged(current: ChannelPermissionsState): ChannelPermissionsState {
        val draft = current.draft ?: return current.copy(access = null, matrix = null, unsaved = false)
        if (current.roleLoading != null || current.info !is Load.Ready) return current.copy(access = null, matrix = null)
        // Unknown (a role arrived since the read): what shows stays until core says more.
        val preview = backend.preview(draft) ?: return current
        val matrix = backend.matrix(draft, current.target) ?: return current
        return current.copy(
            unsaved = preview.dirty,
            access = accessModel(draft, preview, current.info.value),
            // A role deleted meanwhile falls back to @everyone.
            target = matrix.roleId,
            matrix = matrixModel(draft, preview, matrix, current.info.value.roles.firstOrNull { it.id == matrix.roleId }?.name.orEmpty()),
        )
    }

    fun refresh(views: Set<ViewKey>, requested: Boolean) {
        val mine = views.any {
            (it is ViewKey.ChannelOverwrites && it.channelId == channelId) ||
                (it is ViewKey.Roles && it.communityId == communityId) ||
                // The privacy on an older server, and who can view the channel.
                (it is ViewKey.Channels && it.communityId == communityId) ||
                // Whether the user is on the private list.
                (it is ViewKey.PrivateMembers && it.channelId == channelId) ||
                (it is ViewKey.CommunityPermissions && it.communityId == communityId)
        }
        if (requested || mine || ViewKey.Session in views || ViewKey.InstancePermissions in views) read()
    }

    /** "Try again": the roles and the set are asked for anew. */
    fun retry() {
        backend.retry(channelId)
        read()
    }

    /** Changes the draft, when the page is editable and nothing is on its way. */
    private fun edit(change: (ChannelPermissionsInfo, AccessDraft) -> AccessDraft) = synchronized(lock) {
        val current = state.value
        val info = (current.info as? Load.Ready)?.value ?: return@synchronized
        val draft = current.draft ?: return@synchronized
        if (!info.editable || current.saving || current.roleLoading != null) return@synchronized
        val next = change(info, draft)
        if (next == draft) return@synchronized
        // Theirs chosen: the refusal is over, and doesn't return with a later edit.
        val theirs = !current.rereading && backend.preview(next)?.dirty == false
        state.value = judged(
            current.copy(
                draft = next,
                conflict = current.conflict.takeUnless { theirs },
                saveError = null,
                flagged = false,
                notice = null,
                changedElsewhere = current.changedElsewhere && !theirs,
            ),
        )
    }

    /** A choice on the simple page replaces what the advanced page made. */
    private fun choose(change: (ChannelPermissionsInfo, PresetChoice) -> PresetChoice?) = edit { info, draft ->
        val choice = choiceOf(draft)
        val next = change(info, choice)
        if (next == null || next == choice) {
            draft
        } else {
            draft.copy(preset = next.card.core(), postRoleIds = next.postRoleIds, membersCanAttach = next.membersCanAttach, rows = null)
        }
    }

    /** A preset picked: one that can't be chosen (Mods only, Custom, one the user lacks the actions for) does nothing. */
    fun pick(card: PresetCard) = choose { info, choice ->
        val preset = card.core()
        if (!presetBuilds(preset) || presetBlock(preset, choice.card.core(), info.missing[card].orEmpty()) != null) {
            null
        } else {
            choosePreset(choice.core(), preset, info.defaultPosters).screens()
        }
    }

    /** A poster's switch: only a role below the user's. */
    fun poster(roleId: String) = choose { info, choice ->
        if (!presetHasPosters(choice.card.core()) || info.roles.none { it.id == roleId && it.belowMe }) {
            null
        } else {
            togglePoster(choice.core(), roleId).screens()
        }
    }

    /** Normal's attach switch: off only when the user holds Attach files. */
    fun setAttach(on: Boolean) = choose { info, choice ->
        if (choice.card != PresetCard.Normal || (!on && !info.canTurnOffAttach)) null else choice.copy(membersCanAttach = on)
    }

    fun setPrivate(on: Boolean) = edit { _, draft -> draft.copy(isPrivate = on.takeIf { it != draft.base.isPrivate }) }

    fun setViewRole(roleId: String, on: Boolean) = edit { _, draft -> backend.setView(draft, roleId, on) }

    fun setTarget(roleId: String?) = synchronized(lock) { state.value = judged(state.value.copy(target = roleId)) }

    fun setOverride(action: String, to: TriStateValue) = edit { _, draft ->
        backend.setOverride(draft, state.value.target, action, to.core())
    }

    fun clearTarget() = edit { _, draft -> backend.clear(draft, state.value.target) }

    fun allowAbove(action: String) = edit { _, draft ->
        state.value.target?.let { backend.allowAbove(draft, it, action) } ?: draft
    }

    /** Drops the draft for what is stored ("Reset" and "Use theirs"). */
    fun reset() = synchronized(lock) {
        if (state.value.saving) return@synchronized
        state.value = state.value.copy(
            draft = null, conflict = null, halfSaved = false, saveError = null, flagged = false, changedElsewhere = false,
        )
        read()
    }

    fun useTheirs() = reset()

    /** Back with unsaved changes: the bar says so, and the page stays. */
    fun flag() = synchronized(lock) { state.value = state.value.copy(flagged = true) }

    fun save() {
        val draft = synchronized(lock) {
            val current = state.value
            if (current.saving || !current.page(NO_CHANNEL).canSave) return
            state.value = current.copy(saving = true, saveError = null, conflict = null, halfSaved = false, flagged = false, changedElsewhere = false)
            current.draft ?: return
        }
        scope.launch {
            var changed = false
            val error = try {
                backend.save(draft)
                null
            } catch (failure: CoreException) {
                changed = failure is CoreException.Refused && failure.code == "CONFLICT"
                failureText(failure, ChannelPermissionsText.SAVE_FAILED)
            }
            synchronized(lock) {
                val current = state.value
                state.value = if (error == null) {
                    // Core has the saved set now: the draft follows it.
                    current.copy(saving = false, draft = null, flagged = false, notice = ChannelPermissionsText.SAVED)
                } else {
                    current.copy(
                        saving = false,
                        saveError = if (changed) ChannelPermissionsText.NOT_SAVED else error,
                        conflict = error.takeIf { changed },
                        halfSaved = listOf(texts.savedChannelNotPermissions, texts.savedPermissionsNotChannel).any { error.contains(it) },
                        // Core reads the set again now; [read] says when it has.
                        rereading = changed,
                    )
                }
                read()
            }
        }
    }

    private companion object {
        val NO_CHANNEL = ChannelAdminItem("", "")
    }
}

/** What the page shows of core's view. */
fun permissionsInfo(view: ChannelOverwritesView) = ChannelPermissionsInfo(
    editable = view.editable,
    roles = view.roles.sortedWith(compareBy({ it.position }, { it.name })).map { PresetRole(it.id, it.name, it.belowMe) },
    missing = view.presetAccess.associate { presetCard(it.preset) to it.missing },
    defaultPosters = view.defaultPostRoleIds,
    canTurnOffAttach = canTurnOffAttach(view.presetAccess),
    storedSummary = summarizeOverwrites(view.overwrites),
)

/** What a stored set says, without the role names: a renamed role isn't a change of permissions. */
private fun AccessBase.permissions() =
    isPrivate to rows.map { Triple((it.target as? OverwriteTarget.Role)?.roleId, it.allow.toSet(), it.deny.toSet()) }.toSet()

/** The draft as the simple page's choice. */
private fun choiceOf(draft: AccessDraft) =
    PresetChoice(presetCard(draft.preset), draft.postRoleIds, draft.membersCanAttach).normalized()

private fun PresetChoice.core() = CorePresetChoice(card.core(), postRoleIds, membersCanAttach)

private fun CorePresetChoice.screens() = PresetChoice(presetCard(preset), postRoleIds, membersCanAttach)

private fun accessModel(draft: AccessDraft, preview: AccessPreview, info: ChannelPermissionsInfo): AccessModel {
    val choice = choiceOf(draft)
    val stored = presetCard(draft.base.detected.preset)
    val kept = info.roles.filter { it.id in preview.keptRoleIds }.map { it.name }
    return AccessModel(
        choice = choice,
        storedCard = stored,
        storedPrivate = draft.base.isPrivate,
        dirty = preview.dirty,
        isPrivate = preview.isPrivate,
        privacyChanged = preview.privacyChanged,
        viewChanged = preview.viewChanged,
        cards = presetsOffered(stored.core(), choice.card.core()).map { preset ->
            val card = presetCard(preset)
            PresetCardState(card, presetBlock(preset, choice.card.core(), info.missing[card].orEmpty()))
        },
        storedLines = storedSetLines(info.storedSummary, stored.title.takeIf { stored != PresetCard.Custom }, draft.base.isPrivate),
        audienceWarning = audienceWarning(preview),
        audienceNow = audienceNow(preview),
        summary = summarizeOverwrites(preview.overwrites),
        keptNote = kept.takeIf { it.isNotEmpty() }?.let(::keptFor),
        viewSupported = preview.viewSupported,
        viewDenied = preview.viewDenied,
        hidesMe = preview.hidesMe,
        viewRoles = preview.viewRoles.map { role ->
            ViewRoleRow(role.roleId, role.name, role.checked, role.locked, role.reason?.let { lockText(it, "READ_CHANNEL") })
        },
        keptRoleIds = preview.keptRoleIds,
    )
}

private fun matrixModel(draft: AccessDraft, preview: AccessPreview, matrix: AccessMatrix, roleName: String) = MatrixModel(
    roleId = matrix.roleId,
    groups = matrix.groups.map { group ->
        MatrixActionGroup(
            group.id,
            group.rows.map { row ->
                MatrixActionRow(
                    action = row.action,
                    state = row.state.kit(),
                    disabled = row.lock.disabled,
                    blocked = row.lock.blocked.mapTo(HashSet()) { it.kit() },
                    reason = row.lock.reason?.let { lockText(it, row.action) },
                    inheritedAllowed = row.inheritedAllowed,
                    allowAboveWarning = row.needsAllowFor.takeIf { it.isNotEmpty() }?.let { allowAboveWarning(roleName, it) },
                )
            },
        )
    },
    hiddenSettings = matrix.hiddenSettings,
    clearable = matrix.clearable,
    customTargets = (draft.rows ?: preview.overwrites).mapTo(HashSet()) { (it.target as? OverwriteTarget.Role)?.roleId },
)

private fun OverrideState.kit() = when (this) {
    OverrideState.ALLOW -> TriStateValue.Allow
    OverrideState.INHERIT -> TriStateValue.Inherit
    OverrideState.DENY -> TriStateValue.Deny
}

private fun TriStateValue.core() = when (this) {
    TriStateValue.Allow -> OverrideState.ALLOW
    TriStateValue.Inherit -> OverrideState.INHERIT
    TriStateValue.Deny -> OverrideState.DENY
}

/** Core's preset as a card; one this app doesn't know shows as Custom. */
fun presetCard(preset: ChannelPreset): PresetCard = when (preset) {
    ChannelPreset.NORMAL -> PresetCard.Normal
    ChannelPreset.READ_ONLY -> PresetCard.ReadOnly
    ChannelPreset.ANNOUNCEMENT -> PresetCard.Announcement
    ChannelPreset.MODS_ONLY -> PresetCard.ModsOnly
    ChannelPreset.CUSTOM, ChannelPreset.UNKNOWN -> PresetCard.Custom
}

private fun PresetCard.core(): ChannelPreset = when (this) {
    PresetCard.Normal -> ChannelPreset.NORMAL
    PresetCard.ReadOnly -> ChannelPreset.READ_ONLY
    PresetCard.Announcement -> ChannelPreset.ANNOUNCEMENT
    PresetCard.ModsOnly -> ChannelPreset.MODS_ONLY
    PresetCard.Custom -> ChannelPreset.CUSTOM
}
