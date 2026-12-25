// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import app.semaphorechat.android.screens.RemoveLinkModel
import app.semaphorechat.android.screens.InstanceSignInScreen
import app.semaphorechat.android.screens.InstanceSignInModel
import app.semaphorechat.android.screens.InfoLine
import androidx.activity.ComponentActivity
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.assertIsNotSelected
import androidx.compose.ui.test.assertIsSelected
import androidx.compose.ui.test.filterToOne
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithTag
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
        storage = true,
        communitiesRead = true,
        communitiesDelete = true,
        rolesRead = true,
        rolesWrite = true,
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
        lastSeen = "Last seen Dec 18, 2026",
    )

    private val community = InstanceCommunityRow(
        id = "c1",
        name = "Lumen Studio",
        description = "Photographers and writers",
        avatarFileId = null,
        memberCount = 12,
        channelCount = 4,
        created = "Nov 3, 2025",
    )

    private val groups = listOf(
        PermissionGroup("Instance", listOf("READ_INSTANCE_SETTINGS", "UPDATE_INSTANCE_SETTINGS")),
        PermissionGroup("Users", listOf("READ_USER")),
    )

    private val support = InstanceRoleRow(
        id = "r1",
        name = "Support",
        actions = listOf("READ_USER", "READ_INSTANCE_SETTINGS"),
        isDefault = false,
        editable = true,
        deletable = true,
    )

    @Test
    fun theSignInPageIsListedOnlyForWhoMayOpenIt() {
        var rights by mutableStateOf(all)
        val opened = mutableListOf<InstanceAdminSection>()
        show { InstanceAdminListScreen(rights, onOpen = { opened += it }, onBack = {}) }
        rule.onNodeWithTag(InstanceAdminTags.section(InstanceAdminSection.SignIn)).assertDoesNotExist()
        rights = all.copy(signIn = true)
        rule.waitForIdle()
        rule.onNodeWithTag(InstanceAdminTags.section(InstanceAdminSection.SignIn)).performScrollTo().performClick()
        assertEquals(listOf(InstanceAdminSection.SignIn), opened)
    }

    @Test
    fun theSignInPageShowsItsRowsAndOpensTheWebPage() {
        val opened = mutableListOf<String>()
        var retried = 0
        var model by mutableStateOf(
            InstanceSignInModel("Caption", "Change in browser", "https://c.example/#/admin/sign-in", "Couldn't load", Load.Ready(listOf(InfoLine("Issuer URL", "https://id.example")))),
        )
        show { InstanceSignInScreen(model, onOpen = { opened += it }, onRetry = { retried++ }, onBack = {}) }
        rule.onNodeWithText("Issuer URL").assertExists()
        rule.onNodeWithText("https://id.example").assertExists()
        rule.onNodeWithText("Change in browser").performClick()
        assertEquals(listOf("https://c.example/#/admin/sign-in"), opened)

        model = model.copy(rows = Load.Failed("No answer."))
        rule.waitForIdle()
        rule.onNodeWithText("Couldn't load").assertExists()
        rule.onNodeWithText("Change in browser").assertDoesNotExist()
        rule.onNodeWithText(InstanceAdminText.TRY_AGAIN).performClick()
        assertEquals(1, retried)
    }

    @Test
    fun aLinkedUserShowsItsNotesAndTheDeleteWarning() {
        val linked = ada.copy(
            signInNotes = listOf("No password"),
            deleteWarning = "Ban them instead.",
            removeLink = RemoveLinkModel("Remove provider link", "Remove Ada's provider link?", "Signs them out.", "Remove link"),
        )
        var panel by mutableStateOf<UserPanel?>(null)
        val asked = mutableListOf<UserPanel>()
        show {
            InstanceUserScreen(UserPageModel(user = Load.Ready(linked), panel = panel), all, UserActions(onAsk = { asked += it }), onBack = {})
        }
        rule.onNodeWithText("No password").assertExists()
        rule.onNodeWithTag(InstanceAdminTags.action("remove-link")).performScrollTo().performClick()
        assertEquals(listOf(UserPanel.RemoveLink), asked)
        panel = UserPanel.Delete
        rule.waitForIdle()
        rule.onNodeWithText(InstanceAdminText.deleteBody("ada") + " Ban them instead.").assertExists()
        panel = UserPanel.RemoveLink
        rule.waitForIdle()
        rule.onNodeWithText("Remove Ada's provider link?").assertExists()
    }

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
        rule.onAllNodesWithText(InstanceAdminText.joinPermission(InstanceAdminText.PERM_READ_SETTINGS))[0].assertExists()
        rule.onNodeWithTag(InstanceAdminTags.section(InstanceAdminSection.Communities)).assertIsNotEnabled()
        rule.onNodeWithText(InstanceAdminText.joinPermission(InstanceAdminText.PERM_READ_COMMUNITIES)).assertExists()
        rule.onNodeWithTag(InstanceAdminTags.section(InstanceAdminSection.Roles)).assertIsNotEnabled()
        rule.onNodeWithTag(InstanceAdminTags.section(InstanceAdminSection.Storage)).assertIsNotEnabled()
        rule.onNodeWithTag(InstanceAdminTags.section(InstanceAdminSection.Dashboard)).performClick()
        assertEquals(listOf<InstanceAdminSection>(), opened)
        rule.onNodeWithTag(InstanceAdminTags.section(InstanceAdminSection.Invites)).performClick()
        assertEquals(listOf(InstanceAdminSection.Invites), opened)
    }

    @Test
    fun theBannedTileOpensBannedUsers() {
        var banned = 0
        val opened = mutableListOf<InstanceAdminSection>()
        val tiles = listOf(
            StatTile(StatKind.Banned, InstanceAdminText.TILE_BANNED, "3", InstanceAdminSection.Users),
            StatTile(StatKind.Users, InstanceAdminText.TILE_USERS, "1,204", InstanceAdminSection.Users),
        )
        show {
            InstanceDashboardScreen(
                Load.Ready(DashboardModel(tiles = tiles)),
                all,
                DashboardActions(onOpen = { opened += it }, onOpenBanned = { banned++ }),
                onBack = {},
            )
        }
        rule.onNodeWithText("3").performClick()
        rule.onNodeWithText("1,204").performClick()
        assertEquals(1, banned)
        assertEquals(listOf(InstanceAdminSection.Users), opened)
    }

    @Test
    fun theDashboardShowsWhatNeedsAttentionAndOpensItsPage() {
        val opened = mutableListOf<InstanceAdminSection>()
        var storageFilter: Int? = null
        val dashboard = DashboardModel(
            tiles = listOf(StatTile(StatKind.Users, InstanceAdminText.TILE_USERS, "1,204", InstanceAdminSection.Users)),
            attention = listOf(
                AttentionRow(AttentionLevel.Warning, "Disk almost full", "5% left", "View storage", AttentionTarget.Page(InstanceAdminSection.Storage, 90), enabled = true),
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
        show {
            InstanceDashboardScreen(
                Load.Ready(dashboard),
                all,
                DashboardActions(onOpen = { opened += it }, onOpenStorage = { storageFilter = it }),
                onBack = {},
            )
        }
        rule.onNodeWithText("Disk almost full").assertExists()
        rule.onNodeWithText("LiveKit is down").assertExists()
        rule.onNodeWithText("Open settings").performClick()
        rule.onNodeWithText("View storage").performClick()
        rule.onNodeWithText("1,204").performClick()
        assertEquals(listOf(InstanceAdminSection.Settings, InstanceAdminSection.Users), opened)
        assertEquals(90, storageFilter)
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
        rule.onNodeWithText(InstanceAdminText.GENERATE).assertExists()
        rule.onNodeWithText(InstanceAdminText.COPY).assertDoesNotExist()
        rule.onNode(field(InstanceAdminTags.RESET_PASSWORD), useUnmergedTree = true).performTextInput("short")
        rule.onNodeWithText(InstanceAdminText.PASSWORD_SHORT).assertExists()
        rule.onNodeWithText(InstanceAdminText.COPY).assertExists()
        rule.onAllNodesWithText(InstanceAdminText.RESET_PASSWORD).filterToOne(hasClickAction() and !hasTestTag(InstanceAdminTags.action("password"))).assertIsNotEnabled()
    }

    @Test
    fun thePasswordDialogGeneratesShowsAndCopies() {
        var page by mutableStateOf(UserPageModel(user = Load.Ready(ada), panel = UserPanel.ResetPassword))
        var generates = 0
        var copies = 0
        rule.setContent {
            SemaphoreTheme(STORY_THEMES.first().palette) {
                KitRoot {
                    InstanceUserScreen(
                        page,
                        all,
                        UserActions(
                            onPassword = { page = page.copy(password = it) },
                            onPasswordVisible = { page = page.copy(passwordVisible = it) },
                            onGeneratePassword = {
                                generates++
                                page = page.copy(password = "aB3x9Qk2Lm7Pw4Rt", passwordVisible = true)
                            },
                            onCopyPassword = { copies++ },
                        ),
                        onBack = {},
                    )
                }
            }
        }
        rule.onNodeWithContentDescription("Show password").assertIsNotSelected()
        rule.onNodeWithText(InstanceAdminText.GENERATE).performClick()
        assertEquals(1, generates)
        assertEquals(0, copies)
        rule.onNodeWithContentDescription("Show password").assertIsSelected()
        rule.onNodeWithText(InstanceAdminText.COPY).performClick()
        assertEquals(1, copies)
        rule.onAllNodesWithText(InstanceAdminText.RESET_PASSWORD).filterToOne(hasClickAction() and !hasTestTag(InstanceAdminTags.action("password"))).assertIsEnabled()
        // The reveal toggle reports back to the caller.
        rule.onNodeWithContentDescription("Show password").performClick()
        assertTrue(!page.passwordVisible)
    }

    @Test
    fun theUserPageShowsLastSeenOrNoActivity() {
        show {
            InstanceUserScreen(
                UserPageModel(user = Load.Ready(ada)),
                all,
                UserActions(),
                onBack = {},
            )
        }
        rule.onNodeWithText("Joined Jan 1, 2026").assertExists()
        rule.onNodeWithText("Last seen Dec 18, 2026").assertExists()
    }

    @Test
    fun aUserWithNoActivitySaysSo() {
        show {
            InstanceUserScreen(
                UserPageModel(user = Load.Ready(ada.copy(lastSeen = null))),
                all,
                UserActions(),
                onBack = {},
            )
        }
        rule.onNodeWithText(InstanceAdminText.NO_ACTIVITY).assertExists()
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
    fun theCreateDialogPicksCommunitiesButNeedsNone() {
        val picked = mutableListOf<Pair<String, Boolean>>()
        var submitted = 0
        val create = InviteCreateModel(
            communities = listOf(InviteCommunityChoice("c1", "Lumen")),
            picked = emptySet(),
        )
        show {
            InstanceInvitesScreen(
                InstanceInvitesPage(create = create),
                all,
                InvitesActions(onCommunity = { id, on -> picked += id to on }, onSubmit = { submitted++ }),
                onBack = {},
            )
        }
        rule.onAllNodesWithText(InstanceAdminText.CREATE_INVITE)[0].assertExists()
        rule.onNodeWithText(InstanceAdminText.NEVER_EXPIRES).assertExists()
        rule.onNodeWithText(InstanceAdminText.NO_COMMUNITY_PICKED).assertExists()
        rule.onNodeWithText("Lumen").performClick()
        assertEquals(listOf("c1" to true), picked)
        val dialogCreate = rule.onAllNodesWithText(InstanceAdminText.CREATE_INVITE)
            .filterToOne(
                hasClickAction() and SemanticsMatcher.expectValue(SemanticsProperties.Role, Role.Button) and
                    !hasTestTag(InstanceAdminTags.INVITES_CREATE),
            )
        dialogCreate.assertIsEnabled()
        dialogCreate.performClick()
        assertEquals(1, submitted)
    }

    private fun createDialogButton() = rule.onAllNodesWithText(InstanceAdminText.CREATE_INVITE)
        .filterToOne(
            hasClickAction() and SemanticsMatcher.expectValue(SemanticsProperties.Role, Role.Button) and
                !hasTestTag(InstanceAdminTags.INVITES_CREATE),
        )

    @Test
    fun theCreateDialogShowsTheLoadingStateAndKeepsCreateOffWhileCommunitiesLoad() {
        val create = InviteCreateModel(communitiesState = InviteCommunitiesState.Loading)
        show { InstanceInvitesScreen(InstanceInvitesPage(create = create), all, InvitesActions(), onBack = {}) }
        rule.onNodeWithContentDescription(InstanceAdminText.LOADING_YOUR_COMMUNITIES).assertExists()
        rule.onNodeWithText(InstanceAdminText.NO_COMMUNITIES).assertDoesNotExist()
        createDialogButton().assertIsNotEnabled()
    }

    @Test
    fun theCreateDialogSaysWhenTheCommunitiesFailedToLoadAndStillCreates() {
        val create = InviteCreateModel(communitiesState = InviteCommunitiesState.Failed)
        show { InstanceInvitesScreen(InstanceInvitesPage(create = create), all, InvitesActions(), onBack = {}) }
        rule.onNodeWithText(InstanceAdminText.COMMUNITIES_FAILED_TO_LOAD).assertExists()
        rule.onNodeWithText(InstanceAdminText.NO_COMMUNITIES).assertDoesNotExist()
        createDialogButton().assertIsEnabled()
    }

    @Test
    fun theCreateDialogWithNoCommunitiesSaysSo() {
        val create = InviteCreateModel(communities = emptyList(), picked = emptySet())
        show {
            InstanceInvitesScreen(
                InstanceInvitesPage(create = create),
                all,
                InvitesActions(),
                onBack = {},
            )
        }
        rule.onNodeWithText(InstanceAdminText.NO_COMMUNITIES).assertExists()
        rule.onNodeWithText(InstanceAdminText.NO_COMMUNITY_PICKED).assertDoesNotExist()
        rule.onAllNodesWithText(InstanceAdminText.CREATE_INVITE)
            .filterToOne(
                hasClickAction() and SemanticsMatcher.expectValue(SemanticsProperties.Role, Role.Button) and
                    !hasTestTag(InstanceAdminTags.INVITES_CREATE),
            )
            .assertIsEnabled()
    }

    @Test
    fun theSettingsFormIsReadOnlyWithoutTheWriteRight() {
        val form = InstanceSettingsForm(name = "Lumen", description = "", canWrite = false)
        show { InstanceSettingsScreen(Load.Ready(form), InstanceRights(showAdmin = true, settingsRead = true), SettingsActions(), onBack = {}) }
        rule.onNodeWithText(InstanceSettingsText.REGISTRATION).assertExists()
        rule.onNodeWithText(InstanceAdminText.joinPermission("Update instance settings")).assertExists()
        rule.onNodeWithTag(SettingsTags.SAVE).assertDoesNotExist()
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
        rule.onNodeWithTag(SettingsTags.SAVE).assertDoesNotExist()
        rule.onNode(field(InstanceAdminTags.SETTINGS_NAME), useUnmergedTree = true).performTextInput(" Lab")
        rule.onNodeWithTag(SettingsTags.SAVE).assertIsEnabled()
        rule.onNodeWithTag(SettingsTags.SAVE).performClick()
        assertEquals(1, saved)
    }

    @Test
    fun communitiesAreOneDenseRowEachAndPage() {
        val opened = mutableListOf<String>()
        var more = 0
        show {
            InstanceCommunitiesScreen(
                InstanceCommunitiesPage(rows = Load.Ready(listOf(community)), more = true),
                CommunitiesActions(onOpen = { opened += it }, onMore = { more++ }),
                onBack = {},
            )
        }
        rule.onNodeWithText(InstanceAdminText.communityMeta(12, 4)).assertExists()
        rule.onNodeWithTag(InstanceAdminTags.community("c1")).performClick()
        rule.onNodeWithTag(InstanceAdminTags.COMMUNITIES_MORE).performClick()
        assertEquals(listOf("c1"), opened)
        assertEquals(1, more)
    }

    @Test
    fun theCommunitiesListSaysWhenItIsEmptyOrFailed() {
        show { InstanceCommunitiesScreen(InstanceCommunitiesPage(rows = Load.Ready(emptyList())), CommunitiesActions(), onBack = {}) }
        rule.onNodeWithText(InstanceAdminText.NO_COMMUNITIES_FOUND).assertExists()
    }

    @Test
    fun theCommunitiesListFailureOffersARetry() {
        var retries = 0
        show {
            InstanceCommunitiesScreen(
                InstanceCommunitiesPage(rows = Load.Failed("Offline")),
                CommunitiesActions(onRetry = { retries++ }),
                onBack = {},
            )
        }
        rule.onNodeWithText("Offline").assertExists()
        rule.onNodeWithText(InstanceAdminText.TRY_AGAIN).performClick()
        assertEquals(1, retries)
    }

    @Test
    fun aFailedCommunitiesNextPageSaysWhy() {
        var more = 0
        show {
            InstanceCommunitiesScreen(
                InstanceCommunitiesPage(rows = Load.Ready(listOf(community)), more = true, moreError = "Service unavailable"),
                CommunitiesActions(onMore = { more++ }),
                onBack = {},
            )
        }
        rule.onNodeWithText("Service unavailable").assertExists()
        rule.onNodeWithText(InstanceAdminText.TRY_AGAIN).performClick()
        assertEquals(1, more)
    }

    @Test
    fun aCommunityPageShowsItsCountsAndAsksBeforeDeleting() {
        val asked = mutableListOf<String>()
        show {
            InstanceCommunityScreen(
                Load.Ready(InstanceCommunityDetail(community, 40)),
                all,
                confirm = false,
                deleting = false,
                error = null,
                phrase = "",
                actions = CommunityActions(onAskDelete = { asked += it }),
                onBack = {},
            )
        }
        rule.onNodeWithText("12").assertExists()
        rule.onNodeWithText("40").assertExists()
        rule.onNodeWithTag(InstanceAdminTags.COMMUNITY_DELETE).performClick()
        assertEquals(listOf("c1"), asked)
    }

    @Test
    fun aCommunityPageWithoutTheDeleteRightSaysWhichOneItNeeds() {
        show {
            InstanceCommunityScreen(
                Load.Ready(InstanceCommunityDetail(community, 40)),
                all.copy(communitiesDelete = false),
                confirm = false,
                deleting = false,
                error = null,
                phrase = "",
                actions = CommunityActions(),
                onBack = {},
            )
        }
        rule.onNodeWithTag(InstanceAdminTags.COMMUNITY_DELETE).assertIsNotEnabled()
        rule.onAllNodesWithText(InstanceAdminText.joinPermission(InstanceAdminText.PERM_DELETE_COMMUNITIES))[0].assertExists()
    }

    @Test
    fun theCommunityDeleteWaitsForTheTypedName() {
        var typed by mutableStateOf("")
        var confirms = 0
        rule.setContent {
            SemaphoreTheme(STORY_THEMES.first().palette) {
                KitRoot {
                    InstanceCommunityScreen(
                        Load.Ready(InstanceCommunityDetail(community, 40)),
                        all,
                        confirm = true,
                        deleting = false,
                        error = null,
                        phrase = typed,
                        actions = CommunityActions(onPhrase = { typed = it }, onConfirm = { confirms++ }),
                        onBack = {},
                    )
                }
            }
        }
        rule.onAllNodesWithText(InstanceAdminText.DELETE_COMMUNITY)
            .filterToOne(hasClickAction() and !hasTestTag(InstanceAdminTags.COMMUNITY_DELETE))
            .assertIsNotEnabled()
        rule.onNode(field(CONFIRM_PHRASE_TAG), useUnmergedTree = true).performTextInput("Lumen Studio")
        rule.onAllNodesWithText(InstanceAdminText.DELETE_COMMUNITY)
            .filterToOne(hasClickAction() and !hasTestTag(InstanceAdminTags.COMMUNITY_DELETE))
            .performClick()
        assertEquals(1, confirms)
    }

    @Test
    fun theRolesListOpensARoleAndLeavesItsActionsToItsPage() {
        val opened = mutableListOf<String>()
        show {
            InstanceRolesScreen(
                InstanceRolesPage(rows = Load.Ready(listOf(support)), grantable = emptySet(), groups = groups),
                all,
                RolesActions(onEdit = { opened += it }),
                onBack = {},
            )
        }
        rule.onNodeWithText(permissionPreview(support.actions)).assertExists()
        rule.onNodeWithTag(InstanceAdminTags.roleRow("r1")).performClick()
        assertEquals(listOf("r1"), opened)
        // One compact row: the role's users and its delete live on the role's page.
        rule.onAllNodesWithTag(InstanceAdminTags.roleUsers("r1")).assertCountEquals(0)
        rule.onAllNodesWithTag(InstanceAdminTags.roleDelete("r1")).assertCountEquals(0)
    }

    @Test
    fun theRolesListLocksOnlyItsWritesWithoutTheRight() {
        val opened = mutableListOf<String>()
        show {
            InstanceRolesScreen(
                InstanceRolesPage(rows = Load.Ready(listOf(support))),
                all.copy(rolesWrite = false),
                RolesActions(onEdit = { opened += it }),
                onBack = {},
            )
        }
        rule.onNodeWithTag(InstanceAdminTags.ROLE_NEW).assertIsNotEnabled()
        // The role page stays readable: its switches are off, not the row.
        rule.onNodeWithTag(InstanceAdminTags.roleRow("r1")).performClick()
        assertEquals(listOf("r1"), opened)
    }

    @Test
    fun theRolePageListsItsMembersAndItsDelete() {
        val users = mutableListOf<String>()
        val deletes = mutableListOf<String>()
        show {
            InstanceRoleEditorScreen(
                InstanceRolesPage(
                    rows = Load.Ready(listOf(support)),
                    groups = groups,
                    editor = InstanceRoleEditor(roleId = "r1", name = "Support", originalName = "Support", groups = groups),
                ),
                all,
                RoleActions(onUsers = { users += it }, onAskDelete = { deletes += it }),
                onBack = {},
            )
        }
        rule.onNodeWithText(InstanceAdminText.MEMBERS).assertExists()
        rule.onNodeWithTag(InstanceAdminTags.roleUsers("r1")).performScrollTo().performClick()
        rule.onNodeWithTag(InstanceAdminTags.ROLE_DELETE).performScrollTo().performClick()
        assertEquals(listOf("r1"), users)
        assertEquals(listOf("r1"), deletes)
    }

    @Test
    fun theRolePageTurnsDeleteOffWithWhy() {
        show {
            InstanceRoleEditorScreen(
                InstanceRolesPage(
                    rows = Load.Ready(listOf(support.copy(deletable = false))),
                    groups = groups,
                    editor = InstanceRoleEditor(roleId = "r1", name = "Support", originalName = "Support", groups = groups),
                ),
                all,
                RoleActions(),
                onBack = {},
            )
        }
        rule.onNodeWithTag(InstanceAdminTags.ROLE_DELETE).assertIsNotEnabled()
        rule.onNodeWithText(InstanceAdminText.ROLE_DELETE_UNGATED).assertExists()
    }

    @Test
    fun theRolesListSaysWhenItIsEmptyOrFailed() {
        show { InstanceRolesScreen(InstanceRolesPage(rows = Load.Ready(emptyList())), all, RolesActions(), onBack = {}) }
        rule.onNodeWithText(InstanceAdminText.ROLE_NO_ROLES).assertExists()
    }

    @Test
    fun aRolesUsersDialogListsWhoHoldsIt() {
        show {
            InstanceRolesScreen(
                InstanceRolesPage(
                    rows = Load.Ready(listOf(support)),
                    usersRoleId = "r1",
                    users = Load.Ready(listOf(RoleUserRow("u2", "Kai Chen"))),
                ),
                all,
                RolesActions(),
                onBack = {},
            )
        }
        rule.onNodeWithText(InstanceAdminText.roleUsersTitle("Support")).assertExists()
        rule.onNodeWithText("Kai Chen").assertExists()
    }

    @Test
    fun theRoleEditorNamesTogglesGroupAndSaves() {
        val names = mutableListOf<String>()
        val toggles = mutableListOf<Pair<String, Boolean>>()
        val groupToggles = mutableListOf<String>()
        var saves = 0
        var editor by mutableStateOf(
            InstanceRoleEditor(groups = groups, grantable = groups.flatMap { it.actions }.toSet(), touched = true),
        )
        rule.setContent {
            SemaphoreTheme(STORY_THEMES.first().palette) {
                KitRoot {
                    InstanceRoleEditorScreen(
                        InstanceRolesPage(rows = Load.Ready(listOf(support)), groups = groups, editor = editor),
                        all,
                        RoleActions(
                            onName = { names += it; editor = editor.copy(name = it) },
                            onAction = { action, on -> toggles += action to on; editor = editor.copy(actions = if (on) editor.actions + action else editor.actions - action) },
                            onGroup = { groupToggles += it },
                            onSave = { saves++ },
                        ),
                        onBack = {},
                    )
                }
            }
        }
        rule.onNodeWithTag(SettingsTags.SAVE).assertDoesNotExist()
        rule.onNode(field(InstanceAdminTags.ROLE_NAME), useUnmergedTree = true).performTextInput("Support")
        rule.onNodeWithTag(InstanceAdminTags.roleAction("READ_USER"), useUnmergedTree = true).performClick()
        rule.onNodeWithTag(InstanceAdminTags.roleGroup("Users")).performClick()
        rule.onNodeWithTag(SettingsTags.SAVE).assertIsEnabled().performClick()
        assertEquals(listOf("Support"), names)
        assertEquals(listOf("READ_USER" to true), toggles)
        assertEquals(listOf("Users"), groupToggles)
        assertEquals(1, saves)
    }

    @Test
    fun aDirtyRoleEditorHoldsBackAndFlagsTheBar() {
        var flags = 0
        var backs = 0
        show {
            InstanceRoleEditorScreen(
                InstanceRolesPage(
                    rows = Load.Ready(listOf(support)),
                    groups = groups,
                    editor = InstanceRoleEditor(
                        roleId = "r1",
                        name = "Support team",
                        originalName = "Support",
                        groups = groups,
                        grantable = groups.flatMap { it.actions }.toSet(),
                        flagged = true,
                    ),
                ),
                all,
                RoleActions(onFlag = { flags++ }),
                onBack = { backs++ },
            )
        }
        rule.onNodeWithText(SettingsText.CAREFUL).assertExists()
        rule.runOnUiThread { rule.activity.onBackPressedDispatcher.onBackPressed() }
        rule.waitForIdle()
        assertEquals(1, flags)
        assertEquals(0, backs)
    }

    @Test
    fun aDirtySettingsFormHoldsBackAndFlagsTheBar() {
        var flags = 0
        var backs = 0
        show {
            InstanceSettingsScreen(
                Load.Ready(InstanceSettingsForm(name = "Lumen Lab", canWrite = true, baseName = "Lumen", dirty = true, flagged = true)),
                all,
                SettingsActions(onFlag = { flags++ }),
                onBack = { backs++ },
            )
        }
        rule.onNodeWithText(SettingsText.CAREFUL).assertExists()
        rule.runOnUiThread { rule.activity.onBackPressedDispatcher.onBackPressed() }
        rule.waitForIdle()
        assertEquals(1, flags)
        assertEquals(0, backs)
    }

    @Test
    fun theRoleEditorIsReadOnlyWithoutTheWriteRight() {
        show {
            InstanceRoleEditorScreen(
                InstanceRolesPage(
                    rows = Load.Ready(listOf(support)),
                    groups = groups,
                    editor = InstanceRoleEditor(
                        roleId = "r1",
                        name = "Support",
                        originalName = "Support",
                        groups = groups,
                    ),
                ),
                all.copy(rolesWrite = false),
                RoleActions(),
                onBack = {},
            )
        }
        rule.onNodeWithTag(SettingsTags.SAVE).assertDoesNotExist()
        rule.onAllNodesWithText(InstanceAdminText.joinPermission(InstanceAdminText.PERM_UPDATE_SETTINGS))[0].assertExists()
    }

    @Test
    fun aRoleWithPermissionsTheUserLacksIsReadOnlyWithWhy() {
        show {
            InstanceRoleEditorScreen(
                InstanceRolesPage(
                    rows = Load.Ready(listOf(support.copy(editable = false))),
                    groups = groups,
                    editor = InstanceRoleEditor(
                        roleId = "r1",
                        editable = false,
                        name = "Support",
                        originalName = "Support",
                        actions = setOf("READ_USER"),
                        originalActions = setOf("READ_USER"),
                        groups = groups,
                        grantable = groups.flatMap { it.actions }.toSet(),
                        touched = true,
                    ),
                ),
                all,
                RoleActions(),
                onBack = {},
            )
        }
        rule.onNodeWithText(InstanceAdminText.ROLE_NOT_EDITABLE).assertExists()
        rule.onNodeWithTag(SettingsTags.SAVE).assertDoesNotExist()
        rule.onNodeWithTag(InstanceAdminTags.roleGroup("Users")).assertIsNotEnabled()
    }

    @Test
    fun theRolePageTurnsDeleteOffWhileItsDeleteIsOnItsWay() {
        show {
            InstanceRoleEditorScreen(
                InstanceRolesPage(
                    rows = Load.Ready(listOf(support.copy(busy = true))),
                    groups = groups,
                    editor = InstanceRoleEditor(roleId = "r1", name = "Support", originalName = "Support", groups = groups),
                ),
                all,
                RoleActions(),
                onBack = {},
            )
        }
        rule.onNodeWithTag(InstanceAdminTags.ROLE_DELETE).performScrollTo().assertIsNotEnabled()
    }

    @Test
    fun aStorageRowShowsItsUseAndOpensItsChoices() {
        val quotas = mutableListOf<String>()
        val recalculated = mutableListOf<String>()
        val rows = listOf(
            StorageRowModel("u1", "ada", 5L * 1024 * 1024 * 1024, 10L * 1024 * 1024 * 1024, 50.0, 3),
        )
        var page by mutableStateOf(InstanceStoragePage(rows = Load.Ready(rows), total = 1))
        rule.setContent {
            SemaphoreTheme(STORY_THEMES.first().palette) {
                KitRoot {
                    InstanceStorageScreen(
                        page,
                        all,
                        StorageActions(
                            onActions = { page = page.copy(actionsFor = it) },
                            onCloseActions = { page = page.copy(actionsFor = null) },
                            onQuota = { quotas += it },
                            onRecalculate = { recalculated += it },
                        ),
                        onBack = {},
                    )
                }
            }
        }
        val line = "${InstanceAdminText.storageUsage("5 GB", "10 GB")} · ${InstanceAdminText.storagePercent(50.0)}"
        rule.onNodeWithText(line).assertExists()
        rule.onNodeWithTag(InstanceAdminTags.storageRow("u1")).performClick()
        rule.onNodeWithTag(InstanceAdminTags.storageMenu("u1")).assertExists()
        rule.onNodeWithTag(InstanceAdminTags.action("quota")).performClick()
        rule.onNodeWithTag(InstanceAdminTags.storageRow("u1")).performClick()
        rule.onNodeWithTag(InstanceAdminTags.action("recalculate")).performClick()
        assertEquals(listOf("u1"), quotas)
        assertEquals(listOf("u1"), recalculated)
        // Each choice closes the sheet again.
        rule.onAllNodesWithTag(InstanceAdminTags.storageMenu("u1")).assertCountEquals(0)
    }

    @Test
    fun aBusyStorageRowKeepsBothChoicesOff() {
        show {
            InstanceStorageScreen(
                InstanceStoragePage(
                    rows = Load.Ready(listOf(StorageRowModel("u1", "ada", 1, 10, 50.0, 1, busy = true))),
                    total = 1,
                    actionsFor = "u1",
                ),
                all,
                StorageActions(),
                onBack = {},
            )
        }
        rule.onNodeWithTag(InstanceAdminTags.action("quota")).assertIsNotEnabled()
        rule.onNodeWithTag(InstanceAdminTags.action("recalculate")).assertIsNotEnabled()
    }

    @Test
    fun theStorageFilterAsksForItsPercent() {
        val filters = mutableListOf<StorageFilter>()
        show {
            InstanceStorageScreen(
                InstanceStoragePage(rows = Load.Ready(emptyList())),
                all,
                StorageActions(onFilter = { filters += it }),
                onBack = {},
            )
        }
        rule.onNodeWithText(InstanceAdminText.STORAGE_OVER_90, useUnmergedTree = true).performClick()
        assertEquals(listOf(StorageFilter.Over90), filters)
    }

    @Test
    fun theStorageQuotaDialogChecksTheNumber() {
        var typed by mutableStateOf("10")
        var saves = 0
        rule.setContent {
            SemaphoreTheme(STORY_THEMES.first().palette) {
                KitRoot {
                    InstanceStorageScreen(
                        InstanceStoragePage(
                            rows = Load.Ready(listOf(StorageRowModel("u1", "ada", 1, 10, 50.0, 1))),
                            total = 1,
                            quotaFor = "u1",
                            quotaText = typed,
                        ),
                        all,
                        StorageActions(onQuotaText = { typed = it }, onQuotaSave = { saves++ }),
                        onBack = {},
                    )
                }
            }
        }
        rule.onNodeWithText(InstanceAdminText.storageQuotaFor("ada")).assertExists()
        rule.onNodeWithTag(InstanceAdminTags.STORAGE_QUOTA_SAVE).assertIsEnabled()
        rule.onNode(field(InstanceAdminTags.STORAGE_QUOTA_FIELD), useUnmergedTree = true).performTextInput("x")
        rule.onNodeWithTag(InstanceAdminTags.STORAGE_QUOTA_SAVE).assertIsNotEnabled()
    }

    @Test
    fun theStoragePageWithoutTheRightSaysWhichOneItNeeds() {
        show {
            InstanceStorageScreen(
                InstanceStoragePage(rows = Load.Ready(emptyList())),
                all.copy(storage = false),
                StorageActions(),
                onBack = {},
            )
        }
        rule.onNodeWithText(InstanceAdminText.joinPermission(InstanceAdminText.PERM_STORAGE)).assertExists()
    }

    @Test
    fun aUsersQuotaActionOpensItsDialogAndChecksTheNumber() {
        var asked: UserPanel? = null
        var typed by mutableStateOf("10")
        var confirmed = 0
        rule.setContent {
            SemaphoreTheme(STORY_THEMES.first().palette) {
                KitRoot {
                    InstanceUserScreen(
                        UserPageModel(user = Load.Ready(ada.copy(storageQuotaBytes = 10L * 1024 * 1024 * 1024)), panel = UserPanel.Quota, quota = typed),
                        all,
                        UserActions(onAsk = { asked = it }, onQuota = { typed = it }, onConfirm = { confirmed++ }),
                        onBack = {},
                    )
                }
            }
        }
        rule.onNodeWithTag(InstanceAdminTags.action("quota")).assertExists()
        rule.onNodeWithText(InstanceAdminText.storageQuotaFor("Ada Lovelace")).assertExists()
        rule.onNodeWithTag(InstanceAdminTags.STORAGE_QUOTA_SAVE).assertIsEnabled()
        rule.onNode(field(InstanceAdminTags.STORAGE_QUOTA_FIELD), useUnmergedTree = true).performTextInput("x")
        rule.onNodeWithTag(InstanceAdminTags.STORAGE_QUOTA_SAVE).assertIsNotEnabled()
        assertNull(asked)
        assertEquals(0, confirmed)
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
