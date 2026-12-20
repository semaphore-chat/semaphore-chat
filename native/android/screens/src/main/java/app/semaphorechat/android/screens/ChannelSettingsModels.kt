// Semaphore Chat's Android screens. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens

/** A channel's pages, and the settings section each belongs to (which closes it with itself). */
enum class ChannelPage(val section: CommunitySection) {
    Edit(CommunitySection.Channels),
    Members(CommunitySection.PrivateChannels),
    Webhooks(CommunitySection.Channels),
    Permissions(CommunitySection.Channels),
}

/** A channel's kind as the settings name it: a text channel or a voice room. */
enum class ChannelType(val label: String) {
    Text("Text channel"),
    Voice("Voice room"),
}

/** A channel as Settings > Channels lists and edits it (core's `ChannelRow`, what the page uses). */
data class ChannelAdminItem(
    val id: String,
    val name: String,
    val type: ChannelType = ChannelType.Text,
    val isPrivate: Boolean = false,
    val slowmodeSeconds: Int = 0,
    /**
     * The channel's MANAGE_CHANNEL_PERMISSIONS, which changing its privacy also needs (the
     * server's `channels.service.ts` update); null while core hasn't read the channel's rights.
     */
    val managePermissions: Boolean? = null,
)

/** The server's limits (`CreateChannelDto`, `UpdateChannelDto`). */
object ChannelLimits {
    const val NAME = 100
    /** Six hours: `UpdateChannelDto`'s `@Max(21600)`. */
    const val SLOWMODE_MAX = 21_600
}

/** What is wrong with a channel name (trimmed), or null: the web's `channelNameError`. */
fun channelNameError(name: String): String? {
    val trimmed = name.trim()
    return when {
        trimmed.isEmpty() -> ChannelText.NAME_EMPTY
        trimmed.length > ChannelLimits.NAME -> ChannelText.NAME_LONG
        else -> null
    }
}

/** Slowmode's choices, Discord's list (the server caps it at six hours). */
enum class Slowmode(val seconds: Int, val label: String) {
    Off(0, "Off"),
    S5(5, "5 seconds"),
    S10(10, "10 seconds"),
    S15(15, "15 seconds"),
    S30(30, "30 seconds"),
    M1(60, "1 minute"),
    M2(120, "2 minutes"),
    M5(300, "5 minutes"),
    M10(600, "10 minutes"),
    M15(900, "15 minutes"),
    M30(1_800, "30 minutes"),
    H1(3_600, "1 hour"),
    H2(7_200, "2 hours"),
    H6(21_600, "6 hours"),
}

/** "30 seconds", "2 minutes", "1 hour": a preset's own words, else the largest whole unit. */
fun slowmodeLabel(seconds: Int): String {
    Slowmode.entries.firstOrNull { it.seconds == seconds }?.let { return it.label }
    fun unit(n: Int, one: String) = if (n == 1) "1 $one" else "$n ${one}s"
    return when {
        seconds % 3_600 == 0 -> unit(seconds / 3_600, "hour")
        seconds % 60 == 0 -> unit(seconds / 60, "minute")
        else -> unit(seconds, "second")
    }
}

/**
 * Slowmode's options for a channel set to [current]: the presets, plus [current] in its place
 * when it is none of them (another client set it), so the field never shows blank.
 */
fun slowmodeOptions(current: Int): List<Pair<Int, String>> {
    val presets = Slowmode.entries.map { it.seconds to it.label }
    if (presets.any { it.first == current }) return presets
    return (presets + (current to slowmodeLabel(current))).sortedBy { it.first }
}

/** What the user may do to a community's channels (core's `CommunityCaps`). */
data class ChannelRights(
    val create: Boolean = false,
    val update: Boolean = false,
    val delete: Boolean = false,
    /** CREATE_MEMBER: a private channel's Add members. */
    val addMembers: Boolean = false,
    /** DELETE_MEMBER: a private channel's Remove. */
    val removeMembers: Boolean = false,
    /** MANAGE_WEBHOOKS: a text channel's Webhooks. */
    val webhooks: Boolean = false,
) {
    companion object {
        fun of(rights: CommunityRights?) = ChannelRights(
            create = rights?.createChannel == true,
            update = rights?.updateChannel == true,
            delete = rights?.deleteChannel == true,
            addMembers = rights?.addPrivateMembers == true,
            removeMembers = rights?.removePrivateMembers == true,
            webhooks = rights?.manageWebhooks == true,
        )
    }
}

/** A private channel's Members is offered with either member right. */
fun canManageMembers(channel: ChannelAdminItem, rights: ChannelRights): Boolean =
    (rights.addMembers || rights.removeMembers) && channel.isPrivate

/** A text channel's Webhooks is offered with MANAGE_WEBHOOKS (voice rooms have none). */
fun canManageWebhooks(channel: ChannelAdminItem, rights: ChannelRights): Boolean = rights.webhooks && channel.type == ChannelType.Text

/**
 * A channel's Permissions is offered with the channel's MANAGE_CHANNEL_PERMISSIONS (core's channel
 * capability, as the web's editor gates its Permissions tab); not while core hasn't read it.
 */
fun canManagePermissions(channel: ChannelAdminItem): Boolean = channel.managePermissions == true

/** Some page of [channel]'s can be opened: Edit channel, its Members, Webhooks or Permissions. */
fun canOpenChannel(channel: ChannelAdminItem, rights: ChannelRights): Boolean =
    rights.update || canDeleteChannel(channel, rights) || canManageMembers(channel, rights) || canManageWebhooks(channel, rights) ||
        canManagePermissions(channel)

/** The Private switch's line once it has been moved off the saved state (the desktop's words); null: not moved. */
fun privateMovedNote(channel: ChannelAdminItem, draftPrivate: Boolean): String? = when {
    draftPrivate == channel.isPrivate -> null
    !draftPrivate -> ChannelText.PRIVATE_MOVED_OFF
    channel.name == "general" -> ChannelText.PRIVATE_MOVED_ON_GENERAL
    else -> ChannelText.PRIVATE_MOVED_ON
}

/** Privacy changes with UPDATE_CHANNEL and the channel's MANAGE_CHANNEL_PERMISSIONS. */
fun canChangePrivacy(channel: ChannelAdminItem, rights: ChannelRights): Boolean = rights.update && channel.managePermissions == true

/** Delete channel is offered with DELETE_CHANNEL, never on `general` (the web's `canDeleteChannel`). */
fun canDeleteChannel(channel: ChannelAdminItem, rights: ChannelRights): Boolean = rights.delete && channel.name != "general"

/** "#clips" for a text channel; a voice room's own name. */
fun channelLabel(channel: ChannelAdminItem): String = if (channel.type == ChannelType.Text) "#${channel.name}" else channel.name

/** A channel's place in its own group (text channels or voice rooms), which is what moving changes. */
data class ChannelPlace(val index: Int, val count: Int) {
    val first: Boolean get() = index == 0
    val last: Boolean get() = index == count - 1

    /** "3 of 7". */
    val label: String get() = "${index + 1} of $count"
}

/** [channelId]'s place among the channels of its type in [channels] (core's order), or null. */
fun channelPlace(channels: List<ChannelAdminItem>, channelId: String): ChannelPlace? {
    val channel = channels.firstOrNull { it.id == channelId } ?: return null
    val group = channels.filter { it.type == channel.type }
    return ChannelPlace(group.indexOfFirst { it.id == channelId }, group.size)
}

// ----- Create channel ------------------------------------------------------------------------------

/** Where Create channel was opened: from the home a new text channel opens, from settings it doesn't. */
enum class CreateOrigin { Home, Settings }

/** The Create channel sheet, while it is open. */
data class CreateChannelModel(
    val name: String = "",
    val type: ChannelType = ChannelType.Text,
    val isPrivate: Boolean = false,
    /** Create was pressed: the name's problem shows from then on. */
    val tried: Boolean = false,
    val busy: Boolean = false,
    val error: String? = null,
    val origin: CreateOrigin = CreateOrigin.Settings,
) {
    val nameError: String? get() = if (tried) channelNameError(name) else null
}

class CreateChannelActions(
    val onName: (String) -> Unit = {},
    val onType: (ChannelType) -> Unit = {},
    val onPrivate: (Boolean) -> Unit = {},
    val onCreate: () -> Unit = {},
    val onClose: () -> Unit = {},
)

// ----- the Channels page -----------------------------------------------------------------------------

data class ChannelsPageModel(
    val channels: Load<List<ChannelAdminItem>> = Load.Loading,
    val rights: ChannelRights = ChannelRights(),
    /** The channel whose actions sheet is open. */
    val open: String? = null,
    /** The channel being moved, while the server has the move. */
    val moving: String? = null,
    val moveError: String? = null,
    /** The channel whose deletion is being asked about. */
    val confirmDelete: ChannelAdminItem? = null,
    val deleting: Boolean = false,
    val deleteError: String? = null,
) {
    /** A row's tap opens its sheet only when the sheet would have something in it. */
    fun actionable(channel: ChannelAdminItem): Boolean = canOpenChannel(channel, rights)
}

class ChannelsPageActions(
    val onCreate: () -> Unit = {},
    val onOpen: (String?) -> Unit = {},
    val onMove: (String, up: Boolean) -> Unit = { _, _ -> },
    val onEdit: (String) -> Unit = {},
    val onMembers: (String) -> Unit = {},
    val onWebhooks: (String) -> Unit = {},
    val onPermissions: (String) -> Unit = {},
    val onAskDelete: (String) -> Unit = {},
    val onConfirmDelete: () -> Unit = {},
    val onCancelDelete: () -> Unit = {},
    val onRetry: () -> Unit = {},
)

// ----- Edit channel ----------------------------------------------------------------------------------

/** What Edit channel changes: the name, slowmode and privacy (the type is fixed once made). */
data class ChannelEdits(val name: String, val slowmodeSeconds: Int, val isPrivate: Boolean) {
    companion object {
        fun of(channel: ChannelAdminItem) = ChannelEdits(channel.name, channel.slowmodeSeconds, channel.isPrivate)
    }
}

/** How many of [draft]'s fields differ from [saved] (the name trimmed, as Save sends it). */
fun channelChanges(saved: ChannelAdminItem, draft: ChannelEdits): Int =
    listOf(
        draft.name.trim() != saved.name,
        draft.slowmodeSeconds != saved.slowmodeSeconds,
        draft.isPrivate != saved.isPrivate,
    ).count { it }

/** Edit channel: the draft over the saved channel, and what the bar and the delete question need. */
data class ChannelEditForm(
    val channel: ChannelAdminItem,
    val draft: ChannelEdits = ChannelEdits.of(channel),
    /** UPDATE_CHANNEL: without it the fields show disabled, with why. */
    val canEdit: Boolean = false,
    val canDelete: Boolean = false,
    /** A private channel, and either member right: the Members row. */
    val canMembers: Boolean = false,
    /** A text channel, and MANAGE_WEBHOOKS: the Webhooks row. */
    val canWebhooks: Boolean = false,
    /** The channel's MANAGE_CHANNEL_PERMISSIONS: the Permissions row. */
    val canPermissions: Boolean = false,
    val nameError: String? = null,
    val changes: Int = 0,
    val saving: Boolean = false,
    val saveError: String? = null,
    val flagged: Boolean = false,
    /** "Channel updated.", until the next edit. */
    val notice: String? = null,
    val confirmDelete: Boolean = false,
    val deleting: Boolean = false,
    val deleteError: String? = null,
) {
    val dirty: Boolean get() = changes > 0

    /** Private can change with UPDATE_CHANNEL and the channel's MANAGE_CHANNEL_PERMISSIONS. */
    val canChangePrivate: Boolean get() = canEdit && channel.managePermissions == true
}

class ChannelEditActions(
    val onName: (String) -> Unit = {},
    val onSlowmode: (Int) -> Unit = {},
    val onPrivate: (Boolean) -> Unit = {},
    val onReset: () -> Unit = {},
    val onSave: () -> Unit = {},
    val onFlag: () -> Unit = {},
    val onAskDelete: () -> Unit = {},
    val onConfirmDelete: () -> Unit = {},
    val onCancelDelete: () -> Unit = {},
    val onRetry: () -> Unit = {},
    val onMembers: () -> Unit = {},
    val onWebhooks: () -> Unit = {},
    val onPermissions: () -> Unit = {},
)

object ChannelText {
    const val MEMBERS = "Members"
    const val WEBHOOKS = "Webhooks"
    const val MEMBERS_ROW = "Who can see this private channel"
    const val WEBHOOKS_ROW = "Post into this channel from other apps"
    const val CREATE = "Create channel"
    const val TYPE = "Channel type"
    const val NAME = "Channel name"
    const val TEXT_PLACEHOLDER = "new-channel"
    const val VOICE_PLACEHOLDER = "Lounge"
    const val TEXT_DESCRIPTION = "Messages, pictures, links and threads."
    const val VOICE_DESCRIPTION = "Talk, share video and your screen."
    const val PRIVATE = "Private channel"
    const val PRIVATE_DESCRIPTION = "Only members you add can see it."
    const val PRIVATE_MOVED_ON = "Only you and people already on its member list keep access. Add others under Private channels."
    const val PRIVATE_MOVED_ON_GENERAL =
        "Only you and people already on its member list keep access, and new members aren't added any more. Add others under Private channels."
    const val PRIVATE_MOVED_OFF = "Everyone in the community will see it, including its past messages."
    const val PRIVATE_LOCKED = "You can't change who sees this channel."
    const val PRIVATE_CHECKING = "Checking your permissions…"
    const val NAME_EMPTY = "Enter a name for the channel."
    const val NAME_LONG = "Use at most ${ChannelLimits.NAME} characters."
    const val CREATE_FAILED = "Couldn't create the channel. Try again."
    const val DESCRIPTION = "Text channels and voice rooms, in the order members see them."
    const val TEXT_GROUP = "Text channels"
    const val VOICE_GROUP = "Voice rooms"
    const val PRIVATE_TAG = "Private"
    const val LOADING = "Loading channels"
    const val LOAD_FAILED = "Couldn't load the channels."
    const val EMPTY = "No channels yet"
    const val EMPTY_BODY = "Create one to get people talking."
    const val MOVE_UP = "Move up"
    const val MOVE_DOWN = "Move down"
    const val EDIT = "Edit channel"
    const val DELETE = "Delete channel"
    const val DELETE_BODY = "Messages in it will be gone for everyone."
    const val DELETE_FAILED = "Couldn't delete the channel. Try again."
    const val SAVE_FAILED = "Couldn't save the channel. Try again."
    const val SAVED = "Channel updated."
    const val SLOWMODE = "Slowmode"
    const val SLOWMODE_DESCRIPTION = "How long members wait between messages."
    const val NO_EDIT = "You can't change this channel."
    const val GONE = "This channel is gone."
    const val DANGER_BODY = "Deletes the channel and its messages for everyone. It can't be undone."
    const val TYPE_FIXED = "The type can't be changed."

    fun position(place: ChannelPlace) = "Position ${place.label}"
    fun deleteTitle(label: String) = "Delete $label?"
    fun moveFailed(label: String) = "Couldn't move $label. Try again."
    fun slowmodeOn(seconds: Int) = "Slowmode ${slowmodeLabel(seconds)}"
}

// ----- Private channels and their members ------------------------------------------------------------

/** Settings > Private channels: the private channels, each opening its Members. */
data class PrivateChannelsModel(val channels: Load<List<ChannelAdminItem>> = Load.Loading)

/** A person as the members page shows them (core's `UserView`). */
data class PersonRow(
    val id: String,
    val name: String,
    /** "@ada", or null when it would say the name again. */
    val handle: String? = null,
    val avatarFileId: String? = null,
)

/** A person's row from core's names: the display name, else the username. */
fun personRow(id: String, username: String, displayName: String?, avatarFileId: String?): PersonRow {
    val name = displayName?.takeIf { it.isNotBlank() } ?: username
    return PersonRow(id, name, "@$username".takeIf { name != username }, avatarFileId)
}

/** The community members [query] finds who aren't in the channel yet, by name or username. */
fun addCandidates(community: List<PersonRow>, members: List<PersonRow>, query: String): List<PersonRow> {
    val inside = members.mapTo(HashSet()) { it.id }
    val needle = query.trim().removePrefix("@").lowercase()
    return community.filter { person ->
        person.id !in inside &&
            (needle.isEmpty() || person.name.lowercase().contains(needle) || person.handle?.lowercase()?.contains(needle) == true)
    }
}

/** How many candidates the page lists at once; typing narrows the rest. */
const val ADD_CANDIDATES_SHOWN = 20

/** A private channel's Members page. */
data class ChannelMembersModel(
    val channel: ChannelAdminItem,
    val members: Load<List<PersonRow>> = Load.Loading,
    /** Community members who can be added, already filtered by [query]; Loading while the community's list is. */
    val candidates: Load<List<PersonRow>> = Load.Loading,
    /** Core read only the community's first 1000 members: the rest can't be found here. */
    val truncated: Boolean = false,
    val query: String = "",
    /** The people being added now. */
    val adding: Set<String> = emptySet(),
    val addError: String? = null,
    /** The member whose removal is being asked about, held as asked (core drops the row at once). */
    val confirmRemove: PersonRow? = null,
    val removing: Boolean = false,
    val removeError: String? = null,
    /** CREATE_MEMBER: the Add group shows. */
    val canAdd: Boolean = true,
    /** DELETE_MEMBER: each row's remove button shows. */
    val canRemove: Boolean = true,
)

class ChannelMembersActions(
    val onQuery: (String) -> Unit = {},
    val onAdd: (PersonRow) -> Unit = {},
    val onAskRemove: (PersonRow) -> Unit = {},
    val onConfirmRemove: () -> Unit = {},
    val onCancelRemove: () -> Unit = {},
    val onRetry: () -> Unit = {},
)

object PrivateMembersText {
    const val PRIVATE_DESCRIPTION = "Only the members you add (and admins) see a private channel."
    const val NO_PRIVATE = "No private channels"
    const val NO_PRIVATE_BODY = "Make a channel private in Settings > Channels, then choose who sees it here."
    const val LOADING = "Loading members"
    const val LOAD_FAILED = "Couldn't load the members."
    const val EMPTY = "No one added yet. Admins see it anyway."
    const val ADD = "Add members"
    const val ADD_BUTTON = "Add"
    const val SEARCH = "Search members"
    const val SEARCH_PLACEHOLDER = "Name or username"
    const val NO_MATCH = "No community members match."
    const val ALL_IN = "Everyone in the community is already a member."
    const val LOADING_COMMUNITY = "Loading community members"
    const val ADD_FAILED = "Couldn't add them. Try again."
    const val REMOVE = "Remove"
    const val REMOVE_BODY = "They stop seeing the channel and its messages."
    const val REMOVE_FAILED = "Couldn't remove them. Try again."
    const val TRUNCATED = "Only the community's first 1000 members can be found here."

    fun description(channel: String) = "Who sees $channel, besides admins."
    fun count(n: Int) = "Members ($n)"
    fun more(shown: Int, total: Int) = "Showing $shown of $total. Type to narrow it down."
    fun removeTitle(name: String, channel: String) = "Remove $name from $channel?"
    fun removeLabel(name: String) = "Remove $name"
    fun addLabel(name: String) = "Add $name"
}

// ----- Webhooks ------------------------------------------------------------------------------------

/** The server's limit on a webhook's name (`CreateWebhookDto`). */
const val WEBHOOK_NAME_MAX = 80

/** What is wrong with a webhook name (trimmed), or null. */
fun webhookNameError(name: String): String? {
    val trimmed = name.trim()
    return when {
        trimmed.isEmpty() -> WebhookText.NAME_EMPTY
        trimmed.length > WEBHOOK_NAME_MAX -> WebhookText.NAME_LONG
        else -> null
    }
}

/** A webhook as listed (core's `WebhookRow`; its URL is never listed). [created] is "Created Nov 10, 2026". */
data class WebhookItem(val id: String, val name: String, val created: String = "")

/** "Created Nov 10, 2026", in [zone]. */
fun webhookCreated(ms: Long, zone: java.time.ZoneId = java.time.ZoneId.systemDefault()): String =
    WebhookText.created(
        java.time.format.DateTimeFormatter.ofPattern("MMM d, yyyy", java.util.Locale.US).withZone(zone).format(java.time.Instant.ofEpochMilli(ms)),
    )

/** A new webhook's URL, shown once: it lives in memory only, until Done (or leaving the page). */
data class WebhookSecret(val id: String, val name: String, val url: String, val copied: Boolean = false)

data class WebhookDraft(val name: String = "", val avatarUrl: String = "", val tried: Boolean = false) {
    val nameError: String? get() = if (tried) webhookNameError(name) else null
}

/** A text channel's Webhooks page. */
data class WebhooksModel(
    val channel: ChannelAdminItem,
    val webhooks: Load<List<WebhookItem>> = Load.Loading,
    val draft: WebhookDraft = WebhookDraft(),
    val creating: Boolean = false,
    val createError: String? = null,
    val secret: WebhookSecret? = null,
    /** Back or Done with the URL not copied: the question. */
    val confirmClose: Boolean = false,
    val confirmDelete: WebhookItem? = null,
    val deleting: Boolean = false,
    val deleteError: String? = null,
) {
    /** Leaving now would lose a URL never copied, or one still on its way. */
    val unsaved: Boolean get() = creating || (secret != null && !secret.copied)
}

class WebhooksActions(
    val onName: (String) -> Unit = {},
    val onAvatarUrl: (String) -> Unit = {},
    val onCreate: () -> Unit = {},
    val onCopy: (String) -> Unit = {},
    /** Done under the URL: closes it, or asks first when it wasn't copied. */
    val onDone: () -> Unit = {},
    /** Back with a URL never copied: the same question, and confirming it leaves the page. */
    val onLeave: () -> Unit = {},
    val onConfirmClose: () -> Unit = {},
    val onCancelClose: () -> Unit = {},
    val onAskDelete: (WebhookItem) -> Unit = {},
    val onConfirmDelete: () -> Unit = {},
    val onCancelDelete: () -> Unit = {},
    val onRetry: () -> Unit = {},
)

object WebhookText {
    const val COPIED_LABEL = "Copied"
    const val CREATE = "Create webhook"
    const val NAME = "Name"
    const val NAME_PLACEHOLDER = "Build bot"
    const val AVATAR = "Avatar URL"
    const val AVATAR_PLACEHOLDER = "https://example.com/bot.png"
    const val AVATAR_HELPER = "Optional: the picture its messages show."
    const val NAME_EMPTY = "Enter a name for the webhook."
    const val NAME_LONG = "Use at most $WEBHOOK_NAME_MAX characters."
    const val CREATE_FAILED = "Couldn't create the webhook. Try again."
    const val SECRET_TITLE = "Copy the URL now"
    const val SECRET_BODY = "It won't be shown again. If it's lost, delete the webhook and make another."
    const val COPY = "Copy URL"
    const val COPIED = "Webhook URL copied"
    const val DONE = "Done"
    const val CLOSE_TITLE = "Close without copying?"
    const val CLOSE_BODY = "You haven't copied the webhook URL. Close anyway?"
    const val CLOSE = "Close anyway"
    const val LOADING = "Loading webhooks"
    const val LOAD_FAILED = "Couldn't load the webhooks."
    const val EMPTY = "No webhooks yet."
    const val DELETE = "Delete webhook"
    const val DELETE_BODY = "Its URL stops working at once. Messages it posted stay."
    const val DELETE_FAILED = "Couldn't delete the webhook. Try again."

    fun count(n: Int) = "Webhooks ($n)"
    fun description(channel: String) = "Webhooks let other apps post messages in $channel. Anyone with a webhook's URL can post as it."
    fun deleteTitle(name: String) = "Delete $name?"
    fun deleteLabel(name: String) = "Delete $name"
    fun created(date: String) = "Created $date"
}
