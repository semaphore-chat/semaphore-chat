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
 * for a stored set no preset makes. The overrides, the locks and who sees the channel are core's
 * (its `AccessDraft`); these are the choice on the simple page.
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
    /** MANAGE_CHANNEL_PERMISSIONS here: without it the page is read-only. */
    val editable: Boolean = false,
    /** The community's roles, highest first. */
    val roles: List<PresetRole> = emptyList(),
    /** What the user lacks to apply each preset (core's `preset_access`). */
    val missing: Map<PresetCard, List<String>> = emptyMap(),
    /** Who posts when a read-only kind is first picked (core's `default_post_role_ids`). */
    val defaultPosters: List<String> = emptyList(),
    /** The stored overrides, for "Now saved". */
    val overrides: List<OverrideRow> = emptyList(),
)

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
    /** False for a server older than View entries: the page then has no View control. */
    val viewSupported: Boolean = true,
    val viewAllowed: List<String> = emptyList(),
    val viewDenied: List<String> = emptyList(),
    val newlyAllowed: List<String> = emptyList(),
    val hidesMe: Boolean = false,
    val viewRoles: List<ViewRoleRow> = emptyList(),
    val keptOnList: Int? = null,
    /** Roles at or above the user that the save keeps allowed. */
    val keptRoleIds: List<String> = emptyList(),
    /** The set a save writes. */
    val overrides: List<OverrideRow> = emptyList(),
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
    /** Roles at or above the user that would lose it through this denial. */
    val needsAllowFor: List<String> = emptyList(),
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

/** A row's name in the summary: "@everyone", the role's name, or "Deleted role". */
fun overrideTargetName(target: OverrideTarget): String = when (target) {
    OverrideTarget.Everyone -> ChannelPermissionsText.EVERYONE
    is OverrideTarget.Role -> if (target.missing) ChannelPermissionsText.DELETED_ROLE else target.name
}

/** `summarizeOverwrites`: "@everyone: can't send messages, attach files". */
fun summarizeOverrides(rows: List<OverrideRow>): List<String> = rows.map { row ->
    fun list(actions: List<String>) = actions.joinToString(", ") { channelActionLabel(it).lowercase() }
    val parts = listOfNotNull(
        row.allow.takeIf { it.isNotEmpty() }?.let { "can ${list(it)}" },
        row.deny.takeIf { it.isNotEmpty() }?.let { "can't ${list(it)}" },
    )
    "${overrideTargetName(row.target)}: ${parts.joinToString("; ")}"
}

/** "A, B and C". */
fun nameList(names: List<String>): String =
    if (names.size < 2) names.firstOrNull().orEmpty() else "${names.dropLast(1).joinToString(", ")} and ${names.last()}"

/** Plain words for who sees a channel: the roles its View entries allow and deny. */
fun audienceText(allowed: List<String>, denied: List<String>, private: Boolean): String {
    val with = nameList(allowed)
    if (private) {
        return if (with.isEmpty()) {
            "Only people added in Private channels can see this channel."
        } else {
            "Only people added in Private channels and people with $with can see this channel."
        }
    }
    val except = nameList(denied)
    if (except.isEmpty()) return "Everyone in the community can see this channel."
    val still = if (with.isEmpty()) "" else " People who also have $with still see it."
    return "Everyone in the community can see this channel, except people with $except.$still"
}

/** What making a channel private keeps of its member list; an older server doesn't count it. */
fun listKept(count: Int?): String = when (count) {
    0 -> "No one already on its list keeps seeing it."
    1 -> "1 person already on its list keeps seeing it."
    null -> "People already on its list keep seeing it."
    else -> "$count people already on its list keep seeing it."
}

/** What saving the draft would change about who sees the channel, to warn with; null: nothing. */
fun audienceWarning(access: AccessModel): String? {
    if (!access.privacyChanged && !access.viewChanged) return null
    var line = "After you save: ${audienceText(access.viewAllowed, access.viewDenied, access.isPrivate)}"
    if (access.privacyChanged && access.isPrivate) line += " ${listKept(access.keptOnList)} The instance owner always sees it."
    if (access.isPrivate) {
        if (access.newlyAllowed.isNotEmpty()) line += " People with ${nameList(access.newlyAllowed)} can read everything already posted."
    } else if (access.privacyChanged) {
        line += " Anyone who can see it can read everything already posted."
    }
    return line
}

/** Who sees a restricted channel now, where nothing about that is unsaved. */
fun audienceNow(access: AccessModel): String? =
    if (access.viewSupported && (access.isPrivate || access.viewAllowed.isNotEmpty() || access.viewDenied.isNotEmpty())) {
        audienceText(access.viewAllowed, access.viewDenied, access.isPrivate)
    } else {
        null
    }

/** The stored set in words, for a refused save: Private, its preset's name where it is one, then each override. */
fun storedSetLines(info: ChannelPermissionsInfo, access: AccessModel): List<String> {
    val private = listOfNotNull("Private".takeIf { access.storedPrivate })
    return if (info.overrides.isEmpty()) {
        private + ChannelPermissionsText.NOW_NORMAL
    } else {
        private + listOfNotNull(access.storedCard.title.takeIf { access.storedCard != PresetCard.Custom }) + summarizeOverrides(info.overrides)
    }
}

/** An action as the channel editor names it. */
fun channelActionLabel(action: String): String = if (action == VIEW_ACTION) "View channel" else RoleText.actionLabel(action)

/** What it lets someone do (the web's `ACTION_DESCRIPTIONS`, for the channel's actions). */
fun channelActionDescription(action: String): String? = when (action) {
    VIEW_ACTION -> "See the channel and everything in it."
    "CREATE_MESSAGE" -> "Send messages in channels."
    "ATTACH_FILES" -> "Attach files to messages."
    "CREATE_REACTION" -> "Add reactions to messages."
    "PIN_MESSAGE" -> "Pin messages in a channel."
    "UNPIN_MESSAGE" -> "Unpin messages."
    "DELETE_ANY_MESSAGE" -> "Delete anyone's messages."
    "JOIN_CHANNEL" -> "Join voice channels."
    "SPEAK" -> "Talk in voice channels."
    "VIDEO" -> "Turn their camera on."
    "SCREEN_SHARE" -> "Share their screen in a call."
    "MUTE_PARTICIPANT" -> "Mute people in a voice call."
    "CAPTURE_REPLAY" -> "Capture voice replays."
    else -> null
}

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
    const val CUSTOM_REPLACE_KEEPS_VIEW = "Pick a preset above to replace them, except who can see the channel."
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

    fun hiddenSettings(everyone: Boolean) = "${if (everyone) EVERYONE else "This role"} also has settings this app can't show."
    fun keptFor(names: List<String>) =
        "Kept for ${names.joinToString(", ")}, which ${if (names.size == 1) "ranks" else "rank"} at or above yours."
    fun allowAboveWarning(role: String, names: List<String>) =
        "People ranked at or above you who also have $role would lose this, so the save would be refused. It can be allowed for ${nameList(names)} too."

    fun needs(missing: List<String>) = "You need ${missing.joinToString(", ") { RoleText.actionLabel(it).lowercase() }} to use this"
    fun recheckFailed(message: String) = "Couldn't check the change: $message"
    fun lockedMissing(action: String) = "You need the \"${channelActionLabel(action)}\" permission to change this."
    const val LOCK_CANNOT_VIEW = "Only people who can see this channel can change who sees it."
    const val LOCK_HIGHER_HAS_DENY = "Only someone above this role can change it."
    const val LOCK_HIGHER_DENY = "You can't deny this to a role at or above yours."
    const val LOCK_ONLY_SOURCE = "Only someone above this role can take this away."
}
