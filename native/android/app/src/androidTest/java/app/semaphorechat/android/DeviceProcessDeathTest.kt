// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.app.Activity
import android.app.Application
import android.app.Instrumentation
import android.content.ContentValues
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.net.Uri
import android.os.Bundle
import android.provider.MediaStore
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.performClick
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.filters.SdkSuppress
import androidx.test.platform.app.InstrumentationRegistry
import app.semaphorechat.android.fakecontrol.fakeControl
import app.semaphorechat.android.kit.chat.AttachmentText
import app.semaphorechat.android.screens.ChatText
import app.semaphorechat.android.screens.Route
import app.semaphorechat.android.screens.StartState
import java.io.File
import java.util.concurrent.CopyOnWriteArrayList
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/**
 * The app coming back after Android killed its process, against the fake server: an open channel's
 * saved activity state brings the channel back, over a core that starts and restores its session
 * again, and the photo or file asked for there arrives in it. The kill is stood in for by shutting the core down and marking a new process: a real one
 * would take the test with it.
 */
@OptIn(ExperimentalTestApi::class)
@RunWith(AndroidJUnit4::class)
class DeviceProcessDeathTest {
    @get:Rule
    val compose = deviceComposeRule()

    private val context = InstrumentationRegistry.getInstrumentation().targetContext

    @Before
    fun setUp() {
        NativeLib.init(context)
        context.getSharedPreferences(NotificationPermission.PREFS, Context.MODE_PRIVATE)
            .edit().putBoolean(NotificationPermission.ASKED, true).commit()
    }

    @After
    fun tearDown() {
        runBlocking { SemaphoreHost.shutdownForTest() }
    }

    private fun argument(name: String): String {
        val value = InstrumentationRegistry.getArguments().getString(name)
        assumeTrue("native/scripts/android-device-test.sh passes -e $name", value != null)
        return value!!
    }

    private fun model() = runBlocking { SemaphoreHost.get(context) }.model

    /** Signed in, with #general open. */
    private fun openGeneral(): ActivityScenario<MainActivity> {
        val server = argument("server")
        runBlocking { SemaphoreHost.shutdownForTest() }
        listOf("core", "secrets", "e2ee-secrets", "last-community").forEach { File(context.noBackupFilesDir, it).deleteRecursively() }
        val scenario = ActivityScenario.launch(MainActivity::class.java)
        DeviceSignIn.signIn(compose, server)
        DeviceUi.waitUntilAtLeastOneExists(compose, hasText("general") and hasClickAction(), DeviceSignIn.timeoutMs)
        compose.onNode(hasText("general") and hasClickAction()).whenStill(compose).performClick()
        DeviceUi.waitUntilAtLeastOneExists(compose, hasTestTag(ChatText.LIST_TAG), DeviceSignIn.timeoutMs)
        return scenario
    }

    /** The activity saves its state and goes; the process "dies" before the new one is made. */
    private fun die(scenario: ActivityScenario<MainActivity>) {
        val application = context.applicationContext as Application
        val dies = object : Application.ActivityLifecycleCallbacks {
            var died = false
            override fun onActivityPreCreated(activity: Activity, savedInstanceState: Bundle?) {
                if (died || activity !is MainActivity) return
                died = true
                runBlocking { SemaphoreHost.shutdownForTest() }
                SemaphoreHost.newProcessForTest()
            }
            override fun onActivityCreated(activity: Activity, savedInstanceState: Bundle?) = Unit
            override fun onActivityStarted(activity: Activity) = Unit
            override fun onActivityResumed(activity: Activity) = Unit
            override fun onActivityPaused(activity: Activity) = Unit
            override fun onActivityStopped(activity: Activity) = Unit
            override fun onActivitySaveInstanceState(activity: Activity, outState: Bundle) = Unit
            override fun onActivityDestroyed(activity: Activity) = Unit
        }
        application.registerActivityLifecycleCallbacks(dies)
        try {
            scenario.recreate()
        } finally {
            application.unregisterActivityLifecycleCallbacks(dies)
        }
        assertTrue("the core was shut down under the activity", dies.died)
    }

    /** What the app started for a result: the intent, and the code Android answers it with. */
    private class Asked(val intent: Intent, val code: Int)

    /** Opens [row] of the attach sheet; the other app it starts is held back, its answer still to come. */
    private fun ask(scenario: ActivityScenario<MainActivity>, row: String, action: String): Asked {
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        val intents = CopyOnWriteArrayList<Intent>()
        val watch = object : Instrumentation.ActivityMonitor() {
            override fun onStartActivity(intent: Intent): Instrumentation.ActivityResult? {
                if (intent.action == action) intents += intent
                return null
            }
        }
        // Its data type is part of a filter's match: both pickers' are any type, the camera has none.
        val filter = IntentFilter(action).apply { if (action == Intent.ACTION_OPEN_DOCUMENT) addDataType("*/*") }
        val hold = Instrumentation.ActivityMonitor(filter, null, true)
        instrumentation.addMonitor(watch)
        instrumentation.addMonitor(hold)
        try {
            compose.onNode(hasContentDescription(AttachmentText.ATTACH) and hasClickAction()).whenStill(compose).performClick()
            DeviceUi.waitUntilAtLeastOneExists(compose, hasText(row) and hasClickAction(), DeviceSignIn.timeoutMs)
            compose.onNode(hasText(row) and hasClickAction()).whenStill(compose).performClick()
            DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) { intents.isNotEmpty() && hold.hits > 0 }
        } finally {
            instrumentation.removeMonitor(watch)
            instrumentation.removeMonitor(hold)
        }
        val registry = Bundle()
        scenario.onActivity { it.activityResultRegistry.onSaveInstanceState(registry) }
        val launched = registry.getStringArrayList("KEY_COMPONENT_ACTIVITY_LAUNCHED_KEYS")!!.single()
        val at = registry.getStringArrayList("KEY_COMPONENT_ACTIVITY_REGISTERED_KEYS")!!.indexOf(launched)
        return Asked(intents.single(), registry.getIntegerArrayList("KEY_COMPONENT_ACTIVITY_REGISTERED_RCS")!![at])
    }

    /** The other app's answer, as Android gives it to the activity it made again. */
    private fun answer(scenario: ActivityScenario<MainActivity>, asked: Asked, data: Intent? = null) =
        scenario.onActivity { it.activityResultRegistry.dispatchResult(asked.code, Activity.RESULT_OK, data) }

    /** A file in Downloads: another package's provider serves it. */
    private fun download(name: String): Uri {
        val values = ContentValues().apply {
            put(MediaStore.Downloads.DISPLAY_NAME, name)
            put(MediaStore.Downloads.MIME_TYPE, "text/plain")
        }
        val uri = context.contentResolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, values)!!
        context.contentResolver.openOutputStream(uri)!!.use { it.write("picked".toByteArray()) }
        return uri
    }

    private fun composer(model: AppModel = model()) =
        (model.navigator.top as Route.Channel).let { model.composer(it.communityId, it.channelId) }

    private fun tray(): List<Pair<String, Long>> =
        (model().navigator.top as? Route.Channel)?.let { composer().state.value.files.map { file -> file.name to file.sizeBytes } }.orEmpty()

    @Test
    @SdkSuppress(minSdkVersion = 29)
    fun anOpenChannelComesBack() {
        openGeneral().use { scenario ->
            val stack = model().navigator.stack.value
            assertEquals(Route.Channel::class, stack.last()::class)
            die(scenario)
            DeviceUi.waitUntilAtLeastOneExists(compose, hasTestTag(ChatText.LIST_TAG), DeviceSignIn.timeoutMs)
            assertEquals(stack, model().navigator.stack.value)
        }
    }

    /** Larger than the 10 MB taken for a server that sends no limit: this one's isn't known yet. */
    @Test
    @SdkSuppress(minSdkVersion = 29)
    fun aPhotoTakenWhileTheAppWasGoneIsAttached() {
        fakeControl(argument("server"), "public_settings", """{"maxFileSizeBytes":524288000}""")
        assumeTrue("no camera app on this image", Intent(MediaStore.ACTION_IMAGE_CAPTURE).resolveActivity(context.packageManager) != null)
        InstrumentationRegistry.getInstrumentation().uiAutomation.grantRuntimePermission(context.packageName, android.Manifest.permission.CAMERA)
        openGeneral().use { scenario ->
            val asked = ask(scenario, ChatText.ATTACH_PHOTO, MediaStore.ACTION_IMAGE_CAPTURE)
            @Suppress("DEPRECATION")
            val output = asked.intent.getParcelableExtra<Uri>(MediaStore.EXTRA_OUTPUT)!!
            context.contentResolver.openOutputStream(output)!!.use { it.write(ByteArray(PHOTO_BYTES)) }
            // The new process asks for the limit and gets no answer.
            fakeControl(argument("server"), "fail_route", """{"operationId":"InstanceController_getPublicSettings","status":503,"code":"UNAVAILABLE"}""")
            die(scenario)
            answer(scenario, asked)
            DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) { tray().isNotEmpty() }
            val (name, size) = tray().single()
            assertTrue(name, name.startsWith("IMG_"))
            assertEquals(PHOTO_BYTES.toLong(), size)
            composer().removeFile(0)
        }
    }

    @Test
    @SdkSuppress(minSdkVersion = 29)
    fun aFilePickedWhileTheAppWasGoneIsAttached() {
        val name = "picked-${System.currentTimeMillis()}.txt"
        val uri = download(name)
        openGeneral().use { scenario ->
            val asked = ask(scenario, ChatText.ATTACH_FILES, Intent.ACTION_OPEN_DOCUMENT)
            die(scenario)
            answer(scenario, asked, Intent().setData(uri))
            DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) { tray().isNotEmpty() }
            assertEquals(listOf(name), tray().map { it.first })
            composer().removeFile(0)
        }
        context.contentResolver.delete(uri, null, null)
    }

    /** The server can't be reached after the restart, and someone else signs in instead. */
    @Test
    @SdkSuppress(minSdkVersion = 29)
    fun anotherAccountGetsNothingOfIt() {
        val server = argument("server")
        val uri = download("not-yours-${System.currentTimeMillis()}.txt")
        openGeneral().use { scenario ->
            val place = model().navigator.top as Route.Channel
            val asked = ask(scenario, ChatText.ATTACH_FILES, Intent.ACTION_OPEN_DOCUMENT)
            val photo = File(captureDir(context).apply { mkdirs() }, "left.jpg").apply { writeText("photo") }
            fakeControl(server, "sign_in_as", """{"username":"pri","userId":"${argument("author")}"}""")
            fakeControl(server, "fail_route", """{"operationId":"AuthController_refresh","status":503,"code":"UNAVAILABLE"}""")
            die(scenario)
            answer(scenario, asked, Intent().setData(uri))
            val model = model()
            DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) { model.start.value is StartState.Unreachable }
            assertTrue("the photo waits for its own account", photo.exists())
            model.useAnotherServer()
            runBlocking { SemaphoreHost.get(context).host.core().signIn(server, "pri", "pw") }
            DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) { (model.navigator.top as? Route.Community)?.id == place.communityId }
            assertFalse("the other account's photo", photo.exists())

            model.openChannelFromList(place.channelId)
            DeviceUi.waitUntilAtLeastOneExists(compose, hasTestTag(ChatText.LIST_TAG), DeviceSignIn.timeoutMs)
            DeviceUi.waitUntilAtLeastOneExists(compose, hasContentDescription(AttachmentText.ATTACH), DeviceSignIn.timeoutMs)
            compose.waitForIdle()
            assertEquals(emptyList<Pair<String, Long>>(), tray())
            assertNull(composer().state.value.preparing)
        }
        context.contentResolver.delete(uri, null, null)
    }

    private companion object {
        const val PHOTO_BYTES = 12 * 1024 * 1024
    }
}
