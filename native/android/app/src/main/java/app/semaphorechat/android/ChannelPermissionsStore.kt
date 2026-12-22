// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.screens.ChannelAdminItem
import app.semaphorechat.android.screens.ChannelPermissionsInfo
import app.semaphorechat.android.screens.ChannelPermissionsModel
import app.semaphorechat.android.screens.ChannelPermissionsText
import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.OverrideRow
import app.semaphorechat.android.screens.OverrideTarget
import app.semaphorechat.android.screens.PresetCard
import app.semaphorechat.android.screens.PresetChoice
import app.semaphorechat.android.screens.PresetRole
import app.semaphorechat.android.screens.canTurnOffAttach
import app.semaphorechat.android.screens.choosePreset
import app.semaphorechat.android.screens.errorText
import app.semaphorechat.android.screens.presetBlock
import app.semaphorechat.android.screens.presetDirty
import app.semaphorechat.android.screens.sameChoice
import app.semaphorechat.android.screens.togglePoster
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import uniffi.semaphore.ChannelOverwritesView
import uniffi.semaphore.ChannelPreset
import uniffi.semaphore.CoreException
import uniffi.semaphore.LoadState
import uniffi.semaphore.OverwriteTarget
import uniffi.semaphore.OverwritesDraft
import uniffi.semaphore.SemaphoreCoreInterface
import uniffi.semaphore.ViewKey

/** The calls a channel's Permissions page makes on core; a fake in the unit tests. */
interface ChannelPermissionsBackend {
    fun read(communityId: String, channelId: String): PermissionsRead
    /** The roles at or above the user that [choice] keeps (core's `build_preset` preview). */
    fun preview(channelId: String, choice: PresetChoice): List<String>
    /** Builds [choice]'s set and replaces the channel's with it, if it is still at [expectedRevision]. */
    suspend fun save(channelId: String, choice: PresetChoice, expectedRevision: String?)
}

/**
 * A read of the channel's permissions: the page's data, and core's last read of the overrides
 * failing ([failure], its words) even while what came before still shows (a save waiting on that
 * read must end). A failed read of the roles or the rights fails a first load, but doesn't end a
 * wait: it isn't the read that shows the save.
 */
data class PermissionsRead(
    val info: Load<ChannelPermissionsInfo>,
    val failure: String? = null,
    /** Core is reading the overrides again: [info] may be from before the last change. */
    val rereading: Boolean = false,
    /** The stored set's revision as core has it, even where [info] couldn't be read. */
    val revision: String? = null,
)

/** [ChannelPermissionsBackend] over core. */
class CoreChannelPermissions(private val core: SemaphoreCoreInterface) : ChannelPermissionsBackend {
    override fun read(communityId: String, channelId: String): PermissionsRead {
        // The overrides' own state covers only them: the roles and the user's standing (which
        // decide `editable`, `below_me` and what each preset needs) load apart, so the page waits
        // for all three rather than show "not editable, no roles" for a moment.
        val rolesState = core.roles(communityId).state
        val rightsState = core.communityPermissions(communityId).state
        val view = core.channelOverwrites(channelId)
        return permissionsRead(view, listOf(rolesState, rightsState))
    }

    override fun preview(channelId: String, choice: PresetChoice): List<String> =
        core.buildPreset(channelId, choice.card.core(), choice.postRoleIds, choice.membersCanAttach).autoAllowedRoleIds

    override suspend fun save(channelId: String, choice: PresetChoice, expectedRevision: String?) {
        val built = core.buildPreset(channelId, choice.card.core(), choice.postRoleIds, choice.membersCanAttach)
        core.replaceChannelOverwrites(channelId, OverwritesDraft(built.preset, built.overwrites, expectedRevision))
    }
}

/**
 * The page's data from core's view, once it and every one of [others] (the roles, the rights) is
 * ready; the first failure otherwise. [PermissionsRead.failure] is the overrides' own.
 */
fun permissionsRead(view: ChannelOverwritesView, others: List<LoadState>): PermissionsRead {
    fun words(state: LoadState) = (state as? LoadState.Failed)?.let { errorText(it.error.code, it.error.message) }
    val states = listOf(view.state) + others
    val failed = states.firstNotNullOfOrNull(::words)
    val info = when {
        failed != null -> Load.Failed(failed)
        states.any { it == LoadState.Loading } -> Load.Loading
        else -> Load.Ready(permissionsInfo(view))
    }
    return PermissionsRead(info, words(view.state), view.rereading, view.revision)
}

fun permissionsInfo(view: ChannelOverwritesView): ChannelPermissionsInfo = ChannelPermissionsInfo(
    // Core reads a read-only kind back with attach off (it denies it to everyone); the switch is
    // Normal's, so outside Normal it starts on, and picking Normal doesn't take files away.
    stored = presetCard(view.detected.preset).let { card ->
        PresetChoice(card, view.detected.postRoleIds, view.detected.membersCanAttach || card != PresetCard.Normal).normalized()
    },
    overrides = view.overwrites.map { row ->
        OverrideRow(
            target = when (val target = row.target) {
                is OverwriteTarget.Everyone -> OverrideTarget.Everyone
                is OverwriteTarget.Role -> OverrideTarget.Role(target.roleId, target.name, row.roleMissing)
            },
            allow = row.allow,
            deny = row.deny,
        )
    },
    editable = view.editable,
    roles = view.roles.map { PresetRole(it.id, it.name, it.belowMe) },
    missing = view.presetAccess.associate { presetCard(it.preset) to it.missing },
    defaultPosters = view.defaultPostRoleIds,
    revision = view.revision,
)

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

/** What the store holds for the page. */
data class ChannelPermissionsState(
    val info: Load<ChannelPermissionsInfo> = Load.Loading,
    /** The user's choice; null follows the stored set. */
    val draft: PresetChoice? = null,
    /**
     * The stored set's revision when [draft] first differed from it: what a save expects to
     * replace. Null (after a refusal because the set changed, once a change under the choice is
     * shown, and after a taken save that didn't come back as sent): the one shown when saving.
     */
    val basis: String? = null,
    /** Core's preview for [draft]; null until it answers. */
    val autoAllowed: List<String>? = null,
    val saving: Boolean = false,
    /** The server took the save and core's re-read doesn't show it yet: the choice stays until it does. */
    val landing: Boolean = false,
    /** What was sent, and the stored set when it went: the re-read is checked against both. */
    val sent: PresetChoice? = null,
    val before: PresetChoice? = null,
    val saveError: String? = null,
    /** The last save was refused because the set changed: the server's words, until Save or Reset. */
    val conflict: String? = null,
    /** Core is reading the set again. */
    val rereading: Boolean = false,
    val flagged: Boolean = false,
    val notice: String? = null,
    val changedElsewhere: Boolean = false,
) {
    fun page(channel: ChannelAdminItem) = ChannelPermissionsModel(
        channel = channel,
        info = info,
        draft = draft,
        autoAllowed = autoAllowed?.takeIf { draft != null },
        saving = saving || landing,
        saveError = saveError,
        flagged = flagged,
        notice = notice,
        conflict = conflict,
        readingAgain = conflict != null && rereading,
        // A save refused for that reason says it already.
        changedElsewhere = changedElsewhere && saveError == null && conflict == null,
    )
}

/**
 * A channel's Permissions: the preset choice over the stored set, saved as a whole with the
 * unsaved-changes bar. Lives in [CoreStore] while the page is on the stack (a rotation keeps the
 * choice and a save on its way).
 *
 * Core changes nothing before the server answers and reads the set again after, so Save stays
 * busy until the answer, and a save the server took keeps the choice until core's read shows it.
 * A save says which revision of the set it was made on, and the server refuses it if another admin
 * has changed the set since: the choice stays, to check and save again. (A server too old for
 * revisions lets the last save win.) A change landing under an unsaved choice is said at once.
 */
class ChannelPermissionsStore(
    val channelId: String,
    private val communityId: String,
    private val backend: ChannelPermissionsBackend,
    private val scope: CoroutineScope,
) {
    private val state = MutableStateFlow(ChannelPermissionsState())

    val model: StateFlow<ChannelPermissionsState> = state

    /** Reads are one at a time, each applied before the next starts: an older read never lands over a newer one. */
    private val reading = Any()

    fun read() = synchronized(reading) {
        val read = backend.read(communityId, channelId)
        state.update { landed(it, read) }
    }

    /**
     * [read] applied: a stored set that moved under an unsaved choice is said; a save waiting on
     * core's read ends once the read shows it (or someone else's, or core's failure to read).
     */
    private fun landed(before: ChannelPermissionsState, read: PermissionsRead): ChannelPermissionsState {
        val current = before.copy(rereading = read.rereading)
        val was = (current.info as? Load.Ready)?.value
        val info = (read.info as? Load.Ready)?.value
        if (info == null) {
            // Nothing new to show: the last set keeps showing; the overrides' own failed read ends a wait with its words.
            // After a refused save the set shown is the old one: a failed read takes its place.
            if (was == null || (current.conflict != null && read.failure != null)) return current.copy(info = read.info)
            val failure = read.failure
            return if (current.landing && failure != null) {
                current.copy(landing = false, sent = null, before = null, basis = read.revision, saveError = ChannelPermissionsText.recheckFailed(failure))
            } else {
                current
            }
        }
        var next = current.copy(info = read.info)
        val pickable = info.pickable
        if (current.landing) {
            val sent = current.sent
            val before = current.before
            next = when {
                sent == null || sameChoice(info.stored, sent, pickable) ->
                    next.copy(landing = false, sent = null, before = null, draft = null, autoAllowed = null, notice = ChannelPermissionsText.SAVED)
                // Someone else's set landed: the choice stays, unsaved, to check and save again.
                before != null && !sameChoice(info.stored, before, pickable) ->
                    next.copy(landing = false, sent = null, before = null, basis = null, saveError = ChannelPermissionsText.CHANGED_WHILE_SAVING)
                else -> next
            }
            return next
        }
        val draft = current.draft ?: return next
        if (current.saving || (current.conflict != null && read.rereading)) return next
        return when {
            // The stored set caught up with the choice: nothing is unsaved any more.
            !presetDirty(draft, info.stored, pickable) -> next.copy(draft = null, autoAllowed = null, saveError = null, conflict = null, changedElsewhere = false)
            // Nothing was changed in it (picked and picked back): it follows the stored set.
            current.conflict == null && was != null && sameChoice(draft, was.stored, pickable) -> next.copy(draft = null, autoAllowed = null)
            // The page shows theirs, so saving again is made on it.
            was != null && !sameChoice(was.stored, info.stored, pickable) -> next.copy(changedElsewhere = true, basis = null)
            else -> next
        }
    }

    fun refresh(views: Set<ViewKey>, requested: Boolean) {
        val mine = views.any {
            (it is ViewKey.ChannelOverwrites && it.channelId == channelId) ||
                (it is ViewKey.Roles && it.communityId == communityId) ||
                (it is ViewKey.CommunityPermissions && it.communityId == communityId)
        }
        if (requested || mine || ViewKey.Session in views || ViewKey.InstancePermissions in views) read()
    }

    /** Changes the choice, when the page is editable and nothing is on its way; then asks core which roles it keeps. */
    private fun choose(change: (ChannelPermissionsInfo, PresetChoice) -> PresetChoice?) {
        var chosen: PresetChoice? = null
        state.update { current ->
            val info = (current.info as? Load.Ready)?.value ?: return@update current
            if (!info.editable || current.saving || current.landing) return@update current
            val choice = current.draft ?: info.stored
            val next = change(info, choice) ?: return@update current
            if (next == choice) return@update current
            chosen = next
            val fresh = current.draft == null || !presetDirty(current.draft, info.stored, info.pickable)
            // Theirs chosen: the refusal is over, and doesn't return with a later edit.
            val theirs = !current.rereading && !presetDirty(next, info.stored, info.pickable)
            current.copy(
                conflict = current.conflict.takeUnless { theirs },
                draft = next, autoAllowed = null, saveError = null, flagged = false, notice = null,
                basis = if (fresh) info.revision else current.basis,
                changedElsewhere = !theirs && current.changedElsewhere && current.saveError == null,
            )
        }
        val choice = chosen ?: return
        scope.launch {
            val kept = backend.preview(channelId, choice)
            state.update { if (it.draft == choice) it.copy(autoAllowed = kept) else it }
        }
    }

    /** A preset picked: one that can't be chosen (Mods only, Custom, one the user lacks the actions for) does nothing. */
    fun pick(card: PresetCard) = choose { info, choice ->
        if (!card.builds || presetBlock(card, choice.card, info.missing[card].orEmpty()) != null) {
            null
        } else {
            choosePreset(choice, card, info.defaultPosters)
        }
    }

    /** A poster's switch: only a role below the user's. */
    fun poster(roleId: String) = choose { info, choice ->
        if (!choice.card.hasPosters || roleId !in info.pickable) null else togglePoster(choice, roleId)
    }

    /** Normal's attach switch: off only when the user holds Attach files. */
    fun setAttach(on: Boolean) = choose { info, choice ->
        if (choice.card != PresetCard.Normal || (!on && !canTurnOffAttach(info))) null else choice.copy(membersCanAttach = on)
    }

    fun reset() = state.update {
        if (it.saving || it.landing) it else it.copy(draft = null, autoAllowed = null, saveError = null, conflict = null, flagged = false, changedElsewhere = false)
    }

    /** Back with unsaved changes: the bar says so, and the page stays. */
    fun flag() = state.update { it.copy(flagged = true) }

    fun save() {
        var send: PresetChoice? = null
        var expected: String? = null
        state.update { current ->
            val info = (current.info as? Load.Ready)?.value ?: return@update current
            val draft = current.draft ?: return@update current
            if (!info.editable || current.saving || current.landing || (current.conflict != null && current.rereading)) return@update current
            if (!presetDirty(draft, info.stored, info.pickable)) return@update current
            send = draft
            expected = current.basis ?: info.revision
            current.copy(saving = true, saveError = null, conflict = null, flagged = false, changedElsewhere = false, before = info.stored)
        }
        val choice = send ?: return
        scope.launch {
            var changed = false
            val error = try {
                backend.save(channelId, choice, expected)
                null
            } catch (failure: CoreException) {
                changed = failure is CoreException.Refused && failure.code == "CONFLICT"
                failureText(failure, ChannelPermissionsText.SAVE_FAILED)
            }
            state.update {
                if (error != null) {
                    it.copy(
                        saving = false,
                        before = null,
                        saveError = if (changed) ChannelPermissionsText.NOT_SAVED else error,
                        conflict = error.takeIf { changed },
                        // Core reads the set again now; [read] says when it has.
                        rereading = changed,
                        basis = if (changed) null else it.basis,
                    )
                } else {
                    it.copy(saving = false, landing = true, sent = choice)
                }
            }
            read()
        }
    }
}

