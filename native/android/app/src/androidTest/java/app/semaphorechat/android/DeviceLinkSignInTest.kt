// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTextInput
import androidx.lifecycle.Lifecycle
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import androidx.test.runner.lifecycle.ActivityLifecycleMonitorRegistry
import androidx.test.runner.lifecycle.Stage
import app.semaphorechat.android.kit.voice.PictureSize
import app.semaphorechat.android.kit.voice.VideoSurface
import com.google.zxing.BarcodeFormat
import com.google.zxing.qrcode.QRCodeWriter
import io.livekit.android.renderer.TextureViewRenderer
import kotlin.concurrent.thread
import app.semaphorechat.android.screens.CodeSignInText
import app.semaphorechat.android.screens.ConnectText
import app.semaphorechat.android.screens.Route
import app.semaphorechat.android.screens.SignInText
import java.io.File
import java.net.InetSocketAddress
import java.net.Socket
import java.net.URI
import java.net.URLEncoder
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assume.assumeTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/**
 * Signing in with a code on the emulator, against the fake server, which the test also drives as
 * the signed-in computer. Scanned: "Scan a code" on the first screen, over a fake camera whose
 * frames hold the computer's code, to the wait. Typed: "Type the code" on sign-in, the letters, the digits (kept over a
 * recreation and a trip away), approve, signed in. From outside: a real `VIEW` intent for
 * `app.semaphorechat.android://link?…` with the app closed, resolved by the manifest to
 * LinkSignInActivity, asks first and Back ends it.
 */
@OptIn(ExperimentalTestApi::class)
@RunWith(AndroidJUnit4::class)
class DeviceLinkSignInTest {
    @get:Rule
    val compose = deviceComposeRule()

    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val context = instrumentation.targetContext
    private val arguments = InstrumentationRegistry.getArguments()

    @Before
    fun initNativeLib() {
        NativeLib.init(context)
    }

    /** The permission prompt would cover the screens this drives: it counts as asked already. */
    @Before
    fun noNotificationPrompt() {
        context.getSharedPreferences(NotificationPermission.PREFS, android.content.Context.MODE_PRIVATE)
            .edit().putBoolean(NotificationPermission.ASKED, true).commit()
    }

    private fun server(): String {
        val value = arguments.getString("server")
        assumeTrue("native/scripts/android-device-test.sh passes -e server", value != null)
        return value!!
    }

    /** A request on a plain socket: the app's Java side may not speak cleartext HTTP. */
    private fun request(server: String, method: String, path: String, body: String = "", token: String? = null): String {
        val url = URI(server)
        val bytes = body.toByteArray()
        val auth = token?.let { "Authorization: Bearer $it\r\n" }.orEmpty()
        val head = "$method $path HTTP/1.1\r\nHost: ${url.host}\r\nContent-Type: application/json\r\n" +
            "${auth}Content-Length: ${bytes.size}\r\nConnection: close\r\n\r\n"
        val response = Socket().use {
            it.connect(InetSocketAddress(url.host, url.port), 10_000)
            it.soTimeout = 10_000
            it.getOutputStream().apply {
                write(head.toByteArray())
                write(bytes)
                flush()
            }
            it.getInputStream().readBytes().toString(Charsets.UTF_8)
        }
        check(response.substringBefore("\r\n").contains(" 2")) { "$method $path: ${response.take(300)}" }
        return response.substringAfter("\r\n\r\n")
    }

    private fun field(json: String, name: String): String =
        requireNotNull(Regex("\"$name\":\\s*\"([^\"]*)\"").find(json)) { "no $name in the answer" }.groupValues[1]

    /** The signed-in computer: its own session, and the code it shows. */
    private inner class Computer(private val server: String) {
        private val token = field(request(server, "POST", "/api/auth/login", """{"username":"me","password":"pw"}"""), "accessToken")
        private val code = request(server, "POST", "/api/auth/device-link", """{"password":"pw"}""", token)
        private val id = field(code, "id")
        val letters = field(code, "userCode")
        val secret = field(code, "secret")

        fun status(): String = request(server, "GET", "/api/auth/device-link/$id", token = token)
        fun approve() = request(server, "POST", "/api/auth/device-link/$id/approve", "{}", token)
    }

    private fun waitFor(matcher: androidx.compose.ui.test.SemanticsMatcher) =
        DeviceUi.waitUntilAtLeastOneExists(compose, matcher, DeviceSignIn.timeoutMs)

    private fun press(label: String) {
        val button = hasText(label) and hasClickAction()
        waitFor(button)
        compose.onNode(button).performScrollTo().whenStill(compose).performClick()
    }

    private fun freshApp() {
        runBlocking { SemaphoreHost.shutdownForTest() }
        listOf("core", "secrets", "e2ee-secrets", "last-community").forEach { File(context.noBackupFilesDir, it).deleteRecursively() }
    }

    private fun activities(): List<android.app.Activity> {
        var activities = emptyList<android.app.Activity>()
        instrumentation.runOnMainSync {
            val registry = ActivityLifecycleMonitorRegistry.getInstance()
            activities = listOf(Stage.RESUMED, Stage.PAUSED, Stage.STARTED, Stage.STOPPED, Stage.CREATED)
                .flatMap { registry.getActivitiesInStage(it) }
        }
        return activities
    }

    private fun closeApp() {
        stopConnectionForGood(context, compose)
        activities().forEach { activity -> instrumentation.runOnMainSync { activity.finish() } }
        val deadline = System.nanoTime() + 30_000L * 1_000_000
        while (activities().isNotEmpty()) {
            check(System.nanoTime() < deadline) { "timed out waiting for every activity to go" }
            Thread.sleep(50)
        }
        runBlocking { SemaphoreHost.shutdownForTest() }
    }

    /** The task a cold link made is the app's own: listed in Recents, and started by no link. */
    private fun appIsInRecentsWithoutTheSecret(secret: String) {
        val tasks = context.getSystemService(android.app.ActivityManager::class.java).appTasks.map { it.taskInfo.baseIntent }
        assertEquals("a task's base intent holds the secret", 0, tasks.count { secret in it.toUri(0) })
        val listed = tasks.filter { it.flags and android.content.Intent.FLAG_ACTIVITY_EXCLUDE_FROM_RECENTS == 0 }
        assertEquals(
            "the app's task, listed in Recents: $listed",
            listOf(MainActivity::class.java.name),
            listed.mapNotNull { it.component?.className }.distinct(),
        )
    }

    @Test
    fun aTypedCodeSignsIn() {
        val server = server()
        freshApp()
        val scenario = ActivityScenario.launch(MainActivity::class.java)
        try {
            DeviceSignIn.toForm(compose, server)
            val computer = Computer(server)
            press("Type the code")
            waitFor(hasText("Enter the code from your computer."))
            compose.onNode(hasSetTextAction()).performTextInput(computer.letters.lowercase())
            press(ConnectText.CONTINUE)

            waitFor(hasText("Now approve on your computer"))
            val digits = field(computer.status(), "digits")
            val spoken = hasContentDescription(digits.toList().joinToString(" "))
            waitFor(spoken)
            // A recreation and a trip away keep the attempt and its digits.
            scenario.recreate()
            waitFor(spoken)
            scenario.moveToState(Lifecycle.State.CREATED)
            scenario.moveToState(Lifecycle.State.RESUMED)
            waitFor(spoken)

            computer.approve()
            waitFor(hasText(DeviceSignIn.FIRST_COMMUNITY))
            DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) {
                SemaphoreHost.current()?.model?.navigator?.top is Route.Community
            }
            assertEquals(server.trimEnd('/'), SemaphoreHost.current()?.model?.server)
        } finally {
            runCatching { closeApp() }
            runCatching { scenario.close() }
        }
    }

    /** A camera that shows [text] as a QR code, frame after frame, until it is released. */
    private class CodeCamera(private val text: String) : CameraSource {
        @Volatile
        var released = false

        private var frames: Thread? = null

        private val surface = object : VideoSurface {
            override val size: PictureSize? get() = null
            override fun sized(size: PictureSize) = Unit
            override fun attach(renderer: TextureViewRenderer) = Unit
            override fun detach(renderer: TextureViewRenderer) = Unit
        }

        override fun canFlip() = false

        override fun start(front: Boolean, events: CameraEvents): Boolean {
            val reader = requireNotNull(events.frames())
            val code = QRCodeWriter().encode(text, BarcodeFormat.QR_CODE, FRAME, FRAME)
            val pixels = ByteArray(FRAME * FRAME) { if (code[it % FRAME, it / FRAME]) 0 else -1 }
            released = false
            frames = thread {
                events.on(surface)
                while (!released) {
                    if (reader.wants()) reader.read(LumaFrame(pixels, FRAME, FRAME, FRAME))
                    Thread.sleep(30)
                }
            }
            return true
        }

        override fun stop() {
            released = true
            frames?.join(5_000)
        }

        private companion object {
            const val FRAME = 480
        }
    }

    @Test
    fun aScannedCodeGoesToTheWait() {
        val server = server()
        freshApp()
        val computer = Computer(server)
        val camera = CodeCamera("${server.trimEnd('/')}/#/link?v=1&s=${computer.secret}")
        instrumentation.uiAutomation.grantRuntimePermission(context.packageName, android.Manifest.permission.CAMERA)
        SemaphoreHost.cameraForTest = { camera }
        val scenario = ActivityScenario.launch(MainActivity::class.java)
        try {
            press("Scan a code")
            // The fake server is plain http: asked about before anything is sent.
            waitFor(hasText("This server's address isn't secure."))
            DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) { camera.released }
            assertEquals("nothing was sent yet", "waiting", field(computer.status(), "status"))
            press(ConnectText.CONTINUE)
            waitFor(hasText("Now approve on your computer"))
            assertEquals("scanned", field(computer.status(), "status"))
            press(CodeSignInText.CANCEL)
            waitFor(hasText(ConnectText.TITLE))
        } finally {
            SemaphoreHost.cameraForTest = null
            runCatching { closeApp() }
            runCatching { scenario.close() }
        }
    }

    @Test
    fun aLinkFromOutsideStartsTheAppAndAsksFirst() {
        val server = server()
        freshApp()
        val computer = Computer(server)
        val link = "$SIGN_IN_LINK?server=${URLEncoder.encode(server, "UTF-8")}&v=1&s=${computer.secret}"
        try {
            // What the browser does with the page's `intent:` URL. No shell runs this.
            instrumentation.uiAutomation.executeShellCommand(
                "am start -a android.intent.action.VIEW -c android.intent.category.BROWSABLE -p ${context.packageName} -d $link",
            ).close()
            waitFor(hasText("You opened a sign-in code from another app.", substring = true))
            appIsInRecentsWithoutTheSecret(computer.secret)
            assertEquals("nothing was sent yet", "waiting", field(computer.status(), "status"))
            press(SignInText.SIGN_IN)
            waitFor(hasText("Now approve on your computer"))
            assertEquals("scanned", field(computer.status(), "status"))
            // Back ends it, and the screen underneath is back.
            instrumentation.uiAutomation.performGlobalAction(android.accessibilityservice.AccessibilityService.GLOBAL_ACTION_BACK)
            waitFor(hasText(ConnectText.TITLE))
            assertEquals(0, compose.onAllNodes(hasText(CodeSignInText.CANCEL)).fetchSemanticsNodes().size)
        } finally {
            runCatching { closeApp() }
        }
    }
}
