// Semaphore Chat's Android screens. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens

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
) {
    companion object {
        fun of(rights: CommunityRights?) = ChannelRights(
            create = rights?.createChannel == true,
            update = rights?.updateChannel == true,
            delete = rights?.deleteChannel == true,
        )
    }
}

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
    fun actionable(channel: ChannelAdminItem): Boolean = rights.update || canDeleteChannel(channel, rights)
}

class ChannelsPageActions(
    val onCreate: () -> Unit = {},
    val onOpen: (String?) -> Unit = {},
    val onMove: (String, up: Boolean) -> Unit = { _, _ -> },
    val onEdit: (String) -> Unit = {},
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
)

object ChannelText {
    const val CREATE = "Create channel"
    const val TYPE = "Channel type"
    const val NAME = "Channel name"
    const val TEXT_PLACEHOLDER = "new-channel"
    const val VOICE_PLACEHOLDER = "Lounge"
    const val TEXT_DESCRIPTION = "Messages, pictures, links and threads."
    const val VOICE_DESCRIPTION = "Talk, share video and your screen."
    const val PRIVATE = "Private channel"
    const val PRIVATE_DESCRIPTION = "Only members you add can see it."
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
