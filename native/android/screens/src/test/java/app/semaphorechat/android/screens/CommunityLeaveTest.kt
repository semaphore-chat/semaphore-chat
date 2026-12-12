// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import androidx.activity.ComponentActivity
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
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

/** Leave community: the menu, the question naming the community, and the owner's refusal. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h800dp-xhdpi")
class CommunityLeaveTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private val lumen = CommunitySummary("c-lumen", "Lumen Studio")

    private fun lounge(phase: () -> CommunityLeaveModel, actions: CommunityLeaveActions?) = rule.setContent {
        SemaphoreTheme(STORY_THEMES.first().palette) {
            KitRoot {
                LoungeScreen(
                    communities = Load.Ready(listOf(lumen)),
                    home = CommunityHomeModel(lumen, Load.Ready(CommunityChannels(emptyList(), emptyList()))),
                    allOpen = false,
                    sheetQuery = "",
                    onSheetQuery = {},
                    onOpenCommunity = {},
                    onOpenAll = {},
                    onCloseAll = {},
                    onOpenChannel = {},
                    onRetry = {},
                    onOpenWeb = {},
                    leave = phase(),
                    leaveActions = actions,
                )
            }
        }
    }

    @Test
    fun theMenuAsksFirstThenConfirmsAndCancelStaysIn() {
        var phase by mutableStateOf<LeavePhase>(LeavePhase.Idle)
        var confirmed = 0
        val actions = CommunityLeaveActions(
            onAsk = { phase = LeavePhase.Confirming },
            onConfirm = { confirmed++ },
            onCancel = { phase = LeavePhase.Idle },
        )
        lounge({ CommunityLeaveModel(phase) }, actions)
        rule.onNodeWithContentDescription(LoungeText.menuLabel("Lumen Studio")).performClick()
        rule.onNodeWithTag("community-leave").performClick()
        rule.onNodeWithText("Leave Lumen Studio?").assertExists()
        rule.onNodeWithText(LoungeText.LEAVE_BODY).assertExists()
        rule.onNodeWithText("Cancel").performClick()
        rule.onNodeWithText("Leave Lumen Studio?").assertDoesNotExist()
        assertEquals(0, confirmed)
        rule.onNodeWithContentDescription(LoungeText.menuLabel("Lumen Studio")).performClick()
        rule.onNodeWithTag("community-leave").performClick()
        // The sheet closed as the question opened; its button confirms.
        rule.onNodeWithTag("community-leave").assertDoesNotExist()
        rule.onNodeWithText(LoungeText.LEAVE).performClick()
        assertEquals(1, confirmed)
    }

    @Test
    fun inACallTheQuestionSaysTheCallEndsAndARefusalStaysInIt() {
        val refusal = "The owner can't leave the community. Transfer ownership first, or delete the community."
        var model by mutableStateOf(CommunityLeaveModel(LeavePhase.Confirming, inCall = true))
        lounge({ model }, CommunityLeaveActions({}, {}, {}))
        rule.onNodeWithText(LoungeText.leaveBody(inCall = true)).assertExists()
        model = CommunityLeaveModel(LeavePhase.Failed(refusal), inCall = true)
        rule.onNodeWithText(refusal).assertExists()
        rule.onNodeWithText("Leave Lumen Studio?").assertExists()
    }

    @Test
    fun withoutLeavingThereIsNoMenu() {
        lounge({ CommunityLeaveModel() }, null)
        rule.onNodeWithContentDescription(LoungeText.menuLabel("Lumen Studio")).assertDoesNotExist()
    }

    @Test
    fun theTitleNamesTheCommunity() {
        assertEquals("Leave Lumen Studio?", LoungeText.leaveTitle(" Lumen Studio "))
        assertEquals("Leave this community?", LoungeText.leaveTitle(""))
        assertEquals("${LoungeText.LEAVE_BODY} ${LoungeText.LEAVE_IN_CALL}", LoungeText.leaveBody(true))
    }
}
