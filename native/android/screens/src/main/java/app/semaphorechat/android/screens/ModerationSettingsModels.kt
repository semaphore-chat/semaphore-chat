// Semaphore Chat's Android screens. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens

import app.semaphorechat.android.kit.PillTone
import java.time.Instant
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.util.Locale

/**
 * Settings > Moderation (#1190, part 2): the ban list, the timeout list and the moderation log,
 * as the desktop's moderation tab (`semaphore-ui/src/moderation/tab.rs`) shows them, one tab at a
 * time on a phone. The wording follows the desktop's `format.rs`.
 */

/** Someone a list or the log names (core's `UserView`). */
data class ModPerson(val id: String, val name: String, val avatarFileId: String? = null)

/** An active ban (core's `BanRow`). */
data class BanItem(
    val user: ModPerson,
    val moderator: ModPerson,
    val reason: String?,
    val createdAtMs: Long,
    /** Null: permanent. */
    val expiresAtMs: Long?,
    /** This user may lift it: Unban shows. */
    val canLift: Boolean,
)

/** An active timeout (core's `TimeoutRow`). */
data class TimeoutItem(
    val user: ModPerson,
    val moderator: ModPerson,
    val reason: String?,
    val createdAtMs: Long,
    val expiresAtMs: Long,
    val canLift: Boolean,
)

/** What a log entry records (core's `ModerationActionKind`), with core's label and the desktop's tone. */
enum class LogKind(val label: String, val tone: PillTone) {
    Ban(SharedWords.LOG_BAN, PillTone.Danger),
    Unban(SharedWords.LOG_UNBAN, PillTone.Positive),
    Kick(SharedWords.LOG_KICK, PillTone.Warning),
    Timeout(SharedWords.LOG_TIMEOUT, PillTone.Warning),
    RemoveTimeout(SharedWords.LOG_REMOVE_TIMEOUT, PillTone.Positive),
    DeleteMessage(SharedWords.LOG_DELETE_MESSAGE, PillTone.Danger),
    PinMessage(SharedWords.LOG_PIN_MESSAGE, PillTone.Accent),
    UnpinMessage(SharedWords.LOG_UNPIN_MESSAGE, PillTone.Neutral),
    Unknown(SharedWords.LOG_UNKNOWN, PillTone.Neutral),
    ;

    companion object {
        /** The filter's kinds, in the desktop's order ("Other Action" is never a filter). */
        val FILTERS = entries.filter { it != Unknown }
    }
}

/** A moderation log entry (core's `ModerationLogRow`). */
data class LogItem(
    val id: String,
    val kind: LogKind,
    val moderator: ModPerson?,
    val target: ModPerson?,
    val reason: String?,
    val createdAtMs: Long,
    val durationSeconds: Int? = null,
    val targetMessageId: String? = null,
)

/** The log as read so far: newest first, a page at a time. */
data class ModerationLogModel(
    val rows: Load<List<LogItem>> = Load.Loading,
    /** Only entries of this kind, when set. */
    val filter: LogKind? = null,
    /** The server's count of entries matching the filter. */
    val total: Int = 0,
    val loadingMore: Boolean = false,
    /** Load more failed: the server's words, until the next try. */
    val moreError: String? = null,
) {
    private val shown: Int get() = (rows as? Load.Ready)?.value?.size ?: 0

    /** More entries match than are read: Load more shows. */
    val hasMore: Boolean get() = rows is Load.Ready && shown < total
}

/** The page's tabs, each gated as the desktop's cards are. */
enum class ModerationTab(val label: String) {
    Bans("Bans"),
    Timeouts("Timeouts"),
    Log("Log"),
    ;

    fun visible(rights: CommunityRights): Boolean = when (this) {
        Bans -> rights.viewBans
        // The server accepts VIEW_BAN_LIST or TIMEOUT_USER for the timeout list.
        Timeouts -> rights.viewBans || rights.timeoutMembers
        Log -> rights.viewModerationLog
    }
}

/** The tabs [rights] opens, in order. */
fun CommunityRights.moderationTabs(): List<ModerationTab> = ModerationTab.entries.filter { it.visible(this) }

/** Settings > Moderation as drawn: [tabs] null until the rights are known. */
data class ModerationPageModel(
    val tabs: List<ModerationTab>? = null,
    val tab: ModerationTab = ModerationTab.Bans,
    val bans: Load<List<BanItem>> = Load.Loading,
    val timeouts: Load<List<TimeoutItem>> = Load.Loading,
    val log: ModerationLogModel = ModerationLogModel(),
)

class ModerationPageActions(
    val onTab: (ModerationTab) -> Unit = {},
    val onUnban: (BanItem) -> Unit = {},
    val onRemoveTimeout: (TimeoutItem) -> Unit = {},
    val onFilter: (LogKind?) -> Unit = {},
    val onMore: () -> Unit = {},
    val onRetry: () -> Unit = {},
)

object ModerationSettingsText {
    const val TITLE = "Moderation"
    const val DESCRIPTION = "Bans, timeouts and what moderators have done here."
    const val TABS = "Moderation lists"
    const val LOADING_BANS = "Loading bans"
    const val LOADING_TIMEOUTS = "Loading timeouts"
    const val LOADING_LOG = "Loading the moderation log"
    const val BANS_FAILED = "Couldn't load the bans."
    const val TIMEOUTS_FAILED = "Couldn't load the timeouts."
    const val LOG_FAILED = "Couldn't load the moderation log."
    const val MORE_FAILED = "Couldn't load more entries."
    const val TRY_AGAIN = "Try again"
    const val NO_BANS = "No banned users"
    const val NO_TIMEOUTS = "No active timeouts"
    const val NO_LOG = "No moderation logs found"
    const val UNBAN = "Unban"
    const val REMOVE = "Remove"
    const val FILTER = "Filter by action"
    const val ALL = "All actions"
    const val MORE = "Load more"
    const val END = "End of the log"
    const val PERMANENT = "Permanent"
    const val EXPIRED = "Expired"
    const val NO_DETAILS = "No additional details"
    const val BANS_TAG = "moderation-bans"
    const val TIMEOUTS_TAG = "moderation-timeouts"
    const val LOG_TAG = "moderation-log"
    const val MORE_TAG = "moderation-log-more"

    fun banTag(userId: String) = "moderation-ban-$userId"
    fun timeoutTag(userId: String) = "moderation-timeout-$userId"
    fun unbanTag(userId: String) = "moderation-unban-$userId"
    fun liftTag(userId: String) = "moderation-lift-$userId"
    fun bannedUsers(n: Int) = "Banned users ($n)"
    fun activeTimeouts(n: Int) = "Active timeouts ($n)"
    fun unbanLabel(name: String) = "Unban $name"
    fun removeLabel(name: String) = "Remove the timeout for $name"
}

/** "Nov 10, 2026 at 8:40 PM", in [zone] (the desktop's `date_time`). */
fun moderationDateTime(ms: Long, zone: ZoneId): String =
    DateTimeFormatter.ofPattern("MMM d, yyyy 'at' h:mm a", Locale.US).withZone(zone).format(Instant.ofEpochMilli(ms))

/** "by Ada", or "by someone" when the account is gone (the desktop's `log_by`). */
fun moderationBy(moderator: ModPerson?): String = moderator?.let { "by ${it.name}" } ?: "by someone"

/**
 * [reason] on one line, cut to [max] user-perceived characters with an ellipsis (the desktop's
 * `reason_preview`).
 */
fun reasonPreview(reason: String, max: Int): String {
    val joined = reason.trim().split(Regex("\\s+")).filter { it.isNotEmpty() }.joinToString(" ")
    val graphemes = Regex("\\X").findAll(joined).map { it.value }.toList()
    if (graphemes.size <= max) return joined
    if (max <= 0) return ""
    return graphemes.take(max - 1).joinToString("").trimEnd() + "…"
}

/** A ban's chip: Permanent, Expired, or "Until …", with its tone. */
fun banStatus(expiresAtMs: Long?, nowMs: Long, zone: ZoneId): Pair<String, PillTone> = when {
    expiresAtMs == null -> ModerationSettingsText.PERMANENT to PillTone.Danger
    expiresAtMs <= nowMs -> ModerationSettingsText.EXPIRED to PillTone.Neutral
    else -> "Until ${moderationDateTime(expiresAtMs, zone)}" to PillTone.Warning
}

/** A timeout's chip: "Until …", or Expired once over (until the list is read again). */
fun timeoutStatus(expiresAtMs: Long, nowMs: Long, zone: ZoneId): Pair<String, PillTone> =
    if (expiresAtMs <= nowMs) ModerationSettingsText.EXPIRED to PillTone.Neutral
    else "Until ${moderationDateTime(expiresAtMs, zone)}" to PillTone.Warning

/** "Banned Nov 10, 2026 at 8:40 PM by Ada". */
fun bannedLine(ban: BanItem, zone: ZoneId) = "Banned ${moderationDateTime(ban.createdAtMs, zone)} ${moderationBy(ban.moderator)}"

/** "Timed out Nov 10, 2026 at 8:40 PM by Ada". */
fun timedOutLine(timeout: TimeoutItem, zone: ZoneId) =
    "Timed out ${moderationDateTime(timeout.createdAtMs, zone)} ${moderationBy(timeout.moderator)}"

/** "Reason: …", cut to 160 (the desktop's list rows); null without one. */
fun reasonLine(reason: String?): String? = reason?.takeIf { it.isNotBlank() }?.let { "Reason: ${reasonPreview(it, 160)}" }

/**
 * A log entry's details (the desktop's `log_detail`): "Target: Bo • Message: 1a2b3c4d… • For 1 day
 * • Reason: …", or "No additional details".
 */
fun logDetail(entry: LogItem): String {
    val parts = buildList {
        entry.target?.let { add("Target: ${it.name}") }
        entry.targetMessageId?.trim()?.takeIf { it.isNotEmpty() }?.let { add("Message: ${it.take(8)}…") }
        entry.durationSeconds?.let { add("For ${durationLabel(it)}") }
        entry.reason?.trim()?.takeIf { it.isNotEmpty() }?.let { add("Reason: ${reasonPreview(it, 200)}") }
    }
    return if (parts.isEmpty()) ModerationSettingsText.NO_DETAILS else parts.joinToString(" • ")
}

/** "12 entries", "1 entry", or "Showing 50 of 120" (the desktop's `log_count`). */
fun logCount(shown: Int, total: Int): String = when {
    shown >= total -> if (total == 1) "1 entry" else "$total entries"
    else -> "Showing $shown of $total"
}
