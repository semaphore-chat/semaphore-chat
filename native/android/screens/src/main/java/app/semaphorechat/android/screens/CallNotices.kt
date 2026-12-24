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

/** `VoiceView.ended`: the call that is over, and whether it was lost while reconnecting. */
data class CallEndedModel(val roomName: String, val whileReconnecting: Boolean)

/** The title and text of the call-ended notice (the desktop's `ended_notice`). */
fun callEndedTitle(model: CallEndedModel): String =
    if (model.whileReconnecting) "Lost connection to voice and could not reconnect" else "The call ended"

fun callEndedMessage(model: CallEndedModel): String =
    if (model.whileReconnecting) "Check your connection, then try again." else "You're no longer in the voice call."

/** Only a call lost while reconnecting offers Retry. */
fun CallEndedModel.retry(): Boolean = whileReconnecting

/**
 * The "call ended" notice (the desktop's `ended_notice`): what happened, with Retry when the call
 * was lost while reconnecting, and Dismiss.
 */
@Composable
fun CallEndedNotice(
    model: CallEndedModel,
    onRetry: () -> Unit,
    onDismiss: () -> Unit,
    modifier: Modifier = Modifier,
) {
    Alert(
        severity = if (model.whileReconnecting) AlertSeverity.Danger else AlertSeverity.Info,
        title = callEndedTitle(model),
        message = callEndedMessage(model),
        action = if (model.retry()) AlertAction("Retry", onRetry) else null,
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

/** Why a join failed, in the backend's classes (core's `JoinFailureClass`). */
enum class JoinFailureKind { MediaUnreachable, ServerUnreachable, Permission, NotFound, Session, ServerError, Unknown }

/**
 * A failed join, as the alert shows it: its class when core classified it (`last_failure`), else
 * only the error's own words ([fallback]). [retry] is offered where trying again can help.
 */
data class JoinFailureNotice(val kind: JoinFailureKind?, val fallback: String) {
    val title: String? get() = kind?.let(::joinFailureTitle)
    val message: String get() = kind?.let(::joinFailureMessage) ?: fallback
    val retry: Boolean
        get() = kind == null || kind == JoinFailureKind.MediaUnreachable || kind == JoinFailureKind.ServerUnreachable ||
            kind == JoinFailureKind.ServerError || kind == JoinFailureKind.Unknown
}

/** The web's `joinFailure.ts` titles. */
fun joinFailureTitle(kind: JoinFailureKind): String = when (kind) {
    JoinFailureKind.MediaUnreachable -> "Can't connect to voice"
    JoinFailureKind.ServerUnreachable -> "Can't reach the voice server"
    JoinFailureKind.Permission -> "You can't join this voice channel"
    JoinFailureKind.NotFound -> "Voice channel not found"
    JoinFailureKind.Session -> "Your session has ended"
    JoinFailureKind.ServerError -> "Voice server error"
    JoinFailureKind.Unknown -> "Couldn't join voice"
}

/** The web's `joinFailure.ts` messages. */
fun joinFailureMessage(kind: JoinFailureKind): String = when (kind) {
    JoinFailureKind.MediaUnreachable ->
        "Can't reach the voice server's media ports. Your network may be blocking UDP: try another network, " +
            "or ask your admin to check the TURN fallback."
    JoinFailureKind.ServerUnreachable ->
        "Check your internet connection. If it's working, the voice server may be down or blocked: ask your admin."
    JoinFailureKind.Permission -> "You don't have permission to connect here. Ask a moderator if you think you should."
    JoinFailureKind.NotFound -> "It may have been deleted."
    JoinFailureKind.Session -> "Sign in again to join voice."
    JoinFailureKind.ServerError -> "Something went wrong on the server. Try again in a moment."
    JoinFailureKind.Unknown -> "Something went wrong while connecting."
}

/** Desktop's `failure_label`: the class in a few words, for the details sheet. */
fun joinFailureLabel(kind: JoinFailureKind): String = when (kind) {
    JoinFailureKind.MediaUnreachable -> "Media server unreachable"
    JoinFailureKind.ServerUnreachable -> "Server unreachable"
    JoinFailureKind.Permission -> "Not allowed"
    JoinFailureKind.NotFound -> "Not found"
    JoinFailureKind.Session -> "Session expired"
    JoinFailureKind.ServerError -> "Server error"
    JoinFailureKind.Unknown -> "Unknown"
}

/**
 * The failed-join alert: the class's title and words, Retry where it can help, Details (the call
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
        severity = AlertSeverity.Danger,
        title = notice.title,
        message = notice.message,
        action = if (notice.retry) AlertAction("Retry", onRetry) else details,
        secondaryAction = if (notice.retry) details else null,
        onClose = onDismiss,
        modifier = modifier.testTag(CallDetailsText.FAILURE_TAG),
    )
}
