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
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.lazy.items
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.Alert
import app.semaphorechat.android.kit.AlertAction
import app.semaphorechat.android.kit.AlertSeverity
import app.semaphorechat.android.kit.Avatar
import app.semaphorechat.android.kit.ListRow
import app.semaphorechat.android.kit.ListRowSize
import app.semaphorechat.android.kit.Pill
import app.semaphorechat.android.kit.Skeleton
import app.semaphorechat.android.kit.SkeletonShape
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.TextTone
import app.semaphorechat.android.kit.TextVariant
import app.semaphorechat.android.kit.personColour
import app.semaphorechat.android.kit.roleColour

private const val SKELETON_ROWS = 8

/**
 * The community's members on a phone (the native shell's `MembersIsland` as the right content's
 * Sheet): "N online" under the title, then Discord's groups ([groupMembers]). An offline row is
 * greyed: its avatar at the kit's disabled opacity, its name muted. A row opens the member's
 * profile ([onOpen], with their id).
 */
@Composable
fun MembersSheet(
    open: Boolean,
    model: MembersModel,
    onRetry: () -> Unit,
    onClose: () -> Unit,
    onOpen: (String) -> Unit = {},
    /** A long press on a row: the member's actions (moderation, #1190); null: rows have none. */
    onLongPress: ((MemberItem) -> Unit)? = null,
    /** In the Wide window's side panel, not a sheet. */
    inPanel: Boolean = false,
    listState: LazyListState = rememberLazyListState(),
) {
    SheetOrPanel(inPanel, open = open, title = MembersText.TITLE, onClose = onClose) {
        onlineCount(model)?.let { Text(MembersText.around(it), variant = TextVariant.Meta, tone = TextTone.Secondary) }
        cutLine(model)?.let { Text(it, variant = TextVariant.Meta, tone = TextTone.Secondary) }
        when (val members = model.members) {
            Load.Loading -> Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Md)) {
                repeat(SKELETON_ROWS) { Skeleton(SkeletonShape.TextLines(), Modifier.padding(Tokens.Space.Xs)) }
            }
            is Load.Failed -> Alert(
                AlertSeverity.Danger,
                title = MembersText.FAILED,
                message = members.message,
                action = AlertAction(MembersText.TRY_AGAIN, onRetry),
            )
            is Load.Ready -> if (members.value.isEmpty()) {
                Text(MembersText.EMPTY, tone = TextTone.Secondary, modifier = Modifier.padding(Tokens.Space.Sm))
            } else {
                // Once per change of the list, not per recomposition: it sorts up to 1000 people.
                val total = model.onlineTotal.takeIf { model.onlineTruncated }
                val groups = remember(members.value, total) { groupMembers(members.value, total) }
                MemberList(groups, onOpen, onLongPress, listState)
            }
        }
    }
}

@Composable
private fun MemberList(groups: List<MemberGroup>, onOpen: (String) -> Unit, onLongPress: ((MemberItem) -> Unit)?, listState: LazyListState) {
    LazyColumn(
        Modifier.fillMaxWidth().testTag(MembersText.LIST_TAG),
        state = listState,
        verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs),
    ) {
        // Keyed by place, not title: a role may be named "Online" or "Offline" too. A member is
        // listed once, so their id is key enough.
        groups.forEachIndexed { index, group ->
            item(key = "group-$index") {
                Box(
                    Modifier
                        .padding(start = Tokens.Space.Sm, top = if (index == 0) Tokens.Space.None else Tokens.Space.Md, bottom = Tokens.Space.Xs)
                        .semantics { heading() },
                ) {
                    Text(MembersText.groupTitle(group), variant = TextVariant.Section, tone = TextTone.Secondary)
                }
            }
            items(group.members, key = { it.id }) { member ->
                MemberRow(member, onLongPress?.let { press -> { press(member) } }) { onOpen(member.id) }
            }
        }
    }
}

@Composable
private fun MemberRow(member: MemberItem, onLongPress: (() -> Unit)?, onOpen: () -> Unit) {
    val offline = !member.online
    ListRow(
        member.name,
        modifier = Modifier.semantics(mergeDescendants = true) { stateDescription = memberStateLabel(member) },
        secondary = memberLine(member),
        size = ListRowSize.Lg,
        muted = offline,
        // An offline name stays dim, whatever their role.
        primaryColour = roleColour(member.colour.takeUnless { offline }),
        leading = {
            Box(if (offline) Modifier.alpha(Tokens.State.Disabled) else Modifier) {
                Avatar(
                    member.name,
                    colour = personColour(member.id),
                    presence = presenceOf(member.online, member.idle),
                    decorative = true,
                    picture = member.avatarFileId,
                )
            }
        },
        // A long role cuts with an ellipsis, so the name keeps most of the row.
        trailing = member.role?.let { role -> { Pill(role, small = true) } },
        capTrailing = true,
        onClick = onOpen,
        onLongClick = onLongPress,
        longClickLabel = onLongPress?.let { ModerationText.MORE_ACTIONS },
    )
}
