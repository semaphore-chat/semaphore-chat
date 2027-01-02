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
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.click
import androidx.compose.ui.test.isToggleable
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.unit.Density
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.kit.stories.STORY_THEMES
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h800dp-xhdpi")
class E2eeRecoveryScreensTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private val calls = mutableListOf<String>()
    private val actions = E2eeActions(
        onClose = { calls += "close" },
        onRecovery = { calls += "recovery $it" },
        onMakeKey = { calls += "make" },
        onCopyKey = { calls += "copy ${it.reveal()}" },
        onWroteKey = { calls += "wrote" },
        onBackToKey = { calls += "back" },
        onConfirmKey = { calls += "confirm $it" },
        onRemoveKey = { calls += "remove" },
        onOlder = { calls += "older $it" },
    )

    private val key = "ABCD-EFGH-JKMN-PQRS-TVWX-YZ01-2345-6789"
    private val shown = E2eeDialog.KeyShown(1, E2eeSecret(key), replaces = false)
    private val sessions = SessionsModel(Load.Ready(listOf(SessionItem("s1", "Pixel", "Active now", true))))

    private fun themed(content: @Composable () -> Unit) =
        rule.setContent { SemaphoreTheme(STORY_THEMES.first().palette, content = content) }

    private fun largeFont(content: @Composable () -> Unit) = themed {
        val density = LocalDensity.current
        CompositionLocalProvider(LocalDensity provides Density(density.density, fontScale = 2f), content = content)
    }

    private var dialog by mutableStateOf<E2eeDialog?>(null)

    private fun section(block: E2eeRecoveryBlock? = null) = E2eeSection(text = TEST_E2EE_TEXT, dialog = dialog, recovery = block)

    private fun page(block: E2eeRecoveryBlock? = null) = themed {
        SessionsScreen(sessions, SessionsActions(), {}, section(block), actions)
    }

    private fun back() = rule.runOnUiThread { rule.activity.onBackPressedDispatcher.onBackPressed() }

    private fun scrim() = rule.onRoot().performTouchInput { click(Offset(5f, 5f)) }

    private fun frames() = repeat(4) {
        rule.mainClock.advanceTimeByFrame()
        rule.waitForIdle()
    }

    private fun pressed(vararg expected: String) {
        rule.waitForIdle()
        assertEquals(expected.toList(), calls)
        calls.clear()
    }

    @Test
    fun thePagesButtonsSayWhichTheyAre() {
        page(
            E2eeRecoveryBlock(
                "It brings your messages back.",
                warning = "Keep a copy.",
                buttons = listOf(
                    E2eeRecoveryButton(E2eeRecoveryAction.Make, "Make a recovery key"),
                    E2eeRecoveryButton(E2eeRecoveryAction.Later, "Later", busy = true),
                ),
            ),
        )
        rule.onNodeWithText("Keep a copy.").assertExists()
        rule.onNodeWithTag(E2eeTags.recovery(E2eeRecoveryAction.Make)).performScrollTo().performClick()
        rule.onNodeWithTag(E2eeTags.recovery(E2eeRecoveryAction.Later)).assertIsNotEnabled()
        pressed("recovery Make")
    }

    @Test
    fun theKeyIsCopiedAndNothingBesideTheDialogClosesIt() {
        dialog = shown
        page()
        rule.onNodeWithText("ABCD  EFGH").assertExists()
        rule.onNodeWithText("Copy").performScrollTo().performClick()
        pressed("copy $key")
        scrim()
        pressed()
        rule.onNodeWithText("Share", substring = true).assertDoesNotExist()
        rule.onNodeWithText("I wrote it down").performScrollTo().performClick()
        pressed("wrote")
        back()
        pressed("close")
    }

    /** The second tap of a double tap on "Make" lands on what came next. */
    @Test
    fun aKeyBeingMadeIsNotCancelledBesideItsDialog() {
        dialog = E2eeDialog.KeyMaking
        page()
        frames()
        scrim()
        frames()
        pressed()
        back()
        frames()
        pressed("close")
    }

    @Test
    fun cancelAndCopyOfANewKeyWaitUntilItHasRested() {
        rule.mainClock.autoAdvance = false
        dialog = shown.copy(rest = 500)
        page()
        frames()
        rule.onNodeWithText(TEST_E2EE_TEXT.cancel).assertIsNotEnabled()
        rule.onNodeWithText(TEST_E2EE_TEXT.copy).assertIsNotEnabled()
        rule.mainClock.advanceTimeBy(700)
        frames()
        rule.onNodeWithText(TEST_E2EE_TEXT.copy).performScrollTo().performClick()
        frames()
        rule.onNodeWithText(TEST_E2EE_TEXT.cancel).performScrollTo().performClick()
        frames()
        pressed("copy $key", "close")
    }

    @Test
    fun theLastGroupsAreHandedOverAndBackShowsTheKeyAgain() {
        dialog = E2eeDialog.KeyCheck(shown)
        page()
        rule.onNodeWithText("Done").assertIsNotEnabled()
        rule.onNodeWithText("ABCD  EFGH").assertDoesNotExist()
        rule.onNode(hasSetTextAction()).performTextInput("2345-6789")
        scrim()
        pressed()
        rule.onNodeWithText("Done").performScrollTo().assertIsEnabled().performClick()
        pressed("confirm 2345-6789")
        back()
        pressed("back")
        // Gone with the step: it is kept nowhere else.
        dialog = shown
        rule.waitForIdle()
        dialog = E2eeDialog.KeyCheck(shown)
        rule.waitForIdle()
        rule.onNodeWithText("Done").assertIsNotEnabled()
    }

    @Test
    fun whileTheKeyIsSentBackCancelsAndNothingElsePresses() {
        dialog = E2eeDialog.KeyCheck(shown, busy = true)
        page()
        rule.onNodeWithText("Back").assertIsNotEnabled()
        back()
        pressed("close")
    }

    @Test
    fun removingWaitsUntilItsQuestionHasRested() {
        dialog = E2eeDialog.KeyRemove("rk", olderFirst = true, rest = 500)
        rule.mainClock.autoAdvance = false
        page()
        frames()
        rule.onNodeWithText(TEST_E2EE_TEXT.recoveryOlderFirst).assertExists()
        val all = rule.onAllNodesWithText("Remove recovery key")
        val remove = all[all.fetchSemanticsNodes().lastIndex]
        remove.assertIsNotEnabled()
        remove.performTouchInput { down(center) }
        rule.mainClock.advanceTimeBy(700)
        remove.performTouchInput { up() }
        rule.mainClock.advanceTimeBy(100)
        assertEquals(emptyList<String>(), calls)
    }

    @Test
    fun theSwitchTakesNoPressThatBeganBeforeTheQuestionRested() {
        rule.mainClock.autoAdvance = false
        themed { E2eeQuestionDialog(E2EE_ASKING, 500, actions) }
        frames()
        val switch = rule.onNode(isToggleable())
        switch.performTouchInput { down(center) }
        rule.mainClock.advanceTimeBy(700)
        switch.performTouchInput { up() }
        rule.mainClock.advanceTimeBy(100)
        assertEquals(emptyList<String>(), calls)
        switch.performClick()
        rule.mainClock.advanceTimeBy(100)
        assertEquals(listOf("older false"), calls)
    }

    // ----- signing out ---------------------------------------------------------------------------

    private val question = SignOutPhase.Keys(
        warning = "This is your last device.",
        keep = "Keep the keys",
        delete = "Delete them",
        cancel = "Cancel",
        rest = 500,
    )

    private var phase by mutableStateOf<SignOutPhase>(question)

    @Composable
    private fun SignOut() = SignOutDialog(
        phase,
        onConfirm = { calls += "confirm" },
        onCancel = { calls += "cancel" },
        onChoose = { calls += "choose $it" },
        onTryAgain = { calls += "again" },
    )

    @Test
    fun keepAndDeleteCancelByBackAndScrimOnlyOnceTheQuestionHasRested() {
        rule.mainClock.autoAdvance = false
        themed { SignOut() }
        frames()
        val delete = rule.onNodeWithText("Delete them")
        delete.assertIsNotEnabled()
        back()
        scrim()
        delete.performTouchInput { down(center) }
        rule.mainClock.advanceTimeBy(700)
        delete.performTouchInput { up() }
        rule.mainClock.advanceTimeBy(100)
        assertEquals(emptyList<String>(), calls)
        delete.performClick()
        rule.onNodeWithText("Keep the keys").performClick()
        back()
        rule.mainClock.advanceTimeBy(100)
        assertEquals(listOf("choose Delete", "choose Keep", "cancel"), calls)
    }

    @Test
    fun aChoiceUnderWayTakesNoOtherAndNoCancel() {
        phase = question.copy(busy = SignOutChoice.Keep, rest = 0)
        themed { SignOut() }
        rule.onNodeWithText("Delete them").assertIsNotEnabled()
        rule.onNodeWithText("Cancel").assertIsNotEnabled()
        back()
        scrim()
        pressed()
    }

    @Test
    fun aDeletionShowsProgressWithNothingToChooseButTryingAgain() {
        phase = SignOutPhase.Deleting("Deleting the keys")
        themed { SignOut() }
        rule.onNodeWithText("Deleting the keys").assertIsDisplayed()
        rule.onNodeWithText("Cancel").assertDoesNotExist()
        rule.onNodeWithText("Try again").assertDoesNotExist()
        back()
        scrim()
        pressed()
        phase = SignOutPhase.Deleting("Deleting the keys", "Try again")
        rule.onNodeWithText("Try again").performClick()
        pressed("again")
    }

    @Test
    fun whatBecameOfTheKeysIsClosedWithDone() {
        phase = SignOutPhase.Said("This device keeps its encryption keys.", "Done")
        themed { SignOut() }
        rule.onNodeWithText("This device keeps its encryption keys.").assertIsDisplayed()
        rule.onNodeWithText("Done").performClick()
        pressed("cancel")
    }

    @Test
    fun withNothingToAskItIsTheOldConfirm() {
        phase = SignOutPhase.Confirming
        themed { SignOut() }
        rule.onNodeWithText(SettingsText.SIGN_OUT_BODY).assertIsDisplayed()
        rule.onNodeWithText(SettingsText.SIGN_OUT).performClick()
        pressed("confirm")
    }

    @Test
    @Config(qualifiers = "w800dp-h360dp-xhdpi")
    fun onALowScreenWithLargeTextTheKeysButtonsAreReached() {
        dialog = shown
        largeFont { SessionsScreen(sessions, SessionsActions(), {}, section(), actions) }
        rule.onNodeWithText("I wrote it down").performScrollTo().assertIsDisplayed().performClick()
        pressed("wrote")
    }

    @Test
    @Config(qualifiers = "w800dp-h360dp-xhdpi")
    fun onALowScreenWithLargeTextTheSignOutChoicesAreReached() {
        phase = question.copy(rest = 0)
        largeFont { SignOut() }
        rule.onNodeWithText("Delete them").performScrollTo().assertIsDisplayed().performClick()
        pressed("choose Delete")
    }
}
