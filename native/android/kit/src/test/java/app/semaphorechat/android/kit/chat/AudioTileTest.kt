// Semaphore Chat's Android Compose kit. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.kit.chat

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.click
import androidx.compose.ui.test.getUnclippedBoundsInRoot
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.performTouchInput
import app.semaphorechat.android.design.Icons
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.kit.stories.StoryPalettes
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** The inline audio row (#1176): its file-card layout, Play/Pause, position and length, seek, loading and error. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h800dp-xhdpi")
class AudioTileTest {
    @get:Rule
    val compose = createComposeRule()

    private fun show(
        state: AudioPlayback,
        size: String = "625 KB",
        onPlayPause: () -> Unit = {},
        onSeek: (Long) -> Unit = {},
    ) {
        val palette = StoryPalettes.palette("#8E75FF", "dark", "minimal")
        compose.setContent {
            SemaphoreTheme(palette) {
                KitRoot {
                    AudioTile("theme.ogg", size, state, onPlayPause = onPlayPause, onSeek = onSeek)
                }
            }
        }
    }

    @Test
    fun theWholeIdleCardIsThePlayButtonAndItShowsTheFilesSize() {
        var taps = 0
        show(AudioPlayback("a"), onPlayPause = { taps++ })
        compose.onNodeWithContentDescription(AudioText.play("theme.ogg"))
            .assert(SemanticsMatcher.expectValue(SemanticsProperties.Role, Role.Button))
        compose.onNodeWithText("theme.ogg").performClick()
        assertEquals(1, taps)
        compose.onNodeWithText("625 KB").assertIsDisplayed()
        // The icon is not a button of its own any more.
        compose.onNodeWithContentDescription(AudioText.PLAY).assertDoesNotExist()
        // Nothing to seek before playback: no dimmed slider and no unknown length.
        compose.onNodeWithContentDescription(AudioText.seek("theme.ogg")).assertDoesNotExist()
    }

    @Test
    fun aPlayingRowSaysPauseItsPositionAndItsLength() {
        var taps = 0
        show(AudioPlayback("a", AudioPhase.Playing, 42_000, 185_000), onPlayPause = { taps++ })
        compose.onNodeWithContentDescription(AudioText.pause("theme.ogg")).performClick()
        assertEquals(1, taps)
        compose.onNodeWithText("0:42").assertIsDisplayed()
        compose.onNodeWithText("3:05").assertIsDisplayed()
    }

    @Test
    fun theSeekBarMovesThePlayer() {
        val seeks = mutableListOf<Long>()
        show(AudioPlayback("a", AudioPhase.Playing, 42_000, 185_000), onSeek = { seeks += it })
        compose.onNodeWithContentDescription(AudioText.seek("theme.ogg"))
            .performSemanticsAction(SemanticsActions.SetProgress) { it(60_000f) }
        assertEquals(listOf(60_000L), seeks)
    }

    @Test
    fun tappingTheSeekBarSeeksAndDoesNotTogglePlayback() {
        var taps = 0
        val seeks = mutableListOf<Long>()
        show(
            AudioPlayback("a", AudioPhase.Playing, 42_000, 185_000),
            onPlayPause = { taps++ },
            onSeek = { seeks += it },
        )
        val bar = compose.onNodeWithContentDescription(AudioText.seek("theme.ogg"))
        bar.performClick()
        assertEquals(1, seeks.size)
        assertEquals(0, taps)
        // The bar's whole line height seeks, from its top edge down.
        bar.performTouchInput { click(center.copy(y = 1f)) }
        assertEquals(2, seeks.size)
        assertEquals(0, taps)
    }

    @Test
    fun loadingSpinsKeepsTheSizeAndOffersNoPlay() {
        show(AudioPlayback("a", AudioPhase.Loading))
        compose.onNodeWithContentDescription(AudioText.loading("theme.ogg")).assertIsDisplayed()
        compose.onNodeWithText("625 KB").assertIsDisplayed()
        // Nothing to play yet, so the card is not a button.
        compose.onNodeWithText("theme.ogg").assert(SemanticsMatcher.keyNotDefined(SemanticsActions.OnClick))
        compose.onNodeWithContentDescription(AudioText.play("theme.ogg")).assertDoesNotExist()
    }

    @Test
    fun anEndedRowShowsTheSizeAndTheLengthItPlayed() {
        show(AudioPlayback("a", AudioPhase.Ended, 185_000, 185_000))
        compose.onNodeWithText("625 KB · 3:05").assertIsDisplayed()
    }

    @Test
    fun aFailureSaysWhyAndStillOffersPlay() {
        show(AudioPlayback("a", AudioPhase.Failed, error = AudioText.FAILED))
        compose.onNodeWithText(AudioText.FAILED).assertIsDisplayed()
        compose.onNodeWithContentDescription(AudioText.play("theme.ogg")).assertIsDisplayed()
    }

    @Test
    fun theRowIsAsTallAsAFileCard() {
        val palette = StoryPalettes.palette("#8E75FF", "dark", "minimal")
        compose.setContent {
            SemaphoreTheme(palette) {
                KitRoot {
                    Column(Modifier.fillMaxWidth().padding(Tokens.Space.Md)) {
                        AudioTile("theme.ogg", "625 KB", AudioPlayback("a"), {}, {}, Modifier.testTag("idle"))
                        AudioTile(
                            "voice memo.ogg",
                            "1.2 MB",
                            AudioPlayback("b", AudioPhase.Playing, 42_000, 185_000),
                            {},
                            {},
                            Modifier.testTag("playing"),
                        )
                        FileTile("brief.pdf", "1.19 MB", Icons.Paperclip, onOpen = {}, modifier = Modifier.testTag("file"))
                    }
                }
            }
        }
        val file = compose.onNodeWithTag("file").getUnclippedBoundsInRoot().let { (it.bottom - it.top).value }
        assertEquals(file, compose.onNodeWithTag("idle").getUnclippedBoundsInRoot().let { (it.bottom - it.top).value }, 0.5f)
        assertEquals(file, compose.onNodeWithTag("playing").getUnclippedBoundsInRoot().let { (it.bottom - it.top).value }, 0.5f)
    }
}
