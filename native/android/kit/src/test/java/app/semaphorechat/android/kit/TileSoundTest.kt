// Semaphore Chat's Android Compose kit. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.kit

import androidx.activity.ComponentActivity
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import app.semaphorechat.android.kit.stories.StoryPalettes
import app.semaphorechat.android.kit.voice.ParticipantGrid
import app.semaphorechat.android.kit.voice.TILE_SOUND_TAG
import app.semaphorechat.android.kit.voice.TileSound
import app.semaphorechat.android.kit.voice.VoiceParticipant
import app.semaphorechat.android.kit.voice.description
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** The sound on someone's tile: the chip, what it shows when narrow, and what TalkBack says. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h800dp-xhdpi")
class TileSoundTest {
    @get:Rule
    val compose = createAndroidComposeRule<ComponentActivity>()

    private val horn = TileSound("\uD83D\uDCEF", "Airhorn")
    private val person = VoiceParticipant("u-1", "Priya Raman", sound = horn)

    @Test
    fun theChipShowsTheSymbolAloneWhereNoReadablePartOfTheNameFits() {
        // One unit a character.
        val width = { text: String -> text.length }
        assertEquals(horn.label, horn.chipText(100, width))
        // The symbol, a space, four characters and the ellipsis: 8 with this two-unit emoji.
        assertEquals("cut by the chip", horn.label, horn.chipText(8, width))
        assertEquals("\uD83D\uDCEF", horn.chipText(7, width))
        assertEquals("\uD83D\uDD0A", TileSound(null, "Rimshot").chipText(3, width))
        assertEquals("a short name that fits whole", "x Hi", TileSound("x", "Hi").chipText(4, width))
    }

    @Test
    fun talkBackSaysTheSoundAndTheTileHasItsChip() {
        assertTrue(person.description(), person.description().endsWith(", playing Airhorn"))
        compose.setContent {
            SemaphoreTheme(StoryPalettes.palette("#8E75FF", "dark", "minimal")) {
                KitRoot { ParticipantGrid(listOf(person)) }
            }
        }
        compose.onNodeWithContentDescription(person.description()).assertExists()
        compose.onNodeWithTag(TILE_SOUND_TAG, useUnmergedTree = true).assertExists()
    }
}
