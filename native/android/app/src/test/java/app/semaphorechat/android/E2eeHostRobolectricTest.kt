// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import android.app.Application
import android.content.ClipDescription
import android.content.ClipboardManager
import android.view.WindowManager
import androidx.activity.ComponentActivity
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithText
import app.semaphorechat.android.kit.Dialog
import app.semaphorechat.android.kit.KitPalette
import app.semaphorechat.android.kit.LocalSheetWatch
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.kit.SheetWatch
import app.semaphorechat.android.screens.E2eeDialog
import app.semaphorechat.android.screens.E2eeSecret
import app.semaphorechat.android.screens.E2eeStartStage
import app.semaphorechat.android.screens.Route
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.annotation.Config

/** The question's host, composed as the app composes it, and the window flag of the secret dialogs. */
@RunWith(NativeSharingTestRunner::class)
@Config(sdk = [34], application = Application::class, qualifiers = "w360dp-h800dp-xhdpi")
class E2eeHostRobolectricTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private val palette = KitPalette.fromPacked(List(17) { 0x808080FFL }, dark = true)

    private fun absent() = rule.onNodeWithText("title").assertDoesNotExist()
    private fun present() = rule.onNodeWithText("title").assertExists()

    @Test
    fun theQuestionWaitsForWhatIsOverTheAppAndRestsAgainWhenItComesBack() {
        val backend = FakeE2ee().apply { view = aView(question = question()) }
        val store = E2eeStore(backend, CoroutineScope(Dispatchers.Unconfined)) { 0L }
        store.refresh(emptySet(), requested = true)
        val watch = SheetWatch()
        var other by mutableStateOf(false)
        rule.mainClock.autoAdvance = false
        rule.setContent {
            SemaphoreTheme(palette) {
                CompositionLocalProvider(LocalSheetWatch provides watch) {
                    E2eeQuestionHost(store, Route.Inbox, inCall = false, ringing = false)
                    Dialog(open = other, onClose = {}, title = "Other") {}
                }
            }
        }
        fun frames() = repeat(4) {
            rule.mainClock.advanceTimeByFrame()
            rule.waitForIdle()
        }
        fun settle() {
            frames()
            rule.mainClock.advanceTimeBy(700)
            frames()
        }
        settle()
        present()
        rule.onNodeWithText("yes").assertIsEnabled()

        // Another dialog, a sheet, a shared screen or picture.
        val covers = listOf<Pair<() -> Unit, () -> Unit>>(
            { other = true } to { other = false },
            { watch.open++; Unit } to { watch.open--; Unit },
            { watch.fullscreen++; Unit } to { watch.fullscreen--; Unit },
        )
        covers.forEach { (cover, uncover) ->
            rule.runOnUiThread(cover)
            settle()
            absent()
            rule.runOnUiThread(uncover)
            frames()
            present()
            rule.onNodeWithText("yes").assertIsNotEnabled()
            settle()
            rule.onNodeWithText("yes").assertIsEnabled()
        }
    }

    private fun secure(): Boolean {
        var on = false
        rule.runOnUiThread { on = rule.activity.window.attributes.flags and WindowManager.LayoutParams.FLAG_SECURE != 0 }
        return on
    }

    @Test
    fun theCopiedKeyIsMarkedSensitive() {
        val context = rule.activity
        rule.runOnUiThread { copyRecoveryKey(context, E2eeSecret(NEW_KEY), "copied") }
        val clip = context.getSystemService(ClipboardManager::class.java).primaryClip!!
        assertEquals(NEW_KEY, clip.getItemAt(0).text.toString())
        assertEquals(true, clip.description.extras.getBoolean(ClipDescription.EXTRA_IS_SENSITIVE))
    }

    @Test
    @Config(sdk = [30])
    fun theCopiedKeyIsMarkedSensitiveOnOlderAndroidToo() = theCopiedKeyIsMarkedSensitive()

    @Test
    fun aRecoveryKeyOrAPasswordKeepsTheWindowOutOfScreenshots() {
        var dialog by mutableStateOf<E2eeDialog?>(null)
        rule.setContent { E2eeSecureWindow(dialog) }
        val cases = listOf(
            E2eeDialog.Recover() to true,
            E2eeDialog.StartOver(E2eeStartStage.Password(null)) to true,
            E2eeDialog.StartOver(E2eeStartStage.Browser) to false,
            E2eeDialog.Recover(busy = true) to true,
            E2eeDialog.SetUp(deletesKeys = false) to false,
            E2eeDialog.KeyWarning(replaces = true, olderFirst = false) to false,
            E2eeDialog.KeyMaking to true,
            E2eeDialog.KeyShown(1, E2eeSecret(NEW_KEY), false) to true,
            E2eeDialog.KeyCheck(E2eeDialog.KeyShown(1, E2eeSecret(NEW_KEY), false)) to true,
            E2eeDialog.KeySent to false,
        )
        cases.forEach { (shown, expected) ->
            dialog = shown
            rule.waitForIdle()
            assertEquals("$shown", expected, secure())
        }
    }
}
