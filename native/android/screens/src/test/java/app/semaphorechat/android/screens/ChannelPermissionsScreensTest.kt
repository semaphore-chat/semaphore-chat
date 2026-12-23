// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import androidx.activity.ComponentActivity
import androidx.compose.runtime.Composable
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.test.assertHeightIsAtLeast
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsSelected
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.unit.dp
import app.semaphorechat.android.kit.TriStateValue
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.kit.stories.STORY_THEMES
import androidx.compose.ui.test.getUnclippedBoundsInRoot
import app.semaphorechat.android.design.Tokens
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** A channel's Permissions: the presets, posters and attach switch, read-only without the right. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h800dp-xhdpi")
class ChannelPermissionsScreensTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private fun show(content: @Composable () -> Unit) = rule.setContent {
        SemaphoreTheme(STORY_THEMES.first().palette) { KitRoot { content() } }
    }

    private val general = ChannelAdminItem("c1", "general", managePermissions = true)
    private val info = ChannelPermissionsInfo(
        editable = true,
        roles = listOf(PresetRole("admin", "Admin", belowMe = false), PresetRole("mods", "Mods", belowMe = true), PresetRole("crew", "Crew", belowMe = true)),
        missing = mapOf(PresetCard.Announcement to listOf("CREATE_MESSAGE")),
    )
    private val access = AccessModel(
        PresetChoice(PresetCard.ReadOnly, listOf("admin", "mods")),
        PresetCard.ReadOnly,
        keptRoleIds = listOf("admin"),
    )

    private fun model(access: AccessModel = this.access, info: ChannelPermissionsInfo = this.info) =
        ChannelPermissionsModel(general, Load.Ready(info), access)

    private fun preset(card: PresetCard) = hasText(card.title) and hasClickAction()

    @Test
    fun presetsPostersAndKeptRolesAct() {
        val chosen = mutableListOf<PresetCard>()
        val posters = mutableListOf<String>()
        show {
            ChannelPermissionsScreen(model(), ChannelPermissionsActions(onChoose = { chosen += it }, onPoster = { posters += it }), onBack = {})
        }
        rule.onNode(preset(PresetCard.Normal)).performScrollTo().performClick()
        rule.onNode(preset(PresetCard.ModsOnly)).assertIsNotEnabled()
        // Announcement needs an action the user lacks: why shows, and it can't be picked.
        rule.onNode(preset(PresetCard.Announcement)).assertIsNotEnabled()
        rule.onNodeWithText("You need send messages to use this", substring = true).assertExists()
        rule.onNodeWithTag(ChannelPermissionsTags.poster("crew")).performScrollTo().performClick()
        // Admin ranks above the user: kept, locked.
        rule.onNodeWithTag(ChannelPermissionsTags.poster("admin")).performScrollTo().assertIsNotEnabled()
        rule.onNodeWithText(ChannelPermissionsText.KEPT).assertExists()
        assertEquals(listOf(PresetCard.Normal), chosen)
        assertEquals(listOf("crew"), posters)
    }

    @Test
    fun privateTheRolesThatSeeItAndTheAdvancedRowAct() {
        val said = mutableListOf<String>()
        val private = access.copy(
            isPrivate = true,
            viewRoles = listOf(
                ViewRoleRow("mods", "Mods", checked = false, locked = false),
                ViewRoleRow("admin", "Admin", checked = true, locked = true, reason = "Only someone above this role can change it."),
            ),
        )
        show {
            ChannelPermissionsScreen(
                model(private),
                ChannelPermissionsActions(
                    onPrivate = { said += "private $it" },
                    onViewRole = { id, on -> said += "view $id $on" },
                    onAdvanced = { said += "advanced" },
                ),
                onBack = {},
            )
        }
        rule.onNodeWithTag(ChannelPermissionsTags.PRIVATE).assertHeightIsAtLeast(48.dp).performClick()
        rule.onNodeWithTag(ChannelPermissionsTags.viewRole("mods")).performScrollTo().assertHeightIsAtLeast(48.dp).performClick()
        rule.onNodeWithTag(ChannelPermissionsTags.viewRole("admin")).performScrollTo().assertIsNotEnabled()
        rule.onNodeWithTag(ChannelPermissionsTags.ADVANCED).performScrollTo().performClick()
        assertEquals(listOf("private false", "view mods true", "advanced"), said)
    }

    @Test
    fun anOlderServerOffersNoViewControl() {
        show { ChannelPermissionsScreen(model(access.copy(viewSupported = false, isPrivate = true)), ChannelPermissionsActions(), onBack = {}) }
        rule.onNodeWithText(ChannelPermissionsText.OLD_SERVER).assertExists()
        rule.onNodeWithText(ChannelPermissionsText.VIEW_ROLES).assertDoesNotExist()
    }

    private fun segment(action: String, value: TriStateValue) =
        hasContentDescription(value.label) and hasAnyAncestor(hasTestTag(ChannelPermissionsTags.action(action)))

    @Test
    fun theAdvancedPageSetsAllowsAboveAndClears() {
        val said = mutableListOf<String>()
        val matrix = MatrixModel(
            "mods",
            listOf(
                MatrixActionGroup(
                    "chat",
                    listOf(
                        MatrixActionRow("CREATE_MESSAGE", TriStateValue.Deny, inheritedAllowed = true, needsAllowFor = listOf("Admin")),
                        MatrixActionRow("ATTACH_FILES", TriStateValue.Inherit, disabled = true, reason = "Why not."),
                    ),
                ),
            ),
            hiddenSettings = true,
            clearable = true,
        )
        show {
            AdvancedPermissionsScreen(
                model().copy(matrix = matrix),
                ChannelPermissionsActions(
                    onOverride = { action, value -> said += "$action $value" },
                    onAllowAbove = { said += "above $it" },
                    onClear = { said += "clear" },
                ),
                onBack = {},
            )
        }
        rule.onNode(segment("CREATE_MESSAGE", TriStateValue.Deny)).assertIsSelected()
        rule.onNode(segment("CREATE_MESSAGE", TriStateValue.Allow)).assertHeightIsAtLeast(48.dp).performClick()
        rule.onNode(segment("ATTACH_FILES", TriStateValue.Allow)).assertIsNotEnabled()
        rule.onNodeWithText("Why not.").assertExists()
        rule.onNodeWithText(ChannelPermissionsText.ALLOW_ABOVE).performScrollTo().performClick()
        rule.onNodeWithText("This role also has settings this app can't show.").assertExists()
        rule.onNodeWithTag(ChannelPermissionsTags.CLEAR).performScrollTo().performClick()
        assertEquals(listOf("CREATE_MESSAGE Allow", "above CREATE_MESSAGE", "clear"), said)
    }

    @Test
    fun backKeepsTheDraftOnTheAdvancedPageAndFlagsOnTheFirst() {
        var back = 0
        var flagged = 0
        val advanced = mutableStateOf(true)
        show {
            val dirty = model(access.copy(dirty = true))
            val actions = ChannelPermissionsActions(onFlag = { flagged++ })
            if (advanced.value) {
                AdvancedPermissionsScreen(dirty, actions, onBack = { back++ })
            } else {
                ChannelPermissionsScreen(dirty, actions, onBack = { back++ })
            }
        }
        rule.onNodeWithContentDescription(SettingsText.BACK).performClick()
        advanced.value = false
        rule.onNodeWithContentDescription(SettingsText.BACK).performClick()
        assertEquals(1, back)
        assertEquals(1, flagged)
    }

    @Test
    fun backIsHeldUntilTheSaveIsAnswered() {
        var back = 0
        var flagged = 0
        // Core may hold the new set before the answer, so the draft no longer reads as changed.
        show {
            ChannelPermissionsScreen(model().copy(saving = true), ChannelPermissionsActions(onFlag = { flagged++ }), onBack = { back++ })
        }
        rule.onNodeWithContentDescription(SettingsText.BACK).performClick()
        assertEquals(0, back)
        assertEquals(1, flagged)
        rule.onNodeWithTag(SettingsTags.SAVE).assertExists()
    }

    private fun aKeptDraft(info: Load<ChannelPermissionsInfo>) {
        var flagged = 0
        var retried = 0
        show {
            ChannelPermissionsScreen(
                ChannelPermissionsModel(general, info, unsaved = true),
                ChannelPermissionsActions(onFlag = { flagged++ }, onRetry = { retried++ }),
                onBack = { throw AssertionError("left with a kept draft") },
            )
        }
        rule.onNodeWithContentDescription(SettingsText.BACK).performClick()
        rule.onNodeWithText(InviteText.TRY_AGAIN).performClick()
        rule.onNodeWithTag(SettingsTags.SAVE).assertIsNotEnabled()
        rule.onNodeWithTag(SettingsTags.RESET).assertIsEnabled()
        assertEquals(1, flagged)
        assertEquals(1, retried)
    }

    @Test
    fun aKeptDraftHoldsBackOnAFailedPage() = aKeptDraft(Load.Failed("No answer."))

    @Test
    fun aKeptDraftHoldsBackOnALoadingPage() = aKeptDraft(Load.Loading)

    @Test
    fun theAdvancedRowLinesUpWithTheRowsAboveIt() {
        show { ChannelPermissionsScreen(model(), ChannelPermissionsActions(), onBack = {}) }
        fun left(text: String) = rule.onNodeWithText(text, useUnmergedTree = true).performScrollTo().getUnclippedBoundsInRoot().left
        val gap = left(ChannelPermissionsText.ADVANCED) - left(ChannelPermissionsText.PRIVATE)
        assertTrue("indented by $gap", gap <= Tokens.Space.Xs)
    }

    @Test
    fun whoIsKeptReadsRightForOneRoleAndForSeveral() {
        assertEquals("Kept for Admin, which ranks at or above yours.", ChannelPermissionsText.keptFor(listOf("Admin")))
        assertEquals("Kept for Admin, Owner, which rank at or above yours.", ChannelPermissionsText.keptFor(listOf("Admin", "Owner")))
    }

    private fun showRefused(readingAgain: Boolean) = show {
        ChannelPermissionsScreen(
            model(access.copy(dirty = true)).copy(conflict = "Changed meanwhile.", readingAgain = readingAgain),
            ChannelPermissionsActions(),
            onBack = {},
        )
    }

    @Test
    fun aRefusedSaveShowsTheStoredSetOnceItIsRead() {
        showRefused(readingAgain = false)
        rule.onNodeWithText(ChannelPermissionsText.NOW_SAVED, substring = true).assertExists()
        rule.onNodeWithTag(SettingsTags.SAVE).assertIsEnabled()
    }

    @Test
    fun whileTheSetIsReadAgainNothingIsNowSavedAndSaveIsOff() {
        showRefused(readingAgain = true)
        rule.onNodeWithText("Changed meanwhile.", substring = true).assertExists()
        rule.onNodeWithText(ChannelPermissionsText.NOW_SAVED, substring = true).assertDoesNotExist()
        rule.onNodeWithTag(SettingsTags.SAVE).assertIsNotEnabled()
    }

    @Test
    fun withoutTheRightItIsReadOnlyAndShowsOnlyWhoPosts() {
        show { ChannelPermissionsScreen(model(info = info.copy(editable = false)), ChannelPermissionsActions(), onBack = {}) }
        rule.onNodeWithText(ChannelPermissionsText.READ_ONLY).assertExists()
        rule.onNode(preset(PresetCard.Normal)).assertIsNotEnabled()
        rule.onNodeWithTag(ChannelPermissionsTags.poster("mods")).performScrollTo().assertIsNotEnabled()
        rule.onAllNodesWithTag(ChannelPermissionsTags.poster("crew")).assertCountEquals(0)
    }

    @Test
    fun normalsAttachSwitchStaysOnWithoutAttachFiles() {
        val normal = info.copy(missing = mapOf(PresetCard.Normal to listOf("ATTACH_FILES")))
        show { ChannelPermissionsScreen(model(access.copy(choice = PresetChoice(PresetCard.Normal)), normal), ChannelPermissionsActions(), onBack = {}) }
        rule.onNodeWithTag(ChannelPermissionsTags.ATTACH).assertIsNotEnabled()
        rule.onNodeWithText(ChannelPermissionsText.ATTACH_LOCKED).assertExists()
        rule.onNode(preset(PresetCard.ReadOnly)).assertIsEnabled()
    }

    @Test
    fun aDraftShowsTheBarAndSaveSaves() {
        var saved = 0
        show {
            ChannelPermissionsScreen(
                model(access.copy(dirty = true)),
                ChannelPermissionsActions(onSave = { saved++ }),
                onBack = {},
            )
        }
        rule.onNodeWithText(SettingsText.SAVE).performClick()
        assertEquals(1, saved)
    }

    @Test
    fun theEditorAndTheRowSheetOpenPermissions() {
        var opened = 0
        show {
            ChannelEditScreen(Load.Ready(ChannelEditForm(general, canPermissions = true)), ChannelEditActions(onPermissions = { opened++ }), onBack = {})
        }
        rule.onNodeWithTag(ChannelSettingsTags.PERMISSIONS).performScrollTo().performClick()
        assertEquals(1, opened)
    }
}
