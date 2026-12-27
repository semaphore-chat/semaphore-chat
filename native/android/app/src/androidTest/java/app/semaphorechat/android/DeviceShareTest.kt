// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.content.ClipData
import android.content.ClipboardManager
import android.content.ContentValues
import android.content.Intent
import android.graphics.Bitmap
import android.provider.MediaStore
import android.util.Log
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.onLast
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performSemanticsAction
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import app.semaphorechat.android.kit.chat.AttachmentText
import app.semaphorechat.android.kit.chat.ComposerText
import app.semaphorechat.android.screens.ChatText
import app.semaphorechat.android.screens.Route
import app.semaphorechat.android.screens.ShareText
import java.io.File
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.After
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/**
 * Sharing into the app on the emulator (#1178). A file in the phone's Downloads (MediaStore's
 * provider, another package's, which is what the Files app shares) and a line of text are sent
 * with `SEND` to the share target, as the system's share sheet does; the "Share to" picker shows,
 * #general is picked, and the channel opens with the text and the file in its composer, unsent.
 * A picture pasted from the clipboard joins them.
 * Then the attach sheet's camera rows: shown when a camera app answers, and Take a photo hands
 * over to it (the camera app itself is not driven: the emulator image may have none).
 */
@OptIn(ExperimentalTestApi::class)
@RunWith(AndroidJUnit4::class)
class DeviceShareTest {
    @get:Rule
    val compose = deviceComposeRule()

    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val context = instrumentation.targetContext
    private val arguments = InstrumentationRegistry.getArguments()

    @Before
    fun initNativeLib() {
        NativeLib.init(context)
    }

    /** A share left by an earlier run (or a failed one) would cover the next test's screens. */
    @Before
    @After
    fun noShareWaiting() {
        ShareStore.get(context).cancel()
    }

    @Before
    fun noNotificationPrompt() {
        context.getSharedPreferences(NotificationPermission.PREFS, android.content.Context.MODE_PRIVATE)
            .edit().putBoolean(NotificationPermission.ASKED, true).commit()
    }

    private fun argument(name: String): String {
        val value = arguments.getString(name)
        assumeTrue("native/scripts/android-device-test.sh passes -e $name", value != null)
        return value!!
    }

    private fun top(): Route? = SemaphoreHost.current()?.model?.navigator?.top

    private fun shell(command: String): String =
        instrumentation.uiAutomation.executeShellCommand(command).use { fd ->
            android.os.ParcelFileDescriptor.AutoCloseInputStream(fd).bufferedReader().readText()
        }

    /** A text file in Downloads, through MediaStore: a content URI another package serves. */
    private fun downloadedFile(name: String, text: String): android.net.Uri {
        val values = ContentValues().apply {
            put(MediaStore.Downloads.DISPLAY_NAME, name)
            put(MediaStore.Downloads.MIME_TYPE, "text/plain")
        }
        val resolver = context.contentResolver
        val uri = checkNotNull(resolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, values)) { "MediaStore refused the file" }
        resolver.openOutputStream(uri)!!.use { it.write(text.toByteArray()) }
        return uri
    }

    /** A small picture among the phone's images, as a gallery's copy would name it. */
    private fun downloadedPicture(name: String): android.net.Uri {
        val values = ContentValues().apply {
            put(MediaStore.Images.Media.DISPLAY_NAME, name)
            put(MediaStore.Images.Media.MIME_TYPE, "image/png")
        }
        val resolver = context.contentResolver
        val uri = checkNotNull(resolver.insert(MediaStore.Images.Media.EXTERNAL_CONTENT_URI, values)) { "MediaStore refused the picture" }
        resolver.openOutputStream(uri)!!.use { Bitmap.createBitmap(8, 8, Bitmap.Config.ARGB_8888).compress(Bitmap.CompressFormat.PNG, 100, it) }
        return uri
    }

    @Test
    fun aSharedFileAndTextLandInThePickedChannelUnsent() {
        val server = argument("server")
        val community = argument("community")
        val channel = argument("channel")
        runBlocking { SemaphoreHost.shutdownForTest() }
        listOf("core", "secrets", "e2ee-secrets", "last-community").forEach { File(context.noBackupFilesDir, it).deleteRecursively() }
        val scenario = ActivityScenario.launch(MainActivity::class.java)
        DeviceSignIn.signIn(compose, server)

        val name = "share-${System.currentTimeMillis()}.txt"
        val uri = downloadedFile(name, "shared from the device test")
        val share = Intent(Intent.ACTION_SEND)
            .setClass(context, ShareActivity::class.java)
            .setType("text/plain")
            .putExtra(Intent.EXTRA_STREAM, uri)
            .putExtra(Intent.EXTRA_TEXT, "Look at this file")
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_GRANT_READ_URI_PERMISSION)
        var launched: Intent? = null
        scenario.onActivity { launched = it.intent }
        context.startActivity(share)

        // The picker: the file named, once copied; #general under Couch Co-op.
        DeviceUi.waitUntilAtLeastOneExists(compose, hasText(ShareText.TITLE), DeviceSignIn.timeoutMs)
        DeviceUi.waitUntilAtLeastOneExists(compose, hasText("$name and text"), DeviceSignIn.timeoutMs)
        DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) { ShareStore.get(context).pending.value?.copying == false }
        // The list is lazy and #general is below the DMs: the search brings it up.
        // The sheet is drawn last: its search field is the last text field on screen.
        compose.onAllNodes(hasSetTextAction()).onLast().performTextInput("general")
        // The sheet's panel merges what it holds (it swallows taps on itself), so the results'
        // tag is only in the unmerged tree; Couch Co-op's #general is the first match.
        val inResults = hasText("general") and hasAnyAncestor(hasTestTag(ShareText.RESULTS_TAG))
        DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) {
            compose.onAllNodes(inResults, useUnmergedTree = true).fetchSemanticsNodes().isNotEmpty()
        }
        compose.onAllNodes(inResults, useUnmergedTree = true)[0].whenStill(compose).performClick()

        DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) { top() == Route.Channel(community, channel) }
        assertEquals(Route.Channel(community, channel), top())
        DeviceUi.waitUntilAtLeastOneExists(compose, hasText("Look at this file"), DeviceSignIn.timeoutMs)
        DeviceUi.waitUntilAtLeastOneExists(compose, hasText(name), DeviceSignIn.timeoutMs)
        val composer = SemaphoreHost.current()!!.model.composer(community, channel)
        assertEquals("Look at this file", composer.draft.text)
        assertEquals(listOf(name), composer.state.value.files.map { it.name })
        // Unsent: the words are only in the field.
        assertTrue(compose.onAllNodes(hasText("Look at this file")).fetchSemanticsNodes().size == 1)
        context.contentResolver.delete(uri, null, null)

        // A picture on the clipboard, pasted into the field (the system's paste, which the menu
        // and Ctrl+V run): it joins the tray as a picked file does, and the words stay.
        val pictureName = "paste-${System.currentTimeMillis()}.png"
        val picture = downloadedPicture(pictureName)
        instrumentation.runOnMainSync {
            context.getSystemService(ClipboardManager::class.java).setPrimaryClip(ClipData.newUri(context.contentResolver, "picture", picture))
        }
        compose.onNode(hasTestTag(ComposerText.FIELD_TAG)).performSemanticsAction(SemanticsActions.PasteText)
        DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) { composer.state.value.files.size == 2 }
        assertEquals(listOf(name, pictureName), composer.state.value.files.map { it.name })
        DeviceUi.waitUntilAtLeastOneExists(compose, hasText(pictureName), DeviceSignIn.timeoutMs)
        assertEquals("Look at this file", composer.draft.text)
        composer.removeFile(1)
        context.contentResolver.delete(picture, null, null)

        // The attach sheet's camera rows follow whether a camera app answers.
        val camera = Intent(MediaStore.ACTION_IMAGE_CAPTURE).resolveActivity(context.packageManager)
        compose.onNode(hasContentDescription(AttachmentText.ATTACH) and hasClickAction()).whenStill(compose).performClick()
        DeviceUi.waitUntilAtLeastOneExists(compose, hasText(ChatText.ATTACH_FILES), DeviceSignIn.timeoutMs)
        val photoRow = compose.onAllNodes(hasText(ChatText.ATTACH_PHOTO)).fetchSemanticsNodes().isNotEmpty()
        assertEquals("Take a photo shows exactly when a camera app answers ($camera)", camera != null, photoRow)
        if (camera == null) {
            Log.i("DeviceShareTest", "no camera app on this emulator image: the capture itself is covered by Robolectric")
        } else {
            shell("pm grant ${context.packageName} android.permission.CAMERA")
            compose.onNode(hasText(ChatText.ATTACH_PHOTO) and hasClickAction()).whenStill(compose).performClick()
            // The camera app (or its own permission prompt) comes to the front: the app is left.
            fun resumed(): String = shell("dumpsys activity activities").lineSequence()
                .firstOrNull { it.contains("ResumedActivity") }.orEmpty()
            DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) {
                resumed().let { it.isNotEmpty() && !it.contains(context.packageName) }
            }
            // Back out of it, without taking a picture: the app is in front again.
            DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) {
                if (!resumed().contains(context.packageName)) shell("input keyevent KEYCODE_BACK")
                resumed().contains(context.packageName)
            }
            // Cancelled: nothing attached, the capture file gone.
            DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) { captureDir(context).listFiles().orEmpty().isEmpty() }
            assertEquals(listOf(name), composer.state.value.files.map { it.name })
        }
        composer.removeFile(0)
        // The share reaches this activity and replaces its intent, which is how ActivityScenario
        // knows it: without the launch intent back, close() never hears it was destroyed.
        scenario.onActivity { it.intent = launched }
        scenario.close()
        runBlocking { SemaphoreHost.shutdownForTest() }
    }
}
