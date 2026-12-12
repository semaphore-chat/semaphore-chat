// Semaphore Chat's Android Compose kit. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.kit.chat

import androidx.activity.ComponentActivity
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.click
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.swipeDown
import androidx.compose.ui.test.swipeLeft
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.kit.stories.StoryPalettes
import kotlinx.coroutines.flow.MutableStateFlow
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/** The viewer: its bar, stepping, the accessibility actions, Back and Close, swipe to close, its states. */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [34], qualifiers = "w360dp-h800dp-xhdpi")
class MediaViewerTest {
    @get:Rule
    val compose = createAndroidComposeRule<ComponentActivity>()

    private val palette = StoryPalettes.palette("#8E75FF", "dark", "minimal")
    private val image = ImageBitmap(64, 48)

    private fun item(id: String, name: String = "$id.png") = MediaItem(id, name, "image/png", video = false, thumbnail = true)

    private val three = listOf(item("a", "sunset.png"), item("b", "beach.png"), item("c", "dunes.png"))

    private class Calls {
        var closed = 0
        var shared = 0
        var saved = 0
        val indexes = mutableListOf<Int>()
    }

    private fun show(
        items: List<MediaItem> = three,
        index: Int = 0,
        full: (String) -> RemotePicture = { RemotePicture.Still(image) },
        tile: (String) -> ImageLoad = { ImageLoad.Ready(image) },
    ): Calls {
        val calls = Calls()
        compose.setContent {
            SemaphoreTheme(palette) {
                KitRoot {
                    CompositionLocalProvider(
                        LocalAttachmentImages provides AttachmentImages { id, _, _ -> MutableStateFlow(tile(id)) },
                        LocalViewerPictures provides ViewerPictures { id, _, _ -> MutableStateFlow(full(id)) },
                    ) {
                        MediaViewer(
                            items,
                            index,
                            onIndexChange = { calls.indexes += it },
                            onClose = { calls.closed++ },
                            onShare = { calls.shared++ },
                            onSave = { calls.saved++ },
                        )
                    }
                }
            }
        }
        compose.waitForIdle()
        return calls
    }

    @Test
    fun theBarNamesThePictureAndCountsThem() {
        show(index = 1)
        compose.onNodeWithText("beach.png").assertIsDisplayed()
        compose.onNodeWithText("2 of 3").assertIsDisplayed()
    }

    @Test
    fun oneAloneHasNoCount() {
        show(items = listOf(item("a", "sunset.png")))
        compose.onNodeWithText("sunset.png").assertIsDisplayed()
        compose.onNodeWithText("1 of 1").assertDoesNotExist()
    }

    @Test
    fun aSwipeStepsToTheNext() {
        val calls = show()
        compose.onNodeWithTag("media-viewer").performTouchInput { swipeLeft() }
        compose.waitForIdle()
        compose.onNodeWithText("2 of 3").assertIsDisplayed()
        compose.onNodeWithText("beach.png").assertIsDisplayed()
        assertEquals(1, calls.indexes.last())
    }

    @Test
    fun accessibilityActionsStepWithoutAGesture() {
        show()
        val next = SemanticsMatcher("has Next") { node ->
            node.config.getOrNull(SemanticsActions.CustomActions)?.any { it.label == MediaViewerText.NEXT } == true
        }
        val firstPage = compose.onNode(next and SemanticsMatcher("no Previous") { node ->
            node.config.getOrNull(SemanticsActions.CustomActions)?.none { it.label == MediaViewerText.PREVIOUS } == true
        })
        compose.runOnIdle {
            firstPage.fetchSemanticsNode().config[SemanticsActions.CustomActions]
                .single { it.label == MediaViewerText.NEXT }.action()
        }
        compose.waitForIdle()
        compose.onNodeWithText("2 of 3").assertIsDisplayed()
    }

    @Test
    fun closeShareAndSaveAskTheScreen() {
        val calls = show()
        compose.onNodeWithContentDescription(MediaViewerText.SHARE).performClick()
        compose.onNodeWithContentDescription(MediaViewerText.SAVE).performClick()
        compose.onNodeWithContentDescription(MediaViewerText.CLOSE).performClick()
        assertEquals(1, calls.shared)
        assertEquals(1, calls.saved)
        assertEquals(1, calls.closed)
    }

    @Test
    fun backCloses() {
        val calls = show()
        compose.runOnIdle { compose.activity.onBackPressedDispatcher.onBackPressed() }
        assertEquals(1, calls.closed)
    }

    @Test
    fun aDragDownClosesIt() {
        val calls = show()
        compose.onNodeWithTag("media-viewer").performTouchInput { swipeDown(startY = centerY, endY = bottom) }
        compose.waitForIdle()
        assertEquals(1, calls.closed)
    }

    @Test
    fun aTapHidesTheBarsAndAnotherBringsThemBack() {
        show()
        compose.onNodeWithTag("media-viewer").performTouchInput { click(center) }
        // A tap waits out the double tap's window before it counts.
        compose.mainClock.advanceTimeBy(1_000)
        compose.waitForIdle()
        compose.onNodeWithContentDescription(MediaViewerText.CLOSE).assertDoesNotExist()
        compose.onNodeWithTag("media-viewer").performTouchInput { click(center) }
        compose.mainClock.advanceTimeBy(1_000)
        compose.waitForIdle()
        compose.onNodeWithContentDescription(MediaViewerText.CLOSE).assertIsDisplayed()
    }

    @Test
    fun whileTheFullPictureLoadsTheTilesShowsWithASpinner() {
        show(full = { RemotePicture.Loading })
        compose.onNodeWithContentDescription(MediaViewerText.loading("sunset.png")).assertExists()
        compose.onNodeWithContentDescription("sunset.png").assertExists()
    }

    @Test
    fun aPictureThatFailsSaysSo() {
        show(full = { RemotePicture.Failed }, tile = { ImageLoad.Failed })
        compose.onNodeWithText(MediaViewerText.FAILED).assertIsDisplayed()
        // Save and Share still try: they fetch the file again.
        compose.onNodeWithContentDescription(MediaViewerText.SAVE).assertIsDisplayed()
    }

    @Test
    fun aVideoPageGivesItsPlayerTheActivePage() {
        val seen = mutableListOf<Pair<String, Boolean>>()
        val clip = MediaItem("v", "clip.mp4", "video/mp4", video = true, thumbnail = false)
        compose.setContent {
            SemaphoreTheme(palette) {
                KitRoot {
                    MediaViewer(
                        listOf(clip, item("b")),
                        0,
                        onIndexChange = {},
                        onClose = {},
                        onShare = {},
                        onSave = {},
                        video = { media, active, _ -> seen += media.fileId to active },
                    )
                }
            }
        }
        compose.waitForIdle()
        assertTrue(seen.contains("v" to true))
    }
}
