// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import androidx.activity.ComponentActivity
import androidx.compose.runtime.Composable
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTextInput
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.kit.stories.STORY_THEMES
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** Manage roles, a role's Members, and the Manage roles row of the member sheets. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h800dp-xhdpi")
class RoleAssignScreensTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private fun show(content: @Composable () -> Unit) = rule.setContent {
        SemaphoreTheme(STORY_THEMES.first().palette) { KitRoot { content() } }
    }

    private val mods = RoleItem("mods", "Mods", listOf("KICK_USER"), assignable = true)
    private val admin = RoleItem("admin", "Admin", assignBlocked = RoleBlock.Rank)
    private val ada = PersonRow("ada", "Ada", "@ada")
    private val bo = PersonRow("bo", "Bo")

    @Test
    fun aTapGivesOrTakesThatRoleAndALockedOneTakesNoTap() {
        val toggles = mutableListOf<Pair<String, Boolean>>()
        val rows = listOf(
            MemberRoleRow(admin, checked = false, blocked = RoleText.RANK),
            MemberRoleRow(mods, checked = true),
        )
        show {
            MemberRolesScreen(
                MemberRolesModel(ada, Load.Ready(rows)),
                MemberRolesActions(onToggle = { id, give -> toggles += id to give }),
                onBack = {},
            )
        }
        rule.onNodeWithTag(RoleAssignTags.role("admin")).assertIsNotEnabled()
        rule.onNodeWithText(RoleText.RANK).assertExists()
        rule.onNodeWithTag(RoleAssignTags.role("mods")).performClick()
        assertEquals(listOf("mods" to false), toggles)
    }

    @Test
    fun aBusyRowTakesNoTapAndAFailureShowsUnderIt() {
        val toggles = mutableListOf<String>()
        show {
            MemberRolesScreen(
                MemberRolesModel(ada, Load.Ready(listOf(MemberRoleRow(mods, checked = true, busy = true, error = "Server says no")))),
                MemberRolesActions(onToggle = { id, _ -> toggles += id }),
                onBack = {},
            )
        }
        rule.onNodeWithTag(RoleAssignTags.role("mods")).assertIsNotEnabled()
        rule.onNodeWithText("Server says no").assertExists()
        assertEquals(emptyList<String>(), toggles)
    }

    @Test
    fun aLockedMemberSaysWhyOnceAndEveryBoxIsOff() {
        show {
            MemberRolesScreen(
                MemberRolesModel(ada, Load.Ready(listOf(MemberRoleRow(mods, checked = false, blocked = RoleAssignText.MEMBER_RANK))), locked = RoleAssignText.MEMBER_RANK),
                MemberRolesActions(),
                onBack = {},
            )
        }
        rule.onNodeWithTag(RoleAssignTags.LOCKED).assertExists()
        rule.onNodeWithTag(RoleAssignTags.role("mods")).assertIsNotEnabled()
    }

    @Test
    fun aFailedReadOffersTryAgain() {
        var retried = 0
        show { MemberRolesScreen(MemberRolesModel(ada, Load.Failed("Offline")), MemberRolesActions(onRetry = { retried++ }), onBack = {}) }
        rule.onNodeWithText(RoleAssignText.LOAD_FAILED).assertExists()
        rule.onNodeWithText(InviteText.TRY_AGAIN).performClick()
        assertEquals(1, retried)
    }

    @Test
    fun aRolesMembersRemovesAddsAndSearches() {
        val removed = mutableListOf<String>()
        val added = mutableListOf<String>()
        val queries = mutableListOf<String>()
        show {
            RoleMembersScreen(
                RoleMembersModel(
                    role = mods,
                    holders = Load.Ready(listOf(RoleHolderRow(ada))),
                    total = 1,
                    candidates = Load.Ready(listOf(bo)),
                ),
                RoleMembersActions(onQuery = { queries += it }, onAdd = { added += it.id }, onRemove = { removed += it.id }),
                onBack = {},
            )
        }
        rule.onNodeWithText("Mods").assertExists()
        rule.onNodeWithText(RoleAssignText.holders(1)).assertExists()
        rule.onNodeWithTag(RoleAssignTags.remove("ada")).performClick()
        rule.onNodeWithTag(RoleAssignTags.add("bo")).performScrollTo().performClick()
        rule.onNode(hasSetTextAction() and hasAnyAncestor(hasTestTag(RoleAssignTags.SEARCH)), useUnmergedTree = true).performTextInput("b")
        assertEquals(listOf("ada"), removed)
        assertEquals(listOf("bo"), added)
        assertEquals(listOf("b"), queries)
    }

    @Test
    fun aRemovalOnItsWayHoldsItsButton() {
        show {
            RoleMembersScreen(
                RoleMembersModel(role = mods, holders = Load.Ready(listOf(RoleHolderRow(ada, removing = true, error = "Nope"))), total = 1, candidates = Load.Ready(emptyList())),
                RoleMembersActions(),
                onBack = {},
            )
        }
        rule.onNodeWithTag(RoleAssignTags.remove("ada")).assertIsNotEnabled()
        rule.onNodeWithText("Nope").assertExists()
        rule.onNodeWithText(RoleAssignText.ALL_IN).assertExists()
    }

    @Test
    fun aRoleTheUserCantGiveIsReadOnly() {
        show {
            RoleMembersScreen(
                RoleMembersModel(role = admin, holders = Load.Ready(listOf(RoleHolderRow(ada))), total = 1, candidates = Load.Ready(listOf(bo)), locked = RoleText.RANK),
                RoleMembersActions(),
                onBack = {},
            )
        }
        rule.onNodeWithTag(RoleAssignTags.LOCKED).assertExists()
        rule.onNodeWithTag(RoleAssignTags.remove("ada")).assertDoesNotExist()
        rule.onNodeWithText(RoleAssignText.ADD).assertDoesNotExist()
    }

    @Test
    fun anEmptyRoleAndANoMatchSearchSaySo() {
        show {
            RoleMembersScreen(
                RoleMembersModel(role = mods, holders = Load.Ready(emptyList()), total = 0, candidates = Load.Ready(emptyList()), query = "zz"),
                RoleMembersActions(),
                onBack = {},
            )
        }
        rule.onNodeWithText(RoleAssignText.EMPTY).assertExists()
        rule.onNodeWithText(RoleAssignText.NO_MATCH).assertExists()
    }

    @Test
    fun theMemberSheetsManageRolesRowOpensOrSaysWhy() {
        var opened = 0
        show {
            MemberActionsSheet(
                open = true,
                name = "Ada",
                model = MemberModerationModel(rows = emptyList(), manageRoles = ManageRolesEntry()),
                onProfile = {},
                onAction = {},
                onClose = {},
                onManageRoles = { opened++ },
            )
        }
        rule.onNodeWithTag(ModerationText.MANAGE_ROLES_TAG).assertIsEnabled().performClick()
        assertEquals(1, opened)
    }

    @Test
    fun aRankLockedManageRolesRowIsOffWithWhy() {
        show {
            MemberActionsSheet(
                open = true,
                name = "Ada",
                model = MemberModerationModel(rows = emptyList(), manageRoles = ManageRolesEntry(Blocked.Rank)),
                onProfile = {},
                onAction = {},
                onClose = {},
            )
        }
        rule.onNodeWithTag(ModerationText.MANAGE_ROLES_TAG).assertIsNotEnabled()
        rule.onNodeWithText(ModerationText.RANK).assertExists()
    }
}
