// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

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
}
