// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import android.app.Activity
import android.net.Uri
import androidx.activity.ComponentActivity
import androidx.activity.compose.LocalActivityResultRegistryOwner
import androidx.activity.result.ActivityResultRegistry
import androidx.activity.result.ActivityResultRegistryOwner
import androidx.activity.result.contract.ActivityResultContract
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.core.app.ActivityOptionsCompat
import app.semaphorechat.android.kit.chat.MediaItem
import java.io.File
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import uniffi.semaphore.FileRange

/** Saves that are the session's (they go on after the chat is left), and the save dialog's answers. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = android.app.Application::class)
class MediaSavesTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
    private val said = mutableListOf<String>()
    private val saves = MediaSaves(scope) { said += it }
    private val viewer = MediaViewerState()

    /** The second piece of a file waits for this. */
    private val rest = CompletableDeferred<Unit>()
    private val ranges = FileRanges { _, start, _ ->
        if (start > 0) rest.await()
        FileRange(ByteArray(OPEN_CHUNK.toInt()) { 1 }, (OPEN_CHUNK * 2).toULong())
    }

    private val launched = mutableListOf<Int>()
    private val registry = object : ActivityResultRegistry() {
        override fun <I, O> onLaunch(requestCode: Int, contract: ActivityResultContract<I, O>, input: I, options: ActivityOptionsCompat?) {
            launched += requestCode
        }
    }
    private var inChat by mutableStateOf(true)
    private lateinit var actions: SaveActions

    @After
    fun stop() = scope.cancel()

    private fun item(id: String = "f") = MediaItem(id, "$id.bin", "application/octet-stream", video = false, thumbnail = false)

    private fun show() {
        val saver = MediaSaver(RuntimeEnvironment.getApplication().contentResolver, ranges)
        val owner = object : ActivityResultRegistryOwner {
            override val activityResultRegistry = registry
        }
        rule.setContent {
            CompositionLocalProvider(LocalActivityResultRegistryOwner provides owner) {
                if (inChat) actions = rememberSaveActions(saves, saver, viewer)
            }
        }
        rule.waitForIdle()
    }

    private fun target(name: String) = File(RuntimeEnvironment.getApplication().cacheDir, name).apply { delete() }

    /** A save ends on the main thread, which the rule's waiting does not run by itself. */
    private fun awaitSaves() = rule.waitUntil(5_000) {
        org.robolectric.shadows.ShadowLooper.idleMainLooper()
        saves.saving.value.isEmpty()
    }

    private fun startFileSave(target: File) {
        rule.runOnUiThread {
            actions.file(item())
            registry.dispatchResult(launched.last(), Activity.RESULT_OK, android.content.Intent().setData(Uri.fromFile(target)))
        }
        rule.waitUntil(5_000) { target.length() > 0 }
    }

    @Test
    fun aSaveGoesOnAfterTheChatIsLeft() {
        show()
        val file = target("left.bin")
        startFileSave(file)
        inChat = false
        rule.waitForIdle()
        assertEquals(setOf("f"), saves.saving.value)
        rest.complete(Unit)
        awaitSaves()
        assertEquals(OPEN_CHUNK * 2, file.length())
        assertEquals(listOf("Saved"), said)
    }

    @Test
    fun signingOutCancelsASaveAndDeletesWhatItWrote() {
        show()
        val file = target("signed-out.bin")
        startFileSave(file)
        saves.cancelAll()
        awaitSaves()
        assertFalse(file.exists())
        assertEquals(emptyList<String>(), said)
    }

    @Test
    fun aCancelledSaveDialogSavesNothingAndCanBeAskedAgain() {
        show()
        rule.runOnUiThread {
            actions.file(item())
            registry.dispatchResult(launched.last(), Activity.RESULT_CANCELED, null)
        }
        rule.waitForIdle()
        assertEquals(null, viewer.pendingSave)
        assertEquals(emptySet<String>(), saves.saving.value)
        assertEquals(emptyList<String>(), said)
        rule.runOnUiThread { actions.file(item()) }
        assertEquals(2, launched.size)
    }

    @Test
    fun filesSaveSideBySideAndOneAlreadySavingIsLeftAlone() {
        show()
        rule.runOnUiThread {
            val wait: suspend ((String) -> Unit) -> Boolean = {
                rest.await()
                true
            }
            assertTrue(saves.start(item("a"), wait))
            assertTrue(saves.start(item("b"), wait))
            assertFalse(saves.start(item("a"), wait))
            actions.file(item("a"))
        }
        assertEquals("no dialog for a file being saved", 0, launched.size)
        assertEquals(setOf("a", "b"), saves.saving.value)
        rest.complete(Unit)
        awaitSaves()
        assertEquals(listOf("Already downloading", "Already downloading", "Saved", "Saved"), said)
    }
}
