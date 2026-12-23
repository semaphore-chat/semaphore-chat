// Semaphore Chat's Android kit. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.kit.chat

import androidx.activity.ComponentActivity
import androidx.compose.foundation.layout.Column
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.text.TextLayoutResult
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.kit.stories.STORY_THEMES
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** A mentioned row and its quote draw no role colour. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class MentionedColourTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private val palette = STORY_THEMES.first().palette

    private fun ink(text: String): Color {
        val results = mutableListOf<TextLayoutResult>()
        rule.onNodeWithText(text, useUnmergedTree = true).fetchSemanticsNode()
            .config[SemanticsActions.GetTextLayoutResult].action!!.invoke(results)
        return results.single().layoutInput.style.color
    }

    @Test
    fun onlyAnUnmentionedRowDrawsItsColours() {
        rule.setContent {
            SemaphoreTheme(palette) {
                KitRoot {
                    Column {
                        listOf(false to "Plain", true to "Mentioned").forEach { (mentioned, name) ->
                            MessageRow(
                                author = "$name author",
                                authorColourId = "u",
                                time = "12:00",
                                pieces = emptyList(),
                                mentioned = mentioned,
                                authorColour = Color.Magenta,
                                quote = MessageQuoteItem("$name quoted", "words", authorColour = Color.Cyan),
                            )
                        }
                    }
                }
            }
        }
        assertEquals(Color.Magenta, ink("Plain author"))
        assertEquals(Color.Cyan, ink("Plain quoted"))
        assertEquals(palette.text, ink("Mentioned author"))
        assertEquals(palette.textSecondary, ink("Mentioned quoted"))
    }
}
