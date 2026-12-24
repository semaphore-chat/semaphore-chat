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
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import app.semaphorechat.android.design.Icons
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.Alert
import app.semaphorechat.android.kit.AlertAction
import app.semaphorechat.android.kit.AlertSeverity
import app.semaphorechat.android.kit.Avatar
import app.semaphorechat.android.kit.AvatarSize
import app.semaphorechat.android.kit.Badge
import app.semaphorechat.android.kit.BadgeTone
import app.semaphorechat.android.kit.Button
import app.semaphorechat.android.kit.ButtonSize
import app.semaphorechat.android.kit.ButtonVariant
import app.semaphorechat.android.kit.Icon
import app.semaphorechat.android.kit.IconButton
import app.semaphorechat.android.kit.IconSize
import app.semaphorechat.android.kit.Kit
import app.semaphorechat.android.kit.Island
import app.semaphorechat.android.kit.ListRow
import app.semaphorechat.android.kit.Sheet
import app.semaphorechat.android.kit.Spinner
import app.semaphorechat.android.kit.ListRowSize
import app.semaphorechat.android.kit.Skeleton
import app.semaphorechat.android.kit.SkeletonShape
import app.semaphorechat.android.kit.SurfacePadding
import app.semaphorechat.android.kit.TabItem
import app.semaphorechat.android.kit.Tabs
import app.semaphorechat.android.kit.TabsVariant
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.TextTone
import app.semaphorechat.android.kit.TextVariant
import app.semaphorechat.android.kit.layout.LocalWidthRange
import app.semaphorechat.android.kit.layout.PhonePane
import app.semaphorechat.android.kit.layout.WidthRange
import app.semaphorechat.android.kit.personColour

private const val INBOX_SKELETON_ROWS = 6

/** How many rows before the end the next page of mentions is asked for. */
private const val MENTIONS_PAGE_AHEAD = 5

/** What the inbox asks of the app. */
class InboxActions(
    val onTab: (InboxTab) -> Unit = {},
    val onOpenDm: (String) -> Unit = {},
    /** A mention row: marked read, and its channel opened. */
    val onOpenMention: (String) -> Unit = {},
    val onMarkAllRead: () -> Unit = {},
    val onRetry: () -> Unit = {},
    /** The header's "New message": the people picker opens. */
    val onNewMessage: () -> Unit = {},
    /** The Friends entry: the Friends screen opens. */
    val onOpenFriends: () -> Unit = {},
    /** Near the end of Mentions or All, and "Try again" after a failed page: older notifications. */
    val onLoadMore: () -> Unit = {},
    /** A mention's long press or options button: its sheet opens. */
    val onMentionOptions: (String) -> Unit = {},
    val onCloseOptions: () -> Unit = {},
    /** The sheet's "Mark as read". */
    val onMarkRead: (String) -> Unit = {},
    /** The sheet's "Dismiss". */
    val onDismiss: (String) -> Unit = {},
)

/**
 * The inbox on a phone (the web's `InboxLeft` as the phone's pane, C4 I1a): its title, the tabs
 * All / Messages / Mentions with their counts, then one list of conversations and mentions, newest
 * first. A conversation opens its chat over the inbox; a mention opens its channel, and its long
 * press (or its options button) opens a sheet with Mark as read and Dismiss. Mentions and All read
 * older notifications as the list nears its end. Above the dock, with the dock's Inbox current.
 */
@Composable
fun InboxScreen(
    communities: Load<List<CommunitySummary>>,
    inbox: InboxModel,
    format: ChatFormat,
    actions: InboxActions,
    allOpen: Boolean,
    sheetQuery: String,
    onSheetQuery: (String) -> Unit,
    onOpenCommunity: (String) -> Unit,
    onOpenAll: () -> Unit,
    onCloseAll: () -> Unit,
    onOpenSettings: (() -> Unit)? = null,
    onSignOut: (() -> Unit)? = null,
    onAddCommunity: ((CommunityAddStart) -> Unit)? = null,
    /** The Friends entry above the tabs (online friends, requests waiting); absent: none. */
    friends: FriendsSummary? = null,
    /** The conversation open in the centre: its row is the selected one. */
    selectedDmId: String? = null,
    /** Friends is open in the centre: its entry is the selected one. */
    friendsSelected: Boolean = false,
    /** The centre island at Compact and Wide, and what a phone shows with [phonePane] Centre. */
    centre: (@Composable () -> Unit)? = null,
    phonePane: PhonePane = PhonePane.Left,
    /** The call bar under the list at Compact and Wide. */
    callSlot: (@Composable () -> Unit)? = null,
    /** The side panel at Wide, named [rightLabel]. */
    right: (@Composable () -> Unit)? = null,
    rightLabel: String = "",
) {
    LoungeLayout(
        communities = communities,
        current = null,
        inboxCurrent = true,
        inboxCount = inbox.counts.total,
        allOpen = allOpen,
        sheetQuery = sheetQuery,
        onSheetQuery = onSheetQuery,
        onOpenCommunity = onOpenCommunity,
        onOpenInbox = {},
        onOpenAll = onOpenAll,
        onCloseAll = onCloseAll,
        leftLabel = LoungePaneText.CONVERSATIONS,
        left = {
            InboxLeft(inbox, format, actions, friends, selectedDmId, friendsSelected)
            MentionOptionsSheet(inbox, actions)
        },
        centre = centre ?: {},
        onOpenSettings = onOpenSettings,
        onSignOut = onSignOut,
        onAddCommunity = onAddCommunity,
        onRetry = actions.onRetry,
        phonePane = phonePane,
        callSlot = callSlot,
        right = right,
        rightLabel = rightLabel,
    )
}

/**
 * The inbox's list, drawn in the Lounge's left island (which the frame draws): the title, the
 * Friends entry, the tabs and the conversations and mentions. [selectedDmId] and [friendsSelected]
 * mark the page open beside it.
 */
@Composable
fun InboxLeft(
    inbox: InboxModel,
    format: ChatFormat,
    actions: InboxActions,
    friends: FriendsSummary?,
    selectedDmId: String? = null,
    friendsSelected: Boolean = false,
) {
    InboxPane(inbox, format, actions, friends, selectedDmId, friendsSelected)
}

@Composable
private fun InboxPane(inbox: InboxModel, format: ChatFormat, actions: InboxActions, friends: FriendsSummary?, selectedDmId: String?, friendsSelected: Boolean) {
    val inListColumn = LocalWidthRange.current != WidthRange.Phone
    Column(Modifier.fillMaxSize(), verticalArrangement = Arrangement.spacedBy(Tokens.Space.Md)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Box(Modifier.weight(1f)) { Text(InboxText.TITLE, variant = TextVariant.Title, heading = true) }
            IconButton(Icons.Pencil, label = PeopleText.NEW_MESSAGE, onClick = actions.onNewMessage)
        }
        friends?.let { FriendsEntry(it, selected = friendsSelected, onClick = actions.onOpenFriends) }
        Tabs(
            tabs = InboxTab.entries.map { tab ->
                // In the list column beside a page the labels need the room; the rows carry the badges.
                TabItem(tab.name, tab.label, count = inbox.counts.of(tab).takeIf { it > 0 && !inListColumn })
            },
            value = inbox.tab.name,
            onChange = { id -> actions.onTab(InboxTab.valueOf(id)) },
            label = InboxText.TABS,
            variant = TabsVariant.Segmented,
            fullWidth = true,
        )
        when (val face = inboxFace(inbox)) {
            Load.Loading -> Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
                repeat(INBOX_SKELETON_ROWS) {
                    Row(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm), verticalAlignment = Alignment.CenterVertically) {
                        Skeleton(SkeletonShape.Circle(AvatarSize.Md))
                        Skeleton(SkeletonShape.TextLines(), Modifier.weight(1f))
                    }
                }
            }
            is Load.Failed -> Alert(
                AlertSeverity.Danger,
                title = inboxFailedTitle(inbox.tab),
                message = face.message,
                action = AlertAction(InboxText.TRY_AGAIN, actions.onRetry),
            )
            is Load.Ready -> InboxList(inbox, face.value, format, actions, selectedDmId)
        }
    }
}

@Composable
private fun InboxList(inbox: InboxModel, rows: List<InboxRowItem>, format: ChatFormat, actions: InboxActions, selectedDmId: String?) {
    val mentions = (inbox.mentions as? Load.Ready)?.value.orEmpty()
    val pages = inbox.pages()
    Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
        // Only over a list of mentions: an empty tab has nothing to mark.
        if (inbox.tab == InboxTab.Mentions && mentions.isNotEmpty()) {
            Button(
                InboxText.MARK_ALL,
                onClick = actions.onMarkAllRead,
                variant = ButtonVariant.Ghost,
                size = ButtonSize.Sm,
                enabled = mentions.any { !it.read } || inbox.markingAll,
                loading = inbox.markingAll,
            )
        }
        // Empty only once nothing older is left to read: a first page of DMs alone has no mentions.
        if (rows.isEmpty() && !pages) {
            Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
                Text(InboxText.emptyTitle(inbox.tab), variant = TextVariant.Section, heading = true)
                Text(InboxText.emptyBody(inbox.tab), variant = TextVariant.Meta, tone = TextTone.Secondary)
            }
            return
        }
        val listState = rememberLazyListState()
        val loadMore by rememberUpdatedState(actions.onLoadMore)
        // Near the end with more to read: the next page (the store ignores a second ask while one is out).
        val nearEnd by remember(listState) {
            derivedStateOf {
                // Not before the first measure, when the list has no items yet and looks ended.
                val info = listState.layoutInfo
                val last = info.visibleItemsInfo.lastOrNull()?.index ?: -1
                info.totalItemsCount > 0 && last >= info.totalItemsCount - 1 - MENTIONS_PAGE_AHEAD
            }
        }
        LaunchedEffect(nearEnd, pages, inbox.hasMore, inbox.loadingMore, inbox.moreFailed, rows.size) {
            if (nearEnd && pages && inbox.hasMore && !inbox.loadingMore && inbox.moreFailed == null) loadMore()
        }
        LazyColumn(
            modifier = Modifier.fillMaxWidth().testTag(InboxText.LIST_TAG),
            state = listState,
            verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs),
        ) {
            items(rows, key = { it.key }) { row ->
                when (row) {
                    is InboxRowItem.Dm -> DmRow(row.dm, format, selected = row.dm.id == selectedDmId) { actions.onOpenDm(row.dm.id) }
                    is InboxRowItem.Mention -> MentionRow(
                        row.mention,
                        format,
                        onClick = { actions.onOpenMention(row.mention.id) },
                        onOptions = { actions.onMentionOptions(row.mention.id) },
                    )
                }
            }
            if (pages && inbox.moreFailed != null) {
                item(key = "more-failed") {
                    Alert(
                        AlertSeverity.Danger,
                        inbox.moreFailed,
                        title = InboxText.MORE_FAILED,
                        action = AlertAction(InboxText.TRY_AGAIN, actions.onLoadMore),
                    )
                }
            } else if (pages && (inbox.loadingMore || inbox.hasMore)) {
                // Shown from the moment the end is near, so the list never looks finished while it isn't.
                item(key = "more-loading") {
                    Box(Modifier.fillMaxWidth().padding(Tokens.Space.Md), contentAlignment = Alignment.Center) {
                        Spinner(label = InboxText.LOADING_MORE)
                    }
                }
            }
        }
    }
}

/** A conversation's row (the web's `DmRow`): who, the last message, its time, the unread count. */
@Composable
private fun DmRow(dm: DmItem, format: ChatFormat, selected: Boolean, onClick: () -> Unit) {
    ListRow(
        dm.name,
        selected = selected,
        secondary = dm.preview ?: InboxText.NO_MESSAGES_YET,
        size = ListRowSize.Lg,
        unread = dm.unread > 0,
        leading = { DmLeading(DmHeaderModel(dm.isGroup, dm.people, dm.online, dm.idle)) },
        trailing = {
            // The kit's ListRow draws a `trailingLabel` as text: the row's spoken state goes on the slot instead.
            val spoken = listOfNotNull(dm.atMs?.takeIf { dm.preview != null }?.let(format::listTime), dmTrailingLabel(dm)).joinToString(", ")
            Row(
                modifier = Modifier.clearAndSetSemantics { contentDescription = spoken },
                horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Xs),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                if (dm.inCall) Icon(Icons.Phone, size = IconSize.Sm, colour = if (selected) Kit.palette.onAccent else Kit.palette.positive)
                if (dm.preview != null && dm.atMs != null) {
                    // On the accent fill the time takes the row's on-accent ink, as the primary and the preview do.
                    Text(
                        format.listTime(dm.atMs),
                        variant = TextVariant.Meta,
                        tone = if (selected) TextTone.Default else TextTone.Secondary,
                    )
                }
                if (dm.unread > 0) {
                    Badge(label = InboxText.newMessages(dm.unread), count = dm.unread, tone = BadgeTone.Danger)
                }
            }
        },
        onClick = onClick,
    )
}

/**
 * A mention's row (the web's `MentionRow`): "aiko in #general", the words, the time, an @ while
 * unread, and its options button; a long press opens the same options.
 */
@Composable
private fun MentionRow(mention: MentionItem, format: ChatFormat, onClick: () -> Unit, onOptions: () -> Unit) {
    val author = mention.author
    val listColumn = LocalWidthRange.current != WidthRange.Phone
    ListRow(
        mention.title,
        secondary = mention.preview,
        size = ListRowSize.Lg,
        unread = !mention.read,
        leading = {
            Avatar(
                author?.name ?: InboxText.SOMEONE,
                colour = author?.let { personColour(it.id) },
                decorative = true,
                picture = author?.avatarFileId,
            )
        },
        trailing = {
            Row(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Xs), verticalAlignment = Alignment.CenterVertically) {
                Text(format.listTime(mention.atMs), variant = TextVariant.Meta, tone = TextTone.Secondary)
                if (!mention.read && mention.isMention) Icon(Icons.AtSign, size = IconSize.Sm, colour = Kit.palette.accentText)
                // The long press opens the same options; in the list column beside a page the
                // button's room goes to the title.
                if (!listColumn) IconButton(Icons.EllipsisVertical, label = InboxText.OPTIONS, onClick = onOptions, size = ButtonSize.Sm)
            }
        },
        onClick = onClick,
        onLongClick = onOptions,
        longClickLabel = InboxText.OPTIONS,
    )
}

/**
 * The open mention's sheet (the web's touch menu): Mark as read while unread, and Dismiss, each
 * busy until core has it; a refusal shows the server's words above them. Closed once the mention
 * is gone from the list.
 */
@Composable
fun MentionOptionsSheet(inbox: InboxModel, actions: InboxActions) {
    val options = inbox.options
    val mention = options?.let { open -> (inbox.mentions as? Load.Ready)?.value?.firstOrNull { it.id == open.id } }
    Sheet(
        open = mention != null,
        onClose = actions.onCloseOptions,
        title = mention?.title ?: InboxText.OPTIONS,
        modifier = Modifier.testTag(InboxText.OPTIONS_TAG),
    ) {
        if (options == null || mention == null) return@Sheet
        Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
            val failed = options.failed
            if (failed != null && options.error != null) {
                Alert(AlertSeverity.Danger, options.error, title = InboxText.failedTitle(failed))
            }
            Column {
                if (!mention.read) {
                    ListRow(
                        InboxText.MARK_READ,
                        leading = { Icon(Icons.Check, size = IconSize.Md) },
                        enabled = options.busy == null,
                        busy = options.busy == MentionAction.MarkRead,
                        onClick = { actions.onMarkRead(mention.id) },
                    )
                }
                ListRow(
                    InboxText.DISMISS,
                    leading = { Icon(Icons.X, size = IconSize.Md) },
                    enabled = options.busy == null,
                    busy = options.busy == MentionAction.Dismiss,
                    onClick = { actions.onDismiss(mention.id) },
                )
            }
        }
    }
}
