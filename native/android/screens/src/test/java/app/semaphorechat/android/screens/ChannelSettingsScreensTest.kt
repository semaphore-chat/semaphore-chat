// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import androidx.activity.ComponentActivity
import androidx.compose.runtime.Composable
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.assertTextEquals
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTextInput
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.kit.stories.STORY_THEMES
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** Settings > Channels' rows and sheet, Create channel, Edit channel, and the home's entries. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h800dp-xhdpi")
class ChannelSettingsScreensTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private fun show(content: @Composable () -> Unit) = rule.setContent {
        SemaphoreTheme(STORY_THEMES.first().palette) { KitRoot { content() } }
    }

    private val channels = listOf(
        ChannelAdminItem("a", "general"),
        ChannelAdminItem("b", "clips"),
        ChannelAdminItem("c", "news"),
        ChannelAdminItem("v", "Lounge", ChannelType.Voice),
    )

    private val all = ChannelRights(create = true, update = true, delete = true)

    /** The editable text inside a kit TextField tagged [tag]. */
    private fun field(tag: String) = SemanticsMatcher.keyIsDefined(SemanticsProperties.EditableText) and hasAnyAncestor(hasTestTag(tag))

    @Test
    fun aRowsSheetMovesWithinItsKindAndStaysOpen() {
        val open = mutableStateOf<String?>(null)
        val moves = mutableListOf<Pair<String, Boolean>>()
        show {
            ChannelsScreen(
                ChannelsPageModel(Load.Ready(channels), all, open = open.value),
                ChannelsPageActions(onOpen = { open.value = it }, onMove = { id, up -> moves += id to up }),
                onBack = {},
            )
        }
        rule.onNodeWithTag(ChannelSettingsTags.row("a")).performClick()
        // The sheet merges its rows: the line is reached unmerged.
        rule.onNodeWithTag(ChannelSettingsTags.POSITION, useUnmergedTree = true).assertTextEquals(ChannelText.position(ChannelPlace(0, 3)))
        rule.onNodeWithTag(ChannelSettingsTags.MOVE_UP).assertIsNotEnabled()
        rule.onNodeWithTag(ChannelSettingsTags.MOVE_DOWN).performClick()
        // general is never offered for deletion.
        rule.onNodeWithTag(ChannelSettingsTags.DELETE).assertDoesNotExist()
        assertEquals(listOf("a" to false), moves)
        assertEquals("a", open.value)
        // The only voice room can go nowhere.
        open.value = "v"
        rule.onNodeWithTag(ChannelSettingsTags.MOVE_UP).assertIsNotEnabled()
        rule.onNodeWithTag(ChannelSettingsTags.MOVE_DOWN).assertIsNotEnabled()
        rule.onNodeWithTag(ChannelSettingsTags.DELETE).assertExists()
    }

    @Test
    fun aMoveOnItsWayHoldsTheOtherMoves() {
        show {
            ChannelsScreen(ChannelsPageModel(Load.Ready(channels), all, open = "b", moving = "b"), ChannelsPageActions(), onBack = {})
        }
        rule.onNodeWithTag(ChannelSettingsTags.MOVE_DOWN).assertIsNotEnabled()
        rule.onNodeWithTag(ChannelSettingsTags.MOVE_UP).assertIsNotEnabled()
    }

    @Test
    fun editAndDeleteCloseTheSheetAndSayWhichChannel() {
        val open = mutableStateOf<String?>("b")
        val edited = mutableListOf<String>()
        val asked = mutableListOf<String>()
        show {
            ChannelsScreen(
                ChannelsPageModel(Load.Ready(channels), all, open = open.value),
                ChannelsPageActions(onOpen = { open.value = it }, onEdit = { edited += it }, onAskDelete = { asked += it }),
                onBack = {},
            )
        }
        rule.onNodeWithTag(ChannelSettingsTags.EDIT).performClick()
        assertEquals(null, open.value)
        open.value = "c"
        rule.onNodeWithTag(ChannelSettingsTags.DELETE).performClick()
        assertEquals(listOf("b"), edited)
        assertEquals(listOf("c"), asked)
    }

    @Test
    fun withoutRightsTheRowsAreInertAndThereIsNoCreate() {
        var opened = 0
        show {
            ChannelsScreen(ChannelsPageModel(Load.Ready(channels), ChannelRights()), ChannelsPageActions(onOpen = { opened++ }), onBack = {})
        }
        rule.onNodeWithTag(ChannelSettingsTags.CREATE).assertDoesNotExist()
        rule.onNodeWithTag(ChannelSettingsTags.row("b")).performClick()
        assertEquals(0, opened)
    }

    @Test
    fun createTakesTheTypeNameAndPrivacy() {
        val model = mutableStateOf(CreateChannelModel())
        var created = 0
        show {
            CreateChannelSheet(
                model.value,
                CreateChannelActions(
                    onName = { model.value = model.value.copy(name = it) },
                    onType = { model.value = model.value.copy(type = it) },
                    onPrivate = { model.value = model.value.copy(isPrivate = it) },
                    onCreate = { created++ },
                ),
            )
        }
        rule.onNodeWithText(ChannelType.Voice.label).performClick()
        rule.onNode(field(ChannelSettingsTags.CREATE_NAME), useUnmergedTree = true).performTextInput("Late night")
        rule.onNodeWithTag(ChannelSettingsTags.CREATE_PRIVATE).performClick()
        rule.onNodeWithTag(ChannelSettingsTags.CREATE_SUBMIT).performClick()
        assertEquals(CreateChannelModel(name = "Late night", type = ChannelType.Voice, isPrivate = true), model.value)
        assertEquals(1, created)
    }

    @Test
    fun theEditorLocksPrivateWithoutThePermissionsRight() {
        val channel = ChannelAdminItem("b", "clips", managePermissions = false)
        show { ChannelEditScreen(Load.Ready(ChannelEditForm(channel, canEdit = true, canDelete = true)), ChannelEditActions(), onBack = {}) }
        rule.onNodeWithTag(ChannelSettingsTags.EDIT_NAME).assertExists()
        rule.onNodeWithText(ChannelText.PRIVATE_LOCKED).assertExists()
        rule.onNodeWithTag(ChannelSettingsTags.EDIT_SLOWMODE).assertIsEnabled()
        rule.onNodeWithTag(ChannelSettingsTags.EDIT_DELETE).performScrollTo().assertIsEnabled()
    }

    @Test
    fun aMovedPrivateSwitchSaysWhatChanges() {
        val kinds = listOf(
            ChannelAdminItem("a", "clips", managePermissions = true) to ChannelText.PRIVATE_MOVED_ON,
            ChannelAdminItem("b", "general", managePermissions = true) to ChannelText.PRIVATE_MOVED_ON_GENERAL,
        )
        for ((channel, note) in kinds) {
            assertEquals(note, privateMovedNote(channel, true))
        }
        val private = ChannelAdminItem("c", "mods", isPrivate = true, managePermissions = true)
        assertEquals(ChannelText.PRIVATE_MOVED_OFF, privateMovedNote(private, false))
        assertNull(privateMovedNote(private, true))
        assertNull(privateMovedNote(kinds[0].first, false))
    }

    @Test
    fun theEditorShowsTheMovedSwitchsLineAndTheSavedOneWhenNotMoved() {
        val channel = ChannelAdminItem("b", "clips", managePermissions = true)
        val form = mutableStateOf(ChannelEditForm(channel, canEdit = true))
        show { ChannelEditScreen(Load.Ready(form.value), ChannelEditActions(), onBack = {}) }
        rule.onNodeWithText(ChannelText.PRIVATE_DESCRIPTION).assertExists()
        form.value = form.value.copy(draft = ChannelEdits("clips", 0, true), changes = 1)
        rule.onNodeWithText(ChannelText.PRIVATE_MOVED_ON).assertExists()
        rule.onNodeWithText(ChannelText.PRIVATE_DESCRIPTION).assertDoesNotExist()
    }

    @Test
    fun theEditorSendsEditsAndBackWithChangesFlags() {
        val names = mutableListOf<String>()
        var flagged = 0
        var back = 0
        val channel = ChannelAdminItem("b", "clips", managePermissions = true)
        val form = mutableStateOf(ChannelEditForm(channel, canEdit = true))
        show {
            ChannelEditScreen(
                Load.Ready(form.value),
                ChannelEditActions(onName = { names += it }, onFlag = { flagged++ }),
                onBack = { back++ },
            )
        }
        rule.onNode(field(ChannelSettingsTags.EDIT_NAME)).performTextInput("x")
        // Typed into the saved name (where the caret lands is the field's business).
        assertEquals(setOf('x', 'c', 'l', 'i', 'p', 's'), names.single().toSet())
        rule.onNodeWithTag(ChannelSettingsTags.EDIT_DELETE).assertDoesNotExist()
        form.value = form.value.copy(draft = ChannelEdits("clipsx", 0, false), changes = 1)
        rule.onNodeWithContentDescription(SettingsText.BACK).performClick()
        assertEquals(1, flagged)
        assertEquals(0, back)
    }

    @Test
    fun theHomeOffersCreateChannelOnlyWithTheRight() {
        val lumen = CommunitySummary("c-lumen", "Lumen Studio")
        val rights = mutableStateOf(CommunityRights())
        var created = 0
        show {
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
                menu = CommunityMenuModel.of(rights.value),
                menuActions = CommunityMenuActions(onCreateChannel = { created++ }),
            )
        }
        rule.onNodeWithTag(LoungeTags.CREATE_CHANNEL).assertDoesNotExist()
        rights.value = CommunityRights(createChannel = true)
        rule.onNodeWithTag(LoungeTags.CREATE_CHANNEL).performClick()
        rule.onNodeWithContentDescription(LoungeText.menuLabel("Lumen Studio")).performClick()
        rule.onNodeWithTag(CommunitySettingsTags.MENU_CREATE_CHANNEL).performClick()
        assertEquals(2, created)
    }
}
