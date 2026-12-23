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
    /** UPDATE_COMMUNITY: Overview's name, description, icon and banner. */
    val updateCommunity: Boolean = false,
    /** DELETE_COMMUNITY: Overview's Delete community. */
    val deleteCommunity: Boolean = false,
    /** CREATE_CHANNEL: Create channel (Settings > Channels, the home's "+" and the menu's row). */
    val createChannel: Boolean = false,
    /** UPDATE_CHANNEL: a channel's Move up, Move down and Edit channel. */
    val updateChannel: Boolean = false,
    /** DELETE_CHANNEL: Delete channel. */
    val deleteChannel: Boolean = false,
    /** CREATE_ROLE: Create role. */
    val createRole: Boolean = false,
    /** UPDATE_ROLE: a role's editor, Move up, Move down and Reset default roles. */
    val updateRole: Boolean = false,
    /** DELETE_ROLE: Delete role. */
    val deleteRole: Boolean = false,
    /** CREATE_MEMBER: a private channel's Add members (Settings > Private channels). */
    val addPrivateMembers: Boolean = false,
    /** DELETE_MEMBER: a private channel's Remove (Settings > Private channels). */
    val removePrivateMembers: Boolean = false,
    /** MANAGE_WEBHOOKS: a text channel's webhooks. */
    val manageWebhooks: Boolean = false,
    /** KICK_USER, TIMEOUT_USER or BAN_USER: a member's row has moderation actions (#1190). */
    val moderate: Boolean = false,
    /** MANAGE_EMOJIS: Settings > Custom emoji, its Upload emoji and Delete. */
    val manageEmoji: Boolean = false,
    /** CREATE_SOUNDBOARD_SOUND: Settings > Soundboard's Add sound. */
    val createSound: Boolean = false,
    /** DELETE_SOUNDBOARD_SOUND: a sound's Delete. */
    val deleteSound: Boolean = false,
    /** CREATE_MEMBER: Settings > Members' Add members. */
    val addMembers: Boolean = false,
    /** CREATE_ALIAS_GROUP: Create group. */
    val createAliasGroup: Boolean = false,
    /** UPDATE_ALIAS_GROUP: rename a mention group. */
    val updateAliasGroup: Boolean = false,
    /** UPDATE_ALIAS_GROUP_MEMBER: change who is in a mention group. */
    val manageAliasMembers: Boolean = false,
    /** DELETE_ALIAS_GROUP: Delete group. */
    val deleteAliasGroup: Boolean = false,
    /** UPDATE_MEMBER: a member's Manage roles and a role's Members add and remove (#1188). */
    val assignRoles: Boolean = false,
    /** TIMEOUT_USER: Settings > Moderation's Timeouts (#1190). */
    val timeoutMembers: Boolean = false,
    /** VIEW_BAN_LIST: Settings > Moderation's Bans (#1190). */
    val viewBans: Boolean = false,
    /** VIEW_MODERATION_LOGS: Settings > Moderation's Log. */
    val viewModerationLog: Boolean = false,
)

/**
 * A community's settings sections (the web's `communitySettingsAccess`): each shows to someone who
 * can change something in it. #1187-#1190's pages add their entries here.
 */
enum class CommunitySection(val title: String) {
    Overview("Overview"),
    Invites("Invites"),
    Channels("Channels"),
    PrivateChannels("Private channels"),
    Roles("Roles"),
    CustomEmoji("Custom emoji"),
    Soundboard("Soundboard"),
    Members("Members"),
    MentionGroups("Mention groups"),
    Moderation("Moderation"),
    ;

    fun visible(rights: CommunityRights): Boolean = when (this) {
        // The web's `overview`: whoever can edit it or delete the community.
        Overview -> rights.updateCommunity || rights.deleteCommunity
        Invites -> rights.createInvite
        // Webhooks live on a channel's page, so MANAGE_WEBHOOKS alone opens the list too.
        Channels -> rights.createChannel || rights.updateChannel || rights.deleteChannel || rights.manageWebhooks
        PrivateChannels -> rights.addPrivateMembers || rights.removePrivateMembers
        Roles -> rights.createRole || rights.updateRole || rights.deleteRole
        CustomEmoji -> rights.manageEmoji
        Soundboard -> rights.createSound || rights.deleteSound
        // The web's: adding, moderating, or giving roles (a row's Manage roles, #1188).
        Members -> rights.addMembers || rights.moderate || rights.assignRoles
        MentionGroups -> rights.createAliasGroup || rights.updateAliasGroup || rights.manageAliasMembers || rights.deleteAliasGroup
        // The desktop's: the ban list, timeouts or the log.
        Moderation -> rights.viewBans || rights.timeoutMembers || rights.viewModerationLog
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
    /** CREATE_CHANNEL: the menu's Create channel and the home's "+". */
    val createChannel: Boolean = false,
    val settings: Boolean = false,
    /** The rights are known: what the menu shows now is final (the sheet's tag says so, for tests). */
    val known: Boolean = false,
) {
    companion object {
        fun of(rights: CommunityRights?) = CommunityMenuModel(
            invite = rights?.createInvite == true,
            createChannel = rights?.createChannel == true,
            settings = rights?.sections()?.isNotEmpty() == true,
            known = rights != null,
        )
    }
}

/** The community menu's rows: null hides a row. */
class CommunityMenuActions(
    val onInvite: (() -> Unit)? = null,
    val onSettings: (() -> Unit)? = null,
    val onCreateChannel: (() -> Unit)? = null,
    val onMarkRead: (() -> Unit)? = null,
    val onNotifications: (() -> Unit)? = null,
)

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

// ----- overview --------------------------------------------------------------------------------

/** The server's limits (core's `community_forms`; the web's `CreateCommunityDto`). */
object CommunityLimits {
    const val NAME = 100
    const val DESCRIPTION = 500
}

enum class OverviewField { Name, Description }

data class OverviewDraft(val name: String = "", val description: String = "") {
    operator fun get(field: OverviewField): String = when (field) {
        OverviewField.Name -> name
        OverviewField.Description -> description
    }

    fun with(field: OverviewField, value: String): OverviewDraft = when (field) {
        OverviewField.Name -> copy(name = value)
        OverviewField.Description -> copy(description = value)
    }
}

/**
 * The text that differs from the saved overview, as the update sends it: the name trimmed, the
 * description as typed (core trims it and sends an empty one as a removal).
 */
fun overviewChanges(saved: OverviewDraft, draft: OverviewDraft): Map<OverviewField, String> = buildMap {
    val name = draft.name.trim()
    if (name != saved.name) put(OverviewField.Name, name)
    if (draft.description.trim() != saved.description.trim()) put(OverviewField.Description, draft.description)
}

/** Delete community's question, while it is open. */
data class DeleteCommunityModel(
    val typed: String = "",
    val busy: Boolean = false,
    val error: String? = null,
)

/** Settings > Overview: the draft over the saved community, and what the bar needs to say. */
data class OverviewForm(
    val id: String = "",
    /** The saved name: the preview's, the delete question's and the phrase to type. */
    val name: String = "",
    val draft: OverviewDraft = OverviewDraft(),
    val errors: Map<OverviewField, String> = emptyMap(),
    /** UPDATE_COMMUNITY: without it the fields show disabled, the pickers are hidden and the draft goes. */
    val canEdit: Boolean = false,
    val canDelete: Boolean = false,
    val icon: PictureState = PictureState(),
    val banner: PictureState = PictureState(),
    val iconFileId: String? = null,
    val bannerFileId: String? = null,
    val iconProblem: String? = null,
    val bannerProblem: String? = null,
    val dirty: Boolean = false,
    val changes: Int = 0,
    val saving: Boolean = false,
    /** The picture going up while saving, "Uploading lumen.png… 40%", or null. */
    val uploading: String? = null,
    val saveError: String? = null,
    val flagged: Boolean = false,
    /** "Community updated", until the next edit. */
    val notice: String? = null,
    val delete: DeleteCommunityModel? = null,
)

class OverviewActions(
    val onChange: (OverviewField, String) -> Unit = { _, _ -> },
    val onPick: (Picture) -> Unit = {},
    val onRemove: (Picture) -> Unit = {},
    val onReset: () -> Unit = {},
    val onSave: () -> Unit = {},
    val onRetry: () -> Unit = {},
    val onFlag: () -> Unit = {},
    val onAskDelete: () -> Unit = {},
    val onTyped: (String) -> Unit = {},
    val onConfirmDelete: () -> Unit = {},
    val onCancelDelete: () -> Unit = {},
)

object OverviewText {
    const val DESCRIPTION = "How the community shows to its members and to people you invite."
    const val PREVIEW = "Preview"
    const val ICON = "Icon"
    const val BANNER = "Banner"
    const val NAME = "Name"
    const val ABOUT = "Description"
    const val ABOUT_PLACEHOLDER = "What is this community about?"
    const val NO_EDIT = "You can't change this community's overview."
    const val LOADING = "Loading the community"
    const val LOAD_FAILED = "Couldn't load the community."
    const val SAVED = "Community updated."
    const val SAVE_FAILED = "Couldn't save the changes. Try again."
    const val UNREADABLE = "Couldn't read that picture. Pick it again."
    const val DANGER = "Delete community"
    const val DANGER_BODY = "Deletes the community for everyone. It can't be undone."
    const val DELETE = "Delete community"
    const val DELETE_FAILED = "Couldn't delete the community. Try again."
    const val PHRASE_LABEL = "Community name"

    fun deleteTitle(name: String) = "Delete $name?"
    fun deleteBody(name: String) = "This deletes $name for everyone: its channels, messages, roles and files. It can't be undone."
    fun deleted(name: String) = "$name was deleted."

    /** "Uploading lumen.png… 40%" (no percentage before the size is known). */
    fun uploading(file: String, sent: Long, size: Long): String {
        val percent = if (size > 0) " ${(sent * 100 / size).coerceIn(0, 100)}%" else ""
        return "Uploading $file\u2026$percent"
    }
}

