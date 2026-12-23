// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import androidx.activity.ComponentActivity
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.filterToOne
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTextInput
import app.semaphorechat.android.kit.CONFIRM_PHRASE_TAG
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.kit.stories.STORY_THEMES
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** The community menu's rows by rights, Invite people's new link, and an invite row's actions. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h800dp-xhdpi")
class CommunitySettingsScreensTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private val lumen = CommunitySummary("c-lumen", "Lumen Studio")

    private fun show(content: @Composable () -> Unit) = rule.setContent {
        SemaphoreTheme(STORY_THEMES.first().palette) { KitRoot { content() } }
    }

    private fun lounge(menu: CommunityMenuModel, actions: CommunityMenuActions) = show {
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
            leaveActions = CommunityLeaveActions({}, {}, {}),
            menu = menu,
            menuActions = actions,
        )
    }

    @Test
    fun aMemberSeesOnlyLeave() {
        lounge(CommunityMenuModel.of(CommunityRights()), CommunityMenuActions(onInvite = {}, onSettings = {}))
        rule.onNodeWithContentDescription(LoungeText.menuLabel("Lumen Studio")).performClick()
        rule.onNodeWithTag("community-leave").assertExists()
        rule.onNodeWithTag(CommunitySettingsTags.MENU_INVITE).assertDoesNotExist()
        rule.onNodeWithTag(CommunitySettingsTags.MENU_SETTINGS).assertDoesNotExist()
    }

    @Test
    fun anInviterInvitesAndOpensSettingsAndTheMenuCloses() {
        var invited = 0
        var settings = 0
        lounge(CommunityMenuModel.of(CommunityRights(createInvite = true)), CommunityMenuActions(onInvite = { invited++ }, onSettings = { settings++ }))
        rule.onNodeWithContentDescription(LoungeText.menuLabel("Lumen Studio")).performClick()
        rule.onNodeWithTag(CommunitySettingsTags.MENU_INVITE).performClick()
        rule.onNodeWithTag("community-leave").assertDoesNotExist()
        rule.onNodeWithContentDescription(LoungeText.menuLabel("Lumen Studio")).performClick()
        rule.onNodeWithTag(CommunitySettingsTags.MENU_SETTINGS).performClick()
        assertEquals(1, invited)
        assertEquals(1, settings)
    }

    @Test
    fun everyMemberMarksAllAsReadAndOpensNotificationSettings() {
        var marked = 0
        var notifications = 0
        lounge(CommunityMenuModel.of(CommunityRights()), CommunityMenuActions(onMarkRead = { marked++ }, onNotifications = { notifications++ }))
        rule.onNodeWithContentDescription(LoungeText.menuLabel("Lumen Studio")).performClick()
        rule.onNodeWithText(LoungeText.MARK_ALL_READ).performClick()
        rule.onNodeWithTag("community-leave").assertDoesNotExist()
        rule.onNodeWithContentDescription(LoungeText.menuLabel("Lumen Studio")).performClick()
        rule.onNodeWithTag(CommunitySettingsTags.MENU_NOTIFICATIONS).performClick()
        assertEquals(1, marked)
        assertEquals(1, notifications)
    }

    @Test
    fun theSheetCopiesAndSharesAndOffersANewLinkOnlyOnceChanged() {
        val copied = mutableListOf<String>()
        val shared = mutableListOf<String>()
        var created = 0
        val link = InviteLinkState.Ready("c", "https://x/#/join/c", InviteOptions())
        val actions = InviteSheetActions(onCopy = { copied += it }, onShare = { shared += it }, onCreateNew = { created++ })
        val model = androidx.compose.runtime.mutableStateOf(InviteSheetModel("Lumen", link = link))
        show { InviteSheet(open = true, model = model.value, actions = actions, onClose = {}) }
        rule.onNodeWithTag(CommunitySettingsTags.INVITE_CREATE_NEW).assertDoesNotExist()
        rule.onNodeWithTag(CommunitySettingsTags.INVITE_COPY).performClick()
        rule.onNodeWithTag(CommunitySettingsTags.INVITE_SHARE).performClick()
        assertEquals(listOf("https://x/#/join/c"), copied)
        assertEquals(listOf("https://x/#/join/c"), shared)
        model.value = model.value.copy(options = InviteOptions(maxUses = InviteMaxUses.One))
        rule.onNodeWithTag(CommunitySettingsTags.INVITE_CREATE_NEW).performClick()
        assertEquals(1, created)
    }

    @Test
    fun aRowOffersDeleteOnlyWhereTheServerAllowsIt() {
        val row = InviteRowModel("c", "https://x/#/join/c", InviteStatus.Active, "Uses 0/10", "By Ada", deletable = false)
        val open = androidx.compose.runtime.mutableStateOf<InviteRowModel?>(row)
        val asked = mutableListOf<String>()
        show {
            InvitesScreen(
                InvitesPageModel(Load.Ready(listOf(row, row.copy(code = "d", deletable = true))), open = open.value),
                InvitesPageActions(onOpen = { open.value = it }, onAskDelete = { asked += it.code }),
                onBack = {},
            )
        }
        rule.onNodeWithTag(CommunitySettingsTags.INVITE_DELETE).assertDoesNotExist()
        open.value = row.copy(code = "d", deletable = true)
        rule.onNodeWithTag(CommunitySettingsTags.INVITE_DELETE).performClick()
        assertEquals(listOf("d"), asked)
    }

    /** The editable text inside a kit TextField tagged [tag]. */
    private fun field(tag: String) = SemanticsMatcher.keyIsDefined(SemanticsProperties.EditableText) and hasAnyAncestor(hasTestTag(tag))

    private val overview = OverviewForm(
        id = "c-lumen",
        name = "Lumen Studio",
        draft = OverviewDraft("Lumen Studio", "Light"),
        canEdit = true,
        canDelete = true,
    )

    @Test
    fun overviewWithoutTheRightShowsItsFieldsDisabledAndNoPickers() {
        show { OverviewScreen(Load.Ready(overview.copy(canEdit = false)), OverviewActions(), onBack = {}) }
        rule.onNodeWithText(OverviewText.NO_EDIT).assertExists()
        rule.onNode(field(CommunitySettingsTags.OVERVIEW_NAME), useUnmergedTree = true).assertIsNotEnabled()
        rule.onNodeWithTag("change-icon").assertDoesNotExist()
        rule.onNodeWithTag(CommunitySettingsTags.DELETE_COMMUNITY).assertExists()
    }

    @Test
    fun overviewEditsAndDeleteAsksForTheName() {
        val changes = mutableListOf<Pair<OverviewField, String>>()
        var asked = 0
        var confirmed = 0
        show {
            var form by remember { mutableStateOf(overview) }
            OverviewScreen(
                Load.Ready(form),
                OverviewActions(
                    onChange = { field, value -> changes += field to value },
                    onAskDelete = {
                        asked++
                        form = form.copy(delete = DeleteCommunityModel())
                    },
                    onTyped = { form = form.copy(delete = form.delete?.copy(typed = it)) },
                    onConfirmDelete = { confirmed++ },
                ),
                onBack = {},
            )
        }
        rule.onNode(field(CommunitySettingsTags.OVERVIEW_NAME), useUnmergedTree = true).performTextInput("!")
        assertEquals(OverviewField.Name, changes.single().first)
        rule.onNodeWithTag("change-icon").assertExists()
        rule.onNodeWithTag(CommunitySettingsTags.DELETE_COMMUNITY).performScrollTo().performClick()
        assertEquals(1, asked)
        rule.onNodeWithText(OverviewText.deleteTitle("Lumen Studio")).assertExists()
        rule.onAllNodesWithText(OverviewText.DELETE).filterToOne(hasClickAction() and !hasTestTag(CommunitySettingsTags.DELETE_COMMUNITY))
            .assertIsNotEnabled()
        rule.onNode(field(CONFIRM_PHRASE_TAG), useUnmergedTree = true).performTextInput("Lumen Studio")
        rule.onAllNodesWithText(OverviewText.DELETE).filterToOne(hasClickAction() and !hasTestTag(CommunitySettingsTags.DELETE_COMMUNITY))
            .assertIsEnabled()
            .performClick()
        assertEquals(1, confirmed)
    }
}
