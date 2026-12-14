// Semaphore Chat's Android screens. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.input.ImeAction
import app.semaphorechat.android.design.Icons
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.Alert
import app.semaphorechat.android.kit.AlertAction
import app.semaphorechat.android.kit.AlertSeverity
import app.semaphorechat.android.kit.Button
import app.semaphorechat.android.kit.ButtonVariant
import app.semaphorechat.android.kit.Card
import app.semaphorechat.android.kit.Icon
import app.semaphorechat.android.kit.IconSize
import app.semaphorechat.android.kit.ListRow
import app.semaphorechat.android.kit.ListRowSize
import app.semaphorechat.android.kit.Sheet
import app.semaphorechat.android.kit.Skeleton
import app.semaphorechat.android.kit.SkeletonShape
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.TextField
import app.semaphorechat.android.kit.TextFieldType
import app.semaphorechat.android.kit.TextTone
import app.semaphorechat.android.kit.TextVariant

/** What "Add a community" does with a tap or a keystroke; the store does it. */
data class CommunityAddActions(
    val onClose: () -> Unit = {},
    val onBack: () -> Unit = {},
    val onChooseCreate: () -> Unit = {},
    val onChooseJoin: () -> Unit = {},
    val onName: (String) -> Unit = {},
    val onDescription: (String) -> Unit = {},
    val onCreate: () -> Unit = {},
    val onInvite: (String) -> Unit = {},
    val onContinue: () -> Unit = {},
    val onRetry: () -> Unit = {},
    val onJoin: () -> Unit = {},
    val onOpenCommunity: (String) -> Unit = {},
)

/** Test tags of the sheet's controls. */
object CommunityAddTags {
    const val CREATE_ROW = "add-create"
    const val JOIN_ROW = "add-join"
    const val NAME = "add-name"
    const val DESCRIPTION = "add-description"
    const val INVITE = "add-invite"
}

/**
 * "Add a community" (Discord's "+" at the end of the server list): Create or Join, then the form.
 * Joining reads the link or code, checks the invite, and joins only on the Join press: a link
 * never joins by itself. Draw it last in the screen's root box. [state] null is closed.
 */
@Composable
fun CommunityAddSheet(state: CommunityAddState?, actions: CommunityAddActions) {
    Sheet(open = state != null, onClose = actions.onClose, title = CommunityAddText.TITLE) {
        // After the sheet's own Back: a form opened from the choice goes back to it first. While a
        // request is in flight the store's Back closes the sheet, as the X does; the result lands.
        BackHandler(enabled = state?.canGoBack == true, onBack = actions.onBack)
        Column(
            modifier = Modifier.weight(1f, fill = false).verticalScroll(rememberScrollState()),
            verticalArrangement = Arrangement.spacedBy(Tokens.Space.Md),
        ) {
            when (state) {
                null -> Unit
                is CommunityAddState.Choose -> Choose(state, actions)
                is CommunityAddState.Create -> CreateForm(state, actions)
                is CommunityAddState.Join -> JoinForm(state, actions)
                is CommunityAddState.Preview -> Preview(state, actions)
            }
        }
    }
}

@Composable
private fun Choose(state: CommunityAddState.Choose, actions: CommunityAddActions) {
    Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
        if (state.canCreate) {
            ListRow(
                CommunityAddText.CREATE,
                secondary = CommunityAddText.CREATE_HINT,
                size = ListRowSize.Lg,
                leading = { Icon(Icons.Plus, size = IconSize.Md) },
                chevron = true,
                onClick = actions.onChooseCreate,
                modifier = Modifier.testTag(CommunityAddTags.CREATE_ROW),
            )
        }
        ListRow(
            CommunityAddText.JOIN,
            secondary = CommunityAddText.JOIN_HINT,
            size = ListRowSize.Lg,
            leading = { Icon(Icons.Link, size = IconSize.Md) },
            chevron = true,
            onClick = actions.onChooseJoin,
            modifier = Modifier.testTag(CommunityAddTags.JOIN_ROW),
        )
    }
}

/** Back (when there's somewhere to go) then the primary action, at the form's end. */
@Composable
private fun FormActions(
    canGoBack: Boolean,
    onBack: () -> Unit,
    primary: String,
    onPrimary: () -> Unit,
    busy: Boolean = false,
) {
    Row(
        modifier = Modifier.fillMaxWidth(),
        horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm, Alignment.End),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (canGoBack) Button(CommunityAddText.BACK, onClick = onBack, variant = ButtonVariant.Text, enabled = !busy)
        Button(primary, onClick = onPrimary, variant = ButtonVariant.Primary, loading = busy)
    }
}

@Composable
private fun CreateForm(state: CommunityAddState.Create, actions: CommunityAddActions) {
    Text(CommunityAddText.CREATE, variant = TextVariant.Section, heading = true)
    state.error?.let { Alert(AlertSeverity.Danger, it, title = CommunityAddText.CREATE_FAILED) }
    TextField(
        state.name,
        actions.onName,
        label = CommunityAddText.NAME,
        required = true,
        error = state.errors[CommunityAddField.Name],
        enabled = !state.busy,
        imeAction = ImeAction.Next,
        modifier = Modifier.testTag(CommunityAddTags.NAME),
    )
    TextField(
        state.description,
        actions.onDescription,
        label = CommunityAddText.DESCRIPTION,
        helper = CommunityAddText.DESCRIPTION_HELPER,
        error = state.errors[CommunityAddField.Description],
        enabled = !state.busy,
        lines = 3,
        modifier = Modifier.testTag(CommunityAddTags.DESCRIPTION),
    )
    FormActions(state.canGoBack, actions.onBack, CommunityAddText.CREATE_SUBMIT, actions.onCreate, state.busy)
}

@Composable
private fun JoinForm(state: CommunityAddState.Join, actions: CommunityAddActions) {
    Text(CommunityAddText.JOIN, variant = TextVariant.Section, heading = true)
    TextField(
        state.input,
        actions.onInvite,
        label = CommunityAddText.INVITE,
        placeholder = CommunityAddText.INVITE_PLACEHOLDER,
        helper = CommunityAddText.INVITE_HELPER,
        error = state.error,
        type = TextFieldType.Url,
        imeAction = ImeAction.Go,
        onImeAction = actions.onContinue,
        modifier = Modifier.testTag(CommunityAddTags.INVITE),
    )
    FormActions(state.canGoBack, actions.onBack, CommunityAddText.CONTINUE, actions.onContinue)
}

@Composable
private fun Preview(state: CommunityAddState.Preview, actions: CommunityAddActions) {
    when (val check = state.check) {
        InviteCheck.Loading -> Card {
            Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
                Text(CommunityAddText.INVITED, variant = TextVariant.Section, heading = true)
                Skeleton(SkeletonShape.TextLines(2))
            }
        }
        is InviteCheck.Failed -> Alert(
            AlertSeverity.Danger,
            check.message,
            title = CommunityAddText.CHECK_FAILED,
            action = AlertAction(CommunityAddText.TRY_AGAIN, actions.onRetry),
        )
        is InviteCheck.Invalid -> Alert(AlertSeverity.Danger, check.reason, title = CommunityAddText.INVALID_TITLE)
        is InviteCheck.Ready -> Card {
            Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
                Text(CommunityAddText.INVITED, variant = TextVariant.Section, heading = true)
                check.invitedBy?.let { Text("Invited by $it", tone = TextTone.Secondary) }
                Text(CommunityAddText.code(state.code), variant = TextVariant.Meta, tone = TextTone.Dim)
                check.details?.let { Text(it, variant = TextVariant.Meta, tone = TextTone.Dim) }
            }
        }
    }
    when (val outcome = state.outcome) {
        null -> Unit
        is JoinOutcome.AlreadyMember -> Alert(
            AlertSeverity.Info,
            CommunityAddText.alreadyIn(outcome.name),
            action = AlertAction(CommunityAddText.open(outcome.name)) { actions.onOpenCommunity(outcome.communityId) },
        )
        is JoinOutcome.Refused -> Alert(AlertSeverity.Danger, outcome.message)
    }
    state.error?.let { Alert(AlertSeverity.Danger, it, title = CommunityAddText.JOIN_FAILED) }
    val ready = state.check is InviteCheck.Ready && state.outcome == null
    Row(
        modifier = Modifier.fillMaxWidth(),
        horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm, Alignment.End),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Button(CommunityAddText.BACK, onClick = actions.onBack, variant = ButtonVariant.Text, enabled = !state.busy)
        if (ready) Button(CommunityAddText.JOIN_SUBMIT, onClick = actions.onJoin, variant = ButtonVariant.Primary, loading = state.busy)
    }
}
