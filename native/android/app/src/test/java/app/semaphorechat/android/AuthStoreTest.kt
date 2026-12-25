// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import uniffi.semaphore.ServerInfo
import uniffi.semaphore.ProviderInfo
import app.semaphorechat.android.screens.BrowserSignIn
import app.semaphorechat.android.screens.BrowserSignInText
import app.semaphorechat.android.screens.ForgotText
import app.semaphorechat.android.screens.Navigator
import app.semaphorechat.android.screens.RegisterField
import app.semaphorechat.android.screens.RegisterText
import app.semaphorechat.android.screens.Registration
import app.semaphorechat.android.screens.ResetText
import app.semaphorechat.android.screens.Route
import app.semaphorechat.android.screens.ServerSummary
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.semaphore.BrowserSignInFailure
import uniffi.semaphore.BrowserSignInView
import uniffi.semaphore.CoreException
import uniffi.semaphore.ErrorView
import uniffi.semaphore.RegisterForm
import uniffi.semaphore.RegisterRequirements
import uniffi.semaphore.RegistrationMode
import uniffi.semaphore.ResetLink

/** AuthStore's states and routes over a fake core and fake rules: no library needed. */
class AuthStoreTest {
    private val server = ServerSummary("https://chat.example.com", "Example", canRegister = true, passwordReset = true)

    private class FakeBackend : AuthBackend {
        var mode = RegistrationMode.INVITE_ONLY
        val registered = mutableListOf<RegisterForm>()
        var registerFailure: CoreException? = null
        var signInAfter: String? = null
        val mailed = mutableListOf<String>()
        var forgotFailure: CoreException? = null
        val resets = mutableListOf<Pair<String, String>>()
        var resetFailure: CoreException? = null

        override fun registerRequirements() =
            RegisterRequirements(mode, mode != RegistrationMode.CLOSED, mode == RegistrationMode.INVITE_ONLY)

        override suspend fun register(form: RegisterForm): String? {
            registerFailure?.let { throw it }
            registered += form
            return signInAfter
        }

        override suspend fun forgotPassword(email: String) {
            forgotFailure?.let { throw it }
            mailed += email
        }

        override suspend fun resetPassword(token: String, newPassword: String) {
            resetFailure?.let { throw it }
            resets += token to newPassword
        }

        /** Core's attempt, as CoreStore would read it. */
        val view = MutableStateFlow<BrowserSignInView>(BrowserSignInView.Idle)
        var startFailure: CoreException? = null
        /** What start does to core's view: a waiting attempt, unless a test says otherwise. */
        var startsAs: BrowserSignInView = BrowserSignInView.Waiting(1uL)
        /** Holds start's answer until a test releases it. */
        var held: kotlinx.coroutines.CompletableDeferred<Unit>? = null
        val finished = mutableListOf<String>()
        var cancels = 0

        override suspend fun startBrowserSignIn(): String {
            held?.await()
            startFailure?.let { throw it }
            view.value = startsAs
            return "https://chat.example.com/#/desktop-login?challenge=c&state=s&return=android"
        }

        /** Whether core takes the link: false for one no waiting attempt is for. */
        var takes = true

        override suspend fun finishBrowserSignIn(link: String): Boolean {
            finished += link
            return takes
        }

        override fun cancelBrowserSignIn() {
            cancels++
            view.value = BrowserSignInView.Idle
            current = null
        }

        /** Core's attempt now, when a test has CoreStore's copy ([view]) lag behind it. */
        var current: BrowserSignInView? = null
        var signed = false

        override fun browserSignIn(): BrowserSignInView = current ?: view.value

        override fun signedIn(): Boolean = signed
    }

    /** Short rules: a username and password of 3+, a code when required; links are `tok:`. */
    private object Rules : AuthRules {
        override fun validateRegister(form: RegisterForm, inviteRequired: Boolean) = buildMap {
            if (form.username.length < 3) put(RegisterField.Username, "short name")
            if (form.password.length < 3) put(RegisterField.Password, "short password")
            if (inviteRequired && form.inviteCode.isBlank()) put(RegisterField.InviteCode, "code")
        }

        override fun resetErrors(password: String, confirm: String) =
            (if (password.isNotEmpty() && password.length < 8) RESET_TOO_SHORT else null) to
                (if (confirm.isNotEmpty() && confirm != password) RESET_MISMATCH else null)

        override fun readResetLink(input: String, server: String): ResetLink = when {
            input.startsWith("tok:") -> ResetLink.Token(input.removePrefix("tok:"))
            input.startsWith("other:") -> ResetLink.WrongServer("other.example", "chat.example.com")
            input == "nowhere" -> ResetLink.NoServer
            else -> ResetLink.NotALink
        }

        override fun wrongServer(link: String, server: String) = "for $link, not $server"
        override fun target(server: String) = "on $server"
        override fun canSubmitReset(token: String?, password: String, confirm: String) =
            !token.isNullOrEmpty() && password.length in 8..128 && password == confirm
    }

    private val backend = FakeBackend()
    private val navigator = Navigator(Route.Connect).also { it.push(Route.SignIn) }
    private val created = mutableListOf<String>()
    private val store = AuthStore(backend, CoroutineScope(Dispatchers.Unconfined), navigator, Rules, backend.view) { created += it }

    @Test
    fun registerShowsErrorsOnlyAfterSubmitAndSendsTheForm() {
        store.openRegister(server)
        assertEquals(Route.Register, navigator.top)
        assertEquals(Registration.InviteOnly, store.register.value!!.registration)
        store.onUsernameChange("a")
        assertTrue("no errors before Register", store.register.value!!.fieldErrors.isEmpty())

        store.submitRegister()
        assertEquals(setOf(RegisterField.Username, RegisterField.Password, RegisterField.InviteCode), store.register.value!!.fieldErrors.keys)
        assertTrue(backend.registered.isEmpty())

        store.onUsernameChange("alex")
        store.onRegisterPasswordChange("pw-long")
        assertEquals("errors follow the typing after", setOf(RegisterField.InviteCode), store.register.value!!.fieldErrors.keys)
        store.onInviteCodeChange("WELCOME")
        store.onEmailChange("  ")
        store.submitRegister()
        assertEquals(listOf(RegisterForm("alex", "pw-long", null, "WELCOME")), backend.registered)
        assertTrue("busy until the session opens the Lounge", store.register.value!!.busy)
    }

    @Test
    fun aRefusedRegistrationSaysWhyAndClearsThePassword() {
        store.openRegister(server)
        store.onUsernameChange("alex")
        store.onRegisterPasswordChange("pw-long")
        store.onInviteCodeChange("BAD")
        backend.registerFailure = CoreException.Failed("Invalid invite code")
        store.submitRegister()
        val state = store.register.value!!
        assertEquals("Invalid invite code", state.error)
        assertFalse(state.busy)
        assertEquals("", state.password)

        backend.registerFailure = CoreException.Unavailable("registering")
        store.onRegisterPasswordChange("pw-long")
        store.submitRegister()
        assertEquals(RegisterText.FAILED, store.register.value!!.error)

    }

    @Test
    fun anAccountMadeButNotSignedInGoesToSignInWithItsName() {
        store.openRegister(server)
        store.onUsernameChange(" alex ")
        store.onRegisterPasswordChange("pw-long")
        store.onInviteCodeChange("WELCOME")
        backend.signInAfter = "Can't reach the server. Check your connection and try again."
        store.submitRegister()
        assertEquals(1, backend.registered.size)
        assertEquals(listOf("alex"), created)
        assertEquals(Route.SignIn, navigator.top)
        assertNull("the form is done with", store.register.value)
    }

    @Test
    fun summaryOfKeepsAnOlderServerAsItWasAndReadsTheProvider() {
        val older = AppModel.summaryOf(info())
        assertTrue(older.passwordSignIn)
        assertTrue(older.canRegister)
        assertEquals(BrowserSignInText.BUTTON, older.browserLabel)
        assertNull(older.noWayText)

        val provider = ProviderInfo("Sign in with Acme", false, "https://chat.example.com/api/auth/oidc/start")
        val both = AppModel.summaryOf(info().copy(provider = provider, providerSupport = true))
        assertTrue(both.passwordSignIn)
        assertEquals("Sign in with Acme", both.browserLabel)

        val only = AppModel.summaryOf(info().copy(passwordSignIn = false, provider = provider))
        assertFalse(only.passwordSignIn)
        assertFalse(only.canRegister)
        assertNull(only.noWayText)

        val none = AppModel.summaryOf(info().copy(passwordSignIn = false, provider = provider, appBrowserSignIn = false))
        assertTrue(none.noWayText!!.startsWith("Password sign-in is turned off"))
    }

    private fun info() = ServerInfo(
        url = "https://chat.example.com",
        name = "Example",
        maxFileBytes = null,
        attachmentTypeCaps = null,
        maxMessageLength = 4000u,
        passwordReset = true,
        registration = RegistrationMode.OPEN,
        browserSignIn = false,
        appBrowserSignIn = true,
        gifSearch = false,
        needsSetup = false,
    )

    @Test
    fun aClosedServerNeverRegisters() {
        backend.mode = RegistrationMode.CLOSED
        store.openRegister(server)
        assertEquals(Registration.Closed, store.register.value!!.registration)
        store.submitRegister()
        assertTrue(backend.registered.isEmpty())
        store.backToSignIn()
        assertEquals(Route.SignIn, navigator.top)
        assertNull(store.register.value)
    }

    @Test
    fun forgotTakesAnEmailFromSignInAndSends() {
        store.openForgot(server, "alexk")
        assertEquals("", store.forgot.value!!.email)
        store.openForgot(server, " alex@example.com ")
        assertEquals("alex@example.com", store.forgot.value!!.email)

        backend.forgotFailure = CoreException.Unavailable("password reset")
        store.sendReset()
        assertEquals(ForgotText.FAILED, store.forgot.value!!.error)
        backend.forgotFailure = null
        store.onForgotEmailChange("alex@example.com")
        assertNull(store.forgot.value!!.error)
        store.sendReset()
        assertEquals(listOf("alex@example.com"), backend.mailed)
        assertTrue(store.forgot.value!!.sent)
    }

    @Test
    fun aPastedLinkOpensResetOnlyForThisServer() {
        store.openForgot(server, "")
        store.haveLink()
        assertTrue(store.forgot.value!!.pasting)

        for ((input, error) in listOf(
            "junk" to ForgotText.NOT_A_LINK,
            "nowhere" to ForgotText.NO_SERVER,
            "other:x" to "for other.example, not chat.example.com",
        )) {
            store.onResetLinkChange(input)
            store.openResetLink()
            assertEquals(error, store.forgot.value!!.linkError)
            assertEquals(Route.ForgotPassword, navigator.top)
        }
        store.onResetLinkChange("tok:abc")
        assertNull("typing clears the error", store.forgot.value!!.linkError)
        store.openResetLink()
        assertEquals(Route.ResetPassword, navigator.top)
        assertEquals("on https://chat.example.com", store.reset.value!!.target)
        assertEquals("the used link isn't kept", "", store.forgot.value!!.resetLink)

        // Back off Reset drops its token: nothing can be sent with it after.
        navigator.pop()
        assertNull(store.reset.value)
        store.onResetPasswordChange("long-enough")
        store.onResetConfirmChange("long-enough")
        store.submitReset()
        assertTrue(backend.resets.isEmpty())
    }

    /**
     * A reset link opens its screen while the store, on another thread, is still dropping what was
     * there before: the drop never takes the new one's token.
     */
    @Test
    fun aResetOpenedWhileTheLastOneIsDroppedKeepsItsToken() {
        val scope = CoroutineScope(Dispatchers.Default)
        val threaded = AuthStore(backend, scope, navigator, Rules, backend.view)
        try {
            repeat(20_000) { round ->
                threaded.openResetFromLink(server, "tok:$round")
                threaded.onResetPasswordChange("long-enough")
                threaded.onResetConfirmChange("long-enough")
                assertTrue("round $round can be sent", threaded.reset.value?.canSubmit == true)
            }
        } finally {
            scope.coroutineContext[kotlinx.coroutines.Job]?.cancel()
        }
    }

    /** Core's rule over the library: an emoji passphrase of 70 characters is 140 UTF-16 units. */
    @Test
    fun theResetButtonCountsCharactersAsTheServerDoes() {
        org.junit.Assume.assumeTrue("android.sh passes the host library", System.getProperty("jna.library.path") != null)
        val core = AuthStore(backend, CoroutineScope(Dispatchers.Unconfined), navigator)
        core.openForgot(server, "")
        core.onResetLinkChange("aB3x9Q2w")
        core.openResetLink()
        val passphrase = "\uD83D\uDD11".repeat(70)
        assertEquals(140, passphrase.length)
        core.onResetPasswordChange(passphrase)
        core.onResetConfirmChange(passphrase)
        assertNull(core.reset.value!!.passwordError)
        assertTrue(core.reset.value!!.canSubmit)
        core.submitReset()
        assertEquals(listOf("aB3x9Q2w" to passphrase), backend.resets)
    }

    @Test
    fun resetChecksTheFieldsRedeemsTheTokenAndOffersANewLink() {
        store.openForgot(server, "")
        store.onResetLinkChange("tok:abc")
        store.openResetLink()

        store.onResetPasswordChange("short")
        assertEquals(RESET_TOO_SHORT, store.reset.value!!.passwordError)
        assertFalse(store.reset.value!!.canSubmit)
        store.onResetPasswordChange("long-enough")
        store.onResetConfirmChange("long-enougH")
        assertEquals(RESET_MISMATCH, store.reset.value!!.confirmError)
        store.submitReset()
        assertTrue("nothing sent while the rules fail", backend.resets.isEmpty())

        backend.resetFailure = CoreException.Failed("Invalid or expired reset token")
        store.onResetConfirmChange("long-enough")
        assertTrue(store.reset.value!!.canSubmit)
        store.submitReset()
        assertEquals("Invalid or expired reset token", store.reset.value!!.error)

        store.requestNewLink()
        assertEquals(Route.ForgotPassword, navigator.top)
        assertNull(store.reset.value)
        val forgot = store.forgot.value!!
        assertFalse(forgot.sent || forgot.pasting)
        assertEquals("", forgot.resetLink)

        backend.resetFailure = CoreException.Unavailable("password reset")
        store.onResetLinkChange("tok:def")
        store.openResetLink()
        store.onResetPasswordChange("long-enough")
        store.onResetConfirmChange("long-enough")
        store.submitReset()
        assertEquals(ResetText.FAILED, store.reset.value!!.error)

        backend.resetFailure = null
        store.submitReset()
        assertEquals(listOf("def" to "long-enough"), backend.resets)
        val done = store.reset.value!!
        assertTrue(done.done)
        assertEquals("", done.password)
        store.submitReset()
        assertEquals("a done reset never runs twice", 1, backend.resets.size)

        store.backToSignIn()
        assertEquals(Route.SignIn, navigator.top)
        assertNull(store.forgot.value)
        assertNull(store.reset.value)
    }

    // ----- sign in with browser -----------------------------------------------------------------

    @Test
    fun browserSignInOpensThePageOnceCoreWaitsAndFollowsCoresAttempt() {
        val opened = mutableListOf<String>()
        assertEquals(BrowserSignIn.Idle, store.browser.value)
        store.startBrowserSignIn { opened += it }
        assertEquals(BrowserSignIn.Waiting, store.browser.value)
        assertEquals(listOf("https://chat.example.com/#/desktop-login?challenge=c&state=s&return=android"), opened)

        // The browser came back: core redeems (Redeeming), then the attempt is over.
        store.finishBrowserSignIn("app.semaphorechat.android://sign-in?code=c&state=s")
        assertEquals(listOf("app.semaphorechat.android://sign-in?code=c&state=s"), backend.finished)
        backend.view.value = BrowserSignInView.Redeeming
        assertEquals(BrowserSignIn.Redeeming, store.browser.value)
        store.startBrowserSignIn { opened += it }
        assertEquals("no new attempt while one is redeeming", 1, opened.size)
        backend.view.value = BrowserSignInView.Idle
        assertEquals(BrowserSignIn.Idle, store.browser.value)
    }

    @Test
    fun browserSignInFailuresSayWhyInTheirOwnWords() {
        val cases = listOf(
            BrowserSignInFailure.Denied to BrowserSignIn.Failed(BrowserSignInText.DENIED, cancelled = true),
            BrowserSignInFailure.TimedOut to BrowserSignIn.Failed(BrowserSignInText.TIMED_OUT),
            BrowserSignInFailure.Refused(ErrorView("UNAUTHENTICATED", "Invalid or expired sign-in code", false, null)) to
                BrowserSignIn.Failed("Invalid or expired sign-in code"),
            BrowserSignInFailure.ListenFailed("x") to BrowserSignIn.Failed(BrowserSignInText.FAILED),
            BrowserSignInFailure.NotOffered to BrowserSignIn.Failed(BrowserSignInText.NOT_OFFERED),
        )
        for ((reason, shown) in cases) {
            backend.view.value = BrowserSignInView.Failed(reason)
            assertEquals(shown, store.browser.value)
        }
    }

    @Test
    fun aRefusedStartSaysCoresReasonOrTheCallsWords() {
        val opened = mutableListOf<String>()
        backend.startFailure = CoreException.Failed("this server doesn't offer sign in with browser")
        backend.startsAs = BrowserSignInView.Failed(BrowserSignInFailure.NotOffered)
        backend.view.value = BrowserSignInView.Failed(BrowserSignInFailure.NotOffered)
        store.startBrowserSignIn { opened += it }
        assertEquals(BrowserSignIn.Failed(BrowserSignInText.NOT_OFFERED), store.browser.value)

        backend.view.value = BrowserSignInView.Idle
        backend.startFailure = CoreException.Failed("already signed in")
        store.startBrowserSignIn { opened += it }
        assertEquals(BrowserSignIn.Failed("already signed in"), store.browser.value)
        assertTrue("nothing opened", opened.isEmpty())
    }

    @Test
    fun aCancelWhileThePageIsAskedForOpensNothingAndAnOlderAnswerChangesNothing() {
        val opened = mutableListOf<String>()
        backend.held = kotlinx.coroutines.CompletableDeferred()
        store.startBrowserSignIn { opened += it }
        assertEquals(BrowserSignIn.Opening, store.browser.value)
        // Core's view changing meanwhile doesn't replace Opening.
        backend.view.value = BrowserSignInView.Idle
        assertEquals(BrowserSignIn.Opening, store.browser.value)
        store.cancelBrowserSignIn()
        assertEquals(1, backend.cancels)
        assertEquals(BrowserSignIn.Idle, store.browser.value)

        // The cancelled tap's answer arrives late: no tab, and the state is core's.
        backend.startsAs = BrowserSignInView.Idle
        backend.held!!.complete(Unit)
        assertTrue(opened.isEmpty())
        assertEquals(BrowserSignIn.Idle, store.browser.value)
    }

    @Test
    fun aCodeNoAttemptTakesSaysTheSignInExpiredAndNothingElseDoes() {
        backend.takes = false
        // Another attempt waits: a stale code leaves it waiting.
        backend.view.value = BrowserSignInView.Waiting(2uL)
        store.finishBrowserSignIn("app.semaphorechat.android://sign-in?code=c&state=old")
        assertEquals(BrowserSignIn.Waiting, store.browser.value)

        // Nothing waits (the app was closed while the browser was open): the code expired.
        backend.view.value = BrowserSignInView.Idle
        store.finishBrowserSignIn("app.semaphorechat.android://sign-in?error=access_denied&state=old")
        assertEquals("a Cancel with nothing waiting says nothing", BrowserSignIn.Idle, store.browser.value)
        store.finishBrowserSignIn("app.semaphorechat.android://sign-in?code=c&state=old")
        assertEquals(BrowserSignIn.Failed(BrowserSignInText.EXPIRED), store.browser.value)

        // Trying again replaces it.
        backend.takes = true
        val opened = mutableListOf<String>()
        store.startBrowserSignIn { opened += it }
        assertEquals(BrowserSignIn.Waiting, store.browser.value)
        assertEquals(1, opened.size)
    }

    @Test
    fun anExpiredSignInFromBeforeTheSessionStaysUntilCoreMoves() {
        store.browserSignInExpired()
        assertEquals(BrowserSignIn.Failed(BrowserSignInText.EXPIRED), store.browser.value)
        // Core's view repeating what it was changes nothing; a new state replaces the message.
        backend.view.value = BrowserSignInView.Idle
        assertEquals(BrowserSignIn.Failed(BrowserSignInText.EXPIRED), store.browser.value)
        backend.view.value = BrowserSignInView.Failed(BrowserSignInFailure.TimedOut)
        assertEquals(BrowserSignIn.Failed(BrowserSignInText.TIMED_OUT), store.browser.value)
    }

    @Test
    fun onlyAWellFormedLinkWithACodeCountsAsACode() {
        assertTrue(isBrowserSignInCode("app.semaphorechat.android://sign-in?code=c&state=s"))
        assertTrue(isBrowserSignInCode("APP.semaphorechat.android://sign-in?state=s&code=c"))
        assertFalse(isBrowserSignInCode("app.semaphorechat.android://sign-in?error=access_denied&state=s"))
        assertFalse(isBrowserSignInCode("app.semaphorechat.android://sign-in?code=&state=s"))
        assertFalse(isBrowserSignInCode("semaphore://sign-in?code=c&state=s"))
        assertFalse(isBrowserSignInCode("app.semaphorechat.android://join?code=c"))
    }

    @Test
    fun aRefusedStartReadsCoreNowNotCoreStoresLaggingCopy() {
        // CoreStore still shows an earlier attempt's timeout; core has moved on.
        backend.view.value = BrowserSignInView.Failed(BrowserSignInFailure.TimedOut)
        backend.current = BrowserSignInView.Idle
        backend.startFailure = CoreException.Failed("already signed in")
        store.startBrowserSignIn {}
        assertEquals(BrowserSignIn.Failed("already signed in"), store.browser.value)

        // CoreStore hasn't seen it yet, but core says the server doesn't offer it.
        backend.view.value = BrowserSignInView.Idle
        backend.current = BrowserSignInView.Failed(BrowserSignInFailure.NotOffered)
        backend.startFailure = CoreException.Failed("this server doesn't offer sign in with browser")
        store.startBrowserSignIn {}
        assertEquals(BrowserSignIn.Failed(BrowserSignInText.NOT_OFFERED), store.browser.value)
    }

    @Test
    fun aTabThatCannotOpenStopsTheAttemptAndSaysSo() {
        store.startBrowserSignIn {}
        assertEquals(BrowserSignIn.Waiting, store.browser.value)
        store.browserTabFailed()
        assertEquals(1, backend.cancels)
        // Core going idle after the cancel keeps the note; a new attempt replaces it.
        assertEquals(BrowserSignIn.Failed(BrowserSignInText.NO_BROWSER), store.browser.value)
        store.startBrowserSignIn {}
        assertEquals(BrowserSignIn.Waiting, store.browser.value)
    }

    @Test
    fun theExpiredNoteIsForTheSignedOutScreensOnly() {
        // A link that arrives while signed in says nothing, now or later.
        backend.signed = true
        backend.takes = false
        store.finishBrowserSignIn("app.semaphorechat.android://sign-in?code=c&state=old")
        store.browserSignInExpired()
        assertEquals(BrowserSignIn.Idle, store.browser.value)

        // Signed out it shows, until sign-in, sign-out or another server clears it.
        backend.signed = false
        store.browserSignInExpired()
        assertEquals(BrowserSignIn.Failed(BrowserSignInText.EXPIRED), store.browser.value)
        store.clearBrowserNote()
        assertEquals(BrowserSignIn.Idle, store.browser.value)

        // Core's own failure is not a note: clearing leaves it.
        backend.view.value = BrowserSignInView.Failed(BrowserSignInFailure.TimedOut)
        store.clearBrowserNote()
        assertEquals(BrowserSignIn.Failed(BrowserSignInText.TIMED_OUT), store.browser.value)
    }
}
