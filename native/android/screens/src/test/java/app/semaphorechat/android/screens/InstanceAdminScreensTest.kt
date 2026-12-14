// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import androidx.activity.ComponentActivity
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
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
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.kit.stories.STORY_THEMES
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.SemanticsMatcher
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** The instance admin pages by rights and state: each section, its rows, its dialogs. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h800dp-xhdpi")
class InstanceAdminScreensTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private val all = InstanceRights(
        showAdmin = true,
        dashboard = true,
        settingsRead = true,
        settingsWrite = true,
        usersRead = true,
        usersUpdate = true,
        usersBan = true,
        usersDelete = true,
        invitesRead = true,
        invitesCreate = true,
        invitesDelete = true,
    )

    private fun show(content: @Composable () -> Unit) = rule.setContent {
        SemaphoreTheme(STORY_THEMES.first().palette) { KitRoot { content() } }
    }

    private val ada = InstanceUserRow(
        id = "u1",
        username = "ada",
        displayName = "Ada Lovelace",
        email = "ada@example.com",
        isOwner = false,
        banned = false,
        storage = "1 GB of 10 GB",
        joined = "Joined Jan 1, 2026",
    )

    @Test
    fun theListShowsEverySectionAndLocksWhatTheRightsDoNotOpen() {
        val opened = mutableListOf<InstanceAdminSection>()
        show {
            InstanceAdminListScreen(
                InstanceRights(showAdmin = true, usersRead = true, invitesRead = true),
                onOpen = { opened += it },
                onBack = {},
            )
        }
        // All four part-1 sections are listed; the locked ones are off and say what they need.
        rule.onNodeWithTag(InstanceAdminTags.section(InstanceAdminSection.Dashboard)).assertIsNotEnabled()
        rule.onNodeWithText(InstanceAdminText.joinPermission(InstanceAdminText.PERM_READ_STATS)).assertExists()
        rule.onNodeWithTag(InstanceAdminTags.section(InstanceAdminSection.Settings)).assertIsNotEnabled()
        rule.onNodeWithText(InstanceAdminText.joinPermission(InstanceAdminText.PERM_READ_SETTINGS)).assertExists()
        rule.onNodeWithTag(InstanceAdminTags.section(InstanceAdminSection.Dashboard)).performClick()
        assertEquals(listOf<InstanceAdminSection>(), opened)
        rule.onNodeWithTag(InstanceAdminTags.section(InstanceAdminSection.Invites)).performClick()
        assertEquals(listOf(InstanceAdminSection.Invites), opened)
    }

    @Test
    fun theDashboardShowsWhatNeedsAttentionAndOpensItsPage() {
        val opened = mutableListOf<InstanceAdminSection>()
        val dashboard = DashboardModel(
            tiles = listOf(StatTile(StatKind.Users, InstanceAdminText.TILE_USERS, "1,204", InstanceAdminSection.Users)),
            attention = listOf(
                AttentionRow(AttentionLevel.Warning, "Disk almost full", "5% left", "View storage", AttentionTarget.Page(null), enabled = false),
                AttentionRow(AttentionLevel.Error, "LiveKit is down", null, "Open settings", AttentionTarget.Page(InstanceAdminSection.Settings), enabled = true),
            ),
            storage = DashboardStorage(
                disk = UsageLine("Server disk", "90 GB", "100 GB", 90, AttentionLevel.Warning),
                memory = UsageLine("Server memory", "4 GB", "16 GB", 25),
                server = listOf(InfoLine("CPU", "8 cores")),
                files = listOf(InfoLine("Files stored", "1 GB in 20 files")),
                kinds = listOf(InfoLine("Profile pictures", "1 GB · 20 files")),
            ),
        )
        show { InstanceDashboardScreen(Load.Ready(dashboard), all, DashboardActions(onOpen = { opened += it }), onBack = {}) }
        rule.onNodeWithText("Disk almost full").assertExists()
        // A page this build hasn't got offers no action, and no caption where it would be.
        rule.onNodeWithText("View storage").assertDoesNotExist()
        rule.onNodeWithText("LiveKit is down").assertExists()
        rule.onNodeWithText("Open settings").performClick()
        rule.onNodeWithText("1,204").performClick()
        assertEquals(listOf(InstanceAdminSection.Settings, InstanceAdminSection.Users), opened)
        rule.onNodeWithTag(InstanceAdminTags.STORAGE).assertExists()
    }

    @Test
    fun theDashboardLoadingSaysSo() {
        show { InstanceDashboardScreen(Load.Loading, all, DashboardActions(), onBack = {}) }
        rule.onNodeWithContentDescription(InstanceAdminText.CHECKING).assertExists()
    }

    @Test
    fun theDashboardFailureSaysWhyAndOffersARetry() {
        show { InstanceDashboardScreen(Load.Failed("Offline"), all, DashboardActions(), onBack = {}) }
        rule.onNodeWithText("Offline").assertExists()
        rule.onNodeWithText(InstanceAdminText.TRY_AGAIN).assertExists()
    }

    @Test
    fun theUsersListLoadsMoreAndOpensAUser() {
        val opened = mutableListOf<String>()
        var more = 0
        show {
            InstanceUsersScreen(
                InstanceUsersPage(rows = Load.Ready(listOf(ada)), more = true),
                UsersActions(onOpen = { opened += it }, onMore = { more++ }),
                onBack = {},
            )
        }
        rule.onNodeWithTag(InstanceAdminTags.user("u1")).performClick()
        rule.onNodeWithTag(InstanceAdminTags.USERS_MORE).performClick()
        assertEquals(listOf("u1"), opened)
        assertEquals(1, more)
        // One dense row: the handle and email on the one secondary line; storage is on the user's page.
        rule.onNodeWithText("@ada · ada@example.com").assertExists()
        rule.onNodeWithText("1 GB of 10 GB").assertDoesNotExist()
    }

    @Test
    fun theUsersListEmptyStateSaysSo() {
        show { InstanceUsersScreen(InstanceUsersPage(rows = Load.Ready(emptyList())), UsersActions(), onBack = {}) }
        rule.onNodeWithText(InstanceAdminText.NO_USERS).assertExists()
    }

    @Test
    fun theUsersListFailureSaysWhy() {
        show { InstanceUsersScreen(InstanceUsersPage(rows = Load.Failed("Offline")), UsersActions(), onBack = {}) }
        rule.onNodeWithText("Offline").assertExists()
    }

    @Test
    fun aFailedNextPageSaysWhyAndCanBeAskedAgain() {
        var more = 0
        show {
            InstanceUsersScreen(
                InstanceUsersPage(rows = Load.Ready(listOf(ada)), more = true, moreError = "Service unavailable"),
                UsersActions(onMore = { more++ }),
                onBack = {},
            )
        }
        rule.onNodeWithText("Service unavailable").assertExists()
        rule.onNodeWithText(InstanceAdminText.TRY_AGAIN).performClick()
        assertEquals(1, more)
    }

    @Test
    fun aUsersActionsAreOffWithCoresReason() {
        val reasons = UserActionsModel(
            ban = InstanceAdminText.TARGET_OWNER,
            delete = InstanceAdminText.TARGET_OWNER,
            resetPassword = InstanceAdminText.ONLY_OWNER,
            setOwner = InstanceAdminText.LAST_OWNER,
        )
        show {
            InstanceUserScreen(
                UserPageModel(user = Load.Ready(ada.copy(isOwner = true, actions = reasons))),
                InstanceRights(showAdmin = true, usersRead = true),
                UserActions(),
                onBack = {},
            )
        }
        rule.onNodeWithTag(InstanceAdminTags.action("ban")).assertIsNotEnabled()
        rule.onAllNodesWithText(InstanceAdminText.TARGET_OWNER)[0].assertExists()
        rule.onNodeWithTag(InstanceAdminTags.action("owner")).assertIsNotEnabled()
        rule.onNodeWithTag(InstanceAdminTags.action("delete")).assertIsNotEnabled()
        rule.onNodeWithTag(InstanceAdminTags.action("password")).assertIsNotEnabled()
    }

    @Test
    fun unbanSendsWithNoDialog() {
        var asked: UserPanel? = null
        var unbans = 0
        var confirms = 0
        show {
            InstanceUserScreen(
                UserPageModel(user = Load.Ready(ada.copy(banned = true))),
                all,
                UserActions(onAsk = { asked = it }, onUnban = { unbans++ }, onConfirm = { confirms++ }),
                onBack = {},
            )
        }
        rule.onNodeWithTag(InstanceAdminTags.action("unban")).performClick()
        assertEquals(1, unbans)
        assertNull(asked)
        assertEquals(0, confirms)
        rule.onNodeWithText(InstanceAdminText.BAN_USER).assertDoesNotExist()
    }

    @Test
    fun banAsksAndTheDialogSends() {
        var panel by mutableStateOf<UserPanel?>(null)
        var confirmed = 0
        rule.setContent {
            SemaphoreTheme(STORY_THEMES.first().palette) {
                KitRoot {
                    var page by remember { mutableStateOf(UserPageModel(user = Load.Ready(ada))) }
                    page = page.copy(panel = panel)
                    InstanceUserScreen(
                        page,
                        all,
                        UserActions(onAsk = { panel = it }, onConfirm = { confirmed++ }, onCancel = { panel = null }),
                        onBack = {},
                    )
                }
            }
        }
        rule.onNodeWithTag(InstanceAdminTags.action("ban")).performClick()
        rule.onNodeWithText(InstanceAdminText.banBody("ada")).assertExists()
        // The dialog's title is "Ban" too, and the dialog itself can be clicked shut: the confirm
        // button is the one that is a button.
        rule.onAllNodesWithText(InstanceAdminText.BAN)
            .filterToOne(
                hasClickAction() and SemanticsMatcher.expectValue(SemanticsProperties.Role, Role.Button) and
                    !hasTestTag(InstanceAdminTags.action("ban")),
            )
            .performClick()
        assertEquals(1, confirmed)
    }

    @Test
    fun theResetPasswordDialogChecksTheLength() {
        var panel by mutableStateOf<UserPanel?>(UserPanel.ResetPassword)
        var password by mutableStateOf("")
        rule.setContent {
            SemaphoreTheme(STORY_THEMES.first().palette) {
                KitRoot {
                    InstanceUserScreen(
                        UserPageModel(user = Load.Ready(ada), panel = panel, password = password),
                        all,
                        UserActions(onPassword = { password = it }, onCancel = { panel = null }),
                        onBack = {},
                    )
                }
            }
        }
        rule.onNodeWithText(InstanceAdminText.resetPasswordTitle("ada")).assertExists()
        rule.onNode(field(InstanceAdminTags.RESET_PASSWORD), useUnmergedTree = true).performTextInput("short")
        rule.onNodeWithText(InstanceAdminText.PASSWORD_SHORT).assertExists()
        rule.onAllNodesWithText(InstanceAdminText.RESET_PASSWORD).filterToOne(hasClickAction() and !hasTestTag(InstanceAdminTags.action("password"))).assertIsNotEnabled()
    }

    @Test
    fun roleRowsAssignAndRemove() {
        val toggled = mutableListOf<Pair<String, Boolean>>()
        val roles = InstanceRolesModel(
            held = listOf(InstanceRoleItem("r1", "Admin", held = true)),
            available = listOf(InstanceRoleItem("r2", "Helper", held = false)),
        )
        show {
            InstanceUserScreen(
                UserPageModel(user = Load.Ready(ada), roles = Load.Ready(roles)),
                all,
                UserActions(onToggleRole = { id, held -> toggled += id to held }),
                onBack = {},
            )
        }
        rule.onNodeWithText(InstanceAdminText.ASSIGNED_ROLES).assertExists()
        rule.onNodeWithText(InstanceAdminText.AVAILABLE_ROLES).assertExists()
        rule.onNodeWithText(InstanceAdminText.REMOVE).performClick()
        rule.onNodeWithText(InstanceAdminText.ASSIGN).performClick()
        assertEquals(listOf("r1" to true, "r2" to false), toggled)
    }

    @Test
    fun invitesAskBeforeDeletingAndCopyTheirLink() {
        val deleted = mutableListOf<String>()
        val copied = mutableListOf<Pair<String, String>>()
        var confirm by mutableStateOf<String?>(null)
        val row = InstanceInviteRow(
            code = "abc",
            status = InstanceInviteStatus.Active,
            uses = "1/5 uses",
            expires = null,
            created = "Created: Jan 1, 2026",
            communities = listOf("Lumen"),
            link = "https://chat.example/#/join/abc",
            deletable = true,
        )
        rule.setContent {
            SemaphoreTheme(STORY_THEMES.first().palette) {
                KitRoot {
                    InstanceInvitesScreen(
                        InstanceInvitesPage(Load.Ready(listOf(row)), confirmDelete = confirm, copied = "abc"),
                        all,
                        InvitesActions(
                            onCopy = { code, link -> copied += code to link },
                            onAskDelete = { confirm = it },
                            onConfirmDelete = { deleted += confirm ?: "" },
                            onCancelDelete = { confirm = null },
                        ),
                        onBack = {},
                    )
                }
            }
        }
        rule.onNodeWithText(InstanceAdminText.COPIED).assertExists()
        rule.onNodeWithText(InstanceAdminText.inviteMeta("1/5 uses", null)).assertExists()
        rule.onNodeWithText(InstanceAdminText.communities(listOf("Lumen"))).assertExists()
        rule.onNodeWithTag(InstanceAdminTags.copy("abc")).performClick()
        assertEquals(listOf("abc" to "https://chat.example/#/join/abc"), copied)
        rule.onNodeWithTag(InstanceAdminTags.deleteInvite("abc")).performClick()
        rule.onNodeWithText("Delete the invite abc? ${InstanceAdminText.DELETE_INVITE_BODY}").assertExists()
        rule.onAllNodesWithText(InstanceAdminText.DELETE_INVITE)[0].assertExists()
        assertEquals(listOf<String>(), deleted)
    }

    @Test
    fun createIsOffWithoutTheCreateRight() {
        show { InstanceInvitesScreen(InstanceInvitesPage(), InstanceRights(showAdmin = true, invitesRead = true), InvitesActions(), onBack = {}) }
        rule.onNodeWithTag(InstanceAdminTags.INVITES_CREATE).assertIsNotEnabled()
        rule.onNodeWithText(InstanceAdminText.joinPermission("Create instance invites")).assertExists()
    }

    @Test
    fun theCreateDialogPicksTheCommunities() {
        val picked = mutableListOf<Pair<String, Boolean>>()
        val create = InviteCreateModel(
            communities = listOf(InviteCommunityChoice("c1", "Lumen")),
            picked = emptySet(),
            tried = true,
        )
        show {
            InstanceInvitesScreen(
                InstanceInvitesPage(create = create),
                all,
                InvitesActions(onCommunity = { id, on -> picked += id to on }, onSubmit = {}),
                onBack = {},
            )
        }
        rule.onAllNodesWithText(InstanceAdminText.CREATE_INVITE)[0].assertExists()
        rule.onNodeWithText(InstanceAdminText.NEVER_EXPIRES).assertExists()
        rule.onNodeWithText(InstanceAdminText.PICK_COMMUNITY).assertExists()
        rule.onNodeWithText("Lumen").performClick()
        assertEquals(listOf("c1" to true), picked)
    }

    @Test
    fun theSettingsFormIsReadOnlyWithoutTheWriteRight() {
        val form = InstanceSettingsForm(name = "Lumen", description = "", canWrite = false)
        show { InstanceSettingsScreen(Load.Ready(form), InstanceRights(showAdmin = true, settingsRead = true), SettingsActions(), onBack = {}) }
        rule.onNodeWithText(InstanceSettingsText.REGISTRATION).assertExists()
        rule.onNodeWithText(InstanceAdminText.joinPermission("Update instance settings")).assertExists()
        rule.onNodeWithTag(InstanceAdminTags.SETTINGS_SAVE).assertIsNotEnabled()
    }

    @Test
    fun theSettingsFormSavesOnceChangedAndValid() {
        var saved = 0
        show {
            var form by remember { mutableStateOf(InstanceSettingsForm(name = "Lumen", canWrite = true, baseName = "Lumen")) }
            InstanceSettingsScreen(
                Load.Ready(form),
                all,
                SettingsActions(
                    onChange = { field, value -> form = form.copy(name = value, dirty = value != form.baseName) },
                    onSave = { saved++ },
                ),
                onBack = {},
            )
        }
        rule.onNodeWithTag(InstanceAdminTags.SETTINGS_SAVE).assertIsNotEnabled()
        rule.onNode(field(InstanceAdminTags.SETTINGS_NAME), useUnmergedTree = true).performTextInput(" Lab")
        rule.onNodeWithTag(InstanceAdminTags.SETTINGS_SAVE).assertIsEnabled()
        rule.onNodeWithTag(InstanceAdminTags.SETTINGS_SAVE).performScrollTo().performClick()
        assertEquals(1, saved)
    }

    @Test
    fun aUserPageNeverPrintsItsPassword() {
        val printed = UserPageModel(password = "a-long-password").toString()
        assertTrue(printed.contains("***"))
        assertTrue(!printed.contains("a-long-password"))
    }

    /** The editable text inside a kit TextField tagged [tag]. */
    private fun field(tag: String) = SemanticsMatcher.keyIsDefined(SemanticsProperties.EditableText) and hasAnyAncestor(hasTestTag(tag))
}
