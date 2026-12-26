// Semaphore Chat's Android screens. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.runtime.key
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import app.semaphorechat.android.design.Icons
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.Alert
import app.semaphorechat.android.kit.AlertAction
import app.semaphorechat.android.kit.AlertSeverity
import app.semaphorechat.android.kit.Avatar
import app.semaphorechat.android.kit.AvatarShape
import app.semaphorechat.android.kit.AvatarSize
import app.semaphorechat.android.kit.Badge
import app.semaphorechat.android.kit.BadgeTone
import app.semaphorechat.android.kit.Pill
import app.semaphorechat.android.kit.PillTone
import app.semaphorechat.android.kit.voice.LIVE_MARK
import app.semaphorechat.android.kit.Button
import app.semaphorechat.android.kit.ButtonSize
import app.semaphorechat.android.kit.ButtonVariant
import app.semaphorechat.android.kit.Card
import app.semaphorechat.android.kit.ConfirmDialog
import app.semaphorechat.android.kit.Dock
import app.semaphorechat.android.kit.DockDivider
import app.semaphorechat.android.kit.DockItem
import app.semaphorechat.android.kit.Icon
import app.semaphorechat.android.kit.IconButton
import app.semaphorechat.android.kit.IconButtonVariant
import app.semaphorechat.android.kit.IconSize
import app.semaphorechat.android.kit.Island
import app.semaphorechat.android.kit.ListRow
import app.semaphorechat.android.kit.Presence
import app.semaphorechat.android.kit.Kit
import app.semaphorechat.android.kit.ListRowSize
import app.semaphorechat.android.kit.Sheet
import app.semaphorechat.android.kit.Skeleton
import app.semaphorechat.android.kit.SkeletonShape
import app.semaphorechat.android.kit.SurfacePadding
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.TextField
import app.semaphorechat.android.kit.TextFieldShape
import app.semaphorechat.android.kit.TextFieldType
import app.semaphorechat.android.kit.TextTone
import app.semaphorechat.android.kit.TextVariant
import app.semaphorechat.android.kit.personColour
import app.semaphorechat.android.kit.layout.LocalWidthRange
import app.semaphorechat.android.kit.layout.PhonePane
import app.semaphorechat.android.kit.layout.WidthRange
import app.semaphorechat.android.kit.voice.WatchText
import androidx.compose.runtime.remember

/** The Lounge's texts, shared with the tests. */
object LoungeText {
    const val DOCK = "Communities"
    const val ALL = "All communities"
    const val CHANNELS = "Channels"
    const val VOICE = "Voice rooms"
    const val NO_COMMUNITIES = "You're not in any community yet. Create one, or join one with an invite link."
    const val NO_COMMUNITIES_JOIN = "You're not in any community yet. Join one with an invite link."
    const val NO_CHANNELS = "No channels yet. They show here once someone creates one."
    const val NO_TEXT_CHANNELS = "No text channels yet."
    const val CHANNELS_FAILED = "Couldn't load channels"
    const val COMMUNITIES_FAILED = "Couldn't load your communities"
    const val BACK = "Back to the community"
    const val FIND = "Find a community"
    const val NO_MATCH = "No community matches that."
    const val NO_COMMUNITIES_TITLE = "No communities yet"
    const val TRY_AGAIN = "Try again"
    const val JOIN = "Join"
    const val MARK_ALL_READ = "Mark all as read"
    const val MARK_ALL_FAILED = "Couldn't mark this community as read. Try again."
    const val NOTIFICATION_SETTINGS = "Notification settings"
    const val LEAVE = "Leave community"
    const val LEAVE_BODY = "You'll lose access to its channels and messages. To come back, you'll need a new invite."
    const val LEAVE_IN_CALL = "You'll also leave the voice call."
    fun menuLabel(name: String) = "$name, community menu"
    fun peopleInRoom(count: Int) = if (count == 1) "1 person" else "$count people"
    fun leaveTitle(name: String) = if (name.isBlank()) "Leave this community?" else "Leave ${name.trim()}?"
    fun leaveBody(inCall: Boolean) = if (inCall) "$LEAVE_BODY $LEAVE_IN_CALL" else LEAVE_BODY
    /** In a voice room with no one in it. */
    const val NOBODY_HERE = "Nobody here"
    /** What a talking person's row says to TalkBack. */
    const val TALKING = "talking"
}

/**
 * Leaving the community on screen: the question's phase (shared with leaving a group DM) and
 * whether this user is in a call there, which leaving ends.
 */
data class CommunityLeaveModel(val phase: LeavePhase = LeavePhase.Idle, val inCall: Boolean = false)

/** Leave community's actions: the menu's row asks, then the question confirms or cancels. */
class CommunityLeaveActions(val onAsk: () -> Unit, val onConfirm: () -> Unit, val onCancel: () -> Unit)

private const val SKELETON_ROWS = 6
private const val DOCK_SKELETONS = 3

/** "clips, unread, 2 mentions": a channel row's accessible name, as the web's `trailingLabel`. */
fun channelRowLabel(channel: TextChannelItem): String = listOfNotNull(
    channel.name,
    if (channel.unread) "unread" else null,
    when {
        channel.mentions == 1 -> "1 mention"
        channel.mentions > 1 -> "${channel.mentions} mentions"
        else -> null
    },
).joinToString(", ")

/** The communities the sheet's search keeps: a case-insensitive match anywhere in the name. */
fun filterCommunities(communities: List<CommunitySummary>, query: String): List<CommunitySummary> {
    val needle = query.trim()
    return if (needle.isEmpty()) communities else communities.filter { it.name.contains(needle, ignoreCase = true) }
}

/**
 * The Lounge with a community's home as its list (the web's ThreeIslands): at phone width one
 * pane, the community home above the dock; at Compact and Wide the home beside [centre] (nothing
 * the community home when null). With no communities, the list says how to get one. The dock's "All"
 * opens the "All communities" sheet, which the system Back closes first. The app draws the same
 * frame from [LoungeLayout] with the pieces it holds; this is the whole of it for a story.
 */
@Composable
fun LoungeScreen(
    communities: Load<List<CommunitySummary>>,
    home: CommunityHomeModel?,
    allOpen: Boolean,
    sheetQuery: String,
    onSheetQuery: (String) -> Unit,
    onOpenCommunity: (String) -> Unit,
    onOpenAll: () -> Unit,
    onCloseAll: () -> Unit,
    onOpenChannel: (String) -> Unit,
    onRetry: () -> Unit,
    onJoinVoice: ((communityId: String, channelId: String) -> Unit)? = null,
    onWatchLive: ((String) -> Unit)? = null,
    inboxCount: Int = 0,
    onOpenInbox: () -> Unit = {},
    onOpenSettings: (() -> Unit)? = null,
    onSignOut: (() -> Unit)? = null,
    onOpenMembers: (() -> Unit)? = null,
    /** "Add a community": the dock's "+", the sheet's foot and the empty state. Null hides them. */
    onAddCommunity: ((CommunityAddStart) -> Unit)? = null,
    /** The instance lets this account create communities: the empty state offers Create. */
    canCreateCommunity: Boolean = false,
    /** A long press on a channel row: the channel sheet. */
    onChannelOptions: ((String) -> Unit)? = null,
    leave: CommunityLeaveModel = CommunityLeaveModel(),
    leaveActions: CommunityLeaveActions? = null,
    menuOpenAtStart: Boolean = false,
    /** The menu's rows above Leave community, by the user's rights here. */
    menu: CommunityMenuModel = CommunityMenuModel(),
    menuActions: CommunityMenuActions = CommunityMenuActions(),
    /** The channel open in the centre: its row is the selected one. */
    selectedChannelId: String? = null,
    /** The centre island at Compact and Wide, and what a phone shows with [phonePane] Centre. */
    centre: (@Composable () -> Unit)? = null,
    phonePane: PhonePane = PhonePane.Left,
    /** The call bar under the list at Compact and Wide. */
    callSlot: (@Composable () -> Unit)? = null,
    /** The side panel at Wide, named [rightLabel]. */
    right: (@Composable () -> Unit)? = null,
    rightLabel: String = "",
) {
    var menuOpen by rememberSaveable(home?.community?.id) { mutableStateOf(menuOpenAtStart) }
    LoungeLayout(
        communities = communities,
        current = home?.community?.id,
        inboxCurrent = false,
        inboxCount = inboxCount,
        allOpen = allOpen,
        sheetQuery = sheetQuery,
        onSheetQuery = onSheetQuery,
        onOpenCommunity = onOpenCommunity,
        onOpenInbox = onOpenInbox,
        onOpenAll = onOpenAll,
        onCloseAll = onCloseAll,
        leftLabel = LoungePaneText.CHANNELS,
        left = {
            CommunityLeft(
                communities, home, onOpenChannel, onRetry, onJoinVoice, onOpenMembers,
                onAddCommunity, canCreateCommunity, onChannelOptions,
                selectedChannelId = selectedChannelId,
                onOpenMenu = if (home != null && leaveActions != null) ({ menuOpen = true }) else null,
                menuOpen = menuOpen,
                // CREATE_CHANNEL: a "+" on "Channels" (the web's section title).
                onCreateChannel = menuActions.onCreateChannel?.takeIf { menu.createChannel },
                onWatchLive = onWatchLive,
            )
            // The community menu, then the question naming the community and what leaving ends.
            if (home != null && leaveActions != null) {
                CommunityMenuOverlay(home, leave, leaveActions, menu, menuActions, open = menuOpen, onClose = { menuOpen = false })
            }
        },
        centre = {
            if (centre != null) {
                centre()
            } else {
                CommunityHomeCentre(home, onOpenMembers, onRetry)
            }
        },
        onOpenSettings = onOpenSettings,
        onSignOut = onSignOut,
        onAddCommunity = onAddCommunity,
        onRetry = onRetry,
        phonePane = phonePane,
        callSlot = callSlot,
        right = right,
        rightLabel = rightLabel,
    )
}

/** The community menu's sheet and the Leave community question, over the whole frame. */
@Composable
fun CommunityMenuOverlay(
    home: CommunityHomeModel,
    leave: CommunityLeaveModel,
    leaveActions: CommunityLeaveActions,
    menu: CommunityMenuModel,
    menuActions: CommunityMenuActions,
    open: Boolean,
    onClose: () -> Unit,
) {
    Sheet(
        open = open,
        onClose = onClose,
        title = home.community.name,
        modifier = Modifier.testTag(if (menu.known) CommunitySettingsTags.MENU_READY else CommunitySettingsTags.MENU),
    ) {
        CommunityMenuRows(menu, menuActions, close = onClose)
        Button(
            LoungeText.LEAVE,
            onClick = {
                onClose()
                leaveActions.onAsk()
            },
            modifier = Modifier.testTag("community-leave"),
            variant = ButtonVariant.QuietDanger,
            startIcon = Icons.LogOut,
            fullWidth = true,
        )
    }
    ConfirmDialog(
        open = leave.phase.open,
        title = LoungeText.leaveTitle(home.community.name),
        description = LoungeText.leaveBody(leave.inCall),
        confirmLabel = LoungeText.LEAVE,
        onConfirm = leaveActions.onConfirm,
        onCancel = leaveActions.onCancel,
        busy = leave.phase is LeavePhase.Working,
        error = (leave.phase as? LeavePhase.Failed)?.message,
    )
}

/**
 * A community's list, or what stands in for it, drawn in the Lounge's left island (which the
 * frame draws): the home with its channels, the state of the communities, or the no-communities help.
 */
@Composable
fun CommunityLeft(
    communities: Load<List<CommunitySummary>>,
    home: CommunityHomeModel?,
    onOpenChannel: (String) -> Unit,
    onRetry: () -> Unit,
    onJoinVoice: ((communityId: String, channelId: String) -> Unit)?,
    onOpenMembers: (() -> Unit)?,
    onAddCommunity: ((CommunityAddStart) -> Unit)?,
    canCreateCommunity: Boolean,
    onChannelOptions: ((String) -> Unit)?,
    selectedChannelId: String?,
    onOpenMenu: (() -> Unit)?,
    menuOpen: Boolean,
    onCreateChannel: (() -> Unit)? = null,
    /** A live person's row on the current room's card was pressed. */
    onWatchLive: ((String) -> Unit)? = null,
    /** A person in a voice room was pressed: their profile. */
    onOpenPerson: ((String) -> Unit)? = null,
) {
    when {
        home != null -> CommunityHome(home, onOpenChannel, onRetry, onJoinVoice, onOpenMembers, onChannelOptions, selectedChannelId, onOpenMenu, menuOpen, onCreateChannel, onWatchLive, onOpenPerson)
        communities is Load.Failed -> Alert(
            AlertSeverity.Danger,
            title = LoungeText.COMMUNITIES_FAILED,
            message = communities.message,
            action = AlertAction(LoungeText.TRY_AGAIN, onRetry),
        )
        communities is Load.Ready && communities.value.isEmpty() -> NoCommunities(onAddCommunity, canCreateCommunity)
        else -> Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Md)) {
            Skeleton(SkeletonShape.Rect(Tokens.Avatar.Lg + Tokens.Space.Lg * 2))
            repeat(SKELETON_ROWS) { Skeleton(SkeletonShape.TextLines()) }
        }
    }
}

@Composable
private fun NoCommunities(onAdd: ((CommunityAddStart) -> Unit)?, canCreate: Boolean) {
    Column(
        modifier = Modifier.fillMaxSize(),
        verticalArrangement = Arrangement.spacedBy(Tokens.Space.Md, Alignment.CenterVertically),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Text(LoungeText.NO_COMMUNITIES_TITLE, variant = TextVariant.Title, heading = true)
        Text(if (canCreate) LoungeText.NO_COMMUNITIES else LoungeText.NO_COMMUNITIES_JOIN, tone = TextTone.Secondary)
        if (onAdd != null) {
            // Stacked: side by side, the two labels don't fit a phone's width.
            Column(
                verticalArrangement = Arrangement.spacedBy(Tokens.Space.Sm),
                horizontalAlignment = Alignment.CenterHorizontally,
            ) {
                if (canCreate) {
                    Button(
                        CommunityAddText.CREATE,
                        onClick = { onAdd(CommunityAddStart.Create) },
                        variant = ButtonVariant.Primary,
                        startIcon = Icons.Plus,
                    )
                }
                Button(
                    CommunityAddText.JOIN,
                    onClick = { onAdd(CommunityAddStart.Join) },
                    variant = if (canCreate) ButtonVariant.Soft else ButtonVariant.Primary,
                    startIcon = Icons.Link,
                )
            }
        }
    }
}

/** The web's `CommunityLeft` on a phone: the header card, "Channels", then "Voice rooms". */
@Composable
private fun CommunityHome(
    home: CommunityHomeModel,
    onOpenChannel: (String) -> Unit,
    onRetry: () -> Unit,
    onJoinVoice: ((communityId: String, channelId: String) -> Unit)?,
    onOpenMembers: (() -> Unit)?,
    onChannelOptions: ((String) -> Unit)?,
    selectedChannelId: String?,
    onOpenMenu: (() -> Unit)?,
    menuOpen: Boolean,
    onCreateChannel: (() -> Unit)?,
    onWatchLive: ((String) -> Unit)?,
    onOpenPerson: ((String) -> Unit)?,
) {
    LazyColumn(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
        item(key = "header") {
            Card(modifier = Modifier.padding(bottom = Tokens.Space.Sm)) {
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Md),
                ) {
                    Avatar(
                        home.community.name,
                        colour = personColour(home.community.id),
                        size = AvatarSize.Lg,
                        shape = AvatarShape.Rounded,
                        decorative = true,
                        picture = home.community.iconFileId,
                    )
                    // Beside a page the list column is narrow: the next smaller name style, so an ordinary name fits.
                    Text(
                        home.community.name,
                        variant = if (LocalWidthRange.current == WidthRange.Phone) TextVariant.Title else TextVariant.Name,
                        heading = true,
                        truncate = true,
                        modifier = Modifier.weight(1f),
                    )
                    // The way in to the members on a phone (layouts.md): "N online", or
                    // "Members" while no count is known.
                    // Beside a conversation (Compact and Wide) the name needs the room: the chat's
                    // header and the community home have Members.
                    if (onOpenMembers != null && LocalWidthRange.current == WidthRange.Phone) {
                        Button(
                            home.online?.let(MembersText::around) ?: MembersText.OPEN,
                            onClick = onOpenMembers,
                            variant = ButtonVariant.Text,
                            size = ButtonSize.Sm,
                            startIcon = Icons.Users,
                        )
                    }
                    // The community menu (the web's header chevron): Invite people, Community settings and Leave community.
                    if (onOpenMenu != null) {
                        IconButton(
                            Icons.ChevronDown,
                            LoungeText.menuLabel(home.community.name),
                            onClick = onOpenMenu,
                            modifier = Modifier.testTag("community-menu"),
                            variant = IconButtonVariant.Soft,
                            size = ButtonSize.Sm,
                            selected = menuOpen,
                        )
                    }
                }
            }
        }
        sectionTitle(LoungeText.CHANNELS, onCreate = onCreateChannel)
        when (val channels = home.channels) {
            Load.Loading -> items(SKELETON_ROWS) { Skeleton(SkeletonShape.TextLines(), Modifier.padding(Tokens.Space.Sm)) }
            is Load.Failed -> item(key = "failed") {
                Alert(
                    AlertSeverity.Danger,
                    title = LoungeText.CHANNELS_FAILED,
                    message = channels.message,
                    action = AlertAction(LoungeText.TRY_AGAIN, onRetry),
                )
            }
            is Load.Ready -> {
                val (text, voice) = channels.value
                if (text.isEmpty()) {
                    item(key = "empty") {
                        Text(
                            if (voice.isEmpty()) LoungeText.NO_CHANNELS else LoungeText.NO_TEXT_CHANNELS,
                            tone = TextTone.Secondary,
                            modifier = Modifier.padding(Tokens.Space.Sm),
                        )
                    }
                }
                items(text, key = { "c-${it.id}" }) { channel -> ChannelRow(channel, channel.id == selectedChannelId, onOpenChannel, onChannelOptions) }
                if (voice.isNotEmpty()) {
                    sectionTitle(LoungeText.VOICE)
                    items(voice, key = { "v-${it.id}" }) { room ->
                        VoiceRoomCard(
                            room,
                            onJoin = onJoinVoice?.let { join -> { join(home.community.id, room.id) } },
                            onWatchLive = onWatchLive,
                            onOpenPerson = onOpenPerson,
                        )
                    }
                }
            }
        }
    }
}

private fun LazyListScope.sectionTitle(title: String, onCreate: (() -> Unit)? = null) {
    item(key = "section-$title") {
        if (onCreate == null) {
            Box(Modifier.padding(start = Tokens.Space.Sm, top = Tokens.Space.Sm, bottom = Tokens.Space.Xs).semantics { heading() }) {
                Text(title, variant = TextVariant.Section, tone = TextTone.Secondary)
            }
        } else {
            // The "+" keeps the title's line: the row is the button's height, the title centred on it.
            Row(Modifier.padding(start = Tokens.Space.Sm, top = Tokens.Space.Xs), verticalAlignment = Alignment.CenterVertically) {
                Box(Modifier.weight(1f).semantics { heading() }) {
                    Text(title, variant = TextVariant.Section, tone = TextTone.Secondary)
                }
                IconButton(
                    Icons.Plus,
                    label = ChannelText.CREATE,
                    onClick = onCreate,
                    size = ButtonSize.Sm,
                    modifier = Modifier.testTag(LoungeTags.CREATE_CHANNEL),
                )
            }
        }
    }
}

@Composable
private fun ChannelRow(channel: TextChannelItem, selected: Boolean, onOpenChannel: (String) -> Unit, onChannelOptions: ((String) -> Unit)?) {
    val icon = when (channel.icon) {
        ChannelIcon.Hash -> Icons.Hash
        ChannelIcon.Lock -> Icons.Lock
        ChannelIcon.Megaphone -> Icons.Megaphone
    }
    ListRow(
            channel.name,
            leading = { Icon(icon, size = IconSize.Md) },
            trailing = if (channel.mentions > 0) {
                { Badge(label = mentionLabel(channel.mentions), count = channel.mentions, tone = BadgeTone.Accent) }
            } else {
                null
            },
            unread = !channel.muted && (channel.unread || channel.mentions > 0),
            muted = channel.muted,
            spokenState = if (channel.muted) "muted" else null,
            selected = selected,
            onClick = { onOpenChannel(channel.id) },
            onLongClick = onChannelOptions?.let { options -> { options(channel.id) } },
            longClickLabel = ChannelMenuText.OPEN,
        )
}

private fun mentionLabel(count: Int) = if (count == 1) "1 mention" else "$count mentions"

/**
 * A voice room on the community home (the web's `VoiceRoomCard`): its name, then who is in it,
 * each with their marks. The Join button shows only when [onJoin] is given: until voice is wired
 * the card is as it was. A press on a person opens their profile; on someone live it opens the
 * call with their share large, and a long press opens the profile.
 */
@Composable
internal fun VoiceRoomCard(
    room: VoiceRoomItem,
    onJoin: (() -> Unit)? = null,
    onWatchLive: ((String) -> Unit)? = null,
    onOpenPerson: ((String) -> Unit)? = null,
) {
    val live = room.live.associateBy { it.id }
    // Someone the call has and the server's list doesn't yet is listed while live.
    val people = room.people + room.live.filter { sharer -> room.people.none { it.id == sharer.id } }
    Card(modifier = Modifier.padding(vertical = Tokens.Space.Xs)) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
            Icon(Icons.Volume2, size = IconSize.Md)
            Row(Modifier.weight(1f), horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm), verticalAlignment = Alignment.CenterVertically) {
                Box(Modifier.weight(1f, fill = false)) { Text(room.name, variant = TextVariant.Name, truncate = true) }
                if (people.isNotEmpty()) {
                    val spoken = LoungeText.peopleInRoom(people.size)
                    Box(Modifier.clearAndSetSemantics { contentDescription = spoken }) {
                        Text("${people.size}", variant = TextVariant.Meta, tone = TextTone.Secondary)
                    }
                }
            }
            if (onJoin != null) {
                Button(LoungeText.JOIN, onClick = onJoin, variant = ButtonVariant.Soft, size = ButtonSize.Sm, startIcon = Icons.Mic)
            }
        }
        if (people.isEmpty()) Text(LoungeText.NOBODY_HERE, variant = TextVariant.Meta, tone = TextTone.Secondary)
        if (people.isNotEmpty()) {
            // One child of the card, so its gap doesn't part the rows.
            Column {
                people.forEach { person ->
                    key(person.id) { VoicePersonRow(person, isLive = person.id in live, onWatchLive, onOpenPerson) }
                }
            }
        }
    }
}

/**
 * One person in a voice room. A composable of its own, so a change of who is talking recomposes only
 * the rows it changes.
 */
@Composable
private fun VoicePersonRow(person: PersonItem, isLive: Boolean, onWatchLive: ((String) -> Unit)?, onOpenPerson: ((String) -> Unit)?) {
    val watch = onWatchLive?.takeIf { isLive }
    val profile = onOpenPerson?.let { open -> { open(person.id) } }
    // A muted person shows no ring: who is talking can lag their mute.
    val talking = person.speaking && !person.muted && !person.serverMuted
    var replayShown by remember(person.id) { mutableStateOf(false) }
    ListRow(
        person.name,
        // A part of its own, so a long name cuts before it does; the row's gap is the space.
        primarySuffix = SharedWords.YOU_SUFFIX.trim().takeIf { person.you },
        suffixInName = true,
        size = ListRowSize.Sm,
        leading = {
            Avatar(
                person.name,
                colour = personColour(person.id),
                size = AvatarSize.Sm,
                presence = if (talking) Presence.Speaking else null,
                decorative = true,
                picture = person.avatarFileId,
            )
        },
        trailing = { VoiceMarks(person, isLive) { replayShown = !replayShown } },
        spokenState = if (talking) LoungeText.TALKING else null,
        onClick = watch?.let { { it(person.id) } } ?: profile,
        clickLabel = if (watch != null) WatchText.watchScreen(person.name) else profile?.let { VIEW_PROFILE },
        onLongClick = profile?.takeIf { watch != null },
        longClickLabel = VIEW_PROFILE.takeIf { watch != null && profile != null },
    )
    ReplayLine(person.replay.takeIf { replayShown })
}

/** The sentence under a row, once its replay mark was pressed. */
@Composable
internal fun ReplayLine(text: String?) {
    if (text == null) return
    Text(
        text,
        variant = TextVariant.Small,
        tone = TextTone.Secondary,
        modifier = Modifier.fillMaxWidth().padding(horizontal = Tokens.Space.Md, vertical = Tokens.Space.Xs),
    )
}

/** A person's marks at the end of their row: Live, muted (by whom) and deafened. */
@Composable
internal fun VoiceMarks(person: PersonItem, isLive: Boolean, onReplay: () -> Unit) {
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
        if (isLive) Pill(LIVE_MARK, tone = PillTone.Danger)
        if (person.serverMuted) {
            Icon(Icons.MicOff, size = IconSize.Sm, label = VoiceMarkText.SERVER_MUTED, colour = Kit.palette.danger)
        } else if (person.muted) {
            Icon(Icons.MicOff, size = IconSize.Sm, label = VoiceMarkText.MUTED)
        }
        if (person.deafened) Icon(Icons.HeadphoneOff, size = IconSize.Sm, label = VoiceMarkText.DEAFENED)
        person.replay?.let { IconButton(Icons.ImagePlay, label = it, onClick = onReplay, size = ButtonSize.Sm) }
    }
}

/** The marks' spoken names. */
object VoiceMarkText {
    const val SERVER_MUTED = "Muted by a moderator"
    const val MUTED = "Muted"
    const val DEAFENED = "Deafened"
}

/** The dock as the phone's bottom bar: the Inbox, the communities, then "All" (the web's `ShellDock`). */
@Composable
internal fun CommunityDock(
    communities: Load<List<CommunitySummary>>,
    current: String?,
    inboxCurrent: Boolean,
    inboxCount: Int,
    onOpenCommunity: (String) -> Unit,
    onOpenInbox: () -> Unit,
    onOpenAll: () -> Unit,
    /** Discord's "+" after the last community: "Add a community". */
    onAdd: (() -> Unit)? = null,
) {
    val shown = (communities as? Load.Ready)?.value.orEmpty()
    val hasItems = shown.isNotEmpty() || communities == Load.Loading
    Dock(
        label = LoungeText.DOCK,
        start = {
            IconButton(
                Icons.Inbox,
                label = InboxText.TITLE,
                onClick = onOpenInbox,
                variant = IconButtonVariant.Primary,
                badge = inboxCount,
                current = inboxCurrent,
            )
            if (hasItems) DockDivider()
        },
        end = {
            if (hasItems) DockDivider()
            IconButton(Icons.LayoutGrid, label = LoungeText.ALL, onClick = onOpenAll, variant = IconButtonVariant.Soft)
        },
    ) {
        if (communities == Load.Loading) {
            repeat(DOCK_SKELETONS) {
                Box(Modifier.padding(Tokens.Space.Xs)) { Skeleton(SkeletonShape.Circle(AvatarSize.Md)) }
            }
        }
        shown.forEach { community ->
            DockItem(
                name = community.name,
                colourId = community.id,
                current = community.id == current,
                mentions = community.mentions,
                newMessages = community.unread,
                onClick = { onOpenCommunity(community.id) },
                picture = community.iconFileId,
            )
        }
        if (onAdd != null) {
            Box(Modifier.padding(Tokens.Space.Xs)) {
                IconButton(
                    Icons.Plus,
                    label = CommunityAddText.ADD,
                    onClick = onAdd,
                    variant = IconButtonVariant.Soft,
                    modifier = Modifier.testTag(LoungeTags.ADD),
                )
            }
        }
    }
}

/** The web's `AllCommunitiesSheet`: find, then every community with its state line. */
@Composable
internal fun AllCommunitiesSheet(
    open: Boolean,
    communities: Load<List<CommunitySummary>>,
    current: String?,
    query: String,
    onQuery: (String) -> Unit,
    onOpenCommunity: (String) -> Unit,
    onClose: () -> Unit,
    onOpenSettings: (() -> Unit)? = null,
    onSignOut: (() -> Unit)? = null,
    onAdd: (() -> Unit)? = null,
    onRetry: () -> Unit,
) {
    Sheet(open = open, onClose = onClose, title = LoungeText.ALL, modifier = Modifier.testTag(LoungeTags.SHEET)) {
        val all = (communities as? Load.Ready)?.value
        when {
            all == null && communities is Load.Failed -> Alert(
                AlertSeverity.Danger,
                communities.message,
                title = LoungeText.COMMUNITIES_FAILED,
                action = AlertAction(LoungeText.TRY_AGAIN, onRetry),
            )
            all == null -> repeat(DOCK_SKELETONS) { Skeleton(SkeletonShape.TextLines()) }
            all.isEmpty() -> Text(LoungeText.NO_COMMUNITIES, tone = TextTone.Secondary)
            else -> {
                TextField(
                    query,
                    onQuery,
                    label = LoungeText.FIND,
                    labelHidden = true,
                    placeholder = LoungeText.FIND,
                    shape = TextFieldShape.Round,
                    type = TextFieldType.Search,
                    startIcon = Icons.Search,
                )
                val shown = filterCommunities(all, query)
                if (shown.isEmpty()) {
                    Text(LoungeText.NO_MATCH, tone = TextTone.Secondary)
                }
                LazyColumn(modifier = Modifier.weight(1f, fill = false), verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
                    items(shown, key = { it.id }) { community ->
                        ListRow(
                            community.name,
                            secondary = communityStateLine(community),
                            size = ListRowSize.Lg,
                            selected = community.id == current,
                            unread = community.unread || community.mentions > 0,
                            leading = {
                                Avatar(
                                    community.name,
                                    colour = personColour(community.id),
                                    shape = AvatarShape.Rounded,
                                    decorative = true,
                                    picture = community.iconFileId,
                                )
                            },
                            trailing = if (community.mentions > 0) {
                                {
                                    Badge(
                                        label = mentionLabel(community.mentions),
                                        count = community.mentions,
                                        tone = BadgeTone.Danger,
                                    )
                                }
                            } else {
                                null
                            },
                            onClick = {
                                onOpenCommunity(community.id)
                                onClose()
                            },
                        )
                    }
                }
            }
        }
        // The account's places at the foot (the web's phone sheet: Settings, then Sign out…), in
        // every state of the list: someone with no communities can still sign out.
        if (onAdd != null || onOpenSettings != null || onSignOut != null) {
            Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
                if (onAdd != null) {
                    ListRow(
                        CommunityAddText.ADD,
                        leading = { Icon(Icons.Plus, size = IconSize.Md) },
                        onClick = {
                            onClose()
                            onAdd()
                        },
                        modifier = Modifier.testTag(LoungeTags.SHEET_ADD),
                    )
                }
                if (onOpenSettings != null) {
                    ListRow(
                        SettingsText.TITLE,
                        leading = { Icon(Icons.Settings, size = IconSize.Md) },
                        onClick = {
                            onClose()
                            onOpenSettings()
                        },
                        modifier = Modifier.testTag(LoungeTags.SETTINGS),
                    )
                }
                if (onSignOut != null) {
                    ListRow(
                        SettingsText.SIGN_OUT_ROW,
                        leading = { Icon(Icons.LogOut, size = IconSize.Md) },
                        onClick = onSignOut,
                        modifier = Modifier.testTag(LoungeTags.SIGN_OUT),
                    )
                }
            }
        }
    }
}

/** Test tags of the sheet's foot rows. */
object LoungeTags {
    const val ADD = "dock-add"
    const val SHEET_ADD = "sheet-add"
    const val SETTINGS = "sheet-settings"
    const val SIGN_OUT = "sheet-sign-out"
    /** The "+" on the home's "Channels" title (CREATE_CHANNEL). */
    const val CREATE_CHANNEL = "home-create-channel"
    /** The "All communities" sheet, for tests that must tell its controls from the pane's. */
    const val SHEET = "all-communities-sheet"
}
