// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.screens.BrowserSignIn
import app.semaphorechat.android.screens.BrowserSignInText
import app.semaphorechat.android.screens.ForgotText
import app.semaphorechat.android.screens.RegisterField
import app.semaphorechat.android.screens.Registration
import app.semaphorechat.android.screens.Route
import java.io.File
import java.net.HttpURLConnection
import java.net.URI
import java.nio.file.Files
import java.util.UUID
import java.util.concurrent.ConcurrentHashMap
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import uniffi.semaphore.WallClock
import uniffi.semaphore_mobile.MobileConfig
import uniffi.semaphore_mobile.MobileHost
import uniffi.semaphore_mobile.SecretStore
import uniffi.semaphore_mobile.start

/**
 * The account screens' flow (AppModel and AuthStore over the generated bindings and a host build
 * of libsemaphore_mobile.so) against semaphore-fake-server: create an account on the invite-only
 * server (field errors, a refused code, then a good one, which signs in), then, on a fresh
 * install, forget that account's password, paste the mail's link (another server's first) and
 * set a new one, and sign in with it. A new account each run, so the shared "me" keeps its
 * password for the other flow tests. native/scripts/android.sh passes the fake server.
 */
class AuthFlowJvmTest {
    private val server: String? = System.getProperty("semaphore.fakeServer")

    private class MemorySecrets : SecretStore {
        val values = ConcurrentHashMap<String, String>()
        override fun load(key: String): String? = values[key]
        override fun save(key: String, value: String) {
            values[key] = value
        }
        override fun delete(key: String) {
            values.remove(key)
        }
    }

    private class MemoryLastCommunity : LastCommunity {
        val values = ConcurrentHashMap<String, String>()
        override fun get(server: String): String? = values[server]
        override fun set(server: String, communityId: String) {
            values[server] = communityId
        }
    }

    private object Clock : WallClock {
        override fun nowMs(): ULong = System.currentTimeMillis().toULong()
    }

    private class Run(val host: MobileHost, val model: AppModel, val scope: CoroutineScope, val pipe: EventPipe) {
        fun close() {
            pipe.close()
            scope.cancel()
            host.shutdown()
        }
    }

    private fun launch(dir: File): Run {
        val pipe = EventPipe()
        val host = runBlocking {
            start(
                MobileConfig(dir.path, "Semaphore-Android/0.0.0 (JVM test)", "JVM auth test", "0.0.0"),
                MemorySecrets(),
                Clock,
                pipe,
                null,
            )
        }
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
        val store = CoreStore(host.core(), scope, pipe.events)
        return Run(host, AppModel(host.core(), store, scope, MemoryLastCommunity(), host.lastServer()), scope, pipe)
    }

    private val flowTimeoutMs: Long = if (System.getenv("CI") == "true") 60_000 else 15_000

    private fun until(what: String, condition: () -> Boolean) {
        val deadline = System.nanoTime() + flowTimeoutMs * 1_000_000
        while (!condition()) {
            check(System.nanoTime() < deadline) { "timed out waiting for $what" }
            Thread.sleep(10)
        }
    }

    private fun control(name: String, body: String) {
        val connection = URI("$server/__control/$name").toURL().openConnection() as HttpURLConnection
        connection.requestMethod = "POST"
        connection.doOutput = true
        connection.setRequestProperty("Content-Type", "application/json")
        connection.outputStream.use { it.write(body.toByteArray()) }
        assertEquals(200, connection.responseCode)
        connection.disconnect()
    }

    /** A control's JSON answer, as text. */
    private fun controlAnswer(name: String, body: String): String {
        val connection = URI("$server/__control/$name").toURL().openConnection() as HttpURLConnection
        connection.requestMethod = "POST"
        connection.doOutput = true
        connection.setRequestProperty("Content-Type", "application/json")
        connection.outputStream.use { it.write(body.toByteArray()) }
        assertEquals(200, connection.responseCode)
        return connection.inputStream.use { it.readBytes().toString(Charsets.UTF_8) }.also { connection.disconnect() }
    }

    private fun param(query: String, name: String): String =
        query.split('&').first { it.startsWith("$name=") }.substringAfter('=')

    /** Connect to the fake server (plain http: past the warning) and land on sign-in. */
    private fun toSignIn(model: AppModel, url: String) {
        model.onUrlChange(url)
        model.connect()
        until("the probe") { !model.connect.value.probing }
        assertNotNull(model.connect.value.insecure)
        model.continueInsecure()
        assertEquals(Route.SignIn, model.navigator.top)
    }

    @Test
    fun aFailedSignInUsesCoresWordsNeverTheServers() {
        assumeTrue("android.sh passes the fake server", server != null)
        val url = server!!
        val run = launch(Files.createTempDirectory("semaphore-auth-wrong").toFile())
        try {
            val model = run.model
            toSignIn(model, url)
            model.onUsernameChange("me")
            model.onPasswordChange("wrong")
            model.signIn()
            until("the wrong-password refusal") { model.signIn.value?.error != null }
            assertEquals("Wrong username or password.", model.signIn.value?.error)
            assertEquals(Route.SignIn, model.navigator.top)

            control("fail_route", """{"operationId":"AuthController_login","status":401,"code":"ACCOUNT_BANNED"}""")
            model.onPasswordChange("pw")
            model.signIn()
            until("the ban refusal") { model.signIn.value?.error == "This account is banned from this server." }
            assertEquals(Route.SignIn, model.navigator.top)
        } finally {
            run.close()
        }
    }

    @Test
    fun registerWithAnInviteThenResetThePasswordFromAPastedLink() {
        assumeTrue("android.sh passes the fake server", server != null)
        val url = server!!
        val suffix = UUID.randomUUID().toString().take(8)
        val username = "new-$suffix"
        val email = "new-$suffix@example.com"
        val code = "JOIN$suffix"
        control("public_settings", """{"registrationMode":"INVITE_ONLY"}""")
        control("seed_invite", """{"code":"$code"}""")

        val joining = launch(Files.createTempDirectory("semaphore-auth").toFile())
        try {
            val model = joining.model
            toSignIn(model, url)
            model.openRegister()
            assertEquals(Route.Register, model.navigator.top)
            val auth = model.auth
            assertEquals(Registration.InviteOnly, auth.register.value!!.registration)

            // Core's rules first, in the server's words, and only once Register was pressed.
            auth.onUsernameChange("x")
            assertTrue(auth.register.value!!.fieldErrors.isEmpty())
            auth.submitRegister()
            val errors = auth.register.value!!.fieldErrors
            assertEquals("Username must be at least 2 characters", errors[RegisterField.Username])
            assertEquals("Password must be at least 8 characters", errors[RegisterField.Password])
            assertEquals("An invite code is required", errors[RegisterField.InviteCode])
            auth.onUsernameChange(username)
            auth.onEmailChange(email)
            auth.onRegisterPasswordChange("first-password")
            auth.onInviteCodeChange("NOPE$suffix")
            assertTrue(auth.register.value!!.fieldErrors.isEmpty())

            // A code the server doesn't know is its refusal; the good one signs in.
            auth.submitRegister()
            until("the refusal") { auth.register.value?.error != null }
            assertEquals(Route.Register, model.navigator.top)
            assertEquals("", auth.register.value!!.password)
            auth.onRegisterPasswordChange("first-password")
            auth.onInviteCodeChange(code)
            auth.submitRegister()
            until("the Lounge") { model.navigator.top is Route.Community }
            assertEquals(null, auth.register.value)
        } finally {
            joining.close()
        }

        val token = "tok-$suffix"
        val resetting = launch(Files.createTempDirectory("semaphore-auth").toFile())
        try {
            val model = resetting.model
            toSignIn(model, url)
            model.onUsernameChange(email)
            model.openForgot()
            assertEquals(Route.ForgotPassword, model.navigator.top)
            val auth = model.auth
            assertEquals("the email typed at sign-in comes along", email, auth.forgot.value!!.email)
            auth.sendReset()
            until("the mail") { auth.forgot.value?.sent == true }
            control("reset_token", """{"token":"$token","email":"$email"}""")

            // Another server's link never sends its token here; junk isn't a link.
            auth.onResetLinkChange("https://elsewhere.example/reset-password?token=$token")
            auth.openResetLink()
            assertTrue(auth.forgot.value!!.linkError!!.startsWith("This reset link is for elsewhere.example"))
            auth.onResetLinkChange("not a link")
            auth.openResetLink()
            assertEquals(ForgotText.NOT_A_LINK, auth.forgot.value!!.linkError)
            auth.onResetLinkChange("$url/reset-password?token=$token")
            auth.openResetLink()
            assertEquals(Route.ResetPassword, model.navigator.top)

            auth.onResetPasswordChange("short")
            assertEquals(RESET_TOO_SHORT, auth.reset.value!!.passwordError)
            auth.onResetPasswordChange("second-password")
            auth.onResetConfirmChange("second-passwore")
            assertEquals(RESET_MISMATCH, auth.reset.value!!.confirmError)
            auth.onResetConfirmChange("second-password")
            assertTrue(auth.reset.value!!.canSubmit)
            auth.submitReset()
            until("the reset") { auth.reset.value?.done == true }

            model.backToSignIn()
            assertEquals(Route.SignIn, model.navigator.top)
            model.onUsernameChange(username)
            model.onPasswordChange("second-password")
            model.signIn()
            until("the Lounge") { model.navigator.top is Route.Community }
        } finally {
            resetting.close()
        }
    }

    /**
     * Sign in with browser over the real core: the page core hands out asks the web page for the
     * Android app; a link with another attempt's state does nothing; Cancel on the page comes back
     * as cancelled; a new attempt, approved on the server (the fake server plays the browser's
     * approval), comes back with its code and signs in.
     */
    @Test
    fun signInWithTheBrowserFinishesWithTheLinkTheBrowserSendsBack() {
        assumeTrue("android.sh passes the fake server", server != null)
        val url = server!!
        val run = launch(Files.createTempDirectory("semaphore-browser").toFile())
        try {
            val model = run.model
            toSignIn(model, url)
            assertTrue("the fake server offers it", model.signIn.value!!.server.browserSignIn)

            // A code with no attempt waiting (the app was closed while the browser was open).
            model.auth.finishBrowserSignIn("$BROWSER_SIGN_IN_LINK?code=c0deC0deC0deC0deC0deC0deC0deC0deC0deC0de_-x&state=gone")
            until("the expired note") { model.auth.browser.value is BrowserSignIn.Failed }
            assertEquals(BrowserSignIn.Failed(BrowserSignInText.EXPIRED), model.auth.browser.value)
            // Another server clears it.
            model.changeServer()
            assertEquals(BrowserSignIn.Idle, model.auth.browser.value)
            toSignIn(model, url)

            val opened = java.util.concurrent.atomic.AtomicReference<String?>(null)
            model.auth.startBrowserSignIn { opened.set(it) }
            until("core's answer") { model.auth.browser.value != BrowserSignIn.Opening }
            assertEquals(BrowserSignIn.Waiting, model.auth.browser.value)
            until("the page to open") { opened.get() != null }
            var page = opened.get()
            assertTrue(page!!, page!!.startsWith("${url.trimEnd('/')}/#/desktop-login?"))
            var query = page!!.substringAfter('?')
            assertEquals("android", param(query, "return"))

            // Another attempt's link changes nothing; the page's Cancel comes back as cancelled.
            val code43 = "c0deC0deC0deC0deC0deC0deC0deC0deC0deC0de_-x"
            assertFalse(runBlocking { run.host.core().finishBrowserSignIn("$BROWSER_SIGN_IN_LINK?code=$code43&state=nope") })
            assertEquals(BrowserSignIn.Waiting, model.auth.browser.value)
            model.auth.finishBrowserSignIn("$BROWSER_SIGN_IN_LINK?error=access_denied&state=${param(query, "state")}")
            until("the cancel") { model.auth.browser.value is BrowserSignIn.Failed }
            assertEquals(BrowserSignIn.Failed(BrowserSignInText.DENIED, cancelled = true), model.auth.browser.value)

            // Again, approved this time.
            opened.set(null)
            model.auth.startBrowserSignIn { opened.set(it) }
            until("the second page") { opened.get() != null }
            page = opened.get()
            query = page!!.substringAfter('?')
            val answer = controlAnswer("approve_desktop", """{"challenge":"${param(query, "challenge")}"}""")
            val code = Regex("\"code\":\"([A-Za-z0-9_-]{43})\"").find(answer)!!.groupValues[1]
            model.auth.finishBrowserSignIn("$BROWSER_SIGN_IN_LINK?code=$code&state=${param(query, "state")}")
            until("the Lounge after the browser's code") { model.navigator.top is Route.Community }
            // The session and the attempt are separate flows: the attempt's end can land just after.
            until("the attempt to be over") { model.auth.browser.value == BrowserSignIn.Idle }
            // Signed in: a late code is for nobody, and leaves no note for a later sign-out.
            model.auth.finishBrowserSignIn("$BROWSER_SIGN_IN_LINK?code=$code&state=${param(query, "state")}")
            model.auth.browserSignInExpired()
            assertEquals(BrowserSignIn.Idle, model.auth.browser.value)
        } finally {
            run.close()
        }
    }
}
