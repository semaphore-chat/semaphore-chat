// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import androidx.activity.ComponentActivity
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.kit.stories.STORY_THEMES
import java.time.ZoneOffset
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** Settings > Moderation as a moderator meets it: tabs, lifting, the log's filter and Load more. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h800dp-xhdpi")
class ModerationSettingsScreenTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private val now = 1_780_000_000_000L
    private val ada = ModPerson("u-ada", "Ada")
    private val bo = ModPerson("u-bo", "Bo")
    private val cy = ModPerson("u-cy", "Cy")

    private fun show(model: ModerationPageModel, actions: ModerationPageActions) = rule.setContent {
        SemaphoreTheme(STORY_THEMES.first().palette) {
            KitRoot { ModerationSettingsScreen(model, actions, onBack = {}, nowMs = now, zone = ZoneOffset.UTC) }
        }
    }

    @Test
    fun aBanTheUserMayLiftHasUnbanAndOneTheyMayNotHasNone() {
        val lifted = mutableListOf<BanItem>()
        val bans = listOf(BanItem(bo, ada, "spam", now, null, canLift = true), BanItem(cy, ada, null, now, null, canLift = false))
        show(ModerationPageModel(ModerationTab.entries, ModerationTab.Bans, bans = Load.Ready(bans)), ModerationPageActions(onUnban = { lifted += it }))
        rule.onNodeWithText(ModerationSettingsText.bannedUsers(2)).assertExists()
        rule.onNodeWithTag(ModerationSettingsText.unbanTag("u-bo")).performClick()
        rule.onNodeWithTag(ModerationSettingsText.unbanTag("u-cy")).assertDoesNotExist()
        assertEquals(listOf(bans[0]), lifted)
    }

    @Test
    fun aTimeoutsRemoveAsksToLiftIt() {
        val lifted = mutableListOf<TimeoutItem>()
        val timeouts = listOf(TimeoutItem(bo, ada, null, now, now + 60_000, canLift = true))
        show(ModerationPageModel(ModerationTab.entries, ModerationTab.Timeouts, timeouts = Load.Ready(timeouts)), ModerationPageActions(onRemoveTimeout = { lifted += it }))
        rule.onNodeWithTag(ModerationSettingsText.liftTag("u-bo")).performClick()
        assertEquals(timeouts, lifted)
    }

    @Test
    fun theTabsSwitchAndOneTabAloneDrawsNoTabs() {
        val picked = mutableListOf<ModerationTab>()
        show(ModerationPageModel(ModerationTab.entries, ModerationTab.Bans, bans = Load.Ready(emptyList())), ModerationPageActions(onTab = { picked += it }))
        rule.onNodeWithText(ModerationSettingsText.NO_BANS).assertExists()
        rule.onNode(hasContentDescription(ModerationTab.Log.label) and hasClickAction()).performClick()
        assertEquals(listOf(ModerationTab.Log), picked)
    }

    @Test
    fun onlyTheLogMeansNoTabRow() {
        show(ModerationPageModel(listOf(ModerationTab.Log), ModerationTab.Log, log = ModerationLogModel(Load.Ready(emptyList()))), ModerationPageActions())
        rule.onNodeWithText(ModerationSettingsText.NO_LOG).assertExists()
        rule.onNode(hasContentDescription(ModerationTab.Bans.label)).assertDoesNotExist()
    }

    @Test
    fun aFailedListSaysWhyAndTriesAgain() {
        var retries = 0
        show(ModerationPageModel(ModerationTab.entries, ModerationTab.Bans, bans = Load.Failed("No access")), ModerationPageActions(onRetry = { retries++ }))
        rule.onNodeWithText("No access").assertExists()
        rule.onNodeWithText(ModerationSettingsText.TRY_AGAIN).performClick()
        assertEquals(1, retries)
    }

    @Test
    fun theLogLoadsMoreWhileMoreMatch() {
        var more = 0
        val rows = listOf(LogItem("1", LogKind.Ban, ada, bo, null, now))
        show(ModerationPageModel(ModerationTab.entries, ModerationTab.Log, log = ModerationLogModel(Load.Ready(rows), total = 3)), ModerationPageActions(onMore = { more++ }))
        rule.onNodeWithText("Showing 1 of 3").assertExists()
        rule.onNodeWithTag(ModerationSettingsText.MORE_TAG).performScrollTo().performClick()
        assertEquals(1, more)
        assertTrue(rule.onAllNodes(hasText(ModerationSettingsText.END)).fetchSemanticsNodes().isEmpty())
    }
}
