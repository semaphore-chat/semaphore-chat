// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import androidx.activity.ComponentActivity
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.kit.chat.EmojiPickerText
import app.semaphorechat.android.kit.chat.GifItem
import app.semaphorechat.android.kit.chat.GifPanel
import app.semaphorechat.android.kit.chat.GifPickerText
import app.semaphorechat.android.kit.stories.STORY_THEMES
import app.semaphorechat.android.kit.stories.storyEmojiData
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/**
 * The composer panel's GIF tab (#1060): offered only when the server has GIF search and not while
 * editing; GIFs are read only while the tab is shown; a pick is sent and closes the panel.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h800dp-xhdpi")
class GifTabScreenTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private val shown = mutableListOf<Boolean>()
    private val picked = mutableListOf<String>()

    private fun show(gifs: GifTab?, mode: ComposerMode = ComposerMode.Normal) {
        rule.setContent {
            SemaphoreTheme(STORY_THEMES.first().palette) {
                KitRoot {
                    ChatScreen(
                        ChatHeaderModel("general"),
                        ChatModel(face = ChatFace.Ready, atStart = true),
                        ChatFormat.fixed(1_789_763_400_000L),
                        ChatActions(onGifShown = { shown += it }, onGifPick = { picked += it.id }),
                        composer = ComposerModel(mode = mode),
                        emoji = storyEmojiData(),
                        initialEmojiPanel = true,
                        gifs = gifs,
                    )
                }
            }
        }
    }

    private val results = GifTab(panel = GifPanel.Results(listOf(GifItem("g1", "Fixture GIF 1", "https://media.example/g1.gif"))))

    @Test
    fun noGifSearchNoTabs() {
        show(gifs = null)
        rule.onNode(hasContentDescription(ExpressionText.GIFS) and hasClickAction()).assertDoesNotExist()
        rule.onNodeWithTag(EmojiPickerText.GRID_TAG).assertExists()
    }

    @Test
    fun anEditOffersNoGifs() {
        show(results, mode = ComposerMode.Editing("m2"))
        rule.onNode(hasContentDescription(ExpressionText.GIFS) and hasClickAction()).assertDoesNotExist()
    }

    @Test
    fun theTabOpensOnEmojiAndReadsGifsOnlyOnceChosenThenAPickSendsAndCloses() {
        show(results)
        rule.onNodeWithTag(EmojiPickerText.GRID_TAG).assertExists()
        rule.waitForIdle()
        assertEquals("nothing read on the emoji tab", listOf(false), shown)
        rule.onNode(hasContentDescription(ExpressionText.GIFS) and hasClickAction()).performClick()
        rule.onNodeWithTag(GifPickerText.PANEL_TAG).assertExists()
        assertEquals(listOf(false, true), shown)
        rule.onNodeWithContentDescription("Fixture GIF 1").performClick()
        rule.waitForIdle()
        assertEquals(listOf("g1"), picked)
        rule.onNodeWithTag(EmojiPickerText.PANEL_TAG).assertDoesNotExist()
        assertEquals("closing the panel stops the reads", listOf(false, true, false), shown)
    }
}
