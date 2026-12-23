// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import androidx.activity.ComponentActivity
import androidx.compose.runtime.Composable
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.onAllNodesWithContentDescription
import androidx.compose.ui.test.performTextReplacement
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.assertTextEquals
import androidx.compose.ui.test.assertIsSelected
import androidx.compose.ui.test.assertIsNotSelected
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithText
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

/** Settings > Roles' rows and sheet, Reset default roles, and the role editor. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h800dp-xhdpi")
class RoleSettingsScreensTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private fun show(content: @Composable () -> Unit) = rule.setContent {
        SemaphoreTheme(STORY_THEMES.first().palette) { KitRoot { content() } }
    }

    private val roles = listOf(
        RoleItem("admin", "Admin", listOf("UPDATE_ROLE"), editBlocked = RoleBlock.Rank, deleteBlocked = RoleBlock.Rank),
        RoleItem("mods", "Mods", listOf("KICK_USER"), editable = true, deletable = true, canMoveDown = true),
        RoleItem("crew", "Crew", listOf("SPEAK"), editable = true, deletable = true, canMoveUp = true),
        RoleItem("member", "Member", listOf("SPEAK"), isDefault = true, fixed = true, editable = true, deleteBlocked = RoleBlock.DefaultRole),
    )

    private val info = RolesInfo(roles, grantable = setOf("KICK_USER", "SPEAK"), canCreate = true, canReorder = true, canResetDefaults = true)

    @Test
    fun aRowsSheetMovesByCoresFlagsAndStaysOpen() {
        val open = mutableStateOf<String?>(null)
        val moves = mutableListOf<Pair<String, Boolean>>()
        show {
            RolesScreen(
                RolesPageModel(Load.Ready(info), open = open.value),
                RolesPageActions(onOpen = { open.value = it }, onMove = { id, up -> moves += id to up }),
                onBack = {},
            )
        }
        rule.onNodeWithTag(RoleSettingsTags.row("mods")).performClick()
        rule.onNodeWithTag(RoleSettingsTags.POSITION, useUnmergedTree = true).assertTextEquals(RoleText.position(ChannelPlace(1, 3)))
        // Above it is the user's own rank: core says no, and the row says why.
        rule.onNodeWithTag(RoleSettingsTags.MOVE_UP).assertIsNotEnabled()
        rule.onNodeWithText(RoleText.MOVE_LIMIT, useUnmergedTree = true).assertExists()
        rule.onNodeWithTag(RoleSettingsTags.MOVE_DOWN).performClick()
        assertEquals(listOf("mods" to false), moves)
        assertEquals("mods", open.value)
        // Member never moves: no place, no arrows; its delete is off with why.
        open.value = "member"
        rule.onNodeWithTag(RoleSettingsTags.POSITION).assertDoesNotExist()
        rule.onNodeWithTag(RoleSettingsTags.MOVE_UP).assertDoesNotExist()
        rule.onNodeWithTag(RoleSettingsTags.DELETE).assertIsNotEnabled()
        rule.onNodeWithText(RoleText.DEFAULT_UNDELETABLE, useUnmergedTree = true).assertExists()
    }

    @Test
    fun aRoleAboveTheUserOpensToViewOnly() {
        val edited = mutableListOf<String>()
        show {
            RolesScreen(RolesPageModel(Load.Ready(info), open = "admin"), RolesPageActions(onEdit = { edited += it }), onBack = {})
        }
        rule.onNodeWithText(RoleText.VIEW, useUnmergedTree = true).assertExists()
        // Why it can't be edited, and why it can't be deleted.
        rule.onAllNodesWithText(RoleText.RANK, useUnmergedTree = true).assertCountEquals(2)
        rule.onNodeWithTag(RoleSettingsTags.DELETE).assertIsNotEnabled()
        rule.onNodeWithTag(RoleSettingsTags.EDIT).performClick()
        assertEquals(listOf("admin"), edited)
    }

    @Test
    fun aMoveOnItsWayHoldsTheOtherMoves() {
        show { RolesScreen(RolesPageModel(Load.Ready(info), open = "crew", moving = "mods"), RolesPageActions(), onBack = {}) }
        rule.onNodeWithTag(RoleSettingsTags.MOVE_UP).assertIsNotEnabled()
    }

    @Test
    fun withoutCreateOrResetThoseAreHidden() {
        show {
            RolesScreen(RolesPageModel(Load.Ready(info.copy(canCreate = false, canResetDefaults = false))), RolesPageActions(), onBack = {})
        }
        rule.onNodeWithTag(RoleSettingsTags.CREATE).assertDoesNotExist()
        rule.onNodeWithTag(RoleSettingsTags.RESET).assertDoesNotExist()
    }

    @Test
    fun resetAsksFirst() {
        var asked = 0
        var confirmed = 0
        val model = mutableStateOf(RolesPageModel(Load.Ready(info)))
        show {
            RolesScreen(
                model.value,
                RolesPageActions(onAskReset = { asked++; model.value = model.value.copy(confirmReset = true) }, onConfirmReset = { confirmed++ }),
                onBack = {},
            )
        }
        rule.onNodeWithTag(RoleSettingsTags.RESET).performScrollTo().performClick()
        rule.onNodeWithText(RoleText.RESET_CONFIRM).performClick()
        assertEquals(1, asked)
        assertEquals(1, confirmed)
    }

    private val groups = listOf(
        PermissionGroupItem("moderation", listOf("KICK_USER", "BAN_USER")),
        PermissionGroupItem("voice", listOf("SPEAK")),
    )

    @Test
    fun theEditorTurnsOnOnlyWhatTheUserHolds() {
        val toggled = mutableListOf<Pair<String, Boolean>>()
        val mods = roles[1]
        show {
            RoleEditScreen(
                Load.Ready(RoleEditForm(mods, RoleDraft.of(mods), groups, grantable = info.grantable, canDelete = true)),
                RoleEditActions(onAction = { action, on -> toggled += action to on }),
                onBack = {},
            )
        }
        rule.onNodeWithTag(RoleSettingsTags.action("BAN_USER")).assertIsNotEnabled()
        rule.onNodeWithText(RoleText.CANT_GRANT, useUnmergedTree = true).assertExists()
        rule.onNodeWithTag(RoleSettingsTags.action("KICK_USER")).performClick()
        rule.onNodeWithTag(RoleSettingsTags.action("SPEAK")).performScrollTo().performClick()
        assertEquals(listOf("KICK_USER" to false, "SPEAK" to true), toggled)
        rule.onNodeWithTag(RoleSettingsTags.EDIT_DELETE).performScrollTo().assertIsEnabled()
    }

    @Test
    fun aRoleTheUserCantEditIsReadOnlyWithWhy() {
        val admin = roles[0]
        show {
            RoleEditScreen(
                Load.Ready(RoleEditForm(admin, RoleDraft.of(admin), groups, grantable = info.grantable, readOnly = RoleText.RANK)),
                RoleEditActions(),
                onBack = {},
            )
        }
        rule.onNodeWithText(RoleText.RANK, useUnmergedTree = true).assertExists()
        rule.onNodeWithTag(RoleSettingsTags.action("KICK_USER")).assertIsNotEnabled()
        rule.onNodeWithTag(RoleSettingsTags.EDIT_DELETE).assertDoesNotExist()
    }

    @Test
    fun createSavesWithCreateRole() {
        var saved = 0
        show {
            RoleEditScreen(
                Load.Ready(RoleEditForm(null, RoleDraft("Crew", setOf("SPEAK")), groups, grantable = info.grantable)),
                RoleEditActions(onSave = { saved++ }),
                onBack = {},
            )
        }
        rule.onNodeWithText(RoleText.CREATE).performClick()
        assertEquals(1, saved)
        rule.onNodeWithTag(RoleSettingsTags.EDIT_DELETE).assertDoesNotExist()
    }

    @Test
    fun theColourChoicesAreNamedAndSelectedAndARefusedSaveOffersTheirs() {
        val role = roles[1].copy(colour = "#ff8fb8", hoist = true)
        val chosen = mutableListOf<String?>()
        var theirs = 0
        show {
            RoleEditScreen(
                Load.Ready(
                    RoleEditForm(
                        role = role,
                        draft = RoleDraft.of(role),
                        groups = emptyList(),
                        showDisplay = true,
                        stale = StoredDisplay("#5fd49a", false),
                    ),
                ),
                RoleEditActions(onColour = { chosen += it }, onUseTheirs = { theirs++ }),
                onBack = {},
            )
        }
        rule.onNodeWithContentDescription("Pink").performScrollTo().assertIsSelected()
        rule.onNodeWithContentDescription("Green").assertIsNotSelected().performClick()
        rule.onNodeWithContentDescription(RoleText.NO_COLOUR).performClick()
        assertEquals(listOf<String?>("#5fd49a", null), chosen)
        rule.onNodeWithText(RoleText.nowSaved(StoredDisplay("#5fd49a", false)), substring = true).assertExists()
        rule.onNodeWithText(RoleText.USE_THEIRS).performScrollTo().performClick()
        assertEquals(1, theirs)
    }

    @Test
    fun aRefusedSaveSaysSoInTheBarToo() {
        val role = roles[1].copy(colour = "#ff8fb8", hoist = true)
        show {
            RoleEditScreen(
                Load.Ready(
                    RoleEditForm(
                        role, RoleDraft.of(role), emptyList(), changes = 1, showDisplay = true,
                        stale = StoredDisplay("#5fd49a", false),
                    ),
                ),
                RoleEditActions(),
                onBack = {},
            )
        }
        rule.onNodeWithText(RoleText.CHANGED_BAR, useUnmergedTree = true).assertExists()
    }

    @Test
    fun resetDropsAHalfTypedColour() {
        val role = roles[1].copy(colour = "#ff8fb8", hoist = true)
        val form = mutableStateOf(RoleEditForm(role, RoleDraft.of(role), emptyList(), showDisplay = true))
        show { RoleEditScreen(Load.Ready(form.value), RoleEditActions(), onBack = {}) }
        val hex = rule.onNodeWithContentDescription("${RoleText.NAME_COLOUR} (hex)")
        hex.performScrollTo().performTextReplacement("#12")
        form.value = form.value.copy(resets = 1)
        hex.assert(SemanticsMatcher("shows the saved colour") { it.config[SemanticsProperties.EditableText].text == "#ff8fb8" })
    }

    @Test
    fun aLockedRoleSaysSoWithOrWithoutAColour() {
        val coloured = info.copy(roles = roles.map { if (it.id == "admin" || it.id == "mods") it.copy(colour = "#ff8fb8") else it })
        val shown = mutableStateOf(coloured)
        show { RolesScreen(RolesPageModel(Load.Ready(shown.value)), RolesPageActions(), onBack = {}) }
        rule.onNodeWithTag(RoleSettingsTags.row("admin")).assert(hasContentDescription(RoleText.LOCKED))
        rule.onAllNodesWithContentDescription(RoleText.LOCKED, useUnmergedTree = true).assertCountEquals(1)
        shown.value = info
        rule.onNodeWithTag(RoleSettingsTags.row("admin")).assert(hasContentDescription(RoleText.LOCKED))
        rule.onAllNodesWithContentDescription(RoleText.LOCKED, useUnmergedTree = true).assertCountEquals(1)
    }

    @Test
    fun aRoleWithoutColourSupportHasNoAppearance() {
        show { RoleEditScreen(Load.Ready(RoleEditForm(role = roles[1], draft = RoleDraft.of(roles[1]), groups = emptyList())), RoleEditActions(), onBack = {}) }
        rule.onNodeWithText(RoleText.NAME_COLOUR).assertDoesNotExist()
        rule.onNodeWithTag(RoleSettingsTags.HOIST).assertDoesNotExist()
    }
}
