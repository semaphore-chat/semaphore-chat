// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import androidx.activity.ComponentActivity
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.platform.WindowInfo
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.TouchInjectionScope
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.click
import androidx.compose.ui.test.getUnclippedBoundsInRoot
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasScrollAction
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.performTouchInput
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
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.dp
import app.semaphorechat.android.kit.Dialog
import app.semaphorechat.android.kit.LocalSheetWatch
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.kit.SheetWatch
import app.semaphorechat.android.kit.stories.STORY_THEMES
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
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
        onCloseQuestion = { device, revision -> calls += "close $device $revision" },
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
        // Taken: the field is emptied while the dialog stays.
        taken = true
        field().performTextInput("efgh")
        rule.onAllNodesWithText("Use your recovery key").let { it[it.fetchSemanticsNodes().lastIndex] }.performClick()
        rule.onNodeWithText("efgh", substring = true, ignoreCase = true).assertDoesNotExist()
        assertEquals(2, calls.size)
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

    private fun back() = rule.runOnUiThread { rule.activity.onBackPressedDispatcher.onBackPressed() }

    /** Outside the panel: on the scrim. */
    private fun scrim(touch: TouchInjectionScope.() -> Unit) = rule.onRoot().performTouchInput(touch)

    private fun frames() = repeat(4) {
        rule.mainClock.advanceTimeByFrame()
        rule.waitForIdle()
    }

    @Test
    fun backAndTheScrimCloseTheQuestionOnlyOnceItHasRested() {
        rule.mainClock.autoAdvance = false
        themed { E2eeQuestionDialog(E2EE_ASKING, 500, actions) }
        frames()
        back()
        scrim { click(Offset(5f, 5f)) }
        rule.mainClock.advanceTimeBy(700)
        assertEquals(emptyList<String>(), calls)
        back()
        scrim { click(Offset(5f, 5f)) }
        rule.mainClock.advanceTimeBy(100)
        assertEquals(listOf("close d-new 1", "close d-new 1"), calls)
    }

    @Test
    fun aPressThatBeginsBeforeTheQuestionHasRestedCountsForNothing() {
        rule.mainClock.autoAdvance = false
        themed { E2eeQuestionDialog(E2EE_ASKING, 500, actions) }
        frames()
        scrim { down(Offset(5f, 5f)) }
        rule.mainClock.advanceTimeBy(700)
        scrim { up() }
        rule.mainClock.advanceTimeBy(100)
        assertEquals("on the scrim", emptyList<String>(), calls)
    }

    @Test
    fun aPressOnAButtonBegunBeforeItWasEnabledCountsForNothing() {
        rule.mainClock.autoAdvance = false
        themed { E2eeQuestionDialog(E2EE_ASKING, 500, actions) }
        frames()
        val yes = rule.onNodeWithText("Yes, that's me")
        yes.performTouchInput { down(center) }
        rule.mainClock.advanceTimeBy(700)
        yes.performTouchInput { up() }
        rule.mainClock.advanceTimeBy(100)
        assertEquals(emptyList<String>(), calls)
    }

    @Test
    fun aPressHeldWhileTheQuestionChangesCountsForNothing() {
        var asking by mutableStateOf(E2EE_ASKING)
        themed { E2eeQuestionDialog(asking, 0, actions) }
        val yes = rule.onNodeWithText("Yes, that's me")
        yes.performTouchInput { down(center) }
        rule.runOnUiThread { asking = E2EE_ASKING.copy(revision = 2) }
        rule.waitForIdle()
        yes.performTouchInput { up() }
        rule.waitForIdle()
        assertEquals(emptyList<String>(), calls)
    }

    @Test
    fun aPressThatSlidOffLeavesNoMarkOnTheNextActivation() {
        var asking by mutableStateOf(E2EE_ASKING)
        themed { E2eeQuestionDialog(asking, 0, actions) }
        val yes = rule.onNodeWithText("Yes, that's me")
        yes.performTouchInput {
            down(center)
            moveTo(Offset(center.x, -400f))
            up()
        }
        rule.runOnUiThread { asking = E2EE_ASKING.copy(revision = 2) }
        rule.waitForIdle()
        // As a screen reader does it: no finger.
        yes.performSemanticsAction(SemanticsActions.OnClick)
        rule.waitForIdle()
        assertEquals(listOf("yes d-new 2"), calls)
    }

    @Test
    fun aWindowThatLostFocusMakesTheQuestionRestAgain() {
        var focused by mutableStateOf(true)
        val window = object : WindowInfo {
            override val isWindowFocused get() = focused
        }
        rule.mainClock.autoAdvance = false
        themed { CompositionLocalProvider(LocalWindowInfo provides window) { E2eeQuestionDialog(E2EE_ASKING, 500, actions) } }
        frames()
        rule.mainClock.advanceTimeBy(700)
        val yes = rule.onNodeWithText("Yes, that's me")
        yes.assertIsEnabled()
        rule.runOnUiThread { focused = false }
        frames()
        yes.assertIsNotEnabled()
        rule.mainClock.advanceTimeBy(700)
        yes.assertIsNotEnabled()
        rule.runOnUiThread { focused = true }
        frames()
        yes.assertIsNotEnabled()
        rule.mainClock.advanceTimeBy(700)
        yes.assertIsEnabled()
    }

    private fun largeFont(content: @Composable () -> Unit) = themed {
        val density = LocalDensity.current
        CompositionLocalProvider(LocalDensity provides Density(density.density, fontScale = 2f), content = content)
    }

    @Test
    @Config(qualifiers = "w800dp-h360dp-xhdpi")
    fun onALowScreenTheQuestionKeepsReadableTextAboveItsButtons() {
        largeFont { E2eeQuestionDialog(E2EE_ASKING, 0, actions) }
        // The content's own scroll, inside the panel's.
        rule.onNode(hasScrollAction() and hasAnyAncestor(hasScrollAction()), useUnmergedTree = true)
            .assertHeightIsAtLeast(160.dp)
        rule.onNodeWithText("Yes, that's me").performScrollTo().assertIsDisplayed().performClick()
        assertEquals(listOf("yes d-new 1"), calls)
    }

    @Test
    @Config(qualifiers = "w800dp-h360dp-xhdpi")
    fun onALowScreenANewErrorLineIsScrolledTo() {
        var dialog by mutableStateOf<E2eeDialog>(E2eeDialog.Recover())
        largeFont { SessionsScreen(sessions, SessionsActions(), {}, section(dialog), actions) }
        rule.waitForIdle()
        dialog = E2eeDialog.Recover(line = "That did not work")
        rule.waitForIdle()
        // Unmerged: the panel merges its texts, and is itself always displayed.
        rule.onNodeWithText("That did not work", useUnmergedTree = true).assertIsDisplayed()
    }

    @Test
    fun aRowsLinesFollowItsDateAndTheNextDeviceStandsApart() {
        val two = SessionsModel(
            Load.Ready(listOf(SessionItem("s2", "Firefox", "Yesterday", false), SessionItem("s3", "Desktop", "Today", false))),
        )
        val section = E2eeSection(text = TEST_E2EE_TEXT, devices = listOf(E2eeDeviceRow("d2", "s2", listed = true)))
        themed { SessionsScreen(two, SessionsActions(), {}, section, actions) }
        fun bounds(text: String) = rule.onNodeWithText(text).getUnclippedBoundsInRoot()
        val line = bounds(TEST_E2EE_TEXT.canRead)
        val under = line.top - bounds("Yesterday").bottom
        val apart = bounds("Desktop").top - line.bottom
        assertTrue("$under under the date", under <= 1.dp)
        assertTrue("$apart to the next device", apart >= 12.dp)
    }

    @Test
    fun aDeviceBeingRemovedShowsItOnItsSignOut() {
        page(E2eeSection(text = TEST_E2EE_TEXT, devices = listOf(E2eeDeviceRow("d2", "s2", listed = true, removing = true))))
        rule.onNodeWithContentDescription("Sign out of Firefox").assertIsNotEnabled()
    }
}
