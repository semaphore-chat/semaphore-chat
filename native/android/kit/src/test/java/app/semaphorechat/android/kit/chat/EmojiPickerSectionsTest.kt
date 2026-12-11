// Semaphore Chat's Android Compose kit. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.kit.chat

import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithText
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.kit.stories.STORY_THEMES
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/**
 * Data that carries its own sections (the stories') draws them on the first composition, without the
 * off-main-thread search: a shot has no idle wait, so a story must never be captured before its grid
 * is there (#1212).
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h800dp-xhdpi")
class EmojiPickerSectionsTest {
    @get:Rule
    val compose = createComposeRule()

    private var searched = 0

    private fun show(data: EmojiData) {
        compose.setContent {
            SemaphoreTheme(STORY_THEMES.first().palette) {
                KitRoot { EmojiPicker(data, onPick = {}) }
            }
        }
    }

    @Test
    fun givenSectionsTheFirstCompositionDrawsThemWithoutSearching() {
        show(
            EmojiData(
                listOf(EmojiCategory("Smileys & Emotion", listOf("😀"))),
                search = { searched++; emptyList() },
                sections = { listOf(EmojiSection("smileys-emotion", "Smileys & Emotion", listOf(EmojiCell.Unicode("😀", "grinning face")))) },
            ),
        )
        compose.onNodeWithText("Smileys & Emotion").assertExists()
        assertEquals("the picker searched off the main thread", 0, searched)
    }

    @Test
    fun givenEmptySectionsTheFirstCompositionSaysSoWithoutSearching() {
        show(
            EmojiData(
                listOf(EmojiCategory("Smileys & Emotion", listOf("😀"))),
                search = { searched++; emptyList() },
                sections = { emptyList() },
            ),
        )
        compose.onNodeWithText(EmojiPickerText.EMPTY_TITLE).assertExists()
        assertEquals("the picker searched off the main thread", 0, searched)
    }
}
