// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import androidx.activity.ComponentActivity
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.kit.stories.STORY_THEMES
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** The "Entrance sound" sheet, and the soundboard's button that opens it. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class EntranceSoundSheetTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private val words = TEST_ENTRANCE_WORDS
    private val log = mutableListOf<String>()
    private val sounds = listOf(CallSound("s1", "Airhorn", "📯"), CallSound("s2", "Rimshot"))
    private var model by mutableStateOf(EntranceSoundModel(words, EntranceSoundState.Ready, "The note", sounds))

    private fun sheet() = rule.setContent {
        SemaphoreTheme(palette = STORY_THEMES.first().palette) {
            KitRoot {
                EntranceSoundSheet(
                    model,
                    onPick = { log += "pick $it" },
                    onPreview = { log += "preview" },
                    onRetry = { log += "retry" },
                    onClose = {},
                )
            }
        }
    }

    @Test
    fun talkBackHearsTheLoadingAndAFailedSaveOrPreview() {
        model = model.copy(state = EntranceSoundState.Loading)
        sheet()
        rule.onNodeWithContentDescription(EntranceSoundText.LOADING).assertExists()
        model = model.copy(state = EntranceSoundState.Ready, saveFailed = true, previewError = "No sound.")
        val polite = SemanticsMatcher.expectValue(SemanticsProperties.LiveRegion, LiveRegionMode.Polite)
        rule.onNodeWithText(words.saveFailed).assert(polite)
        rule.onNodeWithText("No sound.").assert(polite)
    }

    @Test
    fun aPickFromTheSelectAndThePreviewButton() {
        sheet()
        rule.onNodeWithText(words.preview).assertIsNotEnabled()
        rule.onNodeWithContentDescription(words.title).performClick()
        rule.onNodeWithText("📯 Airhorn").performClick()
        assertEquals(listOf("pick s1"), log)
        model = model.copy(selected = "s1")
        rule.onNodeWithText(words.preview).performClick()
        model = model.copy(playing = true)
        rule.onNodeWithText(words.stop).performClick()
        assertEquals(listOf("pick s1", "preview", "preview"), log)
    }

    @Test
    fun withoutTheRightAStoredChoiceCanOnlyBecomeNone() {
        model = model.copy(state = EntranceSoundState.NoRight, sounds = emptyList(), selected = "s1")
        assertEquals(listOf(words.none, words.yourSound), entranceOptions(model).map { it.label })
        sheet()
        rule.onNodeWithText(words.noRight).assertExists()
        rule.onNodeWithText(words.preview).assertDoesNotExist()
        rule.onNodeWithContentDescription(words.title).performClick()
        rule.onNodeWithText(words.none).performClick()
        assertEquals(listOf("pick null"), log)
    }

    @Test
    fun theOtherStatesSayWhy() {
        model = model.copy(state = EntranceSoundState.Failed)
        sheet()
        rule.onNodeWithText(words.loadFailed).assertExists()
        rule.onNodeWithText(words.tryAgain).performClick()
        assertEquals(listOf("retry"), log)
        model = model.copy(state = EntranceSoundState.OldServer)
        rule.onNodeWithText(words.oldServer).assertExists()
        model = model.copy(state = EntranceSoundState.NoSounds, sounds = emptyList())
        rule.onNodeWithText(words.empty).assertExists()
        model = model.copy(state = EntranceSoundState.Deleted, sounds = sounds)
        rule.onNodeWithText(words.deleted).assertExists()
        model = model.copy(state = EntranceSoundState.Ready, saveFailed = true)
        rule.onNodeWithText(words.saveFailed).assertExists()
        rule.onNodeWithText("The note").assertExists()
    }

    @Test
    fun theSoundboardsFootButtonShowsEvenWhenNothingCanPlay() {
        var board by mutableStateOf(CallSoundboardModel(Load.Ready(sounds), blocked = CallSoundboardText.MUTED, entrance = words.title))
        rule.setContent {
            SemaphoreTheme(palette = STORY_THEMES.first().palette) {
                KitRoot {
                    CallSoundboardSheet(true, board, onPlay = {}, onStop = {}, onRetry = {}, onClose = {}, onEntranceSound = { log += "open" })
                }
            }
        }
        rule.onNodeWithTag(EntranceSoundTags.FOOT).performClick()
        assertEquals(listOf("open"), log)
        board = board.copy(entrance = null)
        rule.onNodeWithTag(EntranceSoundTags.FOOT).assertDoesNotExist()
    }
}
