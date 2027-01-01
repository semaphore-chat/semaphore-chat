// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import androidx.activity.ComponentActivity
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.assertHeightIsAtLeast
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.assertTextContains
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.unit.dp
import app.semaphorechat.android.kit.Dialog
import app.semaphorechat.android.kit.LocalSheetWatch
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.kit.SheetWatch
import app.semaphorechat.android.kit.stories.STORY_THEMES
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h800dp-xhdpi")
class E2eeScreensTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private val calls = mutableListOf<String>()
    private var taken = true
    private val actions = E2eeActions(
        onAnswer = { calls += "answer $it" },
        onWay = { calls += "way $it" },
        onRecover = {
            calls += "recover $it"
            taken
        },
        onStartOver = {
            calls += "startOver $it"
            true
        },
        onRemove = { calls += "remove $it" },
        onYes = { device, revision -> calls += "yes $device $revision" },
        onNo = { calls += "no $it" },
        onUseServerDevices = { calls += "use $it" },
    )

    private fun themed(content: @Composable () -> Unit) =
        rule.setContent { SemaphoreTheme(STORY_THEMES.first().palette, content = content) }

    private val sessions = SessionsModel(
        Load.Ready(listOf(SessionItem("s1", "Pixel", "Active now", true), SessionItem("s2", "Firefox", "Active now", false))),
    )

    private fun page(section: E2eeSection?) = themed { SessionsScreen(sessions, SessionsActions(), {}, section, actions) }

    private fun section(dialog: E2eeDialog? = null) = E2eeSection(
        text = TEST_E2EE_TEXT,
        state = E2eeStateLine("Waiting", warning = false),
        ways = listOf(E2eeWayButton(E2eeWay.UseRecoveryKey, "Use your recovery key"), E2eeWayButton(E2eeWay.StartOver, "Start over")),
        devices = listOf(E2eeDeviceRow("d2", "s2", listed = false, waiting = true)),
        dialog = dialog,
    )

    @Test
    fun withEncryptedChatsOffThePageIsAsItWas() {
        page(null)
        rule.onNodeWithTag(E2eeTags.THIS_DEVICE).assertDoesNotExist()
        rule.onNodeWithText("Is this you?").assertDoesNotExist()
        rule.onNodeWithText("Firefox").assertExists()
    }

    @Test
    fun onlyCoresWaysOutAreOfferedInItsOrder() {
        page(section())
        rule.onNodeWithTag(E2eeTags.way(E2eeWay.UseRecoveryKey)).performScrollTo().assertHeightIsAtLeast(48.dp).performClick()
        rule.onNodeWithTag(E2eeTags.way(E2eeWay.StartOver)).performScrollTo().performClick()
        rule.onNodeWithTag(E2eeTags.way(E2eeWay.SetUpAgain)).assertDoesNotExist()
        rule.onNodeWithText("Answer").performScrollTo().performClick()
        assertEquals(listOf("way UseRecoveryKey", "way StartOver", "answer d2"), calls)
    }

    @Test
    fun theKeyStaysUntilItIsTakenAndIsGoneWithTheDialog() {
        var dialog by mutableStateOf<E2eeDialog?>(E2eeDialog.Recover())
        themed { SessionsScreen(sessions, SessionsActions(), {}, section(dialog), actions) }
        val field = { rule.onNode(hasSetTextAction()) }
        taken = false
        field().performTextInput("abcd")
        rule.onAllNodesWithText("Use your recovery key")[rule.onAllNodesWithText("Use your recovery key").fetchSemanticsNodes().lastIndex].performClick()
        field().assertTextContains("ABCD", ignoreCase = true)
        dialog = null
        rule.waitForIdle()
        dialog = E2eeDialog.Recover()
        rule.waitForIdle()
        rule.onNodeWithText("abcd", ignoreCase = true).assertDoesNotExist()
        assertEquals(1, calls.size)
    }

    @Test
    fun theRemoveButtonWaitsForAChoice() {
        page(section(E2eeDialog.Choose(listOf(E2eeDeviceChoice("c1", "Old laptop", null, false)))))
        rule.onNodeWithText("Remove").assertIsNotEnabled()
    }

    @Test
    fun theQuestionTakesNoPressBeforeItsGuardHasPassed() {
        rule.mainClock.autoAdvance = false
        themed { E2eeQuestionDialog(E2EE_ASKING, 1_000, actions) }
        rule.mainClock.advanceTimeByFrame()
        rule.onNodeWithText("Yes, that's me").performClick()
        rule.mainClock.advanceTimeBy(1_500)
        assertEquals(emptyList<String>(), calls)
        rule.onNodeWithText("Yes, that's me").performClick()
        rule.mainClock.advanceTimeBy(100)
        assertEquals(listOf("yes d-new 1"), calls)
    }

    @Test
    fun anAnswerUnderWayDisablesBoth() {
        themed { E2eeQuestionDialog(E2EE_ASKING.copy(saying = true), 0, actions) }
        rule.waitForIdle()
        rule.onNodeWithText("No, sign it out").assertIsNotEnabled()
        rule.onNodeWithText("Cancel").assertDoesNotExist()
    }

    @Test
    fun startingOverSendsThePasswordOnce() {
        page(section(E2eeDialog.StartOver(E2eeStartStage.Password(null))))
        rule.onNode(hasSetTextAction()).performTextInput("pw")
        rule.onAllNodesWithText("Start over")[rule.onAllNodesWithText("Start over").fetchSemanticsNodes().lastIndex].assertIsEnabled().performClick()
        assertEquals(listOf("startOver pw"), calls)
        rule.onAllNodesWithText("pw").assertCountEquals(0)
    }

    @Test
    fun theNextDevicesQuestionRestsAgainAndItsButtonsAreDrawnDisabled() {
        var asking by mutableStateOf(E2EE_ASKING)
        rule.mainClock.autoAdvance = false
        themed { E2eeQuestionDialog(asking, 500, actions) }
        rule.mainClock.advanceTimeByFrame()
        rule.onNodeWithText("Yes, that's me").assertIsNotEnabled()
        rule.mainClock.advanceTimeBy(700)
        rule.onNodeWithText("Yes, that's me").assertIsEnabled().performClick()
        rule.runOnUiThread { asking = E2EE_ASKING.copy(device = "d-next", revision = 2) }
        rule.mainClock.advanceTimeByFrame()
        rule.mainClock.advanceTimeByFrame()
        rule.onNodeWithText("Yes, that's me").assertIsNotEnabled().performClick()
        rule.onNodeWithText("No, sign it out").assertIsNotEnabled()
        rule.mainClock.advanceTimeBy(100)
        assertEquals(listOf("yes d-new 1"), calls)
    }

    @Test
    fun theQuestionIsNotCountedAmongTheDialogsItWaitsFor() {
        val watch = SheetWatch()
        var other by mutableStateOf(false)
        themed {
            CompositionLocalProvider(LocalSheetWatch provides watch) {
                E2eeQuestionDialog(E2EE_ASKING, 0, actions)
                Dialog(open = other, onClose = {}, title = "Other") {}
            }
        }
        rule.waitForIdle()
        assertEquals(0, watch.dialogs)
        other = true
        rule.waitForIdle()
        assertEquals(1, watch.dialogs)
    }

    @Test
    fun aListThatChangesUnderTheDialogRestsItsButtonAndHandsOverWhatIsShown() {
        fun listed(doubt: String) = E2eeDialog.ServerDevices(listOf(E2eeDeviceChoice(doubt, "Laptop $doubt")), doubt = doubt, rest = 500)
        var dialog by mutableStateOf(listed("one"))
        rule.mainClock.autoAdvance = false
        themed { SessionsScreen(sessions, SessionsActions(), {}, section(dialog), actions) }
        val button = { rule.onAllNodesWithText(TEST_E2EE_TEXT.useServerDevices).let { it[it.fetchSemanticsNodes().lastIndex] } }
        rule.mainClock.advanceTimeByFrame()
        button().assertIsNotEnabled()
        rule.mainClock.advanceTimeBy(700)
        button().assertIsEnabled()
        rule.runOnUiThread { dialog = listed("two") }
        repeat(8) { rule.mainClock.advanceTimeByFrame(); rule.waitForIdle() }
        rule.onNodeWithText("Laptop two", substring = true).assertExists("the new list is not drawn")
        rule.mainClock.advanceTimeBy(100)
        button().assertIsNotEnabled()
        rule.mainClock.advanceTimeBy(700)
        button().assertIsEnabled().performClick()
        rule.mainClock.advanceTimeBy(100)
        assertEquals(listOf("use two"), calls)
    }

    @Test
    fun aKeptEntryIsShownWithItsNoteAndNotPicked() {
        page(section(E2eeDialog.Choose(listOf(E2eeDeviceChoice("c1", "Old laptop", null, false, "Kept", false)))))
        rule.onNodeWithText("Kept", substring = true).assertExists()
        rule.onNodeWithText("Old laptop", substring = true).assertIsNotEnabled()
    }
}
