// Semaphore Chat's Android screens. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens

import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.paneTitle
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import app.semaphorechat.android.PrivateText
import app.semaphorechat.android.kit.Alert
import app.semaphorechat.android.kit.AlertSeverity
import app.semaphorechat.android.kit.Button
import app.semaphorechat.android.kit.ButtonSize
import app.semaphorechat.android.kit.ButtonVariant
import app.semaphorechat.android.kit.Spinner
import app.semaphorechat.android.kit.SpinnerSize
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.TextField
import app.semaphorechat.android.kit.TextFieldType
import app.semaphorechat.android.kit.TextTone
import app.semaphorechat.android.kit.TextVariant
import app.semaphorechat.android.kit.voice.VideoSurface
import app.semaphorechat.android.kit.voice.Viewfinder

/** The code screens' own buttons; every other word on them is core's. */
object CodeSignInText {
    const val CANCEL = "Cancel"
    const val BACK = "Back"
}

/** Why the scanner shows no camera. */
enum class ScanProblem { Denied, Busy, Failed }

/** The scanner's words about its camera (core's), by [ScanProblem]. */
data class ScanProblemText(val problem: ScanProblem, val message: String)

/** The letters of a full code as core formats them: `KXRT-WMPB`. */
private const val TYPED_CODE_LENGTH = 9

/**
 * Signing in with a code, as the new device sees it. Titles, bodies, alerts and button words come
 * in with the state (core's); [PrivateText] keeps the letters and digits out of any log.
 */
sealed interface CodeSignInScreenState {
    /** Typing the letters the other device shows. */
    data class Typing(
        val title: String,
        val body: String,
        val letters: PrivateText,
        /** Why the last try started nothing. */
        val error: String? = null,
    ) : CodeSignInScreenState

    /**
     * Pointing the camera at the other device's code. [video] is the preview; [hint] what was said
     * of the last code read; [problem] why there is no camera. [type] is the typed way's button.
     */
    data class Scanning(
        val title: String,
        val body: String,
        val type: String,
        val video: VideoSurface? = null,
        val hint: String? = null,
        val problem: ScanProblemText? = null,
    ) : CodeSignInScreenState

    /** "Sign in to …?", before anything is sent. [insecure]: the server is on plain `http`. */
    data class Question(
        val title: String,
        val body: String,
        val insecure: Boolean,
        val confirm: String,
    ) : CodeSignInScreenState

    /** Connecting, or signing in: nothing to do but wait or cancel. */
    data class Progress(val title: String, val alert: String? = null) : CodeSignInScreenState

    /** Approve on the other device, which shows the same digits. */
    data class Waiting(
        val title: String,
        val body: String,
        val digits: PrivateText,
        val server: String,
        val alert: String? = null,
    ) : CodeSignInScreenState

    /** The attempt ended. [retry] and [password] are the buttons' words, null where not offered. */
    data class Failed(
        val title: String,
        val body: String,
        val retry: String? = null,
        val password: String? = null,
    ) : CodeSignInScreenState
}

class CodeSignInActions(
    val onLettersChange: (String) -> Unit = {},
    val onSubmit: () -> Unit = {},
    /** What the caller keeps of a typed text (core's formatting). */
    val clean: (String) -> String = { it },
    val onConfirm: () -> Unit = {},
    val onRetry: () -> Unit = {},
    val onPassword: () -> Unit = {},
    /** "Type the code", from the scanner. */
    val onType: () -> Unit = {},
    /** "Open settings", where the camera's permission is given. */
    val onSettings: () -> Unit = {},
    /** Cancel and Back: ends the attempt. */
    val onCancel: () -> Unit = {},
)

@Composable
fun CodeSignInScreen(state: CodeSignInScreenState, actions: CodeSignInActions) {
    AuthFrame {
        when (state) {
            is CodeSignInScreenState.Typing -> {
                val full = state.letters.text.length == TYPED_CODE_LENGTH
                Heading(state.title)
                Text(state.body, tone = TextTone.Secondary)
                TextField(
                    // The field draws the dash itself; core puts it back on every change.
                    state.letters.text.replace("-", ""),
                    actions.onLettersChange,
                    label = state.title,
                    labelHidden = true,
                    type = TextFieldType.Code,
                    clean = { actions.clean(it).replace("-", "") },
                    error = state.error,
                    imeAction = ImeAction.Done,
                    onImeAction = { if (full) actions.onSubmit() },
                )
                Primary(ConnectText.CONTINUE, actions.onSubmit, enabled = full)
                Secondary(CodeSignInText.BACK, actions.onCancel)
            }
            is CodeSignInScreenState.Scanning -> {
                Heading(state.title)
                val problem = state.problem
                if (problem == null) {
                    Text(state.body, tone = TextTone.Secondary)
                    Viewfinder(state.video, Modifier.align(Alignment.CenterHorizontally))
                    state.hint?.let { Alert(AlertSeverity.Warning, it) }
                    Button(state.type, onClick = actions.onType, size = ButtonSize.Lg, fullWidth = true)
                } else {
                    Alert(AlertSeverity.Warning, problem.message)
                    Primary(state.type, actions.onType)
                    if (problem.problem == ScanProblem.Denied) {
                        Button(VoiceCallText.OPEN_SETTINGS, onClick = actions.onSettings, size = ButtonSize.Lg, fullWidth = true)
                    }
                }
                Secondary(CodeSignInText.BACK, actions.onCancel)
            }
            is CodeSignInScreenState.Question -> {
                Heading(state.title)
                Text(state.body, tone = TextTone.Secondary)
                if (state.insecure) Alert(AlertSeverity.Warning, INSECURE_NOTICE, announce = false)
                Primary(state.confirm, actions.onConfirm)
                Secondary(CodeSignInText.CANCEL, actions.onCancel)
            }
            is CodeSignInScreenState.Progress -> {
                Heading(state.title)
                Spinner(size = SpinnerSize.Md, label = state.title)
                state.alert?.let { Alert(AlertSeverity.Warning, it) }
                Secondary(CodeSignInText.CANCEL, actions.onCancel)
            }
            is CodeSignInScreenState.Waiting -> {
                Heading(state.title)
                // One digit at a time: read as a number, "482 913" is two numbers in the hundreds.
                val spoken = state.digits.text.filter(Char::isDigit).toList().joinToString(" ")
                Text(
                    state.digits.text,
                    variant = TextVariant.Digits,
                    centred = true,
                    modifier = Modifier.fillMaxWidth().clearAndSetSemantics {
                        contentDescription = spoken
                        liveRegion = LiveRegionMode.Polite
                    },
                )
                Text(state.body, centred = true, modifier = Modifier.fillMaxWidth())
                Text(state.server, tone = TextTone.Secondary, centred = true, modifier = Modifier.fillMaxWidth())
                state.alert?.let { Alert(AlertSeverity.Warning, it) }
                Secondary(CodeSignInText.CANCEL, actions.onCancel)
            }
            is CodeSignInScreenState.Failed -> {
                Heading(state.title)
                if (state.body.isNotEmpty()) Text(state.body, tone = TextTone.Secondary)
                state.retry?.let { Primary(it, actions.onRetry) }
                state.password?.let {
                    if (state.retry == null) {
                        Primary(it, actions.onPassword)
                    } else {
                        Button(it, onClick = actions.onPassword, size = ButtonSize.Lg, fullWidth = true)
                    }
                }
                Secondary(CodeSignInText.BACK, actions.onCancel)
            }
        }
    }
}

@Composable
private fun Heading(title: String) =
    // A pane title: TalkBack says it each time the screen moves on, to the wait's end too.
    Text(title, variant = TextVariant.Title, heading = true, modifier = Modifier.semantics { paneTitle = title })

@Composable
private fun Primary(label: String, onClick: () -> Unit, enabled: Boolean = true) =
    Button(label, onClick = onClick, variant = ButtonVariant.Primary, size = ButtonSize.Lg, fullWidth = true, enabled = enabled)

@Composable
private fun Secondary(label: String, onClick: () -> Unit) =
    Button(label, onClick = onClick, variant = ButtonVariant.Text, fullWidth = true)
