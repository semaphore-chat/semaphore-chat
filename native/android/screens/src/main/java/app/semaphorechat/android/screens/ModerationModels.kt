// Semaphore Chat's Android screens. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens

/**
 * Moderating a member (#1190): kick, time out (or lift a timeout) and ban, from their profile and
 * from a long press on their row in the members sheet. The rules are the desktop's
 * (`semaphore-ui/src/moderation/format.rs`, `menu.rs`) and the web's `components/Moderation`.
 * What may be done comes from core (`ModerationTargetView`), never from ranks worked out here.
 */

/** A moderation action on a member, in the menu's order. */
enum class ModAction { Kick, Timeout, RemoveTimeout, Ban }

/** Why an action is off (core's `NotAllowed`). */
enum class Blocked { Missing, Rank, SelfTarget }

/**
 * What core says this user may do to one member (`ModerationTargetView`, its parts a screen
 * reads). [notAllowed] is the reason shared by kick, timeout and ban; each has its own too.
 */
data class ModerationTarget(
    val canKick: Boolean = false,
    val canTimeout: Boolean = false,
    val canRemoveTimeout: Boolean = false,
    val canBan: Boolean = false,
    val notAllowed: Blocked? = null,
    val kickNotAllowed: Blocked? = null,
    val timeoutNotAllowed: Blocked? = null,
    val banNotAllowed: Blocked? = null,
    /** Giving and taking their roles (UPDATE_MEMBER and rank): core's answer and why not. */
    val canChangeRoles: Boolean = false,
    val rolesNotAllowed: Blocked? = null,
    /** When their timeout ends, while they are timed out. */
    val timedOutUntilMs: Long? = null,
)

/** One row of the moderation group: [blocked] non-null draws it disabled with the reason under it. */
data class ModerationRow(val action: ModAction, val blocked: Blocked? = null)

/**
 * Why [action] is off for this member, or null when it's on (the desktop's `blocked`): core's own
 * reason for it, else the shared one, else a missing permission. Lifting a timeout has no rank
 * rule, so only self and a missing permission stop it.
 */
fun blocked(target: ModerationTarget, action: ModAction): Blocked? {
    if (target.notAllowed == Blocked.SelfTarget) return Blocked.SelfTarget
    val (allowed, own) = when (action) {
        ModAction.Kick -> target.canKick to target.kickNotAllowed
        ModAction.Timeout -> target.canTimeout to target.timeoutNotAllowed
        ModAction.Ban -> target.canBan to target.banNotAllowed
        ModAction.RemoveTimeout -> target.canRemoveTimeout to null
    }
    if (allowed) return null
    val shared = if (action == ModAction.RemoveTimeout) null else target.notAllowed
    return own ?: shared ?: Blocked.Missing
}

/**
 * The rows a member's moderation group shows: Kick, Timeout (Remove timeout while they are timed
 * out: core says so only while the server does, so the device's clock, which may be off, is not
 * asked) and Ban. An action the user may not take for want of the permission, and every
 * action on themselves, is left out; one their rank stops shows disabled with why, as the desktop
 * does. Empty: no group at all.
 */
fun moderationRows(target: ModerationTarget): List<ModerationRow> {
    if (target.notAllowed == Blocked.SelfTarget) return emptyList()
    val timedOut = target.timedOutUntilMs != null
    val actions = listOf(ModAction.Kick, if (timedOut) ModAction.RemoveTimeout else ModAction.Timeout, ModAction.Ban)
    return actions.mapNotNull { action ->
        when (val why = blocked(target, action)) {
            null -> ModerationRow(action)
            Blocked.Rank -> ModerationRow(action, why)
            else -> null
        }
    }
}

// ----- reasons ---------------------------------------------------------------------------------

/**
 * The reason's soft cap, in characters. The server sets none (its DTOs take any string, the
 * column is text); the desktop's 512 keeps the log readable, for every action alike.
 */
const val REASON_MAX = 512

/** How long a reason is, as the counter counts it: what is sent, trimmed, in characters (graphemes). */
fun reasonLength(raw: String): Int {
    val text = raw.trim()
    if (text.isEmpty()) return 0
    return GRAPHEME.findAll(text).count()
}

/** One user-perceived character (an extended grapheme cluster: a letter with its accents, an emoji). */
private val GRAPHEME = Regex("\\X")

/** "12/512". */
fun reasonCounter(raw: String): String = "${reasonLength(raw)}/$REASON_MAX"

/** What to say when the reason is over the cap; null when it fits. */
fun reasonError(raw: String): String? = if (reasonLength(raw) > REASON_MAX) ModerationText.REASON_TOO_LONG else null

/** What is sent: the reason trimmed, or nothing when it is blank. */
fun reasonForSend(raw: String): String? = raw.trim().takeIf { it.isNotEmpty() }

// ----- lengths ---------------------------------------------------------------------------------

/** The ban dialog's temporary length until one is picked (the web's 1 day). */
const val BAN_DEFAULT_SECONDS = 86_400

/** The timeout dialog's length until one is picked (the web's 10 minutes). */
const val TIMEOUT_DEFAULT_SECONDS = 600

/**
 * A length as the web's presets name it: "60 seconds", "5 minutes", "1 hour", "1 day", "1 week",
 * "1 month" (30 days). Under two minutes, and anything no larger unit divides, stays in seconds.
 */
fun durationLabel(seconds: Int): String {
    val units = listOf(2_592_000 to "month", 604_800 to "week", 86_400 to "day", 3_600 to "hour", 60 to "minute")
    if (seconds >= 120) {
        for ((size, unit) in units) {
            if (seconds % size == 0) return plural(seconds / size, unit)
        }
    }
    return plural(seconds, "second")
}

private fun plural(count: Int, unit: String) = if (count == 1) "1 $unit" else "$count ${unit}s"

/** Which preset is picked: [wanted] when offered, else [default] when that is, else the first. */
fun pickPreset(presets: List<Int>, wanted: Int?, default: Int): Int? =
    wanted?.takeIf { it in presets } ?: default.takeIf { it in presets } ?: presets.firstOrNull()

// ----- dialogs ---------------------------------------------------------------------------------

/** Which moderation dialog is open. Unban joins them with the ban list (#1190, part 2). */
enum class ModerationDialogKind { Kick, Timeout, RemoveTimeout, Ban, Unban }

/** The dialog an action opens. */
fun dialogFor(action: ModAction): ModerationDialogKind = when (action) {
    ModAction.Kick -> ModerationDialogKind.Kick
    ModAction.Timeout -> ModerationDialogKind.Timeout
    ModAction.RemoveTimeout -> ModerationDialogKind.RemoveTimeout
    ModAction.Ban -> ModerationDialogKind.Ban
}

/**
 * A moderation dialog: who it is about, the reason typed, the length ([seconds]: the timeout's,
 * or a temporary ban's, from [presets]) and for a ban whether it is [permanent]. While [busy] the
 * call is on its way; a failure stays as [error] for the same button to try again.
 */
data class ModerationDialogModel(
    val kind: ModerationDialogKind,
    val name: String,
    val reason: String = "",
    val permanent: Boolean = true,
    val seconds: Int = 0,
    val presets: List<Int> = emptyList(),
    val busy: Boolean = false,
    val error: String? = null,
) {
    /** The confirm button may be pressed: the reason fits and a length is chosen where one is needed. */
    val canConfirm: Boolean
        get() = reasonError(reason) == null && when (kind) {
            ModerationDialogKind.Timeout -> seconds > 0
            ModerationDialogKind.Ban -> permanent || seconds > 0
            else -> true
        }

    companion object {
        /** A fresh dialog of [kind] about [name], its length at the web's default among [presets]. */
        fun open(kind: ModerationDialogKind, name: String, presets: List<Int> = emptyList()): ModerationDialogModel {
            val default = if (kind == ModerationDialogKind.Timeout) TIMEOUT_DEFAULT_SECONDS else BAN_DEFAULT_SECONDS
            return ModerationDialogModel(kind, name, seconds = pickPreset(presets, null, default) ?: 0, presets = presets)
        }
    }
}

/** What a moderation dialog's controls call. */
class ModerationDialogActions(
    val onReason: (String) -> Unit = {},
    val onPermanent: (Boolean) -> Unit = {},
    val onSeconds: (Int) -> Unit = {},
    val onConfirm: () -> Unit = {},
    val onCancel: () -> Unit = {},
)

/** The moderation texts, shared with the tests (the desktop's and the web's words). */
object ModerationText {
    const val SECTION = "Moderation"
    const val KICK = "Kick"
    const val TIMEOUT = "Timeout"
    const val REMOVE_TIMEOUT = "Remove timeout"
    const val BAN = "Ban"
    const val VIEW_PROFILE = "View profile"
    const val MORE_ACTIONS = "More actions"
    const val RANK = "They rank the same as or above you"
    const val SELF = "You can't moderate yourself"
    const val MISSING = "You don't have permission"
    const val CHECKING = "Checking what you can do"
    const val CHECK_FAILED = "Couldn't check what you can do"
    const val TRY_AGAIN = "Try again"
    const val REASON = "Reason (optional)"
    const val REASON_PLACEHOLDER = "Shown in the moderation log"
    const val REASON_TOO_LONG = "Keep the reason to $REASON_MAX characters"
    const val LENGTH = "Length"
    const val BAN_LENGTH = "Ban length"
    const val PERMANENT = "Permanent"
    const val TEMPORARY = "Temporary"
    const val CANCEL = "Cancel"
    const val KICK_FAILED = "Couldn't kick them. Try again."
    const val BAN_FAILED = "Couldn't ban them. Try again."
    const val UNBAN_FAILED = "Couldn't lift the ban. Try again."
    const val TIMEOUT_FAILED = "Couldn't time them out. Try again."
    const val REMOVE_TIMEOUT_FAILED = "Couldn't remove the timeout. Try again."
    const val MANAGE_ROLES = "Manage roles"
    const val MANAGE_ROLES_TAG = "member-manage-roles"
    const val GROUP_TAG = "moderation-group"
    const val DIALOG_TAG = "moderation-dialog"
    const val REASON_TAG = "moderation-reason"
    fun rowTag(action: ModAction) = "moderation-${action.name}"
    fun timedOut(until: String) = "Timed out until $until"
    fun moderate(name: String) = "Moderate $name"

    fun label(action: ModAction) = when (action) {
        ModAction.Kick -> KICK
        ModAction.Timeout -> TIMEOUT
        ModAction.RemoveTimeout -> REMOVE_TIMEOUT
        ModAction.Ban -> BAN
    }

    fun why(blocked: Blocked) = when (blocked) {
        Blocked.Rank -> RANK
        Blocked.SelfTarget -> SELF
        Blocked.Missing -> MISSING
    }

    fun title(kind: ModerationDialogKind, name: String) = when (kind) {
        ModerationDialogKind.Kick -> "Kick $name"
        ModerationDialogKind.Timeout -> "Timeout $name"
        ModerationDialogKind.RemoveTimeout -> "Remove timeout for $name"
        ModerationDialogKind.Ban -> "Ban $name"
        ModerationDialogKind.Unban -> "Unban $name"
    }

    fun sentence(kind: ModerationDialogKind, permanent: Boolean) = when (kind) {
        ModerationDialogKind.Kick -> "They will be removed from the community but can rejoin with an invite link."
        ModerationDialogKind.Timeout -> "They won't be able to send messages in this community for the chosen length."
        ModerationDialogKind.RemoveTimeout -> "They will be able to send messages again right away."
        ModerationDialogKind.Unban -> "They can rejoin the community with an invite link."
        ModerationDialogKind.Ban ->
            if (permanent) {
                "They will be removed from the community and can't rejoin."
            } else {
                "They will be removed from the community and can't rejoin until the ban ends."
            }
    }

    fun confirm(kind: ModerationDialogKind) = when (kind) {
        ModerationDialogKind.Kick -> "Kick"
        ModerationDialogKind.Timeout -> "Timeout"
        ModerationDialogKind.RemoveTimeout -> "Remove timeout"
        ModerationDialogKind.Ban -> "Ban"
        ModerationDialogKind.Unban -> "Unban"
    }

    fun failed(kind: ModerationDialogKind) = when (kind) {
        ModerationDialogKind.Kick -> KICK_FAILED
        ModerationDialogKind.Timeout -> TIMEOUT_FAILED
        ModerationDialogKind.RemoveTimeout -> REMOVE_TIMEOUT_FAILED
        ModerationDialogKind.Ban -> BAN_FAILED
        ModerationDialogKind.Unban -> UNBAN_FAILED
    }
}

/** The member's moderation group for their profile, or for the long-press sheet: what it shows. */
data class MemberModerationModel(
    /** Null while core is still checking what the user may do. */
    val rows: List<ModerationRow>?,
    /** "Timed out until 8:19 PM", while they are. */
    val timedOut: String? = null,
    /** Core couldn't check what the user may do: why, to show with Try again (rows are null). */
    val failed: String? = null,
    /** The Manage roles row (#1188), or null for none. */
    val manageRoles: ManageRolesEntry? = null,
)

/** The member actions' Manage roles row: [blocked] non-null draws it off, with why. */
data class ManageRolesEntry(val blocked: Blocked? = null)

/**
 * The Manage roles row for one member, for a user with UPDATE_MEMBER here ([assignRoles]): on
 * their own row always (core lets anyone with it change their own roles below theirs), off with
 * why for someone their rank stops, and none while core is still checking.
 */
fun manageRolesEntry(target: ModerationTarget?, assignRoles: Boolean): ManageRolesEntry? {
    if (!assignRoles || target == null) return null
    if (target.notAllowed == Blocked.SelfTarget) return ManageRolesEntry()
    return when (val why = if (target.canChangeRoles) null else target.rolesNotAllowed ?: Blocked.Missing) {
        null -> ManageRolesEntry()
        Blocked.Rank -> ManageRolesEntry(why)
        else -> null
    }
}

/** The group's model from core's [target] (null: not known yet), with times through [format]. */
fun memberModeration(target: Load<ModerationTarget>?, format: ChatFormat, assignRoles: Boolean = false): MemberModerationModel {
    if (target is Load.Failed) return MemberModerationModel(rows = null, failed = target.message)
    val ready = (target as? Load.Ready)?.value ?: return MemberModerationModel(rows = null)
    return MemberModerationModel(
        moderationRows(ready),
        ready.timedOutUntilMs?.let { ModerationText.timedOut(format.moment(it)) },
        manageRoles = manageRolesEntry(ready, assignRoles),
    )
}
