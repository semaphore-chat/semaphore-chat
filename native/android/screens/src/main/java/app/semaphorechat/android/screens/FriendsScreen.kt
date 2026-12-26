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
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import app.semaphorechat.android.kit.layout.LocalDetailBeside
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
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
import app.semaphorechat.android.kit.ConfirmDialog
import app.semaphorechat.android.kit.Icon
import app.semaphorechat.android.kit.IconButton
import app.semaphorechat.android.kit.IconSize
import app.semaphorechat.android.kit.Kit
import app.semaphorechat.android.kit.IconButtonVariant
import app.semaphorechat.android.kit.Island
import app.semaphorechat.android.kit.ListRow
import app.semaphorechat.android.kit.ListRowSize
import app.semaphorechat.android.kit.Presence
import app.semaphorechat.android.kit.Sheet
import app.semaphorechat.android.kit.Skeleton
import app.semaphorechat.android.kit.SkeletonShape
import app.semaphorechat.android.kit.Spinner
import app.semaphorechat.android.kit.SurfacePadding
import app.semaphorechat.android.kit.TabItem
import app.semaphorechat.android.kit.Tabs
import app.semaphorechat.android.kit.TabsVariant
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.TextField
import app.semaphorechat.android.kit.TextFieldShape
import app.semaphorechat.android.kit.TextFieldType
import app.semaphorechat.android.kit.TextTone
import app.semaphorechat.android.kit.TextVariant
import app.semaphorechat.android.kit.personColour

private const val SKELETON_ROWS = 5

/** What the Friends screen asks of the app. */
class FriendsActions(
    val onBack: () -> Unit = {},
    val onTab: (FriendsTab) -> Unit = {},
    val onQuery: (String) -> Unit = {},
    val onRetry: () -> Unit = {},
    /** The header's "Add friend": the search sheet opens. */
    val onAddFriend: () -> Unit = {},
    /** A row: that person's profile, by user id. */
    val onOpenProfile: (String) -> Unit = {},
    /** A friend's Message: their 1:1, by user id. */
    val onMessage: (String) -> Unit = {},
    val onAccept: (String) -> Unit = {},
    val onDecline: (String) -> Unit = {},
    val onCancel: (String) -> Unit = {},
    /** Unblock, by user id. */
    val onUnblock: (String) -> Unit = {},
    /** The refused action's alert was closed. */
    val onDismissError: () -> Unit = {},
)

/** The inbox's Friends entry (the web's `FriendsEntry`): "Friends · 3 online", a badge for the requests waiting on you. */
@Composable
fun FriendsEntry(summary: FriendsSummary, selected: Boolean = false, onClick: () -> Unit) {
    ListRow(
        FriendsText.TITLE,
        modifier = Modifier.testTag(FriendsText.ENTRY_TAG),
        secondary = FriendsText.entryLine(summary),
        leading = { Icon(Icons.Users, size = IconSize.Lg, colour = if (selected) Kit.palette.onAccent else Kit.palette.textSecondary) },
        trailing = if (summary.incoming > 0) {
            { Badge(label = FriendsText.requests(summary.incoming), count = summary.incoming, tone = BadgeTone.Danger) }
        } else {
            null
        },
        chevron = true,
        strong = summary.incoming > 0,
        selected = selected,
        onClick = onClick,
    )
}

/**
 * The Friends screen (the desktop's Friends page, Discord mobile's Friends): Back to the inbox,
 * the title and "Add friend"; Online, All, Pending and Blocked tabs; a search over the friends;
 * and the tab's list. A row opens the person's profile, where Remove friend and Block are.
 */
@Composable
fun FriendsScreen(model: FriendsModel, actions: FriendsActions) {
    PaneColumn(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
        PaneIsland(modifier = Modifier.weight(1f), padding = SurfacePadding.Md) {
            Column(Modifier.fillMaxSize(), verticalArrangement = Arrangement.spacedBy(Tokens.Space.Md)) {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
                    // Friends is always the first page over the inbox: beside it, no Back.
                    if (!LocalDetailBeside.current) IconButton(Icons.ArrowLeft, label = FriendsText.BACK, onClick = actions.onBack)
                    Box(Modifier.weight(1f)) { Text(FriendsText.TITLE, variant = TextVariant.Title, heading = true, truncate = true) }
                    IconButton(Icons.UserPlus, label = FriendsText.ADD_FRIEND, onClick = actions.onAddFriend, variant = IconButtonVariant.Soft)
                }
                Tabs(
                    tabs = FriendsTab.entries.map { tab ->
                        TabItem(tab.name, FriendsText.tab(tab))
                    },
                    value = model.tab.name,
                    onChange = { id -> actions.onTab(FriendsTab.valueOf(id)) },
                    label = FriendsText.TABS,
                    variant = TabsVariant.Segmented,
                    fullWidth = true,
                )
                model.error?.let { Alert(AlertSeverity.Danger, it, title = FriendsText.ACTION_FAILED, onClose = actions.onDismissError) }
                when (val load = model.data) {
                    Load.Loading -> FriendsSkeleton()
                    is Load.Failed -> Alert(
                        AlertSeverity.Danger,
                        load.message,
                        title = FriendsText.FAILED,
                        action = AlertAction(FriendsText.TRY_AGAIN, actions.onRetry),
                    )
                    is Load.Ready -> FriendsBody(model, load.value, actions)
                }
            }
        }
    }
}

@Composable
private fun FriendsSkeleton() {
    Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
        repeat(SKELETON_ROWS) {
            Row(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm), verticalAlignment = Alignment.CenterVertically) {
                Skeleton(SkeletonShape.Circle(AvatarSize.Md))
                Skeleton(SkeletonShape.TextLines(), Modifier.weight(1f))
            }
        }
    }
}

@Composable
private fun ColumnScope.FriendsBody(model: FriendsModel, data: FriendsData, actions: FriendsActions) {
    if (tabIsEmpty(model.tab, data)) {
        val face = model.emptyFace
        Empty(FriendsText.emptyTitle(face), FriendsText.emptyBody(face))
        if (face == FriendsTab.All || face == FriendsTab.Pending) {
            Button(FriendsText.ADD_FRIEND, onClick = actions.onAddFriend, variant = ButtonVariant.Primary, startIcon = Icons.UserPlus)
        }
        return
    }
    val placeholder = FriendsText.searchPlaceholder(model.tab)
    TextField(
        value = model.query,
        onValueChange = actions.onQuery,
        label = placeholder,
        labelHidden = true,
        placeholder = placeholder,
        shape = TextFieldShape.Round,
        type = TextFieldType.Search,
        startIcon = Icons.Search,
    )
    val shown = model.shown
    val nothing = when (model.tab) {
        FriendsTab.Online, FriendsTab.All -> shown.friends.isEmpty()
        FriendsTab.Pending -> shown.incoming.isEmpty() && shown.outgoing.isEmpty()
        FriendsTab.Blocked -> shown.blocked.isEmpty()
    }
    if (nothing) {
        Empty(FriendsText.noMatch(model.query), null)
        return
    }
    LazyColumn(
        modifier = Modifier.weight(1f).fillMaxWidth().testTag(FriendsText.LIST_TAG),
        verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs),
    ) {
        when (model.tab) {
            FriendsTab.Online, FriendsTab.All -> items(shown.friends, key = { it.friendshipId }) { FriendRow(it, actions) }
            FriendsTab.Pending -> {
                requests(FriendsText.INCOMING, shown.incoming, incoming = true, actions)
                requests(FriendsText.OUTGOING, shown.outgoing, incoming = false, actions)
            }
            FriendsTab.Blocked -> items(shown.blocked, key = { it.person.id }) { BlockedRow(it, actions) }
        }
    }
}

@Composable
private fun Empty(title: String, body: String?) {
    Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
        Text(title, variant = TextVariant.Section, heading = true)
        body?.let { Text(it, variant = TextVariant.Meta, tone = TextTone.Secondary) }
    }
}

@Composable
private fun PersonAvatar(person: FriendPerson, presence: Presence? = null) {
    Avatar(person.name, colour = personColour(person.id), presence = presence, decorative = true, picture = person.avatarFileId)
}

/** A friend: presence on the avatar, their status (or @username), and Message. */
@Composable
private fun FriendRow(friend: FriendItem, actions: FriendsActions) {
    val person = friend.person
    ListRow(
        person.name,
        secondary = friend.status?.takeIf { it.isNotBlank() } ?: "@${person.username}",
        size = ListRowSize.Lg,
        muted = !friend.online,
        enabled = !friend.busy,
        leading = { PersonAvatar(person, presenceOf(friend.online, friend.idle)) },
        trailing = {
            if (friend.busy) {
                Spinner()
            } else {
                Row(
                    horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Xs),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    if (friend.online && friend.idle) {
                        Text(FriendsText.IDLE, variant = TextVariant.Meta, tone = TextTone.Secondary)
                    }
                    IconButton(Icons.MessageSquare, label = "${FriendsText.MESSAGE} ${person.name}", onClick = { actions.onMessage(person.id) })
                }
            }
        },
        onClick = { actions.onOpenProfile(person.id) },
    )
}

private fun LazyListScope.requests(title: String, rows: List<RequestItem>, incoming: Boolean, actions: FriendsActions) {
    if (rows.isEmpty()) return
    item(key = "head-$title") {
        Text("$title — ${rows.size}", variant = TextVariant.Section, tone = TextTone.Secondary, heading = true, modifier = Modifier.padding(top = Tokens.Space.Xs))
    }
    items(rows, key = { (if (incoming) "in-" else "out-") + it.friendshipId }) { request -> RequestRow(request, incoming, actions) }
}

/** A request: Accept and Decline when it waits on you, Cancel when it waits on them. */
@Composable
private fun RequestRow(request: RequestItem, incoming: Boolean, actions: FriendsActions) {
    val person = request.person
    ListRow(
        person.name,
        secondary = "@${person.username}",
        size = ListRowSize.Lg,
        enabled = !request.busy,
        leading = { PersonAvatar(person) },
        trailing = {
            if (request.busy) {
                Spinner()
            } else if (incoming) {
                Row(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
                    IconButton(Icons.Check, label = "${FriendsText.ACCEPT} ${person.name}", onClick = { actions.onAccept(request.friendshipId) }, variant = IconButtonVariant.Primary)
                    IconButton(Icons.X, label = "${FriendsText.DECLINE} ${person.name}", onClick = { actions.onDecline(request.friendshipId) }, variant = IconButtonVariant.Soft)
                }
            } else {
                IconButton(Icons.X, label = "${FriendsText.CANCEL_REQUEST} to ${person.name}", onClick = { actions.onCancel(request.friendshipId) }, variant = IconButtonVariant.Soft)
            }
        },
        onClick = { actions.onOpenProfile(person.id) },
    )
}

@Composable
private fun BlockedRow(row: BlockedItem, actions: FriendsActions) {
    val person = row.person
    ListRow(
        person.name,
        secondary = "@${person.username}",
        size = ListRowSize.Lg,
        muted = true,
        enabled = !row.busy,
        leading = { PersonAvatar(person) },
        trailing = {
            if (row.busy) {
                Spinner()
            } else {
                Button(FriendsText.UNBLOCK, onClick = { actions.onUnblock(person.id) }, variant = ButtonVariant.Soft, size = ButtonSize.Sm)
            }
        },
        onClick = { actions.onOpenProfile(person.id) },
    )
}

/** What Add friend asks of the app. */
class AddFriendActions(
    val onQuery: (String) -> Unit = {},
    val onRetry: () -> Unit = {},
    /** Add: a request to that user id. */
    val onAdd: (String) -> Unit = {},
    /** Accept their request, by friendship id. */
    val onAccept: (String) -> Unit = {},
    val onClose: () -> Unit = {},
)

/**
 * Add friend (the desktop's add search as a phone's bottom sheet): a username field, and the
 * people it finds, each with what can be done: Add, Accept their request, or where you already
 * stand (Sent, Friends, Blocked, You).
 */
@Composable
fun AddFriendSheet(open: Boolean, model: AddFriendModel, data: FriendsData, meId: String?, actions: AddFriendActions) {
    Sheet(open = open, onClose = actions.onClose, title = FriendsText.ADD_FRIEND) {
        TextField(
            value = model.query,
            onValueChange = actions.onQuery,
            label = FriendsText.USERNAME,
            labelHidden = true,
            placeholder = FriendsText.SEARCH_BY_USERNAME,
            shape = TextFieldShape.Round,
            type = TextFieldType.Search,
            startIcon = Icons.Search,
        )
        model.error?.let { Alert(AlertSeverity.Danger, it, title = FriendsText.ACTION_FAILED) }
        Column(Modifier.weight(1f, fill = false), verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
            when (model.status) {
                SearchStatus.Idle -> Text(FriendsText.ADD_IDLE, tone = TextTone.Secondary)
                SearchStatus.Loading -> Column(
                    Modifier.semantics {
                        contentDescription = PeopleText.SEARCHING
                        liveRegion = LiveRegionMode.Polite
                    },
                    verticalArrangement = Arrangement.spacedBy(Tokens.Space.Sm),
                ) {
                    repeat(3) {
                        Row(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm), verticalAlignment = Alignment.CenterVertically) {
                            Skeleton(SkeletonShape.Circle(AvatarSize.Md))
                            Skeleton(SkeletonShape.TextLines(), Modifier.weight(1f))
                        }
                    }
                }
                SearchStatus.Error -> Alert(
                    AlertSeverity.Danger,
                    FriendsText.SEARCH_FAILED_BODY,
                    title = FriendsText.SEARCH_FAILED,
                    action = AlertAction(FriendsText.TRY_AGAIN, actions.onRetry),
                )
                SearchStatus.Ready -> if (model.people.isEmpty()) {
                    Text(FriendsText.NO_MATCH, tone = TextTone.Secondary)
                } else {
                    LazyColumn(Modifier.fillMaxWidth().testTag(FriendsText.RESULTS_TAG), verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
                        items(model.people, key = { it.id }) { person ->
                            val relation = relationOf(person.id, meId, data)
                            val busy = person.id in model.sending || busyFor(person.id, data)
                            ListRow(
                                person.name,
                                secondary = "@${person.username}",
                                size = ListRowSize.Lg,
                                leading = { PersonAvatar(person) },
                                trailing = { AddResult(person, relation, busy, actions) },
                            )
                        }
                    }
                }
            }
        }
    }
}

/** A found person's end of the row: what can be done, or where you stand. */
@Composable
private fun AddResult(person: FriendPerson, relation: Relation, busy: Boolean, actions: AddFriendActions) {
    when (relation) {
        Relation.None -> Button(
            FriendsText.ADD,
            onClick = { actions.onAdd(person.id) },
            variant = ButtonVariant.Primary,
            size = ButtonSize.Sm,
            startIcon = Icons.UserPlus,
            loading = busy,
        )
        is Relation.Received -> Button(
            FriendsText.ACCEPT,
            onClick = { actions.onAccept(relation.friendshipId) },
            variant = ButtonVariant.Primary,
            size = ButtonSize.Sm,
            startIcon = Icons.Check,
            loading = busy,
        )
        is Relation.Sent -> Text(FriendsText.SENT, variant = TextVariant.Meta, tone = TextTone.Secondary)
        is Relation.Friends -> Text(FriendsText.FRIENDS, variant = TextVariant.Meta, tone = TextTone.Secondary)
        Relation.Blocked -> Text(FriendsText.BLOCKED, variant = TextVariant.Meta, tone = TextTone.Secondary)
        Relation.Me -> Text(FriendsText.YOU, variant = TextVariant.Meta, tone = TextTone.Secondary)
    }
}

/** What a profile's friend actions ask of the app. */
class ProfileFriendActions(
    val onAdd: () -> Unit = {},
    val onAccept: (String) -> Unit = {},
    val onDecline: (String) -> Unit = {},
    val onCancel: (String) -> Unit = {},
    /** Remove friend: asks first. */
    val onRemove: (String) -> Unit = {},
    /** Block: asks first. */
    val onBlock: () -> Unit = {},
    val onUnblock: () -> Unit = {},
)

/**
 * Someone else's profile's friend actions, in its action slot: Add friend, the request's answers
 * or Cancel, or Remove friend; then Block or Unblock. Nothing until the friends list has loaded.
 */
@Composable
fun ColumnScope.ProfileFriendButtons(model: ProfileFriendModel, actions: ProfileFriendActions) {
    val relation = model.relation ?: return
    val busy = model.busy
    when (relation) {
        Relation.Me -> return
        Relation.None -> Button(FriendsText.ADD_FRIEND, onClick = actions.onAdd, variant = ButtonVariant.Soft, startIcon = Icons.UserPlus, fullWidth = true, loading = busy)
        is Relation.Sent -> {
            Text(FriendsText.REQUEST_SENT, variant = TextVariant.Meta, tone = TextTone.Secondary)
            Button(FriendsText.CANCEL_REQUEST, onClick = { actions.onCancel(relation.friendshipId) }, variant = ButtonVariant.Soft, startIcon = Icons.X, fullWidth = true, loading = busy)
        }
        is Relation.Received -> {
            Text(FriendsText.WANTS_TO_BE_FRIENDS, variant = TextVariant.Meta, tone = TextTone.Secondary)
            Row(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
                Box(Modifier.weight(1f)) {
                    Button(FriendsText.ACCEPT, onClick = { actions.onAccept(relation.friendshipId) }, variant = ButtonVariant.Soft, startIcon = Icons.Check, fullWidth = true, loading = busy)
                }
                Box(Modifier.weight(1f)) {
                    Button(FriendsText.DECLINE, onClick = { actions.onDecline(relation.friendshipId) }, variant = ButtonVariant.Soft, startIcon = Icons.X, fullWidth = true, enabled = !busy)
                }
            }
        }
        is Relation.Friends -> Button(FriendsText.REMOVE_FRIEND, onClick = { actions.onRemove(relation.friendshipId) }, variant = ButtonVariant.QuietDanger, startIcon = Icons.UserMinus, fullWidth = true, loading = busy)
        Relation.Blocked -> Unit
    }
    if (relation == Relation.Blocked) {
        Button(FriendsText.UNBLOCK, onClick = actions.onUnblock, variant = ButtonVariant.Soft, startIcon = Icons.LockOpen, fullWidth = true, loading = busy)
    } else {
        Button(FriendsText.BLOCK, onClick = actions.onBlock, variant = ButtonVariant.QuietDanger, startIcon = Icons.Ban, fullWidth = true, enabled = !busy)
    }
    model.error?.let { Alert(AlertSeverity.Danger, it, title = FriendsText.ACTION_FAILED) }
}

/** The confirm before Remove friend or Block. */
@Composable
fun FriendConfirmDialog(confirm: FriendConfirm?, busy: Boolean, error: String?, onConfirm: () -> Unit, onCancel: () -> Unit) {
    ConfirmDialog(
        open = confirm != null,
        title = when (confirm) {
            is FriendConfirm.Block -> FriendsText.blockTitle(confirm.name)
            is FriendConfirm.Remove -> FriendsText.removeTitle(confirm.name)
            null -> ""
        },
        description = if (confirm is FriendConfirm.Block) FriendsText.BLOCK_BODY else FriendsText.REMOVE_BODY,
        confirmLabel = if (confirm is FriendConfirm.Block) FriendsText.BLOCK else FriendsText.REMOVE_FRIEND,
        onConfirm = onConfirm,
        onCancel = onCancel,
        busy = busy,
        error = error,
    )
}
