// Semaphore Chat's Android screens. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import app.semaphorechat.android.design.Icons
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.Alert
import app.semaphorechat.android.kit.AlertAction
import app.semaphorechat.android.kit.AlertSeverity
import app.semaphorechat.android.kit.Avatar
import app.semaphorechat.android.kit.AvatarSize
import app.semaphorechat.android.kit.Button
import app.semaphorechat.android.kit.ButtonVariant
import app.semaphorechat.android.kit.ConfirmDialog
import app.semaphorechat.android.kit.Icon
import app.semaphorechat.android.kit.IconSize
import app.semaphorechat.android.kit.Kit
import app.semaphorechat.android.kit.ListRow
import app.semaphorechat.android.kit.ListRowSize
import app.semaphorechat.android.kit.Sheet
import app.semaphorechat.android.kit.Skeleton
import app.semaphorechat.android.kit.SkeletonShape
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.TextField
import app.semaphorechat.android.kit.TextFieldShape
import app.semaphorechat.android.kit.TextFieldType
import app.semaphorechat.android.kit.TextTone
import app.semaphorechat.android.kit.TextVariant
import app.semaphorechat.android.kit.personColour
import app.semaphorechat.android.kit.standOutFill

private const val SKELETON_ROWS = 4

/** What the people picker asks of the app. */
class PeoplePickerActions(
    val onQuery: (String) -> Unit = {},
    val onToggle: (PickPerson) -> Unit = {},
    val onRetry: () -> Unit = {},
    val onSubmit: () -> Unit = {},
    val onGroupName: (String) -> Unit = {},
    val onClose: () -> Unit = {},
)

/**
 * The "New message" picker, or "Add people" to a group (the web's `NewDmSheet` as a phone's bottom
 * sheet): a search field, the picked people as removable chips, the people it found as rows with a
 * check (one makes a direct message, several a group, as Discord), and one primary button.
 */
@Composable
fun PeoplePickerSheet(open: Boolean, mode: PickerMode, model: PeoplePickerModel, actions: PeoplePickerActions) {
    Sheet(open = open, onClose = actions.onClose, title = PeopleText.title(mode)) {
        TextField(
            value = model.query,
            onValueChange = actions.onQuery,
            label = PeopleText.FIND,
            labelHidden = true,
            placeholder = PeopleText.FIND,
            shape = TextFieldShape.Round,
            type = TextFieldType.Search,
            startIcon = Icons.Search,
            enabled = !model.submitting,
        )
        if (model.selected.isNotEmpty()) SelectedChips(model.selected, !model.submitting, actions.onToggle)
        // As Discord and the desktop: a name once it will be a group.
        if (mode == PickerMode.NewMessage && model.selected.size > 1) {
            TextField(
                value = model.groupName,
                onValueChange = actions.onGroupName,
                label = PeopleText.GROUP_NAME,
                enabled = !model.submitting,
            )
        }
        model.error?.let { Alert(AlertSeverity.Danger, it) }
        Column(Modifier.weight(1f, fill = false), verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
            Results(mode, model, actions)
        }
        Button(
            PeopleText.action(mode, model.selected.size),
            onClick = actions.onSubmit,
            variant = ButtonVariant.Primary,
            fullWidth = true,
            enabled = model.selected.isNotEmpty(),
            loading = model.submitting,
        )
    }
}

@Composable
private fun SelectedChips(selected: List<PickPerson>, enabled: Boolean, onRemove: (PickPerson) -> Unit) {
    Row(
        Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).semantics { contentDescription = PeopleText.selectedCount(selected.size) },
        horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm),
    ) {
        selected.forEach { person -> PersonChip(person, enabled) { onRemove(person) } }
    }
}

/** A picked person: their name and an X, one button that takes them out again. */
@Composable
private fun PersonChip(person: PickPerson, enabled: Boolean, onRemove: () -> Unit) {
    val palette = Kit.palette
    Row(
        modifier = Modifier
            .clickable(enabled = enabled, role = Role.Button, onClick = onRemove)
            .clearAndSetSemantics {
                contentDescription = PeopleText.removeChip(person.name)
                role = Role.Button
                if (enabled) onClick { onRemove(); true }
            }
            .heightIn(min = Kit.density.hitArea)
            .background(palette.standOutFill(Kit.surface), CircleShape)
            .padding(horizontal = Tokens.Space.Md),
        horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(person.name, variant = TextVariant.Meta, truncate = true, modifier = Modifier.widthIn(max = CHIP_NAME_MAX))
        Icon(Icons.X, size = IconSize.Xs, colour = palette.textSecondary)
    }
}

private val CHIP_NAME_MAX = Tokens.Space.Lg * 10

@Composable
private fun Results(mode: PickerMode, model: PeoplePickerModel, actions: PeoplePickerActions) {
    when (model.status) {
        SearchStatus.Idle -> Text(PeopleText.idle(mode), tone = TextTone.Secondary)
        SearchStatus.Loading -> Column(
            Modifier.semantics {
                contentDescription = PeopleText.SEARCHING
                liveRegion = LiveRegionMode.Polite
            },
            verticalArrangement = Arrangement.spacedBy(Tokens.Space.Sm),
        ) {
            repeat(SKELETON_ROWS) {
                Row(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm), verticalAlignment = Alignment.CenterVertically) {
                    Skeleton(SkeletonShape.Circle(AvatarSize.Md))
                    Skeleton(SkeletonShape.TextLines(), Modifier.weight(1f))
                }
            }
        }
        SearchStatus.Error -> Alert(
            AlertSeverity.Danger,
            PeopleText.SEARCH_FAILED_BODY,
            title = PeopleText.SEARCH_FAILED,
            action = AlertAction(PeopleText.TRY_AGAIN, actions.onRetry),
        )
        SearchStatus.Ready -> if (model.people.isEmpty()) {
            Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
                Text(PeopleText.NO_ONE_FOUND, variant = TextVariant.Section, heading = true)
                Text(PeopleText.noOneCalled(model.query), variant = TextVariant.Meta, tone = TextTone.Secondary)
            }
        } else {
            LazyColumn(Modifier.fillMaxWidth().testTag(PeopleText.RESULTS_TAG), verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
                items(model.people, key = { it.id }) { person ->
                    val picked = model.isSelected(person.id)
                    ListRow(
                        person.name,
                        secondary = "@${person.username}",
                        size = ListRowSize.Lg,
                        leading = { Avatar(person.name, colour = personColour(person.id), decorative = true, picture = person.avatarFileId) },
                        trailing = { SelectMark(picked) },
                        trailingLabel = PeopleText.selectedLabel(picked),
                        enabled = !model.submitting,
                        onClick = { actions.onToggle(person) },
                    )
                }
            }
        }
    }
}

/** The row's check: a ring, filled with a tick once picked (the web's `Checkbox`). */
@Composable
internal fun SelectMark(picked: Boolean) {
    val palette = Kit.palette
    Box(
        modifier = Modifier
            .size(Tokens.Icon.Lg)
            .background(if (picked) palette.accent else androidx.compose.ui.graphics.Color.Transparent, CircleShape)
            .border(Tokens.Border.Selected, if (picked) palette.accent else palette.textDim, CircleShape),
        contentAlignment = Alignment.Center,
    ) {
        if (picked) Icon(Icons.Check, size = IconSize.Sm, colour = palette.onAccent)
    }
}

/** What the conversation's details ask of the app. */
class DmDetailsActions(
    val onAddPeople: () -> Unit = {},
    val onLeave: () -> Unit = {},
    val onClose: () -> Unit = {},
    /** A person's row: their profile, by user id. */
    val onOpenPerson: (String) -> Unit = {},
    /** "Search messages" (#1171, as Discord mobile's DM profile has it); null: no row. */
    val onSearch: (() -> Unit)? = null,
)

/**
 * A conversation's details (the web's `DmMembersIsland` as a phone's bottom sheet): a group's
 * members, with "Add people" and "Leave group"; a 1:1's other person and whether they are online.
 */
@Composable
fun DmDetailsSheet(
    open: Boolean,
    model: DmDetailsModel,
    actions: DmDetailsActions,
    /** In the Wide window's side panel, not a sheet. */
    inPanel: Boolean = false,
    listState: LazyListState = rememberLazyListState(),
) {
    SheetOrPanel(inPanel, open = open, title = if (model.isGroup) PeopleText.MEMBERS else model.name, onClose = actions.onClose) {
        val subtitle = when {
            model.isGroup -> memberCountText(model.members.size)
            model.online == true && model.idle -> PeopleText.IDLE
            model.online == true -> PeopleText.ONLINE
            model.online == false -> PeopleText.OFFLINE
            else -> null
        }
        subtitle?.let { Text(it, variant = TextVariant.Meta, tone = TextTone.Secondary) }
        actions.onSearch?.let { search ->
            ListRow(SearchText.OPEN, leading = { Icon(Icons.Search, size = IconSize.Md) }, onClick = search)
        }
        LazyColumn(
            Modifier.weight(1f, fill = false).fillMaxWidth().testTag(PeopleText.MEMBERS_TAG),
            state = listState,
            verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs),
        ) {
            val groups = if (model.isGroup) dmMemberGroups(model.members) else listOf(null to model.members)
            groups.forEach { (title, members) ->
                if (title != null) {
                    item(key = "group-$title") {
                        Box(Modifier.padding(start = Tokens.Space.Sm, top = Tokens.Space.Sm).semantics { heading() }) {
                            Text(title, variant = TextVariant.Section, tone = TextTone.Secondary)
                        }
                    }
                }
                items(members, key = { it.id }) { member ->
                    ListRow(
                        memberRowName(member),
                        secondary = "@${member.username}",
                        size = ListRowSize.Lg,
                        muted = member.online == false,
                        leading = {
                            Avatar(
                                member.name,
                                colour = personColour(member.id),
                                presence = presenceOf(member.online, member.idle),
                                decorative = true,
                                picture = member.avatarFileId,
                            )
                        },
                        spokenState = member.online?.let { online ->
                            when {
                                !online -> PeopleText.OFFLINE
                                member.idle -> PeopleText.IDLE
                                else -> PeopleText.ONLINE
                            }.lowercase()
                        },
                        onClick = { actions.onOpenPerson(member.id) },
                    )
                }
            }
        }
        if (model.isGroup) {
            Button(PeopleText.ADD_PEOPLE, onClick = actions.onAddPeople, variant = ButtonVariant.Soft, startIcon = Icons.UserPlus, fullWidth = true)
            Button(PeopleText.LEAVE_GROUP, onClick = actions.onLeave, variant = ButtonVariant.QuietDanger, startIcon = Icons.LogOut, fullWidth = true)
        }
    }
}

/** The confirm "Leave group" opens (the web's `ConfirmDialog` on a destructive action). */
@Composable
fun LeaveGroupDialog(phase: LeavePhase, name: String, onConfirm: () -> Unit, onCancel: () -> Unit) {
    ConfirmDialog(
        open = phase.open,
        title = PeopleText.leaveTitle(name),
        description = PeopleText.LEAVE_BODY,
        confirmLabel = PeopleText.LEAVE_GROUP,
        onConfirm = onConfirm,
        onCancel = onCancel,
        busy = phase is LeavePhase.Working,
        error = (phase as? LeavePhase.Failed)?.message,
    )
}
