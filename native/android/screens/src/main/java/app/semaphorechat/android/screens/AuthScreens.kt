// Semaphore Chat's Android screens. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.paneTitle
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.input.ImeAction
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.Divider
import app.semaphorechat.android.kit.Alert
import app.semaphorechat.android.kit.AlertAction
import app.semaphorechat.android.kit.AlertSeverity
import app.semaphorechat.android.kit.Button
import app.semaphorechat.android.kit.ButtonSize
import app.semaphorechat.android.kit.ButtonVariant
import app.semaphorechat.android.kit.Island
import app.semaphorechat.android.kit.Kit
import app.semaphorechat.android.kit.SelectField
import app.semaphorechat.android.kit.SelectOption
import app.semaphorechat.android.kit.Spinner
import app.semaphorechat.android.kit.SpinnerSize
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.TextField
import app.semaphorechat.android.kit.TextFieldContent
import app.semaphorechat.android.kit.TextFieldType
import app.semaphorechat.android.kit.TextTone
import app.semaphorechat.android.kit.TextVariant

/** The notice a plain-`http://` server gets, under the field and on sign-in. */
const val INSECURE_NOTICE =
    "Not encrypted — messages and passwords can be read on the network."

/** The signed-out screens' wordmark, shared with the tests. */
object AuthText {
    const val WORDMARK = "Semaphore Chat"
}

/** The connect screen's button and field texts, shared with the tests. */
object ConnectText {
    const val TITLE = "Connect to a server"
    const val INTRO = "Enter the address of your Semaphore Chat server."
    const val FIELD = "Server address"
    const val PROTOCOL = "Protocol"
    const val HOST_PLACEHOLDER = "chat.example.com"
    const val CONNECT = "Connect"
    const val CONTINUE = "Continue"
    const val FINISH_SETUP = "Finish setup on the web"
}

object SignInText {
    const val INVITE_WAITING = "You have an invite waiting"
    const val USERNAME = "Username"
    const val PASSWORD = "Password"
    const val SIGN_IN = "Sign in"
    const val CHANGE_SERVER = "Use another server"
    const val FORGOT = "Forgot your password?"
    const val REGISTER = "Create an account"
}

/** Sign in with browser's texts, as desktop's sign-in words them; shared with the tests. */
object BrowserSignInText {
    const val BUTTON = "Sign in with browser"
    const val HELP = "Opens your browser, so you can use its password manager or the session you already have."
    const val WAITING = "Waiting for your browser…"
    const val WAITING_HELP = "Finish signing in in the browser, then come back here."
    const val OPEN_AGAIN = "Open the browser again"
    const val CANCEL = "Cancel"
    const val SIGNING_IN = "Signing you in…"
    const val DENIED = "Sign-in was canceled in the browser."
    const val TIMED_OUT = "The browser didn't finish signing in in time. Try again."
    const val FAILED = "Couldn't sign in through the browser. Try again."
    const val NOT_OFFERED = "This server doesn't offer signing in with the browser."
    const val EXPIRED = "That sign-in expired. Try again."
    const val NO_BROWSER = "Couldn't open a browser. Try again, or sign in with your password."
    /** [NO_BROWSER] where password sign-in is off. */
    const val NO_BROWSER_NO_PASSWORD = "Couldn't open a browser. Try again."
}

/** The start screen's texts, shared with the tests. */
object StartText {
    const val STARTING = "Starting"
    const val FAILED_TITLE = "Semaphore Chat didn't start"
    const val TRY_AGAIN = "Try again"
    const val OTHER_SERVER = "Use another server"
    const val SIGN_IN_AGAIN = "Sign in again"
    const val CHANGE_SERVER = "Change server"

    fun signingIn(server: String) = "Signing in to $server"

    /** A sign-in link opened while this screen waits for a server: [button] is how to leave it. */
    fun linkWaiting(button: String) = "To use the sign-in link you opened, choose \"$button\"."
}

/** The signed-out screens' frame: the wordmark, then one island, centred and scrolling. */
@Composable
internal fun AuthFrame(content: @Composable ColumnScope.() -> Unit) {
    Box(
        modifier = Modifier
            .fillMaxSize()
            // The wordmark sits on the page itself, so the page is the ground, not a theme's frame.
            .background(Kit.palette.ground)
            .safeDrawingPadding()
            .imePadding()
            .verticalScroll(rememberScrollState())
            .padding(Tokens.Layout.Gutter),
        contentAlignment = Alignment.Center,
    ) {
        Column(
            modifier = Modifier.widthIn(max = Tokens.Layout.DialogSm).fillMaxWidth(),
            verticalArrangement = Arrangement.spacedBy(Tokens.Space.Lg),
        ) {
            Text(AuthText.WORDMARK, variant = TextVariant.Title, tone = TextTone.Secondary)
            Island { Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Lg), content = content) }
        }
    }
}

/** What a failed connect says: a title and a line, as the web's server errors read. */
internal fun connectFailureText(failure: ConnectFailure): Pair<String, String>? = when (failure) {
    ConnectFailure.Unreachable ->
        "Can't reach that server" to "Check the address and your connection, then try again."
    is ConnectFailure.TlsRefused -> failure.title to failure.message
    is ConnectFailure.NotSemaphore -> failure.title to failure.message
    is ConnectFailure.ServerTooOld -> failure.title to failure.message
    is ConnectFailure.NeedsSetup ->
        "This server isn't set up yet" to "Finish setting it up in a web browser, then come back here to sign in."
    is ConnectFailure.Failed -> "The server answered with an error" to failure.message
}

/**
 * What a restore that failed says, as the connect screen words the same failures: a refused
 * certificate and a server error read as there, and only "nothing answered" says to check the
 * connection. The session is kept in every case.
 */
internal fun startUnreachableText(state: StartState.Unreachable): Pair<String, String> = when (state.code) {
    "CLIENT_TLS" -> state.title.orEmpty() to state.message
    "CLIENT_UNREACHABLE" ->
        "Can't reach ${hostOf(state.server)}" to
            "Check your connection. You're still signed in: try again when you're back online."
    StartState.STORE_UNREADABLE ->
        "Your sign-in isn't available yet" to
            "This phone's secure storage didn't answer. This doesn't sign you out: try again in a moment."
    else -> "${hostOf(state.server)} had a problem" to state.message
}

/** The way to the scanner: core's words for it. */
data class ScanEntry(val label: String, val hint: String, val onScan: () -> Unit)

/**
 * Connect: the server's address and a probe of it. The scheme is chosen beside the host field;
 * a pasted full URL fills both. A `https://` server that answers goes on to sign-in by itself; a
 * plain `http://` one shows [INSECURE_NOTICE] first, and [onContinue] goes on. A server with no
 * users yet is finished on the web ([onOpenWeb]).
 */
@Composable
fun ConnectScreen(
    state: ConnectState,
    onSchemeChange: (ServerScheme) -> Unit,
    onUrlChange: (String) -> Unit,
    onConnect: () -> Unit,
    onContinue: () -> Unit,
    onOpenWeb: (String) -> Unit,
    /** "Scan a code", or null on a phone with no camera. */
    scan: ScanEntry? = null,
) {
    AuthFrame {
        scan?.let {
            Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
                Button(it.label, onClick = it.onScan, variant = ButtonVariant.Primary, size = ButtonSize.Lg, fullWidth = true)
                Text(it.hint, variant = TextVariant.Meta, tone = TextTone.Secondary)
            }
            Divider()
        }
        Text(ConnectText.TITLE, variant = TextVariant.Title, heading = true)
        Text(ConnectText.INTRO, tone = TextTone.Secondary)
        state.notice?.let { Alert(AlertSeverity.Info, it, announce = false) }
        // A pane title: TalkBack says it as it appears, which a live region new to the screen may not.
        state.typeFirst?.let { words ->
            Alert(AlertSeverity.Info, words, Modifier.semantics { paneTitle = words }, announce = false)
        }
        Text(ConnectText.FIELD, variant = TextVariant.Meta, tone = TextTone.Secondary)
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm),
            verticalAlignment = Alignment.Top,
        ) {
            SelectField(
                value = if (state.scheme == ServerScheme.Http) "http" else "https",
                onValueChange = { onSchemeChange(if (it == "http") ServerScheme.Http else ServerScheme.Https) },
                options = listOf(
                    SelectOption("https", "https://"),
                    SelectOption("http", "http://"),
                ),
                label = ConnectText.PROTOCOL,
                enabled = !state.probing,
            )
            Box(modifier = Modifier.weight(1f)) {
                TextField(
                    value = state.url,
                    onValueChange = onUrlChange,
                    label = ConnectText.FIELD,
                    labelHidden = true,
                    placeholder = ConnectText.HOST_PLACEHOLDER,
                    type = TextFieldType.Url,
                    enabled = !state.probing,
                    imeAction = ImeAction.Done,
                    onImeAction = { if (!state.probing) onConnect() },
                    error = state.urlError,
                    showNote = false,
                )
            }
        }
        // The error or the plain-http notice spans the scheme and the host. The insecure step's
        // warning below already says it, so the notice isn't repeated there.
        val note = state.urlError
            ?: INSECURE_NOTICE.takeIf { state.scheme == ServerScheme.Http && state.insecure == null }
        if (note != null) {
            Text(note, variant = TextVariant.Meta, tone = if (state.urlError != null) TextTone.Danger else TextTone.Secondary)
        }
        state.failure?.let { failure ->
            connectFailureText(failure)?.let { (title, message) ->
                val setup = failure as? ConnectFailure.NeedsSetup
                Alert(
                    severity = if (setup != null) AlertSeverity.Warning else AlertSeverity.Danger,
                    title = title,
                    message = message,
                    action = setup?.let { AlertAction(ConnectText.FINISH_SETUP) { onOpenWeb(it.url) } },
                )
            }
        }
        if (state.insecure != null) {
            Alert(AlertSeverity.Warning, INSECURE_NOTICE)
        }
        Button(
            label = if (state.insecure != null) ConnectText.CONTINUE else ConnectText.CONNECT,
            onClick = if (state.insecure != null) onContinue else onConnect,
            variant = if (scan == null) ButtonVariant.Primary else ButtonVariant.Soft,
            size = ButtonSize.Lg,
            fullWidth = true,
            loading = state.probing,
            enabled = !state.probing,
        )
    }
}

/**
 * Sign-in: username and password on the probed server, with the server's own ways in: "Forgot
 * your password?" ([onForgot]), "Create an account" ([onRegister]) and "Sign in with browser"
 * ([onBrowser], #1170) when it offers them. While the browser is open the screen says it waits,
 * with Cancel ([onCancelBrowser]) and a way to open it again; the password form stays usable, and
 * signing in with it ends the browser's attempt.
 */
@Composable
fun SignInScreen(
    state: SignInState,
    onUsernameChange: (String) -> Unit,
    onPasswordChange: (String) -> Unit,
    onSignIn: () -> Unit,
    onChangeServer: () -> Unit,
    onForgot: () -> Unit,
    onRegister: () -> Unit,
    browser: BrowserSignIn = BrowserSignIn.Idle,
    onBrowser: () -> Unit = {},
    onCancelBrowser: () -> Unit = {},
    onTypeCode: () -> Unit = {},
    /** "Scan a code", or null on a phone with no camera; shown only where codes are offered. */
    scan: ScanEntry? = null,
    /** An opened invite link waits for this sign-in. */
    inviteWaiting: Boolean = false,
) {
    // Core is signing in with the browser's code: nothing else may start.
    val redeeming = browser == BrowserSignIn.Redeeming
    val busy = state.busy || redeeming
    AuthFrame {
        AuthHeading(SignInText.SIGN_IN, state.server)
        state.notice?.let { Alert(AlertSeverity.Info, it, announce = false) }
        if (inviteWaiting) Alert(AlertSeverity.Info, SignInText.INVITE_WAITING, announce = false)
        if (state.server.insecure) Alert(AlertSeverity.Warning, INSECURE_NOTICE, announce = false)
        val passwords = state.server.passwordSignIn
        state.server.noWayText?.let { Alert(AlertSeverity.Warning, it, announce = false) }
        if (passwords) {
            TextField(
                state.username,
                onUsernameChange,
                label = SignInText.USERNAME,
                enabled = !busy,
                contentType = TextFieldContent.Username,
                imeAction = ImeAction.Next,
            )
            Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
                TextField(
                    state.password,
                    onPasswordChange,
                    label = SignInText.PASSWORD,
                    type = TextFieldType.Password,
                    contentType = TextFieldContent.Password,
                    enabled = !busy,
                    imeAction = ImeAction.Done,
                    onImeAction = { if (!busy && state.username.isNotBlank() && state.password.isNotEmpty()) onSignIn() },
                )
                if (state.server.passwordReset) {
                    Button(SignInText.FORGOT, onClick = onForgot, variant = ButtonVariant.Text, enabled = !busy)
                }
            }
        }
        state.error?.let { Alert(AlertSeverity.Danger, it) }
        if (passwords) {
            Button(
                label = SignInText.SIGN_IN,
                onClick = onSignIn,
                variant = ButtonVariant.Primary,
                size = ButtonSize.Lg,
                fullWidth = true,
                loading = state.busy,
                enabled = !redeeming && state.username.isNotBlank() && state.password.isNotEmpty(),
            )
        }
        if (state.server.browserSignIn) {
            BrowserSignInPanel(
                browser,
                label = state.server.browserLabel,
                // The only way in is the screen's main button.
                primary = !passwords,
                enabled = !state.busy,
                onBrowser,
                onCancelBrowser,
            )
        }
        // Signing in with a code from another device.
        state.server.codeLabel?.let {
            scan?.let { entry ->
                Button(entry.label, onClick = entry.onScan, size = ButtonSize.Lg, fullWidth = true, enabled = !busy)
            }
            Button(it, onClick = onTypeCode, size = ButtonSize.Lg, fullWidth = true, enabled = !busy)
        }
        Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
            if (state.server.canRegister) {
                Button(SignInText.REGISTER, onClick = onRegister, variant = ButtonVariant.Text, enabled = !busy)
            }
            Button(SignInText.CHANGE_SERVER, onClick = onChangeServer, variant = ButtonVariant.Text, enabled = !busy)
        }
    }
}

/**
 * Sign in with browser, under the password form: the button and what it does; while the browser
 * is open, that the app waits, with "Open the browser again" (a new attempt) and Cancel; while
 * core signs in with the code, a spinner. The last failure shows above the button.
 */
@Composable
private fun BrowserSignInPanel(
    browser: BrowserSignIn,
    label: String,
    primary: Boolean,
    enabled: Boolean,
    onBrowser: () -> Unit,
    onCancel: () -> Unit,
) {
    Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
        when (browser) {
            BrowserSignIn.Waiting -> {
                Row(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm), verticalAlignment = Alignment.CenterVertically) {
                    Spinner(size = SpinnerSize.Sm)
                    Text(BrowserSignInText.WAITING, variant = TextVariant.BodyStrong)
                }
                Text(BrowserSignInText.WAITING_HELP, tone = TextTone.Secondary)
                Row(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
                    Button(BrowserSignInText.OPEN_AGAIN, onClick = onBrowser, enabled = enabled)
                    Button(BrowserSignInText.CANCEL, onClick = onCancel, variant = ButtonVariant.Text)
                }
            }
            BrowserSignIn.Redeeming -> Row(
                horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Spinner(size = SpinnerSize.Sm, label = BrowserSignInText.SIGNING_IN)
                Text(BrowserSignInText.SIGNING_IN, variant = TextVariant.BodyStrong)
            }
            else -> {
                (browser as? BrowserSignIn.Failed)?.let {
                    Alert(if (it.cancelled) AlertSeverity.Info else AlertSeverity.Danger, it.message)
                }
                Button(
                    label,
                    onClick = onBrowser,
                    variant = if (primary) ButtonVariant.Primary else ButtonVariant.Soft,
                    size = ButtonSize.Lg,
                    fullWidth = true,
                    loading = browser == BrowserSignIn.Opening,
                    enabled = enabled,
                )
                Text(BrowserSignInText.HELP, tone = TextTone.Secondary)
            }
        }
    }
}

/** A signed-out screen's title, and the server it is about under it. */
@Composable
private fun AuthHeading(title: String, server: ServerSummary?) {
    Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
        Text(title, variant = TextVariant.Title, heading = true)
        if (server != null) {
            Text(
                server.name?.let { "$it · ${hostOf(server.url)}" } ?: hostOf(server.url),
                tone = TextTone.Secondary,
                truncate = true,
            )
        }
    }
}

/** Create an account's texts, as desktop's register screen words them; shared with the tests. */
object RegisterText {
    const val TITLE = "Create an account"
    const val USERNAME = "Username"
    const val USERNAME_HELP = "Letters, numbers, _ and -"
    const val EMAIL = "Email"
    const val EMAIL_HELP = "Optional: for resetting your password"
    const val PASSWORD = "Password"
    const val PASSWORD_HELP = "Must be at least 8 characters"
    const val CODE_OPTIONAL = "Invite code (optional)"
    const val CODE_OPTIONAL_HELP = "Optional: ask someone on this server for an invite code"
    const val CODE = "Invite code"
    const val CODE_REQUIRED_HELP = "This server is invite-only: enter the code you were given"
    const val SUBMIT = "Register"
    const val FAILED = "Registration failed. Please try again."
    const val CLOSED_TITLE = "Registration is closed"
    const val CLOSED = "Registration is closed on this server. Ask an administrator for an account."
    const val BACK = "Back to sign in"
}

/**
 * Create an account on the probed server: username, an optional email, a password and the invite
 * code (required on an invite-only server). The field errors are core's, in the server's words.
 * A closed server says so and goes back ([onBack]).
 */
@Composable
fun RegisterScreen(
    state: RegisterState,
    onUsernameChange: (String) -> Unit,
    onEmailChange: (String) -> Unit,
    onPasswordChange: (String) -> Unit,
    onInviteCodeChange: (String) -> Unit,
    onSubmit: () -> Unit,
    onBack: () -> Unit,
    /** An opened invite link waits for this account. */
    inviteWaiting: Boolean = false,
) {
    AuthFrame {
        if (state.registration == Registration.Closed) {
            AuthHeading(RegisterText.CLOSED_TITLE, state.server)
            Alert(AlertSeverity.Info, RegisterText.CLOSED, announce = false)
            Button(RegisterText.BACK, onClick = onBack, variant = ButtonVariant.Primary, size = ButtonSize.Lg, fullWidth = true)
            return@AuthFrame
        }
        AuthHeading(RegisterText.TITLE, state.server)
        if (inviteWaiting) Alert(AlertSeverity.Info, SignInText.INVITE_WAITING, announce = false)
        if (state.server.insecure) Alert(AlertSeverity.Warning, INSECURE_NOTICE, announce = false)
        state.error?.let { Alert(AlertSeverity.Danger, it) }
        val errors = state.fieldErrors
        TextField(
            state.username,
            onUsernameChange,
            label = RegisterText.USERNAME,
            contentType = TextFieldContent.Username,
            helper = RegisterText.USERNAME_HELP,
            error = errors[RegisterField.Username],
            required = true,
            enabled = !state.busy,
            imeAction = ImeAction.Next,
        )
        TextField(
            state.email,
            onEmailChange,
            label = RegisterText.EMAIL,
            contentType = TextFieldContent.Email,
            helper = RegisterText.EMAIL_HELP,
            error = errors[RegisterField.Email],
            type = TextFieldType.Email,
            enabled = !state.busy,
            imeAction = ImeAction.Next,
        )
        TextField(
            state.password,
            onPasswordChange,
            label = RegisterText.PASSWORD,
            contentType = TextFieldContent.NewPassword,
            helper = RegisterText.PASSWORD_HELP,
            error = errors[RegisterField.Password],
            type = TextFieldType.Password,
            required = true,
            enabled = !state.busy,
            imeAction = ImeAction.Next,
        )
        val required = state.registration == Registration.InviteOnly
        TextField(
            state.inviteCode,
            onInviteCodeChange,
            label = if (required) RegisterText.CODE else RegisterText.CODE_OPTIONAL,
            helper = if (required) RegisterText.CODE_REQUIRED_HELP else RegisterText.CODE_OPTIONAL_HELP,
            error = errors[RegisterField.InviteCode],
            required = required,
            enabled = !state.busy,
            imeAction = ImeAction.Done,
            onImeAction = { if (!state.busy) onSubmit() },
        )
        Button(
            label = RegisterText.SUBMIT,
            onClick = onSubmit,
            variant = ButtonVariant.Primary,
            size = ButtonSize.Lg,
            fullWidth = true,
            loading = state.busy,
            enabled = !state.busy,
        )
        Row { Button(RegisterText.BACK, onClick = onBack, variant = ButtonVariant.Text, enabled = !state.busy) }
    }
}

/** Forgot password's texts, as desktop's forgot screen words them; shared with the tests. */
object ForgotText {
    const val TITLE = "Forgot your password?"
    const val SENT_TITLE = "Check your email"
    const val INTRO = "Enter your account email and we'll send you a link to reset your password."
    const val EMAIL = "Email"
    const val SEND = "Send reset link"
    const val SENT = "If an account with that email exists, we've sent a reset link."
    const val FAILED = "Something went wrong. Please try again."
    const val HAVE_LINK = "Already have a reset link?"
    const val PASTE = "Have a reset link? Paste it here to finish in the app."
    const val LINK = "Reset link or token"
    const val CONTINUE = "Continue"
    const val NOT_A_LINK = "That doesn't look like a reset link."
    const val NO_SERVER = "Couldn't tell which server this app uses, so the link can't be checked."
    const val BACK = "Back to sign in"
}

/**
 * Forgot password: the account's email and "Send reset link" ([onSend]), then "check your email".
 * The mail's link opens on the web; pasted here ([onOpenLink]), the app finishes the reset itself.
 * The paste step shows after sending, or at once from "Already have a reset link?" ([onHaveLink]).
 */
@Composable
fun ForgotPasswordScreen(
    state: ForgotState,
    onEmailChange: (String) -> Unit,
    onSend: () -> Unit,
    onHaveLink: () -> Unit,
    onResetLinkChange: (String) -> Unit,
    onOpenLink: () -> Unit,
    onBack: () -> Unit,
) {
    AuthFrame {
        AuthHeading(if (state.sent) ForgotText.SENT_TITLE else ForgotText.TITLE, state.server)
        if (state.sent) {
            Alert(AlertSeverity.Success, ForgotText.SENT)
        } else {
            Text(ForgotText.INTRO, tone = TextTone.Secondary)
            state.error?.let { Alert(AlertSeverity.Danger, it) }
            TextField(
                state.email,
                onEmailChange,
                label = ForgotText.EMAIL,
                contentType = TextFieldContent.Email,
                type = TextFieldType.Email,
                enabled = !state.busy,
                imeAction = ImeAction.Done,
                onImeAction = { if (!state.busy && state.email.isNotBlank()) onSend() },
            )
            Button(
                label = ForgotText.SEND,
                onClick = onSend,
                variant = ButtonVariant.Primary,
                size = ButtonSize.Lg,
                fullWidth = true,
                loading = state.busy,
                enabled = !state.busy && state.email.isNotBlank(),
            )
        }
        if (state.sent || state.pasting) {
            Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
                Text(ForgotText.PASTE, tone = TextTone.Secondary)
                TextField(
                    state.resetLink,
                    onResetLinkChange,
                    label = ForgotText.LINK,
                    error = state.linkError,
                    type = TextFieldType.Url,
                    imeAction = ImeAction.Done,
                    onImeAction = { if (state.resetLink.isNotBlank()) onOpenLink() },
                )
                Button(
                    label = ForgotText.CONTINUE,
                    onClick = onOpenLink,
                    variant = if (state.sent) ButtonVariant.Primary else ButtonVariant.Soft,
                    size = ButtonSize.Lg,
                    fullWidth = true,
                    enabled = state.resetLink.isNotBlank(),
                )
            }
        }
        Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
            if (!state.sent && !state.pasting) {
                Button(ForgotText.HAVE_LINK, onClick = onHaveLink, variant = ButtonVariant.Text, enabled = !state.busy)
            }
            Button(ForgotText.BACK, onClick = onBack, variant = ButtonVariant.Text)
        }
    }
}

/** Reset password's texts, as desktop's reset screen words them; shared with the tests. */
object ResetText {
    const val TITLE = "Reset password"
    const val DONE_TITLE = "Password changed"
    const val PASSWORD = "New password"
    const val PASSWORD_HELP = "Must be at least 8 characters"
    const val CONFIRM = "Confirm new password"
    const val SUBMIT = "Reset password"
    const val FAILED = "Failed to reset password. Please try again."
    const val REQUEST_NEW = "Request a new link"
    const val DONE = "You can now sign in with your new password."
    const val SIGN_IN = "Sign in"
    const val BACK = "Back to sign in"
}

/**
 * Reset password: the new password twice for the pasted token ([onSubmit]), then "Password
 * changed" and back to sign-in ([onSignIn]). A refused token offers a new link ([onRequestNew]).
 */
@Composable
fun ResetPasswordScreen(
    state: ResetState,
    onPasswordChange: (String) -> Unit,
    onConfirmChange: (String) -> Unit,
    onSubmit: () -> Unit,
    onRequestNew: () -> Unit,
    onSignIn: () -> Unit,
) {
    AuthFrame {
        if (state.done) {
            AuthHeading(ResetText.DONE_TITLE, state.server)
            Alert(AlertSeverity.Success, ResetText.DONE)
            Button(ResetText.SIGN_IN, onClick = onSignIn, variant = ButtonVariant.Primary, size = ButtonSize.Lg, fullWidth = true)
            return@AuthFrame
        }
        AuthHeading(ResetText.TITLE, null)
        Text(state.target, tone = TextTone.Secondary)
        state.error?.let {
            Alert(AlertSeverity.Danger, it, action = AlertAction(ResetText.REQUEST_NEW, onRequestNew))
        }
        TextField(
            state.password,
            onPasswordChange,
            label = ResetText.PASSWORD,
            contentType = TextFieldContent.NewPassword,
            helper = ResetText.PASSWORD_HELP,
            error = state.passwordError,
            type = TextFieldType.Password,
            enabled = !state.busy,
            imeAction = ImeAction.Next,
        )
        TextField(
            state.confirm,
            onConfirmChange,
            label = ResetText.CONFIRM,
            contentType = TextFieldContent.NewPassword,
            error = state.confirmError,
            type = TextFieldType.Password,
            enabled = !state.busy,
            imeAction = ImeAction.Done,
            onImeAction = { if (state.canSubmit && !state.busy) onSubmit() },
        )
        Button(
            label = ResetText.SUBMIT,
            onClick = onSubmit,
            variant = ButtonVariant.Primary,
            size = ButtonSize.Lg,
            fullWidth = true,
            loading = state.busy,
            enabled = state.canSubmit && !state.busy,
        )
        Row { Button(ResetText.BACK, onClick = onSignIn, variant = ButtonVariant.Text, enabled = !state.busy) }
    }
}

/** `https://chat.example.com/x` → `chat.example.com/x`, for showing. */
fun hostOf(url: String): String = url.substringAfter("://").trimEnd('/')

/**
 * Starting: the core starting and the session restoring, or why they didn't. A failure keeps the
 * screen here with a way on: [onRetry] starts it again, [onOtherServer] goes to the server picker
 * (and starts the core again to get there). An unreachable server keeps the stored session.
 */
@Composable
fun StartScreen(state: StartState, onRetry: () -> Unit, onOtherServer: () -> Unit, linkWaiting: Boolean = false) {
    Box(
        modifier = Modifier.fillMaxSize().background(Kit.palette.ground).safeDrawingPadding().padding(Tokens.Layout.Gutter),
        contentAlignment = Alignment.Center,
    ) {
        Column(
            modifier = Modifier.widthIn(max = Tokens.Layout.DialogSm).fillMaxWidth(),
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(Tokens.Space.Lg),
        ) {
            Text(AuthText.WORDMARK, variant = TextVariant.Title, heading = true)
            when (state) {
                StartState.Starting -> Spinner(size = SpinnerSize.Md, label = StartText.STARTING)
                is StartState.Restoring -> {
                    Spinner(size = SpinnerSize.Md, label = StartText.signingIn(hostOf(state.server)))
                }
                is StartState.StartFailed -> {
                    Alert(
                        AlertSeverity.Danger,
                        title = StartText.FAILED_TITLE,
                        message = state.message,
                        announce = false,
                        action = AlertAction(StartText.TRY_AGAIN, onRetry),
                    )
                    Row { Button(StartText.OTHER_SERVER, onClick = onOtherServer, variant = ButtonVariant.Text) }
                }
                is StartState.Unreachable -> {
                    val (title, message) = startUnreachableText(state)
                    Alert(
                        AlertSeverity.Warning,
                        title = title,
                        message = message,
                        action = AlertAction(StartText.TRY_AGAIN, onRetry),
                        modifier = Modifier.fillMaxWidth(),
                    )
                    val leave = if (state.code == StartState.STORE_UNREADABLE) StartText.SIGN_IN_AGAIN else StartText.OTHER_SERVER
                    if (linkWaiting) Text(StartText.linkWaiting(leave), centred = true)
                    Row { Button(leave, onClick = onOtherServer, variant = ButtonVariant.Text) }
                }
                is StartState.TooOld -> {
                    Alert(
                        AlertSeverity.Warning,
                        title = state.title,
                        message = state.message,
                        action = AlertAction(StartText.TRY_AGAIN, onRetry),
                        modifier = Modifier.fillMaxWidth(),
                    )
                    if (linkWaiting) Text(StartText.linkWaiting(StartText.CHANGE_SERVER), centred = true)
                    Row { Button(StartText.CHANGE_SERVER, onClick = onOtherServer, variant = ButtonVariant.Text) }
                }
            }
        }
    }
}
