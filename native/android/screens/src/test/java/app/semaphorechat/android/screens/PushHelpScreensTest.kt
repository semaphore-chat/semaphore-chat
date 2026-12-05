// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import androidx.activity.ComponentActivity
import androidx.compose.runtime.Composable
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.kit.stories.STORY_THEMES
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** The notification status card, the setup guide and the troubleshooter, as screens. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h800dp-xhdpi")
class PushHelpScreensTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private fun themed(content: @Composable () -> Unit) =
        rule.setContent { SemaphoreTheme(STORY_THEMES.first().palette) { KitRoot { content() } } }

    @Test
    fun theStatusCardsWordsAndButtonFollowTheStatus() {
        assertEquals(DeliveryCard("Push notifications are on (via ntfy)", PushHelpText.PUSH_ON_LINE, true, null), deliveryCard(DeliveryStatus.Push("ntfy")))
        assertEquals(DeliveryAction.SetUp, deliveryCard(DeliveryStatus.Background(BackgroundReason.NoDistributor)).action)
        assertEquals(null, deliveryCard(DeliveryStatus.Background(BackgroundReason.NoServerPush)).action)
        assertEquals(DeliveryAction.Choose, deliveryCard(DeliveryStatus.Background(BackgroundReason.ChooseDistributor)).action)
        assertEquals(DeliveryAction.Troubleshoot, deliveryCard(DeliveryStatus.Background(BackgroundReason.NotFinished)).action)
        assertEquals(DeliveryAction.SystemSettings, deliveryCard(DeliveryStatus.Off).action)
        assertEquals("Using a background connection", deliveryCard(DeliveryStatus.Background(BackgroundReason.NoDistributor)).title)
    }

    @Test
    fun theNotificationsSectionShowsTheCardAndOpensSetupAndTroubleshoot() {
        val actions = mutableListOf<String>()
        themed {
            NotificationsScreen(
                Load.Ready(NotificationsForm()),
                NotificationsActions(),
                onBack = {},
                delivery = Load.Ready(deliveryCard(DeliveryStatus.Off)),
                deliveryActions = DeliveryActions(
                    onAction = { actions += it.name },
                    onOpenSetup = { actions += "setup" },
                    onOpenTroubleshoot = { actions += "troubleshoot" },
                ),
            )
        }
        rule.onNodeWithText(PushHelpText.OFF_TITLE).assertExists()
        rule.onNodeWithTag(PushHelpTags.CARD_ACTION).performClick()
        rule.onNodeWithTag(PushHelpTags.SET_UP_ROW).performClick()
        rule.onNodeWithTag(PushHelpTags.TROUBLESHOOT_ROW).performClick()
        assertEquals(listOf("SystemSettings", "setup", "troubleshoot"), actions)
    }

    @Test
    fun whileTheStatusIsReadTheCardIsAPlaceholder() {
        themed { NotificationsScreen(Load.Ready(NotificationsForm()), NotificationsActions(), onBack = {}, delivery = Load.Loading) }
        rule.onNodeWithContentDescription(PushHelpText.CHECKING).assertExists()
    }

    @Test
    fun theSetupGuideOffersTheStoreAndThenAChoice() {
        var gets = 0
        themed { PushSetupScreen(Load.Ready(SetupStage.Install), SetupActions(onGetApp = { gets++ }), onBack = {}) }
        rule.onNodeWithText(PushHelpText.STEP_1).assertExists()
        rule.onNodeWithText(PushHelpText.STEP_3).assertExists()
        rule.onNodeWithTag(PushHelpTags.GET_APP).performClick()
        assertEquals(1, gets)
    }

    @Test
    fun choosingADistributorPassesItsPackage() {
        val chosen = mutableListOf<String>()
        val options = listOf(DistributorOption("io.heckel.ntfy", "ntfy"), DistributorOption("org.example.sunup", "Sunup"))
        themed { PushSetupScreen(Load.Ready(SetupStage.Choose(options, null)), SetupActions(onChoose = { chosen += it }), onBack = {}) }
        rule.onNodeWithText("Sunup").performClick()
        assertEquals(listOf("org.example.sunup"), chosen)
    }

    @Test
    fun aCheckRowsFixAndRunAgainReachTheActions() {
        val fixes = mutableListOf<CheckFix>()
        var again = 0
        val checks = listOf(
            PushCheck(PushCheckId.Permission, CheckStatus.Failed, PushHelpText.PERMISSION_ASK, CheckFix.RequestPermission),
            PushCheck(PushCheckId.Test, CheckStatus.NotRun, PushHelpText.TEST_IDLE, CheckFix.SendTest),
        )
        themed { PushTroubleshootScreen(TroubleshootModel(checks), TroubleshootActions(onRunAgain = { again++ }, onFix = { fixes += it }), onBack = {}) }
        rule.onNodeWithTag(PushHelpTags.fix(PushCheckId.Permission)).performClick()
        rule.onNodeWithTag(PushHelpTags.fix(PushCheckId.Test)).performClick()
        rule.onNodeWithContentDescription("Failed").assertExists()
        rule.onNodeWithTag(PushHelpTags.RUN_AGAIN).performScrollTo().performClick()
        assertEquals(listOf(CheckFix.RequestPermission, CheckFix.SendTest), fixes)
        assertEquals(1, again)
    }

    @Test
    fun aRunningCheckCannotBeFixedMeanwhile() {
        val checks = listOf(PushCheck(PushCheckId.Test, CheckStatus.Running, PushHelpText.TEST_WAITING, CheckFix.SendTest))
        themed { PushTroubleshootScreen(TroubleshootModel(checks), TroubleshootActions(), onBack = {}) }
        rule.onNodeWithTag(PushHelpTags.fix(PushCheckId.Test)).assertIsNotEnabled()
    }

    @Test
    fun theTestResultIsAPoliteLiveRegionAndOtherDetailsAreNot() {
        val checks = listOf(
            PushCheck(PushCheckId.Permission, CheckStatus.Passed, PushHelpText.PERMISSION_OK),
            PushCheck(PushCheckId.Test, CheckStatus.Passed, PushHelpText.testReceived("ntfy"), CheckFix.SendTest),
        )
        themed { PushTroubleshootScreen(TroubleshootModel(checks), TroubleshootActions(), onBack = {}) }
        rule.onNodeWithTag(PushHelpTags.TEST_RESULT)
            .assert(SemanticsMatcher.expectValue(SemanticsProperties.LiveRegion, LiveRegionMode.Polite))
        rule.onNodeWithText(PushHelpText.PERMISSION_OK)
            .assert(SemanticsMatcher.keyNotDefined(SemanticsProperties.LiveRegion))
    }

    @Test
    fun aStalledConnectionOffersCheckAgain() {
        var again = 0
        themed {
            PushSetupScreen(Load.Ready(SetupStage.Connecting("ntfy")), SetupActions(onCheckAgain = { again++ }), onBack = {}, stalled = true)
        }
        rule.onNodeWithText(PushHelpText.STALLED).assertExists()
        rule.onNodeWithTag(PushHelpTags.CHECK_AGAIN).performClick()
        assertEquals(1, again)
    }

    @Test
    fun whileConnectingThereIsNoCheckAgain() {
        themed { PushSetupScreen(Load.Ready(SetupStage.Connecting("ntfy")), SetupActions(), onBack = {}) }
        rule.onNodeWithTag(PushHelpTags.CHECK_AGAIN).assertDoesNotExist()
    }
}
