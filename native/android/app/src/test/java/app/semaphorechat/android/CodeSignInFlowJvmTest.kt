// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.screens.CodeSignInScreenState
import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.Route
import kotlinx.coroutines.runBlocking
import uniffi.semaphore.Conversation
import java.io.File
import java.net.HttpURLConnection
import java.net.URI
import java.net.URLEncoder
import java.nio.file.Files
import java.util.concurrent.ConcurrentHashMap
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assume.assumeTrue
import org.junit.Test
import uniffi.semaphore.WallClock
import uniffi.semaphore_mobile.MobileConfig
import uniffi.semaphore_mobile.MobileHost
import uniffi.semaphore_mobile.SecretStore
import uniffi.semaphore_mobile.start

/**
 * Signing in with a code (AppModel and CodeSignInStore over the generated bindings and a host
 * build of libsemaphore_mobile.so) against semaphore-fake-server, which the test also drives as
 * the signed-in computer that shows the code. native/scripts/android.sh passes the fake server.
 */
class CodeSignInFlowJvmTest {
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

    private class Device(val dir: File = Files.createTempDirectory("semaphore-code").toFile()) {
        val secrets = MemorySecrets()
    }

    private fun launch(device: Device, last: MemoryLastCommunity = MemoryLastCommunity()): Run {
        val pipe = EventPipe()
        val host = runBlocking {
            start(
                MobileConfig(device.dir.path, "Semaphore-Android/0.0.0 (JVM test)", "JVM code test", "0.0.0"),
                device.secrets,
                Clock,
                pipe,
                null,
            )
        }
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
        val store = CoreStore(host.core(), scope, pipe.events)
        return Run(host, AppModel(host.core(), store, scope, last, host.lastServer()), scope, pipe)
    }

    private val timeoutMs: Long = if (System.getenv("CI") == "true") 60_000 else 20_000

    private fun until(what: String, condition: () -> Boolean) {
        val deadline = System.nanoTime() + timeoutMs * 1_000_000
        while (!condition()) {
            check(System.nanoTime() < deadline) { "timed out waiting for $what" }
            Thread.sleep(10)
        }
    }

    private fun request(method: String, path: String, body: String? = null, token: String? = null): String {
        val connection = URI("$server$path").toURL().openConnection() as HttpURLConnection
        connection.connectTimeout = 10_000
        connection.readTimeout = 10_000
        connection.requestMethod = method
        token?.let { connection.setRequestProperty("Authorization", "Bearer $it") }
        if (body != null) {
            connection.doOutput = true
            connection.setRequestProperty("Content-Type", "application/json")
            connection.outputStream.use { it.write(body.toByteArray()) }
        }
        check(connection.responseCode in 200..299) { "$method $path: ${connection.responseCode}" }
        return connection.inputStream.use { it.readBytes().toString(Charsets.UTF_8) }.also { connection.disconnect() }
    }

    private fun field(json: String, name: String): String =
        requireNotNull(Regex("\"$name\":\\s*\"([^\"]*)\"").find(json)) { "no $name in the answer" }.groupValues[1]

    /** The signed-in device: its own session, and the code it shows. */
    private inner class Computer {
        private val token = field(request("POST", "/api/auth/login", """{"username":"me","password":"pw"}"""), "accessToken")
        private val code = request("POST", "/api/auth/device-link", """{"password":"pw"}""", token)
        private val id = field(code, "id")
        val letters = field(code, "userCode")
        private val secret = field(code, "secret")

        val link = "$SIGN_IN_LINK?server=${URLEncoder.encode(server!!, "UTF-8")}&v=1&s=$secret"

        fun status(): String = request("GET", "/api/auth/device-link/$id", token = token)
        fun approve() = request("POST", "/api/auth/device-link/$id/approve", "{}", token)
        fun refuse() = request("DELETE", "/api/auth/device-link/$id", token = token)
    }

    private fun toSignIn(model: AppModel) {
        model.onUrlChange(server!!)
        model.connect()
        until("the probe") { !model.connect.value.probing }
        model.continueInsecure()
        assertEquals(Route.SignIn, model.navigator.top)
    }

    private fun Run.screen() = model.codeSignIn.state.value

    private fun Run.typeCode(letters: String) {
        model.codeSignIn.openTyping()
        model.codeSignIn.onLettersChange(letters.lowercase())
        model.codeSignIn.submit()
    }

    private fun Run.waiting(): CodeSignInScreenState.Waiting {
        until("the digits") { screen() is CodeSignInScreenState.Waiting }
        return screen() as CodeSignInScreenState.Waiting
    }

    private fun Run.signedIn() = until("the Lounge") { model.navigator.top is Route.Community }

    @Test
    fun aTypedCodeSignsInAndTheSessionIsKept() {
        assumeTrue("android.sh passes the fake server", server != null)
        val device = Device()
        val run = launch(device)
        try {
            toSignIn(run.model)
            assertEquals("Type the code", run.model.signIn.value!!.server.codeLabel)
            val computer = Computer()
            run.typeCode(computer.letters)
            val waiting = run.waiting()
            assertEquals(field(computer.status(), "digits"), waiting.digits.text.filter(Char::isDigit))

            // Away and back: nothing is asked while away, and the attempt is kept.
            run.model.appBackgrounded()
            computer.approve()
            Thread.sleep(4_000)
            assertEquals(waiting, run.screen())
            run.model.appForegrounded()

            run.signedIn()
            assertEquals(server, run.model.server)
            until("the welcome") { run.model.welcome.value != null }
            assertEquals(true, run.model.welcome.value!!.startsWith("Signed in as "))
            assertNull(run.screen())
        } finally {
            run.close()
        }
        val again = launch(device)
        try {
            again.signedIn()
            // Twice over a session: said, and nothing else happens.
            val computer = Computer()
            again.model.openSignInLink(computer.link)
            assertEquals("You're already signed in", again.model.linkNotice.value)
            assertNull(again.screen())
        } finally {
            again.close()
        }
    }

    @Test
    fun aLinkThatArrivesWhileTheSessionIsRestoredIsAnsweredOnceItIs() {
        assumeTrue("android.sh passes the fake server", server != null)
        val device = Device()
        val run = launch(device)
        try {
            toSignIn(run.model)
            val computer = Computer()
            run.typeCode(computer.letters)
            run.waiting()
            computer.approve()
            run.signedIn()
        } finally {
            run.close()
        }
        val link = Computer().link
        val again = launch(device)
        try {
            again.model.openSignInLink(link)
            again.signedIn()
            until("the refusal") { again.model.linkNotice.value != null }
            assertEquals("You're already signed in", again.model.linkNotice.value)
            assertNull(again.screen())
        } finally {
            again.close()
        }
    }

    @Test
    fun aLinkFromOutsideAsksFirstIsAnsweredOnceAndCanBeRefused() {
        assumeTrue("android.sh passes the fake server", server != null)
        val run = launch(Device())
        try {
            val computer = Computer()
            assertEquals(Route.Connect, run.model.navigator.top)
            run.model.openSignInLink(computer.link)
            val question = run.screen() as CodeSignInScreenState.Question
            assertEquals("Sign in to $server?", question.title)
            assertEquals(true, question.insecure)
            assertEquals("waiting", field(computer.status(), "status"))
            // The same link again: still the one question.
            run.model.openSignInLink(computer.link)
            assertEquals(question, run.screen())

            run.model.codeSignIn.confirm()
            val waiting = run.waiting()
            run.model.openSignInLink(Computer().link)
            assertEquals("a second link leaves the attempt alone", waiting, run.screen())

            computer.refuse()
            until("the refusal") { run.screen() is CodeSignInScreenState.Failed }
            val failed = run.screen() as CodeSignInScreenState.Failed
            assertEquals("The sign-in was refused on your computer.", failed.title)
            assertNull("nothing to type again after a link", failed.retry)
            assertEquals("Use a password", failed.password)

            // Its server's sign-in, past the plain-http warning.
            run.model.codeSignIn.usePassword()
            assertNull(run.screen())
            until("the probe") { run.model.connect.value.insecure != null }
        } finally {
            run.close()
        }
    }

    /** The ids of `me`'s communities, as a password sign-in lists them. */
    private fun communityIds(): List<String> {
        val run = launch(Device())
        try {
            runBlocking { run.host.core().signIn(server!!, "me", "pw") }
            fun listed() = (run.model.store.communities.value as? Load.Ready)?.value.orEmpty()
            until("the communities") { listed().isNotEmpty() }
            return listed().map { it.id }
        } finally {
            run.close()
        }
    }

    /**
     * A link approved through to signed in: the session, a message link and the remembered
     * community are the link's server's, whatever screen was underneath ([under] sets one up).
     */
    private fun aLinkSignsInToItsOwnServer(under: (AppModel) -> Unit) {
        assumeTrue("android.sh passes the fake server", server != null)
        val last = MemoryLastCommunity()
        val computer = Computer()
        val remembered = communityIds().also { assertEquals(true, it.size > 1) }.last()
        last.values[server!!] = remembered
        val run = launch(Device(), last)
        try {
            under(run.model)
            run.model.openSignInLink(computer.link)
            run.model.codeSignIn.confirm()
            run.waiting()
            computer.approve()
            run.signedIn()
            until("a community") { (run.model.navigator.top as? Route.Community)?.id != null }
            assertEquals(server, run.model.server)
            assertEquals(remembered, (run.model.navigator.top as Route.Community).id)
            val message = run.model.messageLink(Conversation.Channel("c"), remembered, "m")!!
            assertEquals(message, true, message.startsWith("$server/"))
            run.model.openCommunity(remembered)
            assertEquals(setOf(server), last.values.keys)
        } finally {
            run.close()
        }
    }

    @Test
    fun aLinkWithNothingUnderneathSignsInToItsOwnServer() = aLinkSignsInToItsOwnServer {}

    @Test
    fun aLinkOverAnotherServersSignInSignsInToItsOwnServer() = aLinkSignsInToItsOwnServer { model ->
        // The same fake server under another name: another server to the app.
        val other = server!!.replace("127.0.0.1", "localhost")
        assertEquals(false, other == server)
        model.onUrlChange(other)
        model.connect()
        until("the probe") { !model.connect.value.probing }
        model.continueInsecure()
        assertEquals(other, model.signIn.value!!.server.url)
    }

    @Test
    fun aPasswordAfterALinkLandsOnSignInWhenItsSignInWasLeft() {
        assumeTrue("android.sh passes the fake server", server != null)
        val run = launch(Device())
        try {
            toSignIn(run.model)
            run.model.changeServer()
            assertEquals(Route.Connect, run.model.navigator.top)
            // Another address half typed: nothing of the first server's connect screen is left.
            run.model.onUrlChange("chat.example.org")
            val computer = Computer()
            run.model.openSignInLink(computer.link)
            run.model.codeSignIn.confirm()
            run.waiting()
            computer.refuse()
            until("the refusal") { run.screen() is CodeSignInScreenState.Failed }
            run.model.codeSignIn.usePassword()
            until("the probe") { run.model.connect.value.insecure != null || run.model.navigator.top == Route.SignIn }
            run.model.continueInsecure()
            assertEquals(Route.SignIn, run.model.navigator.top)
        } finally {
            run.close()
        }
    }

    @Test
    fun cancelEndsTheAttemptAndAUsedCodeCanBeTypedAgain() {
        assumeTrue("android.sh passes the fake server", server != null)
        val run = launch(Device())
        try {
            toSignIn(run.model)
            val computer = Computer()
            run.typeCode(computer.letters)
            run.waiting()
            run.model.codeSignIn.cancel()
            assertNull(run.screen())
            assertEquals(Route.SignIn, run.model.navigator.top)

            run.typeCode(computer.letters)
            until("the used code") { run.screen() is CodeSignInScreenState.Failed }
            assertEquals("Type the code", (run.screen() as CodeSignInScreenState.Failed).retry)
            run.model.codeSignIn.retry()
            assertEquals("", (run.screen() as CodeSignInScreenState.Typing).letters.text)
        } finally {
            run.close()
        }
    }

    @Test
    fun aServerWithItSwitchedOffIsNotOfferedIt() {
        assumeTrue("android.sh passes the fake server", server != null)
        request("POST", "/__control/public_settings", """{"deviceLinkSignIn":false}""")
        val run = launch(Device())
        try {
            toSignIn(run.model)
            assertNull(run.model.signIn.value!!.server.codeLabel)
        } finally {
            run.close()
            request("POST", "/__control/public_settings", """{"deviceLinkSignIn":true}""")
        }
        assertNotNull(server)
    }
}
