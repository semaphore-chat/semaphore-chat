// Semaphore Chat's Android screens. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.Alert
import app.semaphorechat.android.kit.AlertAction
import app.semaphorechat.android.kit.AlertSeverity
import app.semaphorechat.android.kit.Button
import app.semaphorechat.android.kit.ButtonSize
import app.semaphorechat.android.kit.ButtonVariant
import app.semaphorechat.android.kit.Sheet
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.TextTone
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import app.semaphorechat.android.design.Icons

/**
 * A call notice's words, as core has them (`call_ended_notice`, `join_failed_notice`), so both
 * native apps say the same. [retry] is offered only where trying again can help.
 */
data class CallNoticeModel(val severity: AlertSeverity, val title: String, val message: String, val retry: Boolean)

/** `VoiceView.ended`: the call that is over, and why. */
data class CallEndedModel(val roomName: String, val notice: CallNoticeModel)

/** The "call ended" notice: what happened, with Retry where it can help, and Dismiss. */
@Composable
fun CallEndedNotice(
    model: CallEndedModel,
    onRetry: () -> Unit,
    onDismiss: () -> Unit,
    modifier: Modifier = Modifier,
) {
    Alert(
        severity = model.notice.severity,
        title = model.notice.title,
        message = model.notice.message,
        action = if (model.notice.retry) AlertAction("Retry", onRetry) else null,
        onClose = onDismiss,
        modifier = modifier,
    )
}

/**
 * "Microphone access is off": shown when the mic button is pressed in a call whose permission the
 * system will not ask for again. Open settings goes to the app's page there.
 */
@Composable
fun MicSettingsSheet(
    open: Boolean,
    onOpenSettings: () -> Unit,
    onClose: () -> Unit,
    title: String = MIC_SETTINGS_TITLE,
    text: String = MIC_SETTINGS_TEXT,
) {
    Sheet(open = open, onClose = onClose, title = title) {
        Text(text, tone = TextTone.Secondary, modifier = Modifier.fillMaxWidth())
        Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
            Button(label = VoiceCallText.OPEN_SETTINGS, onClick = onOpenSettings, variant = ButtonVariant.Primary, size = ButtonSize.Lg, fullWidth = true)
            Button(label = VoiceCallText.NOT_NOW, onClick = onClose, variant = ButtonVariant.Soft, size = ButtonSize.Lg, fullWidth = true)
        }
    }
}

/**
 * The same sheet for a camera the system will not ask about again: it says why the camera stays
 * off and opens the app's page in Settings.
 */
@Composable
fun CameraSettingsSheet(open: Boolean, onOpenSettings: () -> Unit, onClose: () -> Unit) {
    MicSettingsSheet(
        open = open,
        onOpenSettings = onOpenSettings,
        onClose = onClose,
        title = CAMERA_SETTINGS_TITLE,
        text = CAMERA_SETTINGS_TEXT,
    )
}

/** Someone whose replay includes voices: core's sentence (`VoiceView.replay_notices`). */
data class ReplayNoticeItem(val userId: String, val text: String)

/**
 * The call's replay notices: one card, a line a person, with Settings (where to keep your voice
 * out) and Dismiss. Announced politely; no sound and nothing to answer. [short] is for where
 * height is little: core's one [line] instead. Where even that doesn't fit the card scrolls
 * inside itself.
 */
@Composable
fun ReplayNotices(
    notices: List<ReplayNoticeItem>,
    line: String,
    onSettings: () -> Unit,
    onDismiss: (List<String>) -> Unit,
    modifier: Modifier = Modifier,
    short: Boolean = false,
) {
    if (notices.isEmpty()) return
    Column(modifier.fillMaxWidth().verticalScroll(rememberScrollState())) {
        Alert(
            severity = AlertSeverity.Info,
            message = if (short) line else notices.joinToString("\n") { it.text },
            action = AlertAction(REPLAY_NOTICE_SETTINGS, Icons.Settings, onSettings).takeIf { short }
                ?: AlertAction(REPLAY_NOTICE_SETTINGS, onSettings),
            onClose = { onDismiss(notices.map { it.userId }) },
            compact = short,
        )
    }
}

const val REPLAY_NOTICE_SETTINGS = "Settings"

/** A failed join, as the alert shows it. */
data class JoinFailureNotice(val notice: CallNoticeModel)

/**
 * The failed-join alert: the failure's title and words, Retry where it can help, Details (the call
 * details sheet, with Copy report), and Dismiss.
 */
@Composable
fun JoinFailureAlert(
    notice: JoinFailureNotice,
    onRetry: () -> Unit,
    onDetails: () -> Unit,
    onDismiss: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val details = AlertAction(CallDetailsText.DETAILS, onDetails)
    Alert(
        severity = notice.notice.severity,
        title = notice.notice.title,
        message = notice.notice.message,
        action = if (notice.notice.retry) AlertAction("Retry", onRetry) else details,
        secondaryAction = if (notice.notice.retry) details else null,
        onClose = onDismiss,
        modifier = modifier.testTag(CallDetailsText.FAILURE_TAG),
    )
}
