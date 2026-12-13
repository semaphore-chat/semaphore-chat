// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import androidx.activity.ComponentActivity
import androidx.compose.foundation.layout.Column
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTouchInput
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.kit.stories.STORY_THEMES
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** The moderation group, the members long press, the long-press sheet and the dialogs, as a moderator meets them. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h800dp-xhdpi")
class ModerationSheetsTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private fun themed(content: @androidx.compose.runtime.Composable () -> Unit) =
        rule.setContent { SemaphoreTheme(STORY_THEMES.first().palette) { KitRoot { content() } } }

    private fun row(action: ModAction) = rule.onNode(hasTestTag(ModerationText.rowTag(action)) and hasClickAction())

    @Test
    fun theGroupRunsEachActionAndARankBlockedOneIsOffWithWhy() {
        val picked = mutableListOf<ModAction>()
        themed {
            Column {
                ProfileModeration(
                    MemberModerationModel(listOf(ModerationRow(ModAction.Kick), ModerationRow(ModAction.Timeout), ModerationRow(ModAction.Ban, Blocked.Rank))),
                ) { picked += it }
            }
        }
        rule.onNodeWithText(ModerationText.SECTION).assertExists()
        row(ModAction.Kick).performClick()
        row(ModAction.Timeout).performClick()
        row(ModAction.Ban).assertIsNotEnabled()
        rule.onNodeWithText(ModerationText.RANK).assertExists()
        row(ModAction.Ban).performClick()
        assertEquals(listOf(ModAction.Kick, ModAction.Timeout), picked)
    }

    @Test
    fun noGroupWhileCoreChecksOrForSomeoneWhoMayDoNothing() {
        themed {
            Column {
                ProfileModeration(MemberModerationModel(null)) {}
                ProfileModeration(MemberModerationModel(emptyList())) {}
            }
        }
        rule.onNodeWithTag(ModerationText.GROUP_TAG).assertDoesNotExist()
    }

    @Test
    fun aLongPressOnAMemberRowAsksForTheirActions() {
        val pressed = mutableListOf<String>()
        val opened = mutableListOf<String>()
        themed {
            MembersSheet(
                open = true,
                model = MembersModel(Load.Ready(listOf(MemberItem("u-bo", "Bo", online = true)))),
                onRetry = {},
                onClose = {},
                onOpen = { opened += it },
                onLongPress = { pressed += it.id },
            )
        }
        rule.onNodeWithText("Bo").performTouchInput { longClick() }
        assertEquals(listOf("u-bo"), pressed)
        rule.onNodeWithText("Bo").performClick()
        assertEquals(listOf("u-bo"), opened)
    }

    @Test
    fun theLongPressSheetOpensTheProfileOrAnAction() {
        var profile = 0
        val picked = mutableListOf<ModAction>()
        themed {
            MemberActionsSheet(
                open = true,
                name = "Bo",
                model = MemberModerationModel(listOf(ModerationRow(ModAction.Kick))),
                onProfile = { profile++ },
                onAction = { picked += it },
                onClose = {},
            )
        }
        rule.onNodeWithText(ModerationText.VIEW_PROFILE).performClick()
        row(ModAction.Kick).performClick()
        assertEquals(1, profile)
        assertEquals(listOf(ModAction.Kick), picked)
    }

    @Test
    fun aFailedCheckShowsWhyAndTriesAgainInsteadOfASkeletonForever() {
        var retries = 0
        themed {
            MemberActionsSheet(
                open = true,
                name = "Bo",
                model = MemberModerationModel(rows = null, failed = "Network down"),
                onProfile = {},
                onAction = {},
                onClose = {},
                onRetry = { retries++ },
            )
        }
        rule.onNodeWithText(ModerationText.CHECK_FAILED).assertExists()
        rule.onNodeWithText("Network down").assertExists()
        rule.onNodeWithText(ModerationText.VIEW_PROFILE).assertExists()
        rule.onNodeWithText(ModerationText.TRY_AGAIN).performClick()
        assertEquals(1, retries)
    }

    @Test
    fun theBanDialogSwitchesToTemporaryAndPicksALength() {
        val calls = mutableListOf<String>()
        themed {
            var model by remember {
                mutableStateOf(ModerationDialogModel.open(ModerationDialogKind.Ban, "Bo", listOf(3_600, 86_400, 604_800)))
            }
            ModerationDialog(
                model,
                ModerationDialogActions(
                    onPermanent = { model = model.copy(permanent = it) },
                    onSeconds = { model = model.copy(seconds = it) },
                    onReason = { model = model.copy(reason = it) },
                    onConfirm = { calls += "ban ${model.permanent} ${model.seconds} ${model.reason}" },
                ),
            )
        }
        rule.onNodeWithText("Ban Bo").assertExists()
        rule.onNodeWithText(ModerationText.sentence(ModerationDialogKind.Ban, permanent = true)).assertExists()
        rule.onNodeWithText(ModerationText.LENGTH).assertDoesNotExist()
        rule.onNodeWithText(ModerationText.TEMPORARY).performClick()
        rule.onNodeWithText(ModerationText.sentence(ModerationDialogKind.Ban, permanent = false)).assertExists()
        rule.onNodeWithText("1 day").performClick()
        rule.onNode(hasText("1 week") and hasClickAction()).performClick()
        rule.onNode(hasSetTextAction() and hasAnyAncestor(hasTestTag(ModerationText.REASON_TAG)), useUnmergedTree = true).performTextInput("raids")
        rule.onNode(hasText(ModerationText.confirm(ModerationDialogKind.Ban)) and hasClickAction()).performClick()
        assertEquals(listOf("ban false 604800 raids"), calls)
    }

    @Test
    fun aReasonOverTheCapHoldsTheButtonAndSaysWhy() {
        var confirmed = 0
        themed {
            ModerationDialog(
                ModerationDialogModel(ModerationDialogKind.Kick, "Bo", reason = "a".repeat(REASON_MAX + 1)),
                ModerationDialogActions(onConfirm = { confirmed++ }),
            )
        }
        rule.onNodeWithText(ModerationText.REASON_TOO_LONG, substring = true).assertExists()
        val kick = rule.onNode(hasText(ModerationText.confirm(ModerationDialogKind.Kick)) and hasClickAction())
        kick.assertIsNotEnabled()
        kick.performClick()
        assertEquals(0, confirmed)
    }

    @Test
    fun aBusyDialogCannotBeCancelled() {
        var cancelled = 0
        themed {
            ModerationDialog(
                ModerationDialogModel(ModerationDialogKind.Timeout, "Bo", seconds = 600, presets = listOf(600), busy = true),
                ModerationDialogActions(onCancel = { cancelled++ }),
            )
        }
        rule.onNodeWithText(ModerationText.CANCEL).performClick()
        assertEquals(0, cancelled)
    }

    @Test
    fun aFailureShowsInsideAndTheSameButtonTriesAgain() {
        var cancelled = 0
        themed {
            ModerationDialog(
                ModerationDialogModel(ModerationDialogKind.Timeout, "Bo", seconds = 600, presets = listOf(600), error = "Missing permissions"),
                ModerationDialogActions(onCancel = { cancelled++ }),
            )
        }
        rule.onNodeWithText("Missing permissions").assertExists()
        rule.onNode(hasText(ModerationText.confirm(ModerationDialogKind.Timeout)) and hasClickAction()).assertIsEnabled()
        rule.onNodeWithText(ModerationText.CANCEL).performClick()
        assertTrue(cancelled == 1)
    }
}
