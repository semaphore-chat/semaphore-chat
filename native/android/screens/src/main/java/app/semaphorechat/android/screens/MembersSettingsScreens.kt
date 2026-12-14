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
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import app.semaphorechat.android.design.Icons
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.Alert
import app.semaphorechat.android.kit.AlertAction
import app.semaphorechat.android.kit.AlertSeverity
import app.semaphorechat.android.kit.Avatar
import app.semaphorechat.android.kit.Button
import app.semaphorechat.android.kit.ButtonSize
import app.semaphorechat.android.kit.ButtonVariant
import app.semaphorechat.android.kit.Card
import app.semaphorechat.android.kit.ConfirmDialog
import app.semaphorechat.android.kit.Icon
import app.semaphorechat.android.kit.IconSize
import app.semaphorechat.android.kit.ListRow
import app.semaphorechat.android.kit.ListRowSize
import app.semaphorechat.android.kit.Pill
import app.semaphorechat.android.kit.PillTone
import app.semaphorechat.android.kit.Spinner
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.TextField
import app.semaphorechat.android.kit.TextFieldShape
import app.semaphorechat.android.kit.TextFieldType
import app.semaphorechat.android.kit.TextTone
import app.semaphorechat.android.kit.TextVariant
import app.semaphorechat.android.kit.personColour
import java.time.ZoneId

object MembersSettingsTags {
    const val SEARCH = "members-add-search"
    const val FILTER = "members-filter"
    const val GROUP_CREATE = "mention-groups-create"
    const val GROUP_NAME = "mention-group-name"
    const val GROUP_SEARCH = "mention-group-search"
    const val GROUP_ALL = "mention-group-all"
    const val GROUP_SUBMIT = "mention-group-create-submit"
    const val GROUP_DELETE = "mention-group-delete"
    fun member(id: String) = "members-row-$id"
    fun found(id: String) = "members-found-$id"
    fun add(id: String) = "members-add-$id"
    fun group(id: String) = "mention-group-$id"
    fun pick(id: String) = "mention-group-pick-$id"
}

/** How many rows a list draws at once in a settings page; typing in its search narrows the rest. */
const val SETTINGS_ROWS_SHOWN = 100

@Composable
private fun PersonAvatar(person: PersonRow) =
    Avatar(person.name, colour = personColour(person.id), decorative = true, picture = person.avatarFileId)

// ----- Members -------------------------------------------------------------------------------------

/**
 * Settings > Members (the web's `MemberManagement`): Add members (a search of the instance's
 * users, with CREATE_MEMBER), then the community's members with their top role and when they
 * joined, narrowed by a filter as Discord's. A row opens the member's actions (kick, timeout,
 * ban, as core allows them) for whoever may moderate.
 */
@Composable
fun MembersSettingsScreen(model: MembersPageModel, actions: MembersPageActions, onBack: () -> Unit, zone: ZoneId = ZoneId.systemDefault()) {
    SettingsFrame(CommunitySection.Members.title, onBack) {
        if (model.canAdd) AddMembers(model, actions)
        when (val members = model.members) {
            Load.Loading -> SettingsGroup(CommunitySection.Members.title) { SectionSkeleton(MembersSettingsText.LOADING, rows = 5) }
            is Load.Failed -> Alert(
                AlertSeverity.Danger,
                members.message,
                title = MembersSettingsText.LOAD_FAILED,
                action = AlertAction(InviteText.TRY_AGAIN, actions.onRetry),
            )
            is Load.Ready -> MemberList(members.value, model, actions, zone)
        }
    }
}

@Composable
private fun AddMembers(model: MembersPageModel, actions: MembersPageActions) {
    SettingsGroup(MembersSettingsText.ADD) {
        TextField(
            model.search.query,
            actions.onSearch,
            label = MembersSettingsText.ADD,
            labelHidden = true,
            placeholder = MembersSettingsText.SEARCH_USERS,
            shape = TextFieldShape.Round,
            type = TextFieldType.Search,
            startIcon = Icons.Search,
            modifier = Modifier.fillMaxWidth().testTag(MembersSettingsTags.SEARCH),
        )
        model.addError?.let { Alert(AlertSeverity.Danger, it, title = MembersSettingsText.ADD_FAILED, onClose = actions.onDismissError) }
        when (val results = model.search.results) {
            null -> Text(MembersSettingsText.SEARCH_HINT, variant = TextVariant.Meta, tone = TextTone.Secondary)
            Load.Loading -> Box(Modifier.fillMaxWidth().padding(Tokens.Space.Sm), contentAlignment = Alignment.Center) {
                Spinner(label = MembersSettingsText.SEARCHING)
            }
            is Load.Failed -> Alert(AlertSeverity.Danger, results.message, title = MembersSettingsText.SEARCH_FAILED)
            is Load.Ready -> if (results.value.isEmpty()) {
                Text(MembersSettingsText.NO_USERS, tone = TextTone.Secondary)
            } else {
                Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
                    results.value.forEach { person -> FoundRow(person, model, actions) }
                }
            }
        }
    }
}

@Composable
private fun FoundRow(person: PersonRow, model: MembersPageModel, actions: MembersPageActions) {
    val member = model.isMember(person.id)
    ListRow(
        person.name,
        secondary = person.handle,
        leading = { PersonAvatar(person) },
        muted = member,
        trailing = {
            if (member) {
                Button(MembersSettingsText.ADDED, onClick = {}, variant = ButtonVariant.Text, size = ButtonSize.Sm, enabled = false, modifier = Modifier.testTag(MembersSettingsTags.add(person.id)))
            } else {
                Button(
                    MembersSettingsText.ADD_BUTTON,
                    onClick = { actions.onAdd(person) },
                    variant = ButtonVariant.Soft,
                    size = ButtonSize.Sm,
                    startIcon = Icons.UserPlus,
                    loading = person.id in model.adding,
                    modifier = Modifier.testTag(MembersSettingsTags.add(person.id)),
                )
            }
        },
        modifier = Modifier.testTag(MembersSettingsTags.found(person.id)),
    )
}

@Composable
private fun MemberList(members: List<MemberAdminRow>, model: MembersPageModel, actions: MembersPageActions, zone: ZoneId) {
    SettingsGroup(MembersSettingsText.count(members.size)) {
        if (model.truncated) Alert(AlertSeverity.Info, MembersSettingsText.TRUNCATED)
        if (members.isEmpty()) {
            Text(MembersSettingsText.EMPTY, tone = TextTone.Secondary)
            return@SettingsGroup
        }
        TextField(
            model.filter,
            actions.onFilter,
            label = MembersSettingsText.FILTER,
            labelHidden = true,
            placeholder = MembersSettingsText.FILTER,
            shape = TextFieldShape.Round,
            type = TextFieldType.Search,
            startIcon = Icons.Search,
            modifier = Modifier.fillMaxWidth().testTag(MembersSettingsTags.FILTER),
        )
        val shown = filterMembers(members, model.filter)
        if (shown.isEmpty()) {
            Text(MembersSettingsText.NO_MATCH, tone = TextTone.Secondary)
            return@SettingsGroup
        }
        Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
            shown.take(SETTINGS_ROWS_SHOWN).forEach { member -> MemberRow(member, model.canModerate, model.canAssignRoles, actions, zone) }
        }
        if (shown.size > SETTINGS_ROWS_SHOWN) Text(SettingsListText.more(SETTINGS_ROWS_SHOWN), variant = TextVariant.Meta, tone = TextTone.Secondary)
    }
}

@Composable
private fun MemberRow(member: MemberAdminRow, canModerate: Boolean, canAssignRoles: Boolean, actions: MembersPageActions, zone: ZoneId) {
    val person = member.person
    // Moderation never on your own row; Manage roles on anyone's, yours included.
    val opens = canModerate && !member.me || canAssignRoles
    val secondary = listOfNotNull(person.handle, member.joinedAtMs?.let { joinedLabel(it, zone) }).joinToString(" · ").ifEmpty { null }
    ListRow(
        person.name,
        secondary = secondary,
        size = ListRowSize.Lg,
        leading = { PersonAvatar(person) },
        trailing = {
            Row(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Xs), verticalAlignment = Alignment.CenterVertically) {
                if (member.me) Pill(MembersSettingsText.YOU, small = true)
                Pill(member.role ?: MembersSettingsText.MEMBER, tone = PillTone.Accent, small = true)
                if (opens) Icon(Icons.EllipsisVertical, size = IconSize.Md)
            }
        },
        onClick = if (opens) ({ actions.onOpen(member) }) else null,
        modifier = Modifier.testTag(MembersSettingsTags.member(person.id)),
    )
}

object SettingsListText {
    fun more(n: Int) = "Showing the first $n. Search to find the rest."
}

// ----- Mention groups ------------------------------------------------------------------------------

/**
 * Settings > Mention groups (the web's `AliasGroupManagement`): Create group, then each group as
 * "@name" and how many are in it. A row opens its editor.
 */
@Composable
fun MentionGroupsScreen(model: MentionGroupsPageModel, actions: MentionGroupsPageActions, onBack: () -> Unit) {
    SettingsFrame(CommunitySection.MentionGroups.title, onBack) {
        Text(MentionGroupText.DESCRIPTION, tone = TextTone.Secondary)
        if (model.rights.create) {
            Button(
                MentionGroupText.CREATE,
                onClick = actions.onCreate,
                variant = ButtonVariant.Primary,
                startIcon = Icons.Plus,
                fullWidth = true,
                modifier = Modifier.testTag(MembersSettingsTags.GROUP_CREATE),
            )
        }
        when (val groups = model.groups) {
            Load.Loading -> SectionSkeleton(MentionGroupText.LOADING, rows = 3)
            is Load.Failed -> Alert(
                AlertSeverity.Danger,
                groups.message,
                title = MentionGroupText.LOAD_FAILED,
                action = AlertAction(InviteText.TRY_AGAIN, actions.onRetry),
            )
            is Load.Ready -> SettingsGroup(MentionGroupText.count(groups.value.size)) {
                if (groups.value.isEmpty()) {
                    Card {
                        Text(MentionGroupText.EMPTY, variant = TextVariant.Name)
                        Text(MentionGroupText.EMPTY_BODY, tone = TextTone.Secondary)
                    }
                    return@SettingsGroup
                }
                Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
                    groups.value.forEach { group ->
                        ListRow(
                            MentionGroupText.handle(group.name),
                            secondary = MentionGroupText.members(group.memberCount),
                            leading = { Icon(Icons.AtSign, size = IconSize.Md) },
                            chevron = model.rights.open,
                            onClick = if (model.rights.open) ({ actions.onOpen(group) }) else null,
                            modifier = Modifier.testTag(MembersSettingsTags.group(group.id)),
                        )
                    }
                }
            }
        }
    }
}

/**
 * A mention group's editor (the web's `AliasGroupEditor`), or New mention group: the name, then
 * whom to mention, picked from the community's members. An edited group saves from the
 * unsaved-changes bar; a new one with Create group. Delete group at the foot, for whoever may.
 */
@Composable
fun MentionGroupScreen(form: Load<MentionGroupForm>, actions: MentionGroupActions, onBack: () -> Unit) {
    val ready = (form as? Load.Ready)?.value
    SettingsFrame(
        title = when {
            ready == null || ready.creating -> if (ready?.creating == true) MentionGroupText.NEW else CommunitySection.MentionGroups.title
            else -> MentionGroupText.handle(ready.savedName)
        },
        onBack = onBack,
        dirty = ready?.dirty == true,
        onFlag = actions.onFlag,
        bar = ready?.takeIf { it.dirty }?.let { current ->
            {
                UnsavedBar(
                    text = current.saveError ?: when {
                        current.nameError != null -> SettingsText.FIX_FIELDS
                        current.flagged -> SettingsText.CAREFUL
                        else -> SettingsText.unsaved(current.changes)
                    },
                    danger = current.saveError != null || current.nameError != null || current.flagged,
                    saving = current.saving,
                    onReset = actions.onReset,
                    onSave = actions.onSave,
                )
            }
        },
    ) {
        when (form) {
            Load.Loading -> SectionSkeleton(MentionGroupText.GROUP_LOADING, rows = 4)
            is Load.Failed -> Alert(
                AlertSeverity.Danger,
                form.message,
                title = MentionGroupText.GROUP_FAILED,
                action = AlertAction(InviteText.TRY_AGAIN, actions.onRetry),
            )
            is Load.Ready -> MentionGroupFields(form.value, actions)
        }
    }
    ConfirmDialog(
        open = ready?.confirmDelete == true,
        title = MentionGroupText.deleteTitle(ready?.savedName.orEmpty()),
        description = MentionGroupText.DELETE_BODY,
        confirmLabel = MentionGroupText.DELETE,
        onConfirm = actions.onConfirmDelete,
        onCancel = actions.onCancelDelete,
        busy = ready?.deleting == true,
        error = ready?.deleteError,
    )
}

@Composable
private fun MentionGroupFields(form: MentionGroupForm, actions: MentionGroupActions) {
    if (form.readOnly && !form.creating) Alert(AlertSeverity.Info, MentionGroupText.READ_ONLY)
    // A new group's failure shows here; an edited one's in its bar.
    if (form.creating) form.saveError?.let { Alert(AlertSeverity.Danger, it, title = MentionGroupText.CREATE_FAILED) }
    TextField(
        form.name,
        { actions.onName(it.take(MentionGroupLimits.NAME + 20)) },
        label = MentionGroupText.NAME,
        helper = MentionGroupText.NAME_HELPER,
        required = true,
        error = form.nameError,
        enabled = form.canRename && !form.saving,
        modifier = Modifier.fillMaxWidth().testTag(MembersSettingsTags.GROUP_NAME),
    )
    SettingsGroup(MentionGroupText.MEMBERS) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Box(Modifier.weight(1f)) { Text(MentionGroupText.DESCRIPTION, variant = TextVariant.Meta, tone = TextTone.Secondary) }
            Pill(MentionGroupText.selected(form.selected.size), tone = if (form.selected.isEmpty()) PillTone.Neutral else PillTone.Accent, small = true)
        }
        GroupPicker(form, actions)
    }
    if (form.creating) {
        Button(
            MentionGroupText.CREATE,
            onClick = actions.onSave,
            variant = ButtonVariant.Primary,
            loading = form.saving,
            fullWidth = true,
            modifier = Modifier.testTag(MembersSettingsTags.GROUP_SUBMIT),
        )
    }
    if (form.canDelete && !form.creating) {
        SettingsGroup(MentionGroupText.DELETE) {
            Card {
                Text(MentionGroupText.DELETE_BODY, tone = TextTone.Secondary)
                Button(
                    MentionGroupText.DELETE,
                    onClick = actions.onAskDelete,
                    variant = ButtonVariant.Danger,
                    startIcon = Icons.Trash2,
                    enabled = !form.saving,
                    modifier = Modifier.testTag(MembersSettingsTags.GROUP_DELETE),
                )
            }
        }
    }
}

@Composable
private fun GroupPicker(form: MentionGroupForm, actions: MentionGroupActions) {
    val pickable = form.canPick && !form.saving
    when (val people = form.people) {
        Load.Loading -> SectionSkeleton(MembersSettingsText.LOADING, rows = 3)
        is Load.Failed -> Alert(
            AlertSeverity.Danger,
            people.message,
            title = MembersSettingsText.LOAD_FAILED,
            action = AlertAction(InviteText.TRY_AGAIN, actions.onRetry),
        )
        is Load.Ready -> {
            if (form.noMembers) {
                Alert(AlertSeverity.Info, MentionGroupText.NO_MEMBERS)
                return
            }
            if (form.truncated) Alert(AlertSeverity.Info, MentionGroupText.TRUNCATED)
            TextField(
                form.query,
                actions.onQuery,
                label = MentionGroupText.SEARCH,
                labelHidden = true,
                placeholder = MentionGroupText.SEARCH,
                shape = TextFieldShape.Round,
                type = TextFieldType.Search,
                startIcon = Icons.Search,
                modifier = Modifier.fillMaxWidth().testTag(MembersSettingsTags.GROUP_SEARCH),
            )
            val shown = people.value
            if (shown.isEmpty()) {
                Text(MentionGroupText.NO_MATCH, tone = TextTone.Secondary)
                return
            }
            val all = shown.all { it.id in form.selected }
            Column(Modifier.semantics { contentDescription = MentionGroupText.MEMBERS }, verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
                ListRow(
                    MentionGroupText.selectAll(shown.size),
                    trailing = { SelectMark(all) },
                    trailingLabel = PeopleText.selectedLabel(all),
                    enabled = pickable,
                    onClick = { actions.onAll(!all) },
                    modifier = Modifier.testTag(MembersSettingsTags.GROUP_ALL),
                )
                shown.take(SETTINGS_ROWS_SHOWN).forEach { person ->
                    val picked = person.id in form.selected
                    ListRow(
                        person.name,
                        secondary = person.handle,
                        leading = { PersonAvatar(person) },
                        trailing = { SelectMark(picked) },
                        trailingLabel = PeopleText.selectedLabel(picked),
                        enabled = pickable,
                        onClick = { actions.onToggle(person.id) },
                        modifier = Modifier.testTag(MembersSettingsTags.pick(person.id)),
                    )
                }
            }
            if (shown.size > SETTINGS_ROWS_SHOWN) Text(SettingsListText.more(SETTINGS_ROWS_SHOWN), variant = TextVariant.Meta, tone = TextTone.Secondary)
        }
    }
}
