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
 * What the user may do in a community, as the community menu and its settings read it (core's
 * `CommunityCaps`, only the rights a screen here uses). #1187-#1190 add theirs with their pages.
 */
data class CommunityRights(
    /** The community's CREATE_INVITE, or full instance authority: Invite people and the Invites page. */
    val createInvite: Boolean = false,
)

/**
 * A community's settings sections (the web's `communitySettingsAccess`): each shows to someone who
 * can change something in it. #1186's Overview and #1187-#1190's pages add their entries here.
 */
enum class CommunitySection(val title: String) {
    Invites("Invites"),
    ;

    fun visible(rights: CommunityRights): Boolean = when (this) {
        Invites -> rights.createInvite
    }
}

/** The sections [rights] opens, in the list's order. */
fun CommunityRights.sections(): List<CommunitySection> = CommunitySection.entries.filter { it.visible(this) }

/**
 * The community menu's rows past Leave community. Rows that depend on rights stay hidden until
 * the rights are known ([rights] null), so none flashes in and out.
 */
data class CommunityMenuModel(
    val invite: Boolean = false,
    val settings: Boolean = false,
    /** The rights are known: what the menu shows now is final (the sheet's tag says so, for tests). */
    val known: Boolean = false,
) {
    companion object {
        fun of(rights: CommunityRights?) = CommunityMenuModel(
            invite = rights?.createInvite == true,
            settings = rights?.sections()?.isNotEmpty() == true,
            known = rights != null,
        )
    }
}

/** The community menu's rows: null hides a row. */
class CommunityMenuActions(val onInvite: (() -> Unit)? = null, val onSettings: (() -> Unit)? = null)

// ----- invites ---------------------------------------------------------------------------------

/** An invite, as core lists it (`InviteRow`). */
data class InviteItem(
    val code: String,
    val uses: Int,
    val maxUses: Int?,
    val validUntilMs: Long?,
    val disabled: Boolean = false,
    val createdAtMs: Long,
    /** Their display name, else username; null when the account is gone. */
    val createdBy: String?,
    val mine: Boolean = false,
    /** The server would let this user delete it. */
    val deletable: Boolean = false,
)

/** The chip on an invite row (the web's `InviteManagement`). */
enum class InviteStatus(val label: String, val tone: PillTone) {
    Active("Active", PillTone.Positive),
    Expired("Expired", PillTone.Danger),
    UsedUp("Max uses reached", PillTone.Warning),
    Disabled("Disabled", PillTone.Neutral),
}

/** Expired (strictly after its end) wins, then used up, then disabled. */
fun inviteStatus(invite: InviteItem, nowMs: Long): InviteStatus = when {
    invite.validUntilMs != null && nowMs > invite.validUntilMs -> InviteStatus.Expired
    invite.maxUses != null && invite.maxUses > 0 && invite.uses >= invite.maxUses -> InviteStatus.UsedUp
    invite.disabled -> InviteStatus.Disabled
    else -> InviteStatus.Active
}

private const val MINUTE_MS = 60_000L
private const val HOUR_MS = 60 * MINUTE_MS
private const val DAY_MS = 24 * HOUR_MS

/** "Expires after": the web's presets. */
enum class InviteExpiry(val label: String, val durationMs: Long?) {
    Never("Never", null),
    Hour("1 hour", HOUR_MS),
    Day("1 day", DAY_MS),
    Week("7 days", 7 * DAY_MS),
    Month("30 days", 30 * DAY_MS),
}

/** "Max uses": presets fit a phone better than typing a number. */
enum class InviteMaxUses(val label: String, val count: Int?) {
    NoLimit("No limit", null),
    One("1 use", 1),
    Five("5 uses", 5),
    Ten("10 uses", 10),
    TwentyFive("25 uses", 25),
    Fifty("50 uses", 50),
    Hundred("100 uses", 100),
}

/** A new link's settings. The defaults are the web's quick invite: 7 days, 10 uses. */
data class InviteOptions(val expiry: InviteExpiry = InviteExpiry.Week, val maxUses: InviteMaxUses = InviteMaxUses.Ten) {
    /** The new invite's end, from [nowMs]; null never ends. */
    fun validUntil(nowMs: Long): Long? = expiry.durationMs?.let { nowMs + it }
}

/**
 * The invite Invite people shows on open instead of making another (no pile of links): my newest
 * active one made with the default options that has uses left. Null: make one.
 */
fun reusableInvite(invites: List<InviteItem>, nowMs: Long): InviteItem? {
    val defaults = InviteOptions()
    val lifetime = defaults.expiry.durationMs!!
    return invites
        .filter { invite ->
            invite.mine &&
                inviteStatus(invite, nowMs) == InviteStatus.Active &&
                invite.maxUses == defaults.maxUses.count &&
                invite.validUntilMs != null &&
                // Made with "7 days": its end is a week after it was made, give or take the trip.
                kotlin.math.abs(invite.validUntilMs - invite.createdAtMs - lifetime) <= MINUTE_MS
        }
        .maxByOrNull { it.createdAtMs }
}

/** An invite row as the Invites page draws it: the dates already written out. */
data class InviteRowModel(
    val code: String,
    val link: String?,
    val status: InviteStatus,
    /** "Uses 3/10 · Expires Nov 10, 2026", then "By Ada" on its own line. */
    val details: String,
    val createdBy: String,
    val deletable: Boolean,
)

object InviteText {
    const val INVITE = "Invite people"
    const val SETTINGS = "Community settings"
    const val CREATE = "Create invite"
    const val CREATE_NEW = "Create new link"
    const val COPY = "Copy link"
    const val SHARE = "Share"
    const val DELETE = "Delete invite"
    const val COPIED = "Link copied"
    const val EXPIRES = "Expires after"
    const val MAX_USES = "Max uses"
    const val LINK = "Invite link"
    const val MAKING = "Making a link…"
    const val CREATE_FAILED = "Couldn't create an invite"
    const val DELETE_FAILED = "Couldn't delete the invite"
    const val LOADING = "Loading invites"
    const val LOAD_FAILED = "Couldn't load the invites."
    const val TRY_AGAIN = "Try again"
    const val EMPTY = "No invites yet"
    const val EMPTY_BODY = "Make a link and send it to people you want here."
    const val DESCRIPTION = "Anyone with an invite link can join this community."
    const val DELETE_TITLE = "Delete this invite?"
    const val DELETE_BODY = "The link stops working. People who already joined stay."
    const val DELETED_USER = "Deleted user"
    const val NO_LINK = "The server address isn't known, so there's no link to share."
    const val NO_LONGER = "You can no longer manage this community."

    fun shareTitle(community: String) = "Invite people to ${community.trim()}"
    fun shareText(community: String, link: String) = "Join ${community.trim()} on Semaphore Chat: $link"
    fun sheetTitle(community: String) = if (community.isBlank()) INVITE else "Invite people to ${community.trim()}"
    fun count(n: Int) = "Invite links ($n)"
}

/** "Nov 10, 2026", in [zone]. */
private fun date(ms: Long, zone: ZoneId): String =
    DateTimeFormatter.ofPattern("MMM d, yyyy", Locale.US).withZone(zone).format(Instant.ofEpochMilli(ms))

/** "Uses 3/10" or "Uses 3"; "Expires Nov 10, 2026", "Expired Nov 4, 2026" or "Never expires". */
fun inviteDetails(invite: InviteItem, nowMs: Long, zone: ZoneId): String {
    val uses = if (invite.maxUses != null && invite.maxUses > 0) "Uses ${invite.uses}/${invite.maxUses}" else "Uses ${invite.uses}"
    val ends = when (val until = invite.validUntilMs) {
        null -> "Never expires"
        else -> if (nowMs > until) "Expired ${date(until, zone)}" else "Expires ${date(until, zone)}"
    }
    return "$uses · $ends"
}

/** The page's row for [invite]: newest first is the list's order, core's. */
fun inviteRow(invite: InviteItem, link: String?, nowMs: Long, zone: ZoneId = ZoneId.systemDefault()) = InviteRowModel(
    code = invite.code,
    link = link,
    status = inviteStatus(invite, nowMs),
    details = inviteDetails(invite, nowMs, zone),
    createdBy = "By ${invite.createdBy ?: InviteText.DELETED_USER} · ${date(invite.createdAtMs, zone)}",
    deletable = invite.deletable,
)

// ----- the Invite people sheet ---------------------------------------------------------------------

/** The sheet's link: being found or made, there, or not made. */
sealed interface InviteLinkState {
    data object Making : InviteLinkState
    /** [link] null: the invite exists but the server address isn't known. */
    data class Ready(val code: String, val link: String?, val options: InviteOptions) : InviteLinkState
    data class Failed(val message: String) : InviteLinkState
}

data class InviteSheetModel(
    val community: String,
    val options: InviteOptions = InviteOptions(),
    val link: InviteLinkState = InviteLinkState.Making,
    /** A new link for changed options is being made (the shown one stays until it lands). */
    val making: Boolean = false,
    /** Making the new link failed; the shown one still works. */
    val error: String? = null,
) {
    /** The options differ from the shown link's: offer a new link. */
    val changed: Boolean get() = (link as? InviteLinkState.Ready)?.options?.let { it != options } ?: false
}

class InviteSheetActions(
    val onOptions: (InviteOptions) -> Unit = {},
    val onCreateNew: () -> Unit = {},
    val onCopy: (String) -> Unit = {},
    val onShare: (String) -> Unit = {},
    val onRetry: () -> Unit = {},
)

// ----- the Invites page ----------------------------------------------------------------------------

data class InvitesPageModel(
    val invites: Load<List<InviteRowModel>> = Load.Loading,
    /** The row whose actions are open. */
    val open: InviteRowModel? = null,
    /** The row whose deletion is being asked about. */
    val confirmDelete: InviteRowModel? = null,
    val deleting: Boolean = false,
    val deleteError: String? = null,
)

class InvitesPageActions(
    val onCreate: () -> Unit = {},
    val onOpen: (InviteRowModel?) -> Unit = {},
    val onCopy: (String) -> Unit = {},
    val onShare: (String) -> Unit = {},
    val onAskDelete: (InviteRowModel) -> Unit = {},
    val onConfirmDelete: () -> Unit = {},
    val onCancelDelete: () -> Unit = {},
    val onRetry: () -> Unit = {},
)
