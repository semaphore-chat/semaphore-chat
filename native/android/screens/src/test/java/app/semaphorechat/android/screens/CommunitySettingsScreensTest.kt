// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.hasText
import androidx.compose.ui.unit.Density
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.runtime.CompositionLocalProvider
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
    fun everyMemberOpensTheEntranceSoundFromTheMenuWhereThereIsOneToPick() {
        var opened = 0
        lounge(CommunityMenuModel.of(CommunityRights()), CommunityMenuActions(entrance = MenuEntrance("Entrance sound") { opened++ }))
        rule.onNodeWithContentDescription(LoungeText.menuLabel("Lumen Studio")).performClick()
        rule.onNodeWithTag(EntranceSoundTags.MENU).performClick()
        rule.onNodeWithTag("community-leave").assertDoesNotExist()
        assertEquals(1, opened)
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

    // ----- the custom link -----------------------------------------------------------------------

    private val words = CustomLinkWords("Custom link", "Loading it", "Couldn't load it.", "Set a custom link", "Change it", "Link name", "our-name", "Helper", "Save link", "Copy link", "Turn it off?", "Turn off link")
    private val url = "https://x/#/join/lumen"
    private fun on(canEdit: Boolean = true) = CustomLinkCardState.Shown("lumen", url, "2 joined with this link", "A note.", canEdit)

    /** The page with [model]'s card, at [fontScale]. */
    private fun linkPage(model: androidx.compose.runtime.State<CustomLinkModel>, actions: CustomLinkActions = CustomLinkActions(), fontScale: Float = 1f) = show {
        val density = LocalDensity.current
        CompositionLocalProvider(LocalDensity provides Density(density.density, fontScale)) {
            InvitesScreen(InvitesPageModel(Load.Ready(emptyList()), custom = model.value), InvitesPageActions(custom = actions), onBack = {})
        }
    }

    @Test
    fun theCardShowsEachState() {
        val model = mutableStateOf(CustomLinkModel(words, CustomLinkCardState.Loading))
        var retried = 0
        var edited = 0
        linkPage(model, CustomLinkActions(onRetry = { retried++ }, onEdit = { edited++ }))
        rule.onNodeWithContentDescription("Loading it").assertExists()
        model.value = model.value.copy(card = CustomLinkCardState.Failed)
        rule.onNodeWithText("Couldn't load it.").assertExists()
        rule.onNodeWithText(InviteText.TRY_AGAIN).performClick()
        model.value = model.value.copy(card = CustomLinkCardState.Shown(null, null, "", "A note.", true))
        rule.onNodeWithText("A note.").assertExists()
        rule.onNodeWithTag(CustomLinkTags.COPY).assertDoesNotExist()
        rule.onNodeWithTag(CustomLinkTags.SET).performClick()
        model.value = model.value.copy(card = CustomLinkCardState.Hidden)
        rule.onNodeWithText("Custom link").assertDoesNotExist()
        assertEquals(1, retried)
        assertEquals(1, edited)
    }

    @Test
    fun theLinkIsCopiedAndSharedAndOnlyAnEditorChangesIt() {
        val model = mutableStateOf(CustomLinkModel(words, on()))
        val done = mutableListOf<String>()
        linkPage(
            model,
            CustomLinkActions(
                onCopy = { done += "copy $it" },
                onShare = { done += "share $it" },
                onEdit = { done += "change" },
                onAskTurnOff = { done += "off" },
            ),
        )
        rule.onNodeWithText(url).assertExists()
        rule.onNodeWithText("2 joined with this link").assertExists()
        // What TalkBack reads for each button.
        for (name in listOf("Copy link", InviteText.SHARE, "Change", "Turn off")) {
            rule.onNode(hasText(name) and hasClickAction()).performScrollTo().performClick()
        }
        assertEquals(listOf("copy $url", "share $url", "change", "off"), done)
        model.value = model.value.copy(card = on(canEdit = false))
        rule.onNodeWithTag(CustomLinkTags.CHANGE).assertDoesNotExist()
        rule.onNodeWithTag(CustomLinkTags.TURN_OFF).assertDoesNotExist()
        rule.onNodeWithTag(CustomLinkTags.COPY).assertExists()
    }

    @Test
    fun theSheetTypesAndSavesAndWaitsWhileSaving() {
        val sheet = LinkNameSheet(changing = true, name = "lumen", preview = url, warning = "It stops.")
        val model = mutableStateOf(CustomLinkModel(words, on(), sheet))
        val typed = mutableListOf<String>()
        var saved = 0
        linkPage(model, CustomLinkActions(onType = { typed += it }, onSave = { saved++ }))
        rule.onNodeWithText("Change it").assertExists()
        rule.onNodeWithText("It stops.").assertExists()
        rule.onNodeWithTag(CustomLinkTags.SAVE).assertIsNotEnabled()
        // The field's name to TalkBack.
        rule.onNodeWithContentDescription("Link name").performTextInput("x")
        assertEquals(1, typed.size)
        model.value = model.value.copy(sheet = sheet.copy(canSave = true))
        rule.onNodeWithTag(CustomLinkTags.SAVE).performScrollTo().performClick()
        assertEquals(1, saved)
        // An earlier opening's save holds only Save.
        model.value = model.value.copy(sheet = sheet.copy(saving = true, canSave = true))
        rule.onNodeWithTag(CustomLinkTags.CANCEL).assertIsEnabled()
        rule.onNodeWithContentDescription("Link name").assertIsEnabled()
        model.value = model.value.copy(sheet = sheet.copy(saving = true, sending = true, canSave = true))
        rule.onNodeWithTag(CustomLinkTags.CANCEL).assertIsNotEnabled()
        rule.onNodeWithContentDescription("Link name").assertIsNotEnabled()
        model.value = model.value.copy(sheet = sheet.copy(error = "That name is taken. Try another."))
        rule.onNodeWithText("That name is taken. Try another.").assertExists()
        model.value = model.value.copy(sheet = sheet.copy(failed = "Couldn't save."))
        rule.onNodeWithText("Couldn't save.").assertExists()
    }

    @Test
    fun turningOffIsConfirmed() {
        val model = mutableStateOf(CustomLinkModel(words, on(), turnOff = LinkTurnOffQuestion("It goes.")))
        var confirmed = 0
        linkPage(model, CustomLinkActions(onConfirmTurnOff = { confirmed++ }))
        rule.onNodeWithText("It goes.").assertExists()
        rule.onNodeWithText("Turn off link").performClick()
        assertEquals(1, confirmed)
        model.value = model.value.copy(turnOff = LinkTurnOffQuestion("It goes.", error = "It failed."))
        rule.onNodeWithText("It failed.").assertExists()
    }

    @Test
    fun atTheLargestTextSizeEverySheetControlStaysReachable() {
        val sheet = LinkNameSheet(changing = true, name = "lumen-lab", preview = url, warning = "\u201clumen\u201d stops working at once, and another community can take it.", canSave = true)
        val model = mutableStateOf(CustomLinkModel(words, on(), sheet))
        var saved = 0
        var closed = 0
        linkPage(model, CustomLinkActions(onSave = { saved++ }, onCloseSheet = { closed++ }), fontScale = 2f)
        rule.onNodeWithContentDescription("Link name").performScrollTo().assertIsDisplayed()
        rule.onNodeWithTag(CustomLinkTags.SAVE).performScrollTo().assertIsDisplayed().performClick()
        rule.onNodeWithTag(CustomLinkTags.CANCEL).performScrollTo().assertIsDisplayed().performClick()
        assertEquals(1, saved)
        assertEquals(1, closed)
    }
}
