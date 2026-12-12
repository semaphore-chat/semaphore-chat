// Semaphore Chat's Android Compose kit. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.kit.chat

import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.kit.stories.STORY_THEMES
import kotlinx.coroutines.flow.MutableStateFlow
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** The GIF picker's states (#1060): the notice and its Allow, the failed read, the grid, paging. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h800dp-xhdpi")
class GifPickerTest {
    @get:Rule
    val compose = createComposeRule()

    private val asked = mutableListOf<String>()
    private var allowed = 0
    private var retried = 0
    private var more = 0
    private val picked = mutableListOf<GifItem>()

    private fun show(panel: GifPanel, pictures: RemotePictures? = RemotePictures { url, _ -> asked += url; MutableStateFlow(RemotePicture.Loading) }) {
        compose.setContent {
            SemaphoreTheme(STORY_THEMES.first().palette) {
                KitRoot {
                    CompositionLocalProvider(LocalRemotePictures provides pictures) {
                        GifPicker(panel, "", {}, { picked += it }, { more++ }, { retried++ }, { allowed++ })
                    }
                }
            }
        }
    }

    private fun items(count: Int) = (1..count).map { GifItem("g$it", "Fixture GIF $it", "https://media.example/g$it.gif") }

    @Test
    fun theNoticeOffersAllowAndAsksForNothing() {
        show(GifPanel.Notice(GifAllow.Ready))
        compose.onNodeWithText(GifPickerText.NOTICE).assertExists()
        compose.onNodeWithText(GifPickerText.ALLOW).assertIsEnabled().performClick()
        assertEquals(1, allowed)
        assertTrue("no picture asked for", asked.isEmpty())
    }

    @Test
    fun allowWaitsForTheSettingsAndASave() {
        show(GifPanel.Notice(GifAllow.Waiting))
        compose.onNodeWithText(GifPickerText.ALLOW).assertIsNotEnabled()
        compose.onNodeWithText(GifPickerText.ALLOW_WAITING).assertExists()
    }

    @Test
    fun allowIsOffWhenTheSettingsCouldNotBeRead() {
        show(GifPanel.Notice(GifAllow.ReadFailed))
        compose.onNodeWithText(GifPickerText.ALLOW).assertIsNotEnabled()
        compose.onNodeWithText(GifPickerText.ALLOW_READ_FAILED).assertExists()
    }

    @Test
    fun aFailedReadSaysSoAndTriesAgain() {
        show(GifPanel.Failed("The server couldn't be reached."))
        compose.onNodeWithText(GifPickerText.FAILED).assertExists()
        compose.onNodeWithText(GifPickerText.TRY_AGAIN).performClick()
        assertEquals(1, retried)
    }

    @Test
    fun noResultsSaySo() {
        show(GifPanel.Results(emptyList()))
        compose.onNodeWithText(GifPickerText.EMPTY).assertExists()
    }

    @Test
    fun aCellIsNamedByItsTitleAndAPickSaysWhich() {
        show(GifPanel.Results(items(3)))
        compose.onNodeWithContentDescription("Fixture GIF 2").performClick()
        assertEquals(listOf("g2"), picked.map { it.id })
        assertTrue("the previews go through the gate", "https://media.example/g1.gif" in asked)
    }

    @Test
    fun withPicturesOffTheCellsAskForNothing() {
        show(GifPanel.Results(items(3)), pictures = null)
        compose.onNodeWithContentDescription("Fixture GIF 1").assertExists()
        assertTrue(asked.isEmpty())
    }

    @Test
    fun aShortPageWithMoreAsksForTheNextOnceAndNotWhileOneIsOnItsWay() {
        show(GifPanel.Results(items(4), more = true))
        compose.waitForIdle()
        assertEquals(1, more)
    }

    @Test
    fun noMoreWhileAPageIsOnItsWayOrWhenThereIsNone() {
        show(GifPanel.Results(items(4), more = true, loadingMore = true))
        compose.waitForIdle()
        assertEquals(0, more)
    }

    @Test
    fun aFailedPageIsAskedForOnceAndThenOnlyByTryAgain() {
        var panel by mutableStateOf<GifPanel>(GifPanel.Results(items(4), more = true))
        showLive { panel }
        compose.waitForIdle()
        assertEquals(1, more)
        // The page on its way, then failed: the flag going back asks for nothing.
        panel = GifPanel.Results(items(4), more = true, loadingMore = true)
        compose.waitForIdle()
        panel = GifPanel.Results(items(4), more = true, moreFailed = true)
        compose.waitForIdle()
        assertEquals(1, more)
        compose.onNodeWithText(GifPickerText.MORE_FAILED).assertExists()
        compose.onNodeWithText(GifPickerText.TRY_AGAIN).performClick()
        compose.waitForIdle()
        assertEquals(2, more)
    }

    @Test
    fun aVeryFastFailureNeitherLoopsNorStalls() {
        var panel by mutableStateOf<GifPanel>(GifPanel.Results(items(4), more = true))
        showLive { panel }
        compose.waitForIdle()
        assertEquals(1, more)
        // The loading flag never showed: the list is the same but for the failure.
        panel = GifPanel.Results(items(4), more = true, moreFailed = true)
        compose.waitForIdle()
        assertEquals(1, more)
        compose.onNodeWithText(GifPickerText.TRY_AGAIN).assertExists()
        // And a page that came and went with no change asks nothing more either.
        panel = GifPanel.Results(items(4), more = true, loadingMore = true)
        compose.waitForIdle()
        panel = GifPanel.Results(items(4), more = true)
        compose.waitForIdle()
        assertEquals(1, more)
    }

    private fun showLive(panel: () -> GifPanel) {
        compose.setContent {
            SemaphoreTheme(STORY_THEMES.first().palette) {
                KitRoot {
                    CompositionLocalProvider(LocalRemotePictures provides RemotePictures { _, _ -> MutableStateFlow(RemotePicture.Loading) }) {
                        GifPicker(panel(), "", {}, { picked += it }, { more++ }, { retried++ }, { allowed++ })
                    }
                }
            }
        }
    }
}
