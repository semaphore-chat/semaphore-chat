// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.app.Activity
import android.app.Application
import android.content.ContentProvider
import android.content.ContentUris
import android.content.ContentValues
import android.database.Cursor
import android.net.Uri
import android.os.Bundle
import android.os.ParcelFileDescriptor
import android.provider.MediaStore
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.junit4.createEmptyComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.swipeLeft
import androidx.test.core.app.ActivityScenario
import app.semaphorechat.android.kit.KitPalette
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.kit.chat.MediaItem
import java.io.File
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import uniffi.semaphore.CoreException
import uniffi.semaphore.FileRange

/**
 * The viewer across a recreation (a rotation: the activity is rebuilt with its saved state), and
 * Save into the gallery (Android 10 and up) against a MediaStore provider that records what it was
 * asked.
 */
@RunWith(NativeSharingTestRunner::class)
@Config(sdk = [34], application = Application::class, qualifiers = "w360dp-h800dp-xhdpi")
class MediaViewerStateTest {
    @get:Rule
    val rule = createEmptyComposeRule()

    private val palette = KitPalette.fromPacked(List(16) { 0x808080FFL }, dark = true)

    private val items = listOf(
        MediaItem("a", "sunset.png", "image/png", video = false, thumbnail = true, sizeBytes = 10),
        MediaItem("b", "beach.png", "image/png", video = false, thumbnail = false, sizeBytes = null),
        MediaItem("c", "dunes.png", "image/png", video = false, thumbnail = true, sizeBytes = 30),
    )

    private val noVideo = VideoEngines { error("no videos here") }

    private val quiet = object : PlaybackAudio {
        override fun acquire(onInterrupt: () -> Unit) = true
        override fun abandon() = Unit
        override fun inCall() = false
    }

    private var callbacks: Application.ActivityLifecycleCallbacks? = null

    @After
    fun unregister() {
        callbacks?.let { RuntimeEnvironment.getApplication().unregisterActivityLifecycleCallbacks(it) }
    }

    @Test
    fun theViewerItsPageAndAPendingSaveSurviveARecreation() {
        var created = 0
        var latest: MediaViewerState? = null
        val app = RuntimeEnvironment.getApplication()
        // Every ComponentActivity the scenario makes (the first and the recreated one) sets the
        // chat's viewer content in onCreate, as MainActivity does.
        callbacks = object : Application.ActivityLifecycleCallbacks {
            override fun onActivityCreated(activity: Activity, savedInstanceState: Bundle?) {
                val first = created++ == 0
                (activity as ComponentActivity).setContent {
                    SemaphoreTheme(palette) {
                        KitRoot {
                            val state = rememberMediaViewerState()
                            latest = state
                            if (first && state.open == null) {
                                state.open = items to 1
                                state.pendingSave = items[2]
                            }
                            state.open?.let { (media, index) ->
                                MediaViewerHost(media, index, onClose = { state.open = null }, engines = noVideo, onShare = {}, onSave = {}, audio = quiet)
                            }
                        }
                    }
                }
            }

            override fun onActivityStarted(activity: Activity) = Unit
            override fun onActivityResumed(activity: Activity) = Unit
            override fun onActivityPaused(activity: Activity) = Unit
            override fun onActivityStopped(activity: Activity) = Unit
            override fun onActivitySaveInstanceState(activity: Activity, outState: Bundle) = Unit
            override fun onActivityDestroyed(activity: Activity) = Unit
        }.also(app::registerActivityLifecycleCallbacks)

        val scenario = ActivityScenario.launch(ComponentActivity::class.java)
        rule.waitForIdle()
        rule.onNodeWithText("2 of 3").assertIsDisplayed()
        rule.onNodeWithTag("media-viewer").performTouchInput { swipeLeft() }
        rule.waitForIdle()
        rule.onNodeWithText("3 of 3").assertIsDisplayed()

        scenario.recreate()
        rule.waitForIdle()
        assertEquals(2, created)
        rule.onNodeWithText("dunes.png").assertIsDisplayed()
        rule.onNodeWithText("3 of 3").assertIsDisplayed()
        val restored = checkNotNull(latest)
        assertEquals(items, restored.open?.first)
        assertEquals(items[2], restored.pendingSave)
        scenario.close()
    }

    /** MediaStore as far as Save uses it: rows by id, their values, and a file each. */
    class FakeMediaStore : ContentProvider() {
        val rows = linkedMapOf<Long, ContentValues>()
        val files = mutableMapOf<Long, File>()
        val deleted = mutableListOf<Long>()
        private var next = 1L

        override fun onCreate() = true

        override fun insert(uri: Uri, values: ContentValues?): Uri {
            val id = next++
            rows[id] = ContentValues(values)
            files[id] = File(context!!.cacheDir, "media-$id").apply { delete() }
            return ContentUris.withAppendedId(uri, id)
        }

        override fun update(uri: Uri, values: ContentValues?, selection: String?, args: Array<out String>?): Int {
            val row = rows[ContentUris.parseId(uri)] ?: return 0
            row.putAll(values)
            return 1
        }

        override fun delete(uri: Uri, selection: String?, args: Array<out String>?): Int {
            val id = ContentUris.parseId(uri)
            deleted += id
            files.remove(id)?.delete()
            return if (rows.remove(id) != null) 1 else 0
        }

        override fun openFile(uri: Uri, mode: String): ParcelFileDescriptor {
            val file = checkNotNull(files[ContentUris.parseId(uri)])
            return ParcelFileDescriptor.open(file, ParcelFileDescriptor.parseMode(mode))
        }

        override fun query(uri: Uri, projection: Array<out String>?, selection: String?, args: Array<out String>?, sort: String?): Cursor? = null

        override fun getType(uri: Uri): String? = null
    }

    private fun bytesOf(bytes: ByteArray) = FileRanges { _, start, end ->
        val from = start.toInt().coerceIn(0, bytes.size)
        val to = (minOf(end, (bytes.size - 1).toLong()) + 1).toInt().coerceIn(from, bytes.size)
        FileRange(bytes.copyOfRange(from, to), bytes.size.toULong())
    }

    @Test
    fun saveToGalleryWritesAPendingRowThenPublishesIt() = runBlocking {
        val store = Robolectric.setupContentProvider(FakeMediaStore::class.java, MediaStore.AUTHORITY)
        val app = RuntimeEnvironment.getApplication()
        val data = ByteArray(600_000) { (it % 253).toByte() }
        val saver = MediaSaver(app.contentResolver, bytesOf(data))
        assertTrue(saver.saveToGallery("f", "../holiday/beach.png", "image/png", video = false))
        val (id, row) = store.rows.entries.single().toPair()
        assertEquals("Pictures/Semaphore Chat", row.getAsString(MediaStore.MediaColumns.RELATIVE_PATH))
        assertEquals("image/png", row.getAsString(MediaStore.MediaColumns.MIME_TYPE))
        assertFalse("no path in the name", row.getAsString(MediaStore.MediaColumns.DISPLAY_NAME).contains('/'))
        assertEquals("published once written", 0, row.getAsInteger(MediaStore.MediaColumns.IS_PENDING))
        assertArrayEquals(data, store.files.getValue(id).readBytes())
    }

    @Test
    fun aVideoGoesToMoviesAndAFailedSaveLeavesNoRow() = runBlocking {
        val store = Robolectric.setupContentProvider(FakeMediaStore::class.java, MediaStore.AUTHORITY)
        val app = RuntimeEnvironment.getApplication()
        assertTrue(MediaSaver(app.contentResolver, bytesOf(ByteArray(10) { 3 })).saveToGallery("v", "clip.mp4", "video/mp4", video = true))
        assertEquals("Movies/Semaphore Chat", store.rows.values.single().getAsString(MediaStore.MediaColumns.RELATIVE_PATH))
        val failing = FileRanges { _, _, _ -> throw IllegalStateException("offline") }
        assertFalse(MediaSaver(app.contentResolver, failing).saveToGallery("p", "x.png", "image/png", video = false))
        assertEquals("the failed one's pending row is deleted", 1, store.rows.size)
        assertEquals(1, store.deleted.size)
        assertNotNull(store.rows.values.single())
        // A server that ignores Range: the reason is passed on for the toast.
        val refusing = FileRanges { _, _, _ -> throw CoreException.Refused(NO_RANGE_CODE, "No ranges") }
        var why: String? = null
        assertFalse(MediaSaver(app.contentResolver, refusing).saveToGallery("p", "x.png", "image/png", video = false) { why = it })
        assertEquals("No ranges", why)
    }
}
