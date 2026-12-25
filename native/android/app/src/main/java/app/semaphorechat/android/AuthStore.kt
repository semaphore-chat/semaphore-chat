// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.screens.BrowserSignIn
import app.semaphorechat.android.screens.BrowserSignInText
import app.semaphorechat.android.screens.ForgotState
import app.semaphorechat.android.screens.ForgotText
import app.semaphorechat.android.screens.Navigator
import app.semaphorechat.android.screens.RegisterField
import app.semaphorechat.android.screens.RegisterState
import app.semaphorechat.android.screens.RegisterText
import app.semaphorechat.android.screens.Registration
import app.semaphorechat.android.screens.ResetState
import app.semaphorechat.android.screens.ResetText
import app.semaphorechat.android.screens.Route
import app.semaphorechat.android.screens.ServerSummary
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import uniffi.semaphore.BrowserSignInFailure
import uniffi.semaphore.BrowserSignInView
import uniffi.semaphore.CoreException
import uniffi.semaphore.RegisterForm
import uniffi.semaphore.RegisterRequirements
import uniffi.semaphore.RegistrationMode
import uniffi.semaphore.ResetLink
import uniffi.semaphore.SemaphoreCoreInterface
import uniffi.semaphore.SessionState
import uniffi.semaphore.signInProblem
import uniffi.semaphore.signInProblemText
import uniffi.semaphore.RegisterField as CoreRegisterField

/** What the signed-out account screens ask of core; the JVM test fakes it. */
interface AuthBackend {
    /** The probed server's registration mode. */
    fun registerRequirements(): RegisterRequirements

    /** Creates the account and signs in with it. A sign-in that fails after is the returned text. */
    suspend fun register(form: RegisterForm): String?

    suspend fun forgotPassword(email: String)

    suspend fun resetPassword(token: String, newPassword: String)

    /**
     * Starts sign in with browser (the app-link kind) and returns the page to open: it carries the
     * attempt's `state`, so it is opened, never logged or kept.
     */
    suspend fun startBrowserSignIn(): String

    /** The sign-in link the browser sent back; whether it was the waiting attempt's. Never logged. */
    suspend fun finishBrowserSignIn(link: String): Boolean

    fun cancelBrowserSignIn()

    /** Core's attempt as it is now (CoreStore's copy can be a moment behind). */
    fun browserSignIn(): BrowserSignInView

    /** Whether a session is signed in: a sign-in note is for the signed-out screens only. */
    fun signedIn(): Boolean
}

/** [AuthBackend] over the exported core. */
class CoreAuth(private val core: SemaphoreCoreInterface) : AuthBackend {
    override fun registerRequirements(): RegisterRequirements = core.registerRequirements()

    override suspend fun register(form: RegisterForm): String? {
        core.register(form)
        return (core.session() as? SessionState.SignInFailed)?.error?.let { signInProblemText(signInProblem(it)) }
    }

    override suspend fun forgotPassword(email: String) = core.forgotPassword(email)

    override suspend fun resetPassword(token: String, newPassword: String) = core.resetPassword(token, newPassword)

    override suspend fun startBrowserSignIn(): String = core.startAppBrowserSignIn()

    override suspend fun finishBrowserSignIn(link: String): Boolean = core.finishBrowserSignIn(link)

    override fun cancelBrowserSignIn() = core.cancelBrowserSignIn()

    override fun browserSignIn(): BrowserSignInView = core.browserSignIn()

    override fun signedIn(): Boolean = core.session() is SessionState.SignedIn
}

/** The rules core keeps for the forms, as plain functions so a test can run without the library. */
interface AuthRules {
    fun validateRegister(form: RegisterForm, inviteRequired: Boolean): Map<RegisterField, String>
    fun resetErrors(password: String, confirm: String): Pair<String?, String?>
    fun readResetLink(input: String, server: String): ResetLink
    fun wrongServer(link: String, server: String): String
    fun target(server: String): String

    /** Reset can run: a token, 8 to 128 characters as the server counts them, the same twice. */
    fun canSubmitReset(token: String?, password: String, confirm: String): Boolean

    /** Core's rules, over UniFFI. */
    object Core : AuthRules {
        override fun validateRegister(form: RegisterForm, inviteRequired: Boolean): Map<RegisterField, String> =
            uniffi.semaphore.validateRegister(form, inviteRequired).associate { it.field.toScreen() to it.message }

        override fun resetErrors(password: String, confirm: String): Pair<String?, String?> {
            val errors = uniffi.semaphore.validateReset(password, confirm)
            val passwordError = when {
                errors.tooShort -> RESET_TOO_SHORT
                errors.tooLong -> RESET_TOO_LONG
                else -> null
            }
            return passwordError to RESET_MISMATCH.takeIf { errors.mismatch }
        }

        override fun readResetLink(input: String, server: String): ResetLink = uniffi.semaphore.resetFromInput(input, server)

        override fun wrongServer(link: String, server: String): String = uniffi.semaphore.resetWrongServerMessage(link, server)

        override fun target(server: String): String = uniffi.semaphore.resetTargetLine(server)

        override fun canSubmitReset(token: String?, password: String, confirm: String): Boolean =
            uniffi.semaphore.canSubmitReset(token, password, confirm)
    }
}

/** Sign-in's notice when the account was made but the sign-in after it failed. */
const val ACCOUNT_CREATED = "Your account was created. Sign in to continue."

/** Desktop's reset field errors (`semaphore_core::auth_forms`), in the web's words. */
const val RESET_TOO_SHORT = "Must be at least 8 characters"
const val RESET_TOO_LONG = "Must be at most 128 characters"
const val RESET_MISMATCH = "Passwords do not match"

private fun CoreRegisterField.toScreen(): RegisterField = when (this) {
    CoreRegisterField.USERNAME -> RegisterField.Username
    CoreRegisterField.EMAIL -> RegisterField.Email
    CoreRegisterField.PASSWORD -> RegisterField.Password
    CoreRegisterField.INVITE_CODE -> RegisterField.InviteCode
}

private fun RegistrationMode.toScreen(): Registration = when (this) {
    RegistrationMode.OPEN -> Registration.Open
    RegistrationMode.INVITE_ONLY -> Registration.InviteOnly
    RegistrationMode.CLOSED -> Registration.Closed
}

/** Core's attempt as the sign-in screen shows it; a refusal in the server's words. */
internal fun BrowserSignInView.toScreen(): BrowserSignIn = when (this) {
    BrowserSignInView.Idle -> BrowserSignIn.Idle
    is BrowserSignInView.Waiting -> BrowserSignIn.Waiting
    BrowserSignInView.Redeeming -> BrowserSignIn.Redeeming
    is BrowserSignInView.Failed -> when (val reason = reason) {
        BrowserSignInFailure.Denied -> BrowserSignIn.Failed(BrowserSignInText.DENIED, cancelled = true)
        BrowserSignInFailure.TimedOut -> BrowserSignIn.Failed(BrowserSignInText.TIMED_OUT)
        is BrowserSignInFailure.Refused -> BrowserSignIn.Failed(viewErrorText(reason.error))
        is BrowserSignInFailure.ListenFailed -> BrowserSignIn.Failed(BrowserSignInText.FAILED)
        BrowserSignInFailure.NotOffered -> BrowserSignIn.Failed(BrowserSignInText.NOT_OFFERED)
    }
}

/** A well-formed sign-in link carrying a code (not the page's Cancel). Core checks the rest. */
internal fun isBrowserSignInCode(link: String): Boolean =
    link.startsWith("$BROWSER_SIGN_IN_LINK?", ignoreCase = true) &&
        link.substringAfter('?').split('&').any { it.startsWith("code=") && it.length > "code=".length }

/**
 * The signed-out account screens over sign-in: Create an account, Forgot password and Reset
 * password, and sign in with browser on sign-in itself. Registering (or the browser's code) signs
 * in, and the session takes the app on from there (AppModel).
 */
class AuthStore(
    private val backend: AuthBackend,
    private val scope: CoroutineScope,
    private val navigator: Navigator,
    private val rules: AuthRules = AuthRules.Core,
    /** Core's sign-in-with-browser attempt (CoreStore.browserSignIn); none in a test without one. */
    private val browserView: StateFlow<BrowserSignInView> = MutableStateFlow(BrowserSignInView.Idle),
    /**
     * The account was made but the sign-in after it failed: sign-in, with this username and
     * [ACCOUNT_CREATED], is where to go on. Registering again would find the name taken.
     */
    private val onCreatedNotSignedIn: (username: String) -> Unit = {},
) {
    private val registerState = MutableStateFlow<RegisterState?>(null)
    private val forgotState = MutableStateFlow<ForgotState?>(null)
    private val resetState = MutableStateFlow<ResetState?>(null)

    val register: StateFlow<RegisterState?> = registerState
    val forgot: StateFlow<ForgotState?> = forgotState
    val reset: StateFlow<ResetState?> = resetState

    private val browserState = MutableStateFlow(browserView.value.toScreen())

    /** Core's attempt as last shown: the collector's first read repeats it and changes nothing. */
    private var shownView: BrowserSignInView = browserView.value

    /**
     * A note of the app's own over core's attempt (the sign-in expired, no browser opened). It
     * stays while core has no attempt, and goes when one starts, or on sign-in, sign-out or
     * another server ([clearBrowserNote]).
     */
    @Volatile
    private var note: BrowserSignIn.Failed? = null

    /** Sign in with browser, as the sign-in screen shows it. */
    val browser: StateFlow<BrowserSignIn> = browserState

    /**
     * The tap whose page is still being asked for (0: none). While it is, core's view doesn't
     * replace Opening; a later tap or a cancel makes an earlier one's answer stale.
     */
    @Volatile
    private var opening = 0L
    private var taps = 0L

    /** Register was pressed once: the field errors follow the typing from then on. */
    private var attempted = false

    /** The token the reset screen redeems; never shown. */
    private var token: String? = null

    /**
     * Opening Reset password (its state, the screen, the token) and dropping it once it is off the
     * stack each happen whole: the drop runs on [scope], and half way through an opening it would
     * take the new one's token.
     */
    private val resetLock = Any()

    init {
        // Core's attempt, on this scope: each read is its newest state.
        scope.launch {
            browserView.collect { view ->
                if (view == shownView) return@collect
                shownView = view
                if (opening != 0L) return@collect
                if (note != null && view == BrowserSignInView.Idle) return@collect
                note = null
                browserState.value = view.toScreen()
            }
        }
        // Leaving Reset password (Back, or any way off it) drops the token it was for.
        scope.launch {
            // On every change: Reset password opened and left before this ran leaves the stack it
            // last saw, which the stack's flow would not send again.
            navigator.revisions.collect {
                // The stack as it is now, not as it was when this value was sent.
                synchronized(resetLock) {
                    if (Route.ResetPassword !in navigator.stack.value && (token != null || resetState.value != null)) {
                        token = null
                        resetState.value = null
                    }
                }
            }
        }
    }

    /** Signed in, or another server: the forms are for nobody now. */
    fun clear() {
        registerState.value = null
        forgotState.value = null
        resetState.value = null
        attempted = false
        token = null
    }

    // ----- sign in with browser ---------------------------------------------------------------

    /**
     * "Sign in with browser" (or "Open the browser again", which starts a new attempt): asks core
     * for the page and [open]s it in a browser tab over the app, once core waits for it.
     */
    fun startBrowserSignIn(open: (String) -> Unit) {
        if (browserState.value == BrowserSignIn.Opening || browserState.value == BrowserSignIn.Redeeming) return
        val tap = ++taps
        opening = tap
        note = null
        browserState.value = BrowserSignIn.Opening
        scope.launch {
            val page = try {
                backend.startBrowserSignIn()
            } catch (failure: CoreException) {
                if (opening != tap) return@launch
                opening = 0L
                // Core's own words for a server that doesn't offer it, read now (CoreStore's copy
                // may still be an earlier attempt's); else the call's own words.
                val now = backend.browserSignIn()
                browserState.value = if (now is BrowserSignInView.Failed && now.reason == BrowserSignInFailure.NotOffered) {
                    BrowserSignIn.Failed(BrowserSignInText.NOT_OFFERED)
                } else {
                    BrowserSignIn.Failed(failureText(failure, BrowserSignInText.FAILED))
                }
                return@launch
            }
            // Cancelled, or tapped again, while the page was asked for: nothing to open.
            if (opening != tap) return@launch
            opening = 0L
            // Core waits for this attempt now (its view says so a moment later, through
            // CoreStore): Waiting until core's next view, which takes over from here.
            browserState.value = BrowserSignIn.Waiting
            open(page)
        }
    }

    /** Cancel, while the browser is open: core stops waiting for it. */
    fun cancelBrowserSignIn() {
        opening = 0L
        note = null
        backend.cancelBrowserSignIn()
        browserState.value = backend.browserSignIn().toScreen()
    }

    /** The page couldn't be opened in a browser: core stops waiting, and sign-in says so. */
    fun browserTabFailed(passwordSignIn: Boolean = true) {
        opening = 0L
        backend.cancelBrowserSignIn()
        val text = if (passwordSignIn) BrowserSignInText.NO_BROWSER else BrowserSignInText.NO_BROWSER_NO_PASSWORD
        showNote(BrowserSignIn.Failed(text))
    }

    /**
     * The browser came back (BrowserSignInActivity): core checks the link against its attempt and
     * signs in with the code. Anything not the waiting attempt's changes nothing.
     */
    fun finishBrowserSignIn(link: String) {
        scope.launch {
            if (backend.finishBrowserSignIn(link)) return@launch
            // A code no attempt waits for (the app was closed, or the process killed, while the
            // browser was open): say so rather than nothing. One for another attempt that is
            // still waiting, or one core already timed out, leaves what is shown.
            if (opening == 0L && backend.browserSignIn() == BrowserSignInView.Idle && isBrowserSignInCode(link)) {
                browserSignInExpired()
            }
        }
    }

    /**
     * A sign-in code came back with no attempt left to take it (SemaphoreHost, after a restart).
     * Signed out only: a link that arrives while signed in is for nobody, now or later.
     */
    fun browserSignInExpired() {
        if (!backend.signedIn()) showNote(BrowserSignIn.Failed(BrowserSignInText.EXPIRED))
    }

    /** Signed in, signed out, or another server: an earlier note is for nobody now. */
    fun clearBrowserNote() {
        if (note == null) return
        note = null
        if (opening == 0L) browserState.value = backend.browserSignIn().toScreen()
    }

    private fun showNote(failed: BrowserSignIn.Failed) {
        note = failed
        browserState.value = failed
    }

    // ----- register --------------------------------------------------------------------------

    /** Create an account on [server], its invite code field holding [inviteCode] (an opened invite link's). */
    fun openRegister(server: ServerSummary, inviteCode: String = "") {
        attempted = false
        registerState.value = RegisterState(server, backend.registerRequirements().mode.toScreen(), inviteCode = inviteCode)
        navigator.push(Route.Register)
    }

    /** An invite link opened on Create an account: its code in the field, unless one is typed. */
    fun inviteCodeIfEmpty(code: String) = registerState.update { state ->
        if (state == null || state.inviteCode.isNotBlank() || state.busy) state else state.copy(inviteCode = code)
    }

    fun onUsernameChange(value: String) = editRegister { it.copy(username = value) }
    fun onEmailChange(value: String) = editRegister { it.copy(email = value) }
    fun onRegisterPasswordChange(value: String) = editRegister { it.copy(password = value) }
    fun onInviteCodeChange(value: String) = editRegister { it.copy(inviteCode = value) }

    private fun editRegister(change: (RegisterState) -> RegisterState) = registerState.update { state ->
        state ?: return@update null
        val next = change(state).copy(error = null)
        if (attempted) next.copy(fieldErrors = fieldErrors(next)) else next
    }

    private fun RegisterState.form() = RegisterForm(
        username = username,
        password = password,
        email = email.trim().takeIf { it.isNotEmpty() },
        inviteCode = inviteCode,
    )

    private fun fieldErrors(state: RegisterState) =
        rules.validateRegister(state.form(), state.registration == Registration.InviteOnly)

    fun submitRegister() {
        val state = registerState.value ?: return
        if (state.busy || state.registration == Registration.Closed) return
        attempted = true
        val errors = fieldErrors(state)
        if (errors.isNotEmpty()) {
            registerState.value = state.copy(fieldErrors = errors, error = null)
            return
        }
        registerState.value = state.copy(fieldErrors = emptyMap(), busy = true, error = null)
        scope.launch {
            val signInError = try {
                backend.register(state.form())
            } catch (failure: CoreException) {
                registerState.update { it?.copy(busy = false, password = "", error = failureText(failure, RegisterText.FAILED)) }
                return@launch
            }
            // Success: the session opens the Lounge and clears this form. Made but not signed in:
            // sign-in says so, with the name filled in.
            if (signInError != null) {
                backToSignIn()
                onCreatedNotSignedIn(state.username.trim())
            }
        }
    }

    // ----- forgot ----------------------------------------------------------------------------

    /** Forgot password, with the sign-in field's text when it was an email (Discord does the same). */
    fun openForgot(server: ServerSummary, typed: String) {
        val email = typed.trim().takeIf { '@' in it }.orEmpty()
        forgotState.value = ForgotState(server, email = email)
        navigator.push(Route.ForgotPassword)
    }

    fun onForgotEmailChange(value: String) = forgotState.update { it?.copy(email = value, error = null) }

    fun sendReset() {
        val state = forgotState.value ?: return
        if (state.busy || state.email.isBlank()) return
        forgotState.value = state.copy(busy = true, error = null)
        scope.launch {
            val error = try {
                backend.forgotPassword(state.email.trim())
                null
            } catch (failure: CoreException) {
                failureText(failure, ForgotText.FAILED)
            }
            forgotState.update {
                if (error == null) it?.copy(busy = false, sent = true) else it?.copy(busy = false, error = error)
            }
        }
    }

    fun haveLink() = forgotState.update { it?.copy(pasting = true) }

    fun onResetLinkChange(value: String) = forgotState.update { it?.copy(resetLink = value, linkError = null) }

    /**
     * A `semaphore://reset-password` link opened the app while signed out, with [server] chosen:
     * Forgot password with the link in its field, read as a paste is. Only the form opens; the
     * new password is still the user's to type.
     */
    fun openResetFromLink(server: ServerSummary, link: String) {
        // A second link replaces the first: back to sign-in first, so Forgot and Reset are on the
        // stack once.
        while (navigator.top != Route.SignIn && navigator.pop()) Unit
        token = null
        resetState.value = null
        forgotState.value = ForgotState(server, pasting = true, resetLink = link)
        navigator.push(Route.ForgotPassword)
        openResetLink()
    }

    /** The pasted link or token: the reset screen for this server's, else why not. */
    fun openResetLink() {
        val state = forgotState.value ?: return
        val linkError = when (val read = rules.readResetLink(state.resetLink, state.server.url)) {
            is ResetLink.Token -> {
                // The link has done its job: only the token is kept, and only while Reset is open.
                forgotState.update { it?.copy(resetLink = "") }
                synchronized(resetLock) {
                    resetState.value = ResetState(state.server, target = rules.target(state.server.url))
                    navigator.push(Route.ResetPassword)
                    token = read.token
                }
                null
            }
            is ResetLink.WrongServer -> rules.wrongServer(read.link, read.server)
            ResetLink.NoServer -> ForgotText.NO_SERVER
            ResetLink.NotALink -> ForgotText.NOT_A_LINK
        }
        forgotState.update { it?.copy(linkError = linkError) }
    }

    // ----- reset -----------------------------------------------------------------------------

    fun onResetPasswordChange(value: String) = editReset { it.copy(password = value) }
    fun onResetConfirmChange(value: String) = editReset { it.copy(confirm = value) }

    private fun editReset(change: (ResetState) -> ResetState) = resetState.update { state ->
        state ?: return@update null
        val next = change(state)
        val (passwordError, confirmError) = rules.resetErrors(next.password, next.confirm)
        next.copy(
            passwordError = passwordError,
            confirmError = confirmError,
            canSubmit = rules.canSubmitReset(token, next.password, next.confirm),
            error = null,
        )
    }

    fun submitReset() {
        val state = resetState.value ?: return
        val token = token ?: return
        if (!state.canSubmit || state.busy || state.done) return
        resetState.value = state.copy(busy = true, error = null)
        scope.launch {
            val error = try {
                backend.resetPassword(token, state.password)
                null
            } catch (failure: CoreException) {
                failureText(failure, ResetText.FAILED)
            }
            if (error == null) this@AuthStore.token = null
            resetState.update {
                if (error == null) {
                    it?.copy(busy = false, done = true, password = "", confirm = "", canSubmit = false)
                } else {
                    it?.copy(busy = false, error = error)
                }
            }
        }
    }

    /** "Request a new link": back to Forgot password, ready to send again. */
    fun requestNewLink() {
        token = null
        resetState.value = null
        forgotState.update { it?.copy(sent = false, pasting = false, resetLink = "", linkError = null, error = null) }
        while (navigator.top != Route.ForgotPassword && navigator.top != Route.SignIn && navigator.pop()) Unit
    }

    /** Back to sign-in, from any of these screens. */
    fun backToSignIn() {
        while (navigator.top != Route.SignIn && navigator.pop()) Unit
        token = null
        registerState.value = null
        forgotState.value = null
        resetState.value = null
    }
}
