// Semaphore Chat's Android screens. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens

/**
 * A channel's permission presets (the web's `ChannelPermissionsPanel`, desktop's
 * `roles/overrides.rs`): Normal, Read-only, Announcement, Mods only (not offered yet), and Custom
 * for a stored set no preset makes. The overrides themselves are core's to build
 * (`build_preset`); these are the choice and the rules over it.
 */
enum class PresetCard(val title: String, val description: String) {
    Normal("Normal", "Everyone can talk."),
    ReadOnly("Read-only", "Everyone reads. Only chosen roles post or react."),
    Announcement("Announcement", "Only chosen roles post. Everyone can react."),
    ModsOnly("Mods only", "Coming soon. Make the channel private for now."),
    Custom("Custom", "Set with the advanced editor."),
    ;

    /** Choosing it builds a set: Normal, Read-only, Announcement. */
    val builds: Boolean get() = this == Normal || this == ReadOnly || this == Announcement

    /** It has roles that can post. */
    val hasPosters: Boolean get() = this == ReadOnly || this == Announcement
}

/** What the user picks: the preset, who may post (sorted, no repeats), and Normal's attach switch. */
data class PresetChoice(
    val card: PresetCard,
    val postRoleIds: List<String> = emptyList(),
    val membersCanAttach: Boolean = true,
) {
    fun normalized() = copy(postRoleIds = postRoleIds.distinct().sorted())
}

/** A community role as the posters list offers it; [belowMe]: below the user's best role (core decides). */
data class PresetRole(val id: String, val name: String, val belowMe: Boolean)

/** Whom a stored override is for: @everyone, a role, or a role the community no longer has. */
sealed interface OverrideTarget {
    data object Everyone : OverrideTarget
    data class Role(val id: String, val name: String, val missing: Boolean = false) : OverrideTarget
}

/** One stored override row (core's `OverwriteRow`), for the Custom summary. */
data class OverrideRow(val target: OverrideTarget, val allow: List<String> = emptyList(), val deny: List<String> = emptyList())

/** A channel's permissions as core has them (`ChannelOverwritesView`). */
data class ChannelPermissionsInfo(
    /** What the stored overrides are as a preset (core's `detected`). */
    val stored: PresetChoice,
    val overrides: List<OverrideRow> = emptyList(),
    /** MANAGE_CHANNEL_PERMISSIONS here: without it the page is read-only. */
    val editable: Boolean = false,
    /** The community's roles, highest first. */
    val roles: List<PresetRole> = emptyList(),
    /** What the user lacks to apply each preset (core's `preset_access`). */
    val missing: Map<PresetCard, List<String>> = emptyMap(),
    /** Who posts when a read-only kind is first picked (core's `default_post_role_ids`). */
    val defaultPosters: List<String> = emptyList(),
    /** Changes whenever the stored set does; null from a server that doesn't say. */
    val revision: String? = null,
) {
    /** The roles the user may pick as posters. */
    val pickable: Set<String> get() = roles.filter { it.belowMe }.mapTo(HashSet()) { it.id }
}

/**
 * Whether [a] and [b] write the same set as far as the user picks it: the same preset, Normal's
 * attach switch and the pickable posters of a read-only kind. Roles at or above the user are kept
 * by core whatever is picked, and show up in the stored posters, so they don't count; nor does the
 * attach switch outside Normal (core reads a read-only kind back with it off).
 */
fun sameChoice(a: PresetChoice, b: PresetChoice, pickable: Set<String>): Boolean =
    a.card == b.card &&
        (a.card != PresetCard.Normal || a.membersCanAttach == b.membersCanAttach) &&
        (!a.card.hasPosters || a.postRoleIds.filter { it in pickable }.toSet() == b.postRoleIds.filter { it in pickable }.toSet())

/** The choice differs from what's stored (the web's `dirty`): only a preset that builds a set can be saved. */
fun presetDirty(choice: PresetChoice, stored: PresetChoice, pickable: Set<String>): Boolean =
    choice.card.builds && !sameChoice(choice, stored, pickable)

/** The presets in the web's order, with Custom only when the stored set (or the choice) is one. */
fun presetCards(stored: PresetCard, chosen: PresetCard): List<PresetCard> =
    listOf(PresetCard.Normal, PresetCard.ReadOnly, PresetCard.Announcement, PresetCard.ModsOnly) +
        listOfNotNull(PresetCard.Custom.takeIf { stored == PresetCard.Custom || chosen == PresetCard.Custom })

/**
 * Why [card] can't be chosen, or null. Mods only isn't offered yet, Custom only shows what's
 * stored, and Read-only and Announcement need every action they take away ([missing], by core).
 * Normal itself takes nothing away (only its attach switch off does: [canTurnOffAttach]), so it is
 * never blocked, as on the web.
 */
fun presetBlock(card: PresetCard, chosen: PresetCard, missing: List<String>): String? = when (card) {
    PresetCard.ModsOnly -> ChannelPermissionsText.COMING_SOON
    PresetCard.Custom -> ChannelPermissionsText.CUSTOM_ONLY.takeIf { chosen != PresetCard.Custom }
    PresetCard.Normal -> null
    else -> missing.takeIf { it.isNotEmpty() }?.let(ChannelPermissionsText::needs)
}

/** Normal's "Members can attach files" may be turned off: the server refuses to deny an action the user lacks. */
fun canTurnOffAttach(info: ChannelPermissionsInfo): Boolean = info.missing[PresetCard.Normal].isNullOrEmpty()

/**
 * The choice after [card] is pressed: a read-only kind with no posters yet starts with the default
 * ones, and Normal picked from another preset starts with attach on (the switch is Normal's; a
 * read-only kind reads back with it off, and carrying that over would deny files to everyone).
 */
fun choosePreset(choice: PresetChoice, card: PresetCard, defaultPosters: List<String>): PresetChoice {
    val posters = if (card.hasPosters && choice.postRoleIds.isEmpty()) defaultPosters else choice.postRoleIds
    val attach = if (card == PresetCard.Normal && choice.card != PresetCard.Normal) true else choice.membersCanAttach
    return choice.copy(card = card, postRoleIds = posters, membersCanAttach = attach).normalized()
}

/** A poster's switch pressed. */
fun togglePoster(choice: PresetChoice, roleId: String): PresetChoice =
    choice.copy(postRoleIds = if (roleId in choice.postRoleIds) choice.postRoleIds - roleId else choice.postRoleIds + roleId).normalized()

/**
 * The roles shown locked, "Kept automatically": those at or above the user that the set keeps.
 * From core's preview for the choice ([autoAllowed]) when it has answered; before that, for the
 * stored set, the roles at or above the user it allows anything.
 */
fun keptRoles(info: ChannelPermissionsInfo, choice: PresetChoice, autoAllowed: List<String>?): List<String> =
    info.roles.filter { !it.belowMe }.filter { role ->
        if (autoAllowed != null) {
            role.id in autoAllowed
        } else {
            sameChoice(choice, info.stored, info.pickable) &&
                info.overrides.any { row -> row.allow.isNotEmpty() && (row.target as? OverrideTarget.Role)?.id == role.id }
        }
    }.map { it.id }

/** A row's name in the summary: "@everyone", the role's name, or "Deleted role". */
fun overrideTargetName(target: OverrideTarget): String = when (target) {
    OverrideTarget.Everyone -> ChannelPermissionsText.EVERYONE
    is OverrideTarget.Role -> if (target.missing) ChannelPermissionsText.DELETED_ROLE else target.name
}

/** `summarizeOverwrites`: "@everyone: can't send messages, attach files". */
fun summarizeOverrides(rows: List<OverrideRow>): List<String> = rows.map { row ->
    fun list(actions: List<String>) = actions.joinToString(", ") { RoleText.actionLabel(it).lowercase() }
    val parts = listOfNotNull(
        row.allow.takeIf { it.isNotEmpty() }?.let { "can ${list(it)}" },
        row.deny.takeIf { it.isNotEmpty() }?.let { "can't ${list(it)}" },
    )
    "${overrideTargetName(row.target)}: ${parts.joinToString("; ")}"
}

/** The stored set in words, for a refused save: its preset's name where it is one, then each override. */
fun storedSetLines(info: ChannelPermissionsInfo): List<String> =
    if (info.overrides.isEmpty()) {
        listOf(ChannelPermissionsText.NOW_NORMAL)
    } else {
        listOfNotNull(info.stored.card.title.takeIf { info.stored.card != PresetCard.Custom }) + summarizeOverrides(info.overrides)
    }

/** A channel's Permissions page. */
data class ChannelPermissionsModel(
    val channel: ChannelAdminItem,
    val info: Load<ChannelPermissionsInfo> = Load.Loading,
    /** The user's choice; null follows the stored set. */
    val draft: PresetChoice? = null,
    /** Core's preview of the roles the choice keeps; null until it answers. */
    val autoAllowed: List<String>? = null,
    val saving: Boolean = false,
    val saveError: String? = null,
    val flagged: Boolean = false,
    /** "Permissions saved.", until the next change. */
    val notice: String? = null,
    /** A save refused because the stored set changed, in the server's words. */
    val conflict: String? = null,
    /** The set is being read again after that refusal: it isn't shown, and nothing saves over it. */
    val readingAgain: Boolean = false,
    /** Someone else changed the stored set under an unsaved choice. */
    val changedElsewhere: Boolean = false,
) {
    private val ready: ChannelPermissionsInfo? get() = (info as? Load.Ready)?.value

    /** What the page shows chosen. */
    val choice: PresetChoice? get() = draft ?: ready?.stored

    val dirty: Boolean
        get() {
            val info = ready ?: return false
            val choice = draft ?: return false
            return presetDirty(choice, info.stored, info.pickable)
        }

    /** The choices can be changed now. */
    val editable: Boolean get() = ready?.editable == true && !saving
}

class ChannelPermissionsActions(
    val onChoose: (PresetCard) -> Unit = {},
    val onPoster: (String) -> Unit = {},
    val onAttach: (Boolean) -> Unit = {},
    val onReset: () -> Unit = {},
    val onSave: () -> Unit = {},
    val onFlag: () -> Unit = {},
    val onRetry: () -> Unit = {},
)

object ChannelPermissionsText {
    const val TITLE = "Permissions"
    const val ROW = "Who can post, react and attach files"
    const val PRESET = "Channel preset"
    const val LOADING = "Loading permissions"
    const val LOAD_FAILED = "Couldn't load this channel's permissions."
    const val READ_ONLY = "You need Manage channel permissions to change these."
    const val COMING_SOON = "Coming soon"
    const val CUSTOM_ONLY = "A custom set comes from the advanced editor"
    const val ATTACH = "Members can attach files"
    const val ATTACH_DESCRIPTION = "Pictures, videos and other files."
    const val ATTACH_LOCKED = "You need Attach files to turn this off."
    const val POSTERS = "Roles that can post"
    const val POSTERS_EMPTY = "No roles below yours to choose from."
    const val KEPT = "Kept automatically: ranks at or above yours"
    const val KEPT_NOTE = "Locked roles rank at or above yours and keep what they have."
    const val CUSTOM_TITLE = "This channel has custom permissions"
    const val CUSTOM_NONE = "No overrides: everyone has what their roles give."
    const val CUSTOM_REPLACE = "Pick a preset above to replace them."
    const val EVERYONE = "@everyone"
    const val DELETED_ROLE = "Deleted role"
    const val SAVED = "Permissions saved."
    const val SAVE_FAILED = "Couldn't save the permissions. Try again."
    const val NOT_SAVED = "Not saved: these permissions changed."
    const val NOW_SAVED = "Now saved:"
    const val NOW_NORMAL = "Normal: everyone can talk"
    const val USE_THEIRS = "Use theirs"
    const val CHANGED_ELSEWHERE = "Someone else just changed this channel's permissions. Check your choice and save again."
    const val CHANGED_WHILE_SAVING = "These permissions changed while saving. Check them and save again."

    /** "Who can post, react and attach files in #general." */
    fun description(channel: ChannelAdminItem) =
        if (channel.name.isEmpty()) "Who can post, react and attach files here." else "Who can post, react and attach files in ${channelLabel(channel)}."

    fun needs(missing: List<String>) = "You need ${missing.joinToString(", ") { RoleText.actionLabel(it).lowercase() }} to use this"
    fun recheckFailed(message: String) = "Couldn't check the change: $message"
}
