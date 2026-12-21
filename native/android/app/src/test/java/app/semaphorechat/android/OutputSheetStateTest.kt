// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import android.app.Application
import androidx.activity.ComponentActivity
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.assertIsSelected
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithText
import app.semaphorechat.android.kit.KitPalette
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.kit.voice.AudioOutputKind
import app.semaphorechat.android.kit.voice.AudioOutputOption
import app.semaphorechat.android.kit.voice.AudioOutputSheet
import kotlinx.coroutines.flow.MutableSharedFlow
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.annotation.Config

/** The open output sheet follows VoiceOutputs.changes instead of remembering its first rows. */
@RunWith(NativeSharingTestRunner::class)
@Config(sdk = [34], application = Application::class, qualifiers = "w360dp-h800dp-xhdpi")
class OutputSheetStateTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private val palette = KitPalette.fromPacked(List(16) { 0x808080FFL }, dark = true)

    @Test
    fun anOpenSheetShowsADeviceThatArrivesAndTheNewSelection() {
        val changes = MutableSharedFlow<Unit>(extraBufferCapacity = 1)
        val earpiece = AudioOutputOption("earpiece", AudioOutputKind.Earpiece)
        val speaker = AudioOutputOption("speaker", AudioOutputKind.Speaker)
        val buds = AudioOutputOption("bt-1", AudioOutputKind.Bluetooth, "Buds A")
        var outputs = CallOutputs(listOf(earpiece, speaker), "speaker")

        rule.setContent {
            SemaphoreTheme(palette) {
                KitRoot {
                    val shown = rememberCallOutputs("dm-1", changes) { outputs }
                    AudioOutputSheet(
                        open = true,
                        options = shown.options,
                        selectedId = shown.selectedId,
                        onSelect = {},
                        onClose = {},
                    )
                }
            }
        }
        rule.onNodeWithText("Earpiece").assertExists()
        rule.onNodeWithText("Buds A").assertDoesNotExist()
        rule.onNodeWithText("Speaker").assertIsSelected()

        rule.runOnUiThread {
            outputs = CallOutputs(listOf(earpiece, speaker, buds), "bt-1")
            changes.tryEmit(Unit)
        }
        rule.waitUntil(5_000L) {
            rule.onAllNodesWithText("Buds A").fetchSemanticsNodes().isNotEmpty()
        }
        rule.onNodeWithText("Buds A").assertIsSelected()

        // A selection change with the same rows still reaches the sheet.
        rule.runOnUiThread {
            outputs = CallOutputs(listOf(earpiece, speaker, buds), "earpiece")
            changes.tryEmit(Unit)
        }
        rule.waitUntil(5_000L) {
            rule.onAllNodesWithText("Earpiece").fetchSemanticsNodes()
                .any { it.config.getOrNull(SemanticsProperties.Selected) == true }
        }
    }
}
