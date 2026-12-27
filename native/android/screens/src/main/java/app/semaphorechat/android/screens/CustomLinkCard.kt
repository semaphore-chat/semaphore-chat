// Semaphore Chat's Android screens. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import app.semaphorechat.android.design.Icons
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.Alert
import app.semaphorechat.android.kit.AlertAction
import app.semaphorechat.android.kit.AlertSeverity
import app.semaphorechat.android.kit.Button
import app.semaphorechat.android.kit.ButtonVariant
import app.semaphorechat.android.kit.Card
import app.semaphorechat.android.kit.ConfirmDialog
import app.semaphorechat.android.kit.Sheet
import app.semaphorechat.android.kit.Skeleton
import app.semaphorechat.android.kit.SkeletonShape
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.TextField
import app.semaphorechat.android.kit.TextFieldType
import app.semaphorechat.android.kit.TextTone
import app.semaphorechat.android.kit.TextVariant

/** Core's words for the custom link card and its dialogs (`custom_link_words`). */
data class CustomLinkWords(
    val title: String,
    val loading: String,
    val loadFailed: String,
    val set: String,
    val changeTitle: String,
    val field: String,
    val example: String,
    val helper: String,
    val save: String,
    val copy: String,
    val turnOffTitle: String,
    val turnOff: String,
)

/** The community's custom link, as the Invites page draws it. */
sealed interface CustomLinkCardState {
    /** Nothing here for this user: an older server, or no link and no right to set one. */
    data object Hidden : CustomLinkCardState
    data object Loading : CustomLinkCardState
    data object Failed : CustomLinkCardState

    /** [name] null: the link is off. [link] null with a name: the server address isn't known. */
    data class Shown(
        val name: String?,
        val link: String?,
        /** "14 joined with this link". */
        val joined: String,
        /** Who the link lets in, on this server. */
        val note: String,
        /** UPDATE_COMMUNITY and CREATE_INVITE: set, change, turn off. */
        val canEdit: Boolean,
    ) : CustomLinkCardState
}

/** The set-or-change sheet. */
data class LinkNameSheet(
    /** The link had a name when the sheet opened. */
    val changing: Boolean,
    val name: String,
    /** The full link as it will be. */
    val preview: String,
    /** The field's own problem, or that the name is taken. */
    val error: String? = null,
    val warning: String? = null,
    /** Saving failed for another reason. */
    val failed: String? = null,
    /** A save is running: this sheet's, or an earlier opening's. */
    val saving: Boolean = false,
    /** This sheet's own save: the name and Cancel wait for its answer. */
    val sending: Boolean = false,
    /** The name differs from the one the sheet opened with. */
    val canSave: Boolean = false,
)

data class LinkTurnOffQuestion(val text: String, val busy: Boolean = false, val error: String? = null)

data class CustomLinkModel(
    val words: CustomLinkWords,
    val card: CustomLinkCardState = CustomLinkCardState.Hidden,
    val sheet: LinkNameSheet? = null,
    val turnOff: LinkTurnOffQuestion? = null,
)

class CustomLinkActions(
    val onEdit: () -> Unit = {},
    val onType: (String) -> Unit = {},
    val onSave: () -> Unit = {},
    val onCloseSheet: () -> Unit = {},
    val onAskTurnOff: () -> Unit = {},
    val onConfirmTurnOff: () -> Unit = {},
    val onCancelTurnOff: () -> Unit = {},
    val onCopy: (String) -> Unit = {},
    val onShare: (String) -> Unit = {},
    val onRetry: () -> Unit = {},
)

object CustomLinkTags {
    const val CARD = "custom-link"
    const val SET = "custom-link-set"
    const val COPY = "custom-link-copy"
    const val SHARE = "custom-link-share"
    const val CHANGE = "custom-link-change"
    const val TURN_OFF = "custom-link-off"
    const val SHEET = "custom-link-sheet"
    const val NAME = "custom-link-name"
    const val SAVE = "custom-link-save"
    const val CANCEL = "custom-link-cancel"
}

private const val CHANGE = "Change"
private const val TURN_OFF = "Turn off"
private const val CANCEL = "Cancel"

/** The card at the top of Settings > Invites; nothing when there is nothing for this user. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun CustomLinkCard(model: CustomLinkModel, actions: CustomLinkActions) {
    val words = model.words
    when (val card = model.card) {
        CustomLinkCardState.Hidden -> Unit
        CustomLinkCardState.Loading -> Column(Modifier.semantics { contentDescription = words.loading }) {
            Skeleton(SkeletonShape.TextLines(1))
        }
        CustomLinkCardState.Failed -> Alert(
            AlertSeverity.Danger,
            words.loadFailed,
            action = AlertAction(InviteText.TRY_AGAIN, actions.onRetry),
        )
        is CustomLinkCardState.Shown -> Card(Modifier.fillMaxWidth().testTag(CustomLinkTags.CARD)) {
            Text(words.title, variant = TextVariant.Name, heading = true)
            if (card.name != null) {
                Text(card.link ?: InviteText.NO_LINK)
                Text(card.joined, variant = TextVariant.Meta, tone = TextTone.Secondary)
            }
            Text(card.note, tone = TextTone.Secondary)
            if (card.name == null) {
                Button(words.set, onClick = actions.onEdit, modifier = Modifier.testTag(CustomLinkTags.SET))
                return@Card
            }
            FlowRow(
                horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm),
                verticalArrangement = Arrangement.spacedBy(Tokens.Space.Sm),
            ) {
                card.link?.let { url ->
                    Button(
                        words.copy,
                        onClick = { actions.onCopy(url) },
                        variant = ButtonVariant.Primary,
                        startIcon = Icons.Copy,
                        modifier = Modifier.testTag(CustomLinkTags.COPY),
                    )
                    Button(
                        InviteText.SHARE,
                        onClick = { actions.onShare(url) },
                        startIcon = Icons.Share2,
                        modifier = Modifier.testTag(CustomLinkTags.SHARE),
                    )
                }
                if (card.canEdit) {
                    Button(CHANGE, onClick = actions.onEdit, modifier = Modifier.testTag(CustomLinkTags.CHANGE))
                    Button(TURN_OFF, onClick = actions.onAskTurnOff, modifier = Modifier.testTag(CustomLinkTags.TURN_OFF))
                }
            }
        }
    }
}

/** The set-or-change sheet and the turn-off question. */
@Composable
internal fun CustomLinkOverlays(model: CustomLinkModel, actions: CustomLinkActions) {
    model.sheet?.let { LinkSheet(model.words, it, actions) }
    val question = model.turnOff
    ConfirmDialog(
        open = question != null,
        title = model.words.turnOffTitle,
        description = question?.text.orEmpty(),
        confirmLabel = model.words.turnOff,
        onConfirm = actions.onConfirmTurnOff,
        onCancel = actions.onCancelTurnOff,
        busy = question?.busy == true,
        error = question?.error,
    )
}

/** Over the keyboard and scrolling, so the field and its buttons stay reachable at any text size. */
@Composable
private fun LinkSheet(words: CustomLinkWords, sheet: LinkNameSheet, actions: CustomLinkActions) {
    Sheet(
        open = true,
        onClose = actions.onCloseSheet,
        title = if (sheet.changing) words.changeTitle else words.set,
        modifier = Modifier.testTag(CustomLinkTags.SHEET),
    ) {
        Column(
            Modifier.weight(1f, fill = false).verticalScroll(rememberScrollState()),
            verticalArrangement = Arrangement.spacedBy(Tokens.Space.Md),
        ) {
            TextField(
                sheet.name,
                actions.onType,
                label = words.field,
                placeholder = words.example,
                helper = words.helper,
                error = sheet.error,
                enabled = !sheet.sending,
                // A link name is neither a sentence nor a word: no capitals, no autocorrect.
                type = TextFieldType.Url,
                imeAction = ImeAction.Done,
                onImeAction = actions.onSave,
                modifier = Modifier.testTag(CustomLinkTags.NAME),
            )
            Text(sheet.preview, tone = TextTone.Secondary)
            sheet.warning?.let { Alert(AlertSeverity.Warning, it, announce = false) }
            sheet.failed?.let { Alert(AlertSeverity.Danger, it) }
            Button(
                words.save,
                onClick = actions.onSave,
                variant = ButtonVariant.Primary,
                loading = sheet.saving,
                enabled = sheet.canSave,
                fullWidth = true,
                modifier = Modifier.testTag(CustomLinkTags.SAVE),
            )
            Button(
                CANCEL,
                onClick = actions.onCloseSheet,
                enabled = !sheet.sending,
                fullWidth = true,
                modifier = Modifier.testTag(CustomLinkTags.CANCEL),
            )
        }
    }
}
