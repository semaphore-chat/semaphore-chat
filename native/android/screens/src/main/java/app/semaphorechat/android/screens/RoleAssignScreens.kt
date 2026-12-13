// Semaphore Chat's Android screens. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.toggleableState
import androidx.compose.ui.state.ToggleableState
import app.semaphorechat.android.design.Icons
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.Alert
import app.semaphorechat.android.kit.AlertAction
import app.semaphorechat.android.kit.AlertSeverity
import app.semaphorechat.android.kit.Avatar
import app.semaphorechat.android.kit.Button
import app.semaphorechat.android.kit.ButtonSize
import app.semaphorechat.android.kit.Icon
import app.semaphorechat.android.kit.IconButton
import app.semaphorechat.android.kit.IconSize
import app.semaphorechat.android.kit.ListRow
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.TextField
import app.semaphorechat.android.kit.TextFieldShape
import app.semaphorechat.android.kit.TextFieldType
import app.semaphorechat.android.kit.TextTone
import app.semaphorechat.android.kit.TextVariant
import app.semaphorechat.android.kit.personColour

@Composable
private fun PersonAvatar(person: PersonRow) =
    Avatar(person.name, colour = personColour(person.id), decorative = true, picture = person.avatarFileId)

// ----- Manage roles ------------------------------------------------------------------------------------

/**
 * A member's Manage roles (Discord mobile's member > Roles; the web's `RoleAssignmentDialog`): who,
 * then every role from highest to lowest with a box. A tap gives or takes that one role at once;
 * its row spins until the server answers and core shows it, and a refusal puts the box back with
 * the server's words under it. Roles the user can't change are off with why; a member whose roles
 * they can't change at all shows why above, every box off.
 */
@Composable
fun MemberRolesScreen(model: MemberRolesModel, actions: MemberRolesActions, onBack: () -> Unit) {
    SettingsFrame(RoleAssignText.MANAGE_ROLES, onBack) {
        model.person?.let { person ->
            ListRow(person.name, secondary = person.handle, leading = { PersonAvatar(person) })
            Text(RoleAssignText.memberDescription(person.name), tone = TextTone.Secondary)
        }
        model.locked?.let { Alert(AlertSeverity.Info, it, modifier = Modifier.testTag(RoleAssignTags.LOCKED)) }
        when (val rows = model.rows) {
            Load.Loading -> SectionSkeleton(RoleAssignText.LOADING)
            is Load.Failed -> Alert(
                AlertSeverity.Danger,
                rows.message,
                title = RoleAssignText.LOAD_FAILED,
                action = AlertAction(InviteText.TRY_AGAIN, actions.onRetry),
            )
            is Load.Ready -> SettingsGroup(RoleAssignText.ROLES) {
                Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
                    rows.value.forEach { row -> MemberRoleItem(row, model.locked == null, actions) }
                }
            }
        }
    }
}

@Composable
private fun MemberRoleItem(row: MemberRoleRow, open: Boolean, actions: MemberRolesActions) {
    val enabled = open && row.enabled
    ListRow(
        row.role.name,
        // The page's lock says why once, above; a role's own lock under it.
        secondary = row.blocked?.takeIf { open } ?: RoleText.permissions(row.role.actions.size),
        leading = { Icon(Icons.ShieldUser, size = IconSize.Md) },
        trailing = { SelectMark(row.checked) },
        busy = row.busy,
        enabled = enabled,
        onClick = { actions.onToggle(row.role.id, !row.checked) },
        // The box's state for TalkBack (and the tests): the mark itself is drawn only.
        modifier = Modifier.testTag(RoleAssignTags.role(row.role.id)).semantics { toggleableState = ToggleableState(row.checked) },
    )
    row.error?.let { Alert(AlertSeverity.Danger, it) }
}

// ----- a role's Members -----------------------------------------------------------------------------

/**
 * A role's Members (Discord's role > Manage Members; the web's `RoleMembersPanel`): a search over
 * both lists, who holds the role, each with Remove, then Add members from the community's members
 * who don't. Each add and remove is its own, busy until the server answers and core shows it,
 * with the server's words on a refusal. Read-only, with why, for a role the user can't give.
 */
@Composable
fun RoleMembersScreen(model: RoleMembersModel, actions: RoleMembersActions, onBack: () -> Unit) {
    SettingsFrame(model.role?.name ?: RoleText.MEMBERS, onBack) {
        model.locked?.let { Alert(AlertSeverity.Info, it, modifier = Modifier.testTag(RoleAssignTags.LOCKED)) }
        if (model.holders is Load.Ready) {
            TextField(
                model.query,
                actions.onQuery,
                label = RoleAssignText.SEARCH,
                labelHidden = true,
                placeholder = RoleAssignText.SEARCH_PLACEHOLDER,
                shape = TextFieldShape.Round,
                type = TextFieldType.Search,
                startIcon = Icons.Search,
                modifier = Modifier.testTag(RoleAssignTags.SEARCH),
            )
        }
        when (val holders = model.holders) {
            Load.Loading -> SectionSkeleton(RoleAssignText.MEMBERS_LOADING, rows = 3)
            is Load.Failed -> Alert(
                AlertSeverity.Danger,
                holders.message,
                title = RoleAssignText.MEMBERS_LOAD_FAILED,
                action = AlertAction(InviteText.TRY_AGAIN, actions.onRetry),
            )
            is Load.Ready -> SettingsGroup(RoleAssignText.holders(model.total)) {
                when {
                    holders.value.isNotEmpty() -> Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
                        holders.value.forEach { holder -> HolderRow(holder, model.canChange, actions) }
                    }
                    model.total == 0 -> Text(RoleAssignText.EMPTY, tone = TextTone.Secondary)
                    else -> Text(RoleAssignText.NO_HOLDER_MATCH, tone = TextTone.Secondary)
                }
            }
        }
        // Adding waits for the holders: who can be added depends on them.
        if (model.canChange && model.holders is Load.Ready) SettingsGroup(RoleAssignText.ADD) {
            Candidates(model, actions)
        }
    }
}

@Composable
private fun HolderRow(holder: RoleHolderRow, open: Boolean, actions: RoleMembersActions) {
    val person = holder.person
    ListRow(
        person.name,
        secondary = person.handle,
        leading = { PersonAvatar(person) },
        trailing = if (open) {
            {
                IconButton(
                    Icons.X,
                    label = RoleAssignText.removeLabel(person.name),
                    onClick = { actions.onRemove(person) },
                    size = ButtonSize.Sm,
                    enabled = !holder.removing,
                    modifier = Modifier.testTag(RoleAssignTags.remove(person.id)),
                )
            }
        } else {
            null
        },
        busy = holder.removing,
        modifier = Modifier.testTag(RoleAssignTags.holder(person.id)),
    )
    holder.error?.let { Alert(AlertSeverity.Danger, it) }
}

@Composable
private fun Candidates(model: RoleMembersModel, actions: RoleMembersActions) {
    when (val candidates = model.candidates) {
        Load.Loading -> SectionSkeleton(RoleAssignText.COMMUNITY_LOADING, rows = 2)
        is Load.Failed -> Alert(AlertSeverity.Danger, candidates.message, action = AlertAction(InviteText.TRY_AGAIN, actions.onRetry))
        is Load.Ready -> {
            val all = candidates.value
            if (all.isEmpty()) {
                Text(if (model.query.isBlank()) RoleAssignText.ALL_IN else RoleAssignText.NO_MATCH, tone = TextTone.Secondary)
                if (model.truncated) Text(RoleAssignText.TRUNCATED, variant = TextVariant.Meta, tone = TextTone.Secondary)
                return
            }
            val shown = all.take(ADD_CANDIDATES_SHOWN)
            Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
                shown.forEach { person ->
                    ListRow(
                        person.name,
                        secondary = person.handle,
                        leading = { PersonAvatar(person) },
                        trailing = {
                            Button(
                                RoleAssignText.ADD_BUTTON,
                                onClick = { actions.onAdd(person) },
                                size = ButtonSize.Sm,
                                startIcon = Icons.Plus,
                                loading = person.id in model.adding,
                                modifier = Modifier.testTag(RoleAssignTags.add(person.id)),
                            )
                        },
                        modifier = Modifier.testTag(RoleAssignTags.candidate(person.id)),
                    )
                    model.addErrors[person.id]?.let { Alert(AlertSeverity.Danger, it) }
                }
            }
            if (all.size > shown.size) {
                Text(RoleAssignText.more(shown.size, all.size), variant = TextVariant.Meta, tone = TextTone.Secondary)
            }
            if (model.truncated) {
                Text(RoleAssignText.TRUNCATED, variant = TextVariant.Meta, tone = TextTone.Secondary)
            }
        }
    }
}
