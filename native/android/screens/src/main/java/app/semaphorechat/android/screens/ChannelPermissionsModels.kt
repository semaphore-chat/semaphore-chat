// Semaphore Chat's Android screens. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens

import app.semaphorechat.android.kit.TriStateValue

/**
 * A channel's permission presets (the web's `ChannelPermissionsPanel`, desktop's
 * `roles/overrides.rs`): Normal, Read-only, Announcement, Mods only (not offered yet), and Custom
 * for a stored set no preset makes. Which can be chosen, the overrides, the locks and the sentences
 * about who sees the channel are core's (`channel_presets`, `AccessDraft`), filled in by the app.
 */
enum class PresetCard(val title: String, val description: String) {
    Normal("Normal", "Everyone can talk."),
    ReadOnly("Read-only", "Everyone reads. Only chosen roles post or react."),
    Announcement("Announcement", "Only chosen roles post. Everyone can react."),
    ModsOnly("Mods only", "Coming soon. Make the channel private for now."),
    Custom("Custom", "Set with the advanced editor."),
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

/** A channel's permissions as core has them (`ChannelOverwritesView`). */
data class ChannelPermissionsInfo(
    /** MANAGE_CHANNEL_PERMISSIONS here: without it the page is read-only. */
    val editable: Boolean = false,
    /** The community's roles, highest first. */
    val roles: List<PresetRole> = emptyList(),
    /** What the user lacks to apply each preset (core's `preset_access`). */
    val missing: Map<PresetCard, List<String>> = emptyMap(),
    /** Who posts when a read-only kind is first picked (core's `default_post_role_ids`). */
    val defaultPosters: List<String> = emptyList(),
    /** Normal's "Members can attach files" may be turned off (core's `can_turn_off_attach`). */
    val canTurnOffAttach: Boolean = true,
    /** The stored overrides in words, for "Now saved". */
    val storedSummary: List<String> = emptyList(),
)

/** A preset offered, and why it can't be chosen (core's `preset_block`). */
data class PresetCardState(val card: PresetCard, val block: String? = null)

/** A role in "Roles that can see this channel". */
data class ViewRoleRow(val id: String, val name: String, val checked: Boolean, val locked: Boolean, val reason: String? = null)

/** The draft as core judges it (`AccessPreview`): what a save would write and who would see the channel. */
data class AccessModel(
    val choice: PresetChoice,
    /** The stored set's preset. */
    val storedCard: PresetCard,
    val storedPrivate: Boolean = false,
    val dirty: Boolean = false,
    val isPrivate: Boolean = false,
    val privacyChanged: Boolean = false,
    val viewChanged: Boolean = false,
    /** The presets offered. */
    val cards: List<PresetCardState> = emptyList(),
    /** The stored set in words, for a refused save. */
    val storedLines: List<String> = emptyList(),
    /** What saving would change about who sees the channel, to warn with; null: nothing. */
    val audienceWarning: String? = null,
    /** Who sees a restricted channel now, where nothing about that is unsaved. */
    val audienceNow: String? = null,
    /** The set a save writes, in words. */
    val summary: List<String> = emptyList(),
    /** Whom the save keeps allowed, for the advanced page. */
    val keptNote: String? = null,
    /** False for a server older than View entries: the page then has no View control. */
    val viewSupported: Boolean = true,
    val viewDenied: List<String> = emptyList(),
    val hidesMe: Boolean = false,
    val viewRoles: List<ViewRoleRow> = emptyList(),
    /** Roles at or above the user that the save keeps allowed. */
    val keptRoleIds: List<String> = emptyList(),
)

/** One action of the advanced page's target. */
data class MatrixActionRow(
    val action: String,
    val state: TriStateValue,
    val disabled: Boolean = false,
    val blocked: Set<TriStateValue> = emptySet(),
    val reason: String? = null,
    /** What Inherit comes to for a role; null for @everyone. */
    val inheritedAllowed: Boolean? = null,
    /** Roles at or above the user would lose it through this denial: the warning to allow it for them. */
    val allowAboveWarning: String? = null,
)

data class MatrixActionGroup(val id: String, val rows: List<MatrixActionRow>)

/** The advanced page for one target ([roleId] null: @everyone). */
data class MatrixModel(
    val roleId: String? = null,
    val groups: List<MatrixActionGroup> = emptyList(),
    /** The target has stored actions this app doesn't list. */
    val hiddenSettings: Boolean = false,
    val clearable: Boolean = false,
    /** Targets the draft has something for; null is @everyone. */
    val customTargets: Set<String?> = emptySet(),
)

/** An action as the channel editor names it. */
fun channelActionLabel(action: String): String = if (action == VIEW_ACTION) SharedWords.VIEW_LABEL else RoleText.actionLabel(action)

/** What it lets someone do, in the channel's words for viewing and core's otherwise. */
fun channelActionDescription(action: String): String? =
    if (action == VIEW_ACTION) SharedWords.VIEW_DESCRIPTION else PERMISSION_DESCRIPTIONS[action]

private const val VIEW_ACTION = "READ_CHANNEL"

fun matrixGroupLabel(id: String): String = id.replaceFirstChar { it.uppercase() }

/** A channel's Permissions page, simple and advanced. */
data class ChannelPermissionsModel(
    val channel: ChannelAdminItem,
    val info: Load<ChannelPermissionsInfo> = Load.Loading,
    /** Null until the draft can be read and judged. */
    val access: AccessModel? = null,
    val matrix: MatrixModel? = null,
    /** A stored row names a role that hasn't arrived (core's sentence): nothing is edited or saved. */
    val roleLoading: String? = null,
    val saving: Boolean = false,
    val saveError: String? = null,
    val flagged: Boolean = false,
    /** "Permissions saved.", until the next change. */
    val notice: String? = null,
    /** A save refused because the stored set changed, in core's words. */
    val conflict: String? = null,
    /** The set is being read again after that refusal: it isn't shown, and nothing saves over it. */
    val readingAgain: Boolean = false,
    /** Someone else changed the stored set under an unsaved draft. */
    val changedElsewhere: Boolean = false,
    /** The kept draft has changes, also while the page can't show or judge it. */
    val unsaved: Boolean = false,
) {
    private val ready: ChannelPermissionsInfo? get() = (info as? Load.Ready)?.value

    val dirty: Boolean get() = if (ready != null && roleLoading == null && access != null) access.dirty else unsaved

    /** The controls change the draft now. */
    val editable: Boolean get() = ready?.editable == true && !saving

    val canSave: Boolean get() = roleLoading == null && access?.dirty == true && editable && !readingAgain && !access.hidesMe
}

class ChannelPermissionsActions(
    val onChoose: (PresetCard) -> Unit = {},
    val onPoster: (String) -> Unit = {},
    val onAttach: (Boolean) -> Unit = {},
    val onPrivate: (Boolean) -> Unit = {},
    val onViewRole: (String, Boolean) -> Unit = { _, _ -> },
    val onAdvanced: () -> Unit = {},
    val onTarget: (String?) -> Unit = {},
    val onOverride: (String, TriStateValue) -> Unit = { _, _ -> },
    val onClear: () -> Unit = {},
    val onAllowAbove: (String) -> Unit = {},
    val onUseTheirs: () -> Unit = {},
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
    const val DRAFT_KEPT = "Your changes are kept. Waiting for this channel's permissions."
    const val LOAD_FAILED = "Couldn't load this channel's permissions."
    const val READ_ONLY = "You need Manage channel permissions to change these."
    const val PRIVATE = "Private channel"
    const val PRIVATE_DESCRIPTION = "Only people you add and roles you choose can see it."
    const val PRIVATE_DESCRIPTION_OLD = "Only members you add can see it."
    const val OLD_SERVER = "Update the server to choose which roles can see this channel."
    const val VIEW_ROLES = "Roles that can see this channel"
    const val VIEW_ROLES_NOTE = "Add single people in Private channels. A role you choose can read everything already posted."
    const val ADVANCED = "Advanced permissions"
    const val ADVANCED_CUSTOM = "Custom"
    const val ADVANCED_SAME = "Same as the preset"
    const val TARGET = "Permissions for"
    const val INHERIT_EVERYONE = "Inherit uses each person's roles."
    const val INHERIT_EVERYONE_PRIVATE = "Inherit uses each person's roles. To hide this channel from everyone, turn on Private."
    const val INHERIT_ALLOWED = "Inherit: allowed"
    const val INHERIT_DENIED = "Inherit: not allowed"
    const val CLEAR_EVERYONE = "Clear @everyone's changes"
    const val CLEAR_ROLE = "Clear this role's changes"
    const val ALLOW_ABOVE = "Allow it for them"
    const val HIDES_ME = "You wouldn't be able to see this channel any more. Keep a role of yours allowed to view it."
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
    const val CUSTOM_REPLACE_KEEPS_VIEW = "Pick a preset above to replace them, except who can see the channel."
    const val EVERYONE = "@everyone"
    const val SAVED = "Permissions saved."
    const val SAVE_FAILED = "Couldn't save the permissions. Try again."
    const val NOT_SAVED = "Not saved: these permissions changed."
    const val NOW_SAVED = "Now saved:"
    const val USE_THEIRS = "Use theirs"
    const val CHANGED_ELSEWHERE = "Someone else just changed this channel's permissions. Check your choice and save again."
    const val CHANGED_WHILE_SAVING = "These permissions changed while saving. Check them and save again."

    /** "Who can post, react and attach files in #general." */
    fun description(channel: ChannelAdminItem) =
        if (channel.name.isEmpty()) "Who can post, react and attach files here." else "Who can post, react and attach files in ${channelLabel(channel)}."

    fun hiddenSettings(everyone: Boolean) = "${if (everyone) EVERYONE else "This role"} also has settings this app can't show."
}
