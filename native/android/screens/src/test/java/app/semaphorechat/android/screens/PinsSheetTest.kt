// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import androidx.activity.ComponentActivity
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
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

/** The pinned messages sheet: its rows, states, a jump, Unpin and the channel sheet's row. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h800dp-xhdpi")
class PinsSheetTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    /** Friday 18 September 2026, 20:30 UTC. */
    private val format = ChatFormat.fixed(1_789_763_400_000L)

    private val pin = PinItem("m1", "p1", "u-ana", "Ana", sentAtMs = 1_789_763_400_000L - 3_600_000L, text = "Read the doc", files = 2)

    private fun sheet(model: PinsModel, actions: PinsActions = PinsActions()) = rule.setContent {
        SemaphoreTheme(STORY_THEMES.first().palette) { KitRoot { PinsSheet(open = true, model = model, format = format, actions = actions, onClose = {}) } }
    }

    @Test
    fun aRowSaysWhoWhenAndWhatAndJumps() {
        val jumped = mutableListOf<PinItem>()
        sheet(PinsModel(Load.Ready(listOf(pin))), PinsActions(onJump = { jumped += it }))
        rule.onNodeWithText(PinsText.TITLE).assertExists()
        rule.onNodeWithText("Read the doc · 2 files").assertExists()
        // The name is its own text, so its role colour doesn't take the time with it.
        rule.onNodeWithText("Ana").assertExists()
        rule.onNodeWithText("· ${format.listTime(pin.sentAtMs)}").assertExists()
        rule.onNodeWithContentDescription(PinsText.unpin("Ana")).assertDoesNotExist()
        rule.onNodeWithText("Read the doc · 2 files").performClick()
        assertEquals(listOf(pin), jumped)
    }

    @Test
    fun inTheSidePanelTheTimeMovesToTheSecondLine() {
        rule.setContent {
            SemaphoreTheme(STORY_THEMES.first().palette) {
                KitRoot { PinsSheet(open = true, model = PinsModel(Load.Ready(listOf(pin))), format = format, actions = PinsActions(), onClose = {}, inPanel = true) }
            }
        }
        // The panel is too narrow for the name and a date on one line.
        rule.onNodeWithText("Ana").assertExists()
        rule.onNodeWithText("· ${format.listTime(pin.sentAtMs)}").assertDoesNotExist()
        rule.onNodeWithText("${format.listTime(pin.sentAtMs)} · Read the doc · 2 files").assertExists()
    }

    @Test
    fun unpinIsThereForThoseWhoMay() {
        val unpinned = mutableListOf<PinItem>()
        sheet(PinsModel(Load.Ready(listOf(pin)), canUnpin = true), PinsActions(onUnpin = { unpinned += it }))
        rule.onNodeWithContentDescription(PinsText.unpin("Ana")).performClick()
        assertEquals(listOf(pin), unpinned)
    }

    @Test
    fun emptyFailedAndRefused() {
        var retried = 0
        sheet(PinsModel(Load.Failed("Service Unavailable (503)")), PinsActions(onRetry = { retried++ }))
        rule.onNodeWithText(PinsText.FAILED).assertExists()
        rule.onNodeWithText(PinsText.TRY_AGAIN).performClick()
        assertEquals(1, retried)
    }

    @Test
    fun emptySaysWhatWillShow() {
        sheet(PinsModel(Load.Ready(emptyList()), unpinFailed = true))
        rule.onNodeWithText(PinsText.EMPTY).assertExists()
        rule.onNodeWithText(PinsText.UNPIN_FAILED).assertExists()
    }

    @Test
    fun theSecondLineNamesFilesOrNoText() {
        assertEquals("No text", PinsText.secondary(pin.copy(text = "", files = 0)))
        assertEquals("1 file", PinsText.secondary(pin.copy(text = "", files = 1)))
        assertEquals("Read the doc", PinsText.secondary(pin.copy(files = 0)))
        assertEquals("a b", previewLine("⁦ a \n\t b ⁩"))
        assertEquals("", previewLine(" \n "))
    }

    @Test
    fun theChannelSheetCountsThePins() {
        var opened = 0
        rule.setContent {
            SemaphoreTheme(STORY_THEMES.first().palette) {
                KitRoot {
                    ChannelMenuSheet(
                        open = true,
                        model = ChannelMenuModel("general", pinnedCount = 4),
                        levelsOpen = false,
                        onLevelsOpenChange = {},
                        actions = ChannelMenuActions(onPins = { opened++ }),
                        onClose = {},
                    )
                }
            }
        }
        rule.onNodeWithText("Pinned messages (4)").performClick()
        assertEquals(1, opened)
    }
}
