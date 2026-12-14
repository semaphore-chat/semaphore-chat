// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import app.semaphorechat.android.screens.AttentionLevel
import app.semaphorechat.android.screens.AttentionRow
import app.semaphorechat.android.screens.AttentionTarget
import app.semaphorechat.android.screens.DashboardModel
import app.semaphorechat.android.screens.InfoLine
import app.semaphorechat.android.screens.InstanceAdminSection
import app.semaphorechat.android.screens.InstanceAdminText
import app.semaphorechat.android.screens.InstanceInviteRow
import app.semaphorechat.android.screens.InstanceInviteStatus
import app.semaphorechat.android.screens.InstanceInvitesPage
import app.semaphorechat.android.screens.InstanceRoleItem
import app.semaphorechat.android.screens.InstanceRolesModel
import app.semaphorechat.android.screens.InstanceRights
import app.semaphorechat.android.screens.InstanceSettingsForm
import app.semaphorechat.android.screens.InstanceUserRow
import app.semaphorechat.android.screens.InviteCommunityChoice
import app.semaphorechat.android.screens.InviteCreateModel
import app.semaphorechat.android.screens.InviteExpiryChoice
import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.RegistrationChoice
import app.semaphorechat.android.screens.SettingsField
import app.semaphorechat.android.screens.UserActions
import app.semaphorechat.android.screens.UserActionsModel
import app.semaphorechat.android.screens.UserPanel
import app.semaphorechat.android.screens.UsersQuery
import app.semaphorechat.android.screens.sections
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.advanceUntilIdle
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.semaphore.AdminUserQuery
import uniffi.semaphore.CoreException
import uniffi.semaphore.ViewKey

/** The instance admin store over a fake core: rights, each page, every action and its failure. */
@OptIn(ExperimentalCoroutinesApi::class)
class InstanceAdminStoreTest {
    private val now = 1_800_000_000_000L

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

    private val row = InstanceUserRow(
        id = "u1",
        username = "ada",
        displayName = "Ada Lovelace",
        email = "ada@example.com",
        isOwner = false,
        banned = false,
        storage = "1 GB of 10 GB",
        joined = "Joined Jan 1, 2026",
    )

    private inner class FakeBackend : InstanceAdminBackend {
        var rights: InstanceRights? = all
        var rightsReads = 0
        var dashboardReads = 0
        var dashboards: Load<DashboardModel> = Load.Ready(DashboardModel())
        var usersReads = 0
        val queries = mutableListOf<UsersQuery>()
        var users: Load<List<InstanceUserRow>> = Load.Ready(listOf(row))
        var more = false
        var moreReads = 0
        var user: Load<InstanceUserRow> = Load.Ready(row)
        var roles: Load<InstanceRolesModel> = Load.Ready(InstanceRolesModel())
        var invites: Load<List<InstanceInviteRow>> = Load.Ready(emptyList())
        var settings: Load<SettingsValues> = Load.Ready(SettingsValues("Lumen", "Light", RegistrationChoice.InviteOnly, "10", "25"))
        val bans = mutableListOf<String>()
        val unbans = mutableListOf<String>()
        val deletes = mutableListOf<String>()
        val owners = mutableListOf<Pair<String, Boolean>>()
        val passwords = mutableListOf<Pair<String, String>>()
        val assigned = mutableListOf<Pair<String, String>>()
        val unassigned = mutableListOf<Pair<String, String>>()
        var actionFails = false
        var actionGate: CompletableDeferred<Unit>? = null
        val drafts = mutableListOf<InviteDraftValues>()
        var createFails = false
        val deletedInvites = mutableListOf<String>()
        var deleteFails = false
        var patches = mutableListOf<SettingsPatchValues>()
        var saveFails = false

        private suspend fun action(gate: Boolean = true) {
            if (gate) actionGate?.await()
            if (actionFails) throw CoreException.Failed("FORBIDDEN (403): Missing permissions")
        }

        override fun rights(): InstanceRights? {
            rightsReads++
            return rights
        }

        override fun dashboard(rights: InstanceRights): Load<DashboardModel> {
            dashboardReads++
            return dashboards
        }

        override fun users(query: UsersQuery, rights: InstanceRights): UsersRead {
            usersReads++
            queries += query
            return UsersRead(users, more)
        }

        override suspend fun loadMoreUsers(query: UsersQuery) {
            moreReads++
            action(gate = false)
        }

        override fun user(userId: String) = user
        override fun userRoles(userId: String) = roles
        override suspend fun setUserOwner(userId: String, owner: Boolean) {
            action()
            owners += userId to owner
        }

        override suspend fun banUser(userId: String) {
            action()
            bans += userId
        }

        override suspend fun unbanUser(userId: String) {
            action()
            unbans += userId
        }

        override suspend fun resetUserPassword(userId: String, password: String) {
            action()
            passwords += userId to password
        }

        override suspend fun deleteUser(userId: String) {
            action()
            deletes += userId
        }

        override suspend fun assignInstanceRole(userId: String, roleId: String) {
            action()
            assigned += userId to roleId
        }

        override suspend fun unassignInstanceRole(userId: String, roleId: String) {
            action()
            unassigned += userId to roleId
        }

        override fun invites(rights: InstanceRights) = invites

        override suspend fun createInvite(draft: InviteDraftValues): String {
            action(gate = false)
            if (createFails) throw CoreException.Refused("FORBIDDEN", "That invite is not allowed")
            drafts += draft
            return "new"
        }

        override suspend fun deleteInvite(code: String) {
            action(gate = false)
            if (deleteFails) throw CoreException.Failed("Service Unavailable (503)")
            deletedInvites += code
        }

        override fun inviteLink(code: String) = "https://chat.example/#/join/$code"

        override fun communities() = listOf(InviteCommunityChoice("c1", "Lumen"), InviteCommunityChoice("c2", "Default"))

        override fun settings() = settings
        override suspend fun updateSettings(patch: SettingsPatchValues) {
            action(gate = false)
            if (saveFails) throw CoreException.Failed("Service Unavailable (503)")
            patches += patch
        }

        override fun now() = now
    }

    private fun InstanceRights.canSee(): List<InstanceAdminSection> = sections()

    @Test
    fun sectionsFollowTheRights() = runTest {
        val core = FakeBackend().apply { rights = InstanceRights(showAdmin = true, usersRead = true, invitesRead = true) }
        val store = InstanceAdminStore(core, this)
        store.read()
        assertEquals(listOf(InstanceAdminSection.Users, InstanceAdminSection.Invites), store.model.value.rights!!.canSee())
        core.rights = InstanceRights()
        store.refresh(setOf(ViewKey.InstancePermissions), requested = false)
        assertTrue(store.model.value.rights!!.canSee().isEmpty())
        core.rights = null
        store.refresh(emptySet(), requested = true)
        assertNull(store.model.value.rights)
    }

    @Test
    fun eachPageIsReadOnlyWithItsRightAndOnlyWhileShown() = runTest {
        val core = FakeBackend().apply { rights = InstanceRights(showAdmin = true) }
        val store = InstanceAdminStore(core, this)
        store.read()
        store.open(InstanceAdminSection.Dashboard)
        assertEquals(0, core.dashboardReads)
        store.open(InstanceAdminSection.Users)
        assertEquals(0, core.usersReads)
        core.rights = all
        store.refresh(setOf(ViewKey.InstancePermissions), requested = false)
        store.open(InstanceAdminSection.Dashboard)
        assertEquals(1, core.dashboardReads)
        store.refresh(setOf(ViewKey.AdminInvites), requested = false)
        assertEquals(1, core.dashboardReads)
        store.refresh(setOf(ViewKey.AdminDashboard), requested = false)
        assertEquals(2, core.dashboardReads)
        store.close(InstanceAdminSection.Dashboard)
        store.refresh(emptySet(), requested = true)
        assertEquals(2, core.dashboardReads)
    }

    @Test
    fun theUsersQueryGoesToCoreAndMoreAsksForTheNextPage() = runTest {
        val core = FakeBackend().apply { more = true }
        val store = InstanceAdminStore(core, this)
        store.read()
        store.open(InstanceAdminSection.Users)
        assertEquals(UsersQuery(), core.queries.last())
        assertEquals(Load.Ready(listOf(row)), store.model.value.users.rows)
        store.setStatus(app.semaphorechat.android.screens.UsersStatusFilter.Banned)
        assertEquals(true, core.queries.last().status.banned)
        store.setRole(app.semaphorechat.android.screens.UsersRoleFilter.Owner)
        assertEquals(true, core.queries.last().role.owners)
        store.setSearch("ada")
        assertEquals("ada", store.model.value.users.query.search)
        advanceTimeBy(300)
        runCurrent()
        assertEquals("ada", core.queries.last().search)
        store.loadMore()
        advanceUntilIdle()
        assertEquals(1, core.moreReads)
        core.more = false
        core.queries.clear()
        store.refresh(setOf(ViewKey.AdminUsers(AdminUserQuery("ada", true, true))), requested = false)
        assertEquals(1, core.queries.size)
    }

    @Test
    fun aRefusedUsersListSaysWhy() = runTest {
        val core = FakeBackend().apply { users = Load.Failed("The server didn't answer.") }
        val store = InstanceAdminStore(core, this)
        store.read()
        store.open(InstanceAdminSection.Users)
        assertEquals(Load.Failed("The server didn't answer."), store.model.value.users.rows)
    }

    @Test
    fun theUserPageReadsTheUserAndTheirRoles() = runTest {
        val core = FakeBackend().apply {
            roles = Load.Ready(
                InstanceRolesModel(
                    owner = false,
                    held = listOf(InstanceRoleItem("r1", "Admin", held = true)),
                    available = listOf(InstanceRoleItem("r2", "Helper", held = false)),
                ),
            )
        }
        val store = InstanceAdminStore(core, this)
        store.openUser("u1")
        val page = store.model.value
        assertEquals("u1", page.openUserId)
        assertEquals(row, (page.user.user as Load.Ready).value)
        val roles = (page.user.roles as Load.Ready).value
        assertEquals(listOf("r1"), roles.held.map { it.id })
        assertEquals(listOf("r2"), roles.available.map { it.id })
        store.closeUser()
        assertNull(store.model.value.openUserId)
    }


    @Test
    fun aBannedUserIsUnbannedWithNoQuestion() = runTest {
        val banned = row.copy(banned = true)
        val core = FakeBackend().apply { user = Load.Ready(banned) }
        val store = InstanceAdminStore(core, this)
        store.openUser("u1")
        // The Unban row is wired straight to the store's unban: no dialog, no confirm.
        val actions = UserActions(onUnban = store::unban)
        actions.onUnban()
        advanceUntilIdle()
        assertEquals(listOf("u1"), core.unbans)
        assertTrue(core.bans.isEmpty())
        assertTrue(store.model.value.user.error == null)
    }

    @Test
    fun confirmingBanOnARowThatBecameBannedSendsNothing() = runTest {
        val core = FakeBackend()
        val store = InstanceAdminStore(core, this)
        store.openUser("u1")
        store.askPanel(UserPanel.Ban)
        // Another admin banned them while this dialog was open.
        core.user = Load.Ready(row.copy(banned = true))
        store.retry()
        store.confirm()
        advanceUntilIdle()
        assertTrue(core.bans.isEmpty())
        assertTrue(core.unbans.isEmpty())
        assertNull(store.model.value.user.panel)
    }

    @Test
    fun aBanAsksThenSendsAndAFailureStaysInItsDialog() = runTest {
        val core = FakeBackend().apply { actionFails = true }
        val store = InstanceAdminStore(core, this)
        store.openUser("u1")
        store.askPanel(UserPanel.Ban)
        assertEquals(UserPanel.Ban, store.model.value.user.panel)
        store.confirm()
        advanceUntilIdle()
        assertEquals(UserPanel.Ban, store.model.value.user.panel)
        assertTrue(store.model.value.user.error!!.contains("Missing permissions"))
        assertTrue(core.bans.isEmpty())
        core.actionFails = false
        store.confirm()
        advanceUntilIdle()
        assertEquals(listOf("u1"), core.bans)
        assertNull(store.model.value.user.panel)
    }

    @Test
    fun aDeleteClosesThePageOnceTheServerHasIt() = runTest {
        val core = FakeBackend()
        val store = InstanceAdminStore(core, this)
        store.openUser("u1")
        store.askPanel(UserPanel.Delete)
        store.confirm()
        advanceUntilIdle()
        assertEquals(listOf("u1"), core.deletes)
        assertNull(store.model.value.openUserId)
        assertEquals("u1", store.model.value.deletedUserId)
    }

    @Test
    fun ownerAndPasswordChangesGoThroughTheirDialogs() = runTest {
        val core = FakeBackend()
        val store = InstanceAdminStore(core, this)
        store.openUser("u1")
        store.askPanel(UserPanel.Owner)
        store.confirm()
        advanceUntilIdle()
        assertEquals(listOf("u1" to true), core.owners)
        store.askPanel(UserPanel.ResetPassword)
        store.setPassword("short")
        store.confirm()
        advanceUntilIdle()
        assertTrue(core.passwords.isEmpty())
        store.setPassword("a-long-password")
        store.confirm()
        advanceUntilIdle()
        assertEquals(listOf("u1" to "a-long-password"), core.passwords)
        assertEquals(InstanceAdminText.PASSWORD_RESET, store.model.value.user.notice)
        // The sent password isn't kept in the page's state.
        assertEquals("", store.model.value.user.password)
    }

    @Test
    fun instanceRolesAreGivenAndTakenOneAtATime() = runTest {
        val core = FakeBackend().apply {
            roles = Load.Ready(InstanceRolesModel(available = listOf(InstanceRoleItem("r1", "Admin", held = false))))
        }
        val store = InstanceAdminStore(core, this)
        store.openUser("u1")
        store.toggleRole("r1", held = false)
        advanceUntilIdle()
        assertEquals(listOf("u1" to "r1"), core.assigned)
        val available = (store.model.value.user.roles as Load.Ready).value.available.single { it.id == "r1" }
        assertTrue(!available.busy)
        assertNull(available.error)
        core.roles = Load.Ready(InstanceRolesModel(held = listOf(InstanceRoleItem("r1", "Admin", held = true))))
        store.toggleRole("r1", held = true)
        advanceUntilIdle()
        assertEquals(listOf("u1" to "r1"), core.unassigned)
    }

    @Test
    fun aRefusedRoleStaysOnItsRow() = runTest {
        val core = FakeBackend().apply {
            actionFails = true
            roles = Load.Ready(InstanceRolesModel(available = listOf(InstanceRoleItem("r1", "Admin", held = false))))
        }
        val store = InstanceAdminStore(core, this)
        store.openUser("u1")
        store.toggleRole("r1", held = false)
        advanceUntilIdle()
        core.roles = Load.Ready(InstanceRolesModel(available = listOf(InstanceRoleItem("r1", "Admin", held = false))))
        val available = (store.model.value.user.roles as Load.Ready).value.available.single { it.id == "r1" }
        // The re-read after the failure keeps the refusal on its row.
        assertTrue(available.error != null)
    }

    @Test
    fun anInviteIsMadeForThePickedCommunitiesWithTheChosenExpiry() = runTest {
        val core = FakeBackend()
        val store = InstanceAdminStore(core, this)
        store.read()
        store.open(InstanceAdminSection.Invites)
        store.openCreate()
        val create = store.model.value.invites.create!!
        assertEquals(setOf("c2"), create.picked)
        store.toggleCommunity("c1", true)
        store.setCreateMaxUses("5")
        store.setCreateExpiry(InviteExpiryChoice.Day)
        store.submitCreate()
        advanceUntilIdle()
        assertEquals(listOf(InviteDraftValues(listOf("c1", "c2"), 5, now + 24 * 60 * 60 * 1000L)), core.drafts)
        assertNull(store.model.value.invites.create)
    }

    @Test
    fun aRefusedInviteStaysInTheDialogWithWhy() = runTest {
        val core = FakeBackend().apply { createFails = true }
        val store = InstanceAdminStore(core, this)
        store.read()
        store.open(InstanceAdminSection.Invites)
        store.openCreate()
        store.submitCreate()
        advanceUntilIdle()
        val create = store.model.value.invites.create!!
        assertTrue(create.error!!.contains("not allowed"))
        assertTrue(!create.busy)
    }

    @Test
    fun anInviteDeleteAsksAndReportsARefusal() = runTest {
        val core = FakeBackend().apply { deleteFails = true }
        val store = InstanceAdminStore(core, this)
        store.read()
        store.open(InstanceAdminSection.Invites)
        store.askDelete("abc")
        store.confirmDelete()
        advanceUntilIdle()
        assertEquals("abc", store.model.value.invites.confirmDelete)
        assertTrue(store.model.value.invites.error != null)
        core.deleteFails = false
        store.confirmDelete()
        advanceUntilIdle()
        assertEquals(listOf("abc"), core.deletedInvites)
        assertNull(store.model.value.invites.confirmDelete)
    }

    @Test
    fun copyingAnInviteIsMarkedUntilAnotherIsCopied() = runTest {
        val store = InstanceAdminStore(FakeBackend(), this)
        store.markCopied("abc")
        assertEquals("abc", store.model.value.invites.copied)
        store.markCopied("def")
        assertEquals("def", store.model.value.invites.copied)
    }

    @Test
    fun theSettingsFormFollowsTheServerAndSavesOnlyWhatChanged() = runTest {
        val core = FakeBackend()
        val store = InstanceAdminStore(core, this)
        store.read()
        store.open(InstanceAdminSection.Settings)
        val form = (store.model.value.settings as Load.Ready).value
        assertEquals("Lumen", form.name)
        assertTrue(!form.dirty)
        store.changeField(SettingsField.Name, "Lumen Lab")
        assertTrue((store.model.value.settings as Load.Ready).value.dirty)
        store.saveSettings()
        advanceUntilIdle()
        assertEquals(listOf(SettingsPatchValues(name = "Lumen Lab")), core.patches)
        val saved = (store.model.value.settings as Load.Ready).value
        assertTrue(!saved.dirty)
        assertTrue(saved.saved)
    }

    @Test
    fun aBadFieldStopsTheSaveAndSaysWhy() = runTest {
        val core = FakeBackend()
        val store = InstanceAdminStore(core, this)
        store.read()
        store.open(InstanceAdminSection.Settings)
        store.changeField(SettingsField.Quota, "0")
        val form = (store.model.value.settings as Load.Ready).value
        assertEquals("Quota must be at least 1 GB", form.errors[SettingsField.Quota])
        store.saveSettings()
        advanceUntilIdle()
        assertTrue(core.patches.isEmpty())
    }

    @Test
    fun aRefusedSaveStaysOnTheForm() = runTest {
        val core = FakeBackend().apply { saveFails = true }
        val store = InstanceAdminStore(core, this)
        store.read()
        store.open(InstanceAdminSection.Settings)
        store.changeField(SettingsField.Description, "Brighter")
        store.saveSettings()
        advanceUntilIdle()
        val form = (store.model.value.settings as Load.Ready).value
        assertTrue(form.saveError != null)
        assertTrue(form.saving.not())
        assertTrue(form.dirty)
    }

    @Test
    fun theSettingsAreNotSavedWithoutTheWriteRight() = runTest {
        val core = FakeBackend().apply { rights = all.copy(settingsWrite = false) }
        val store = InstanceAdminStore(core, this)
        store.read()
        store.open(InstanceAdminSection.Settings)
        store.changeField(SettingsField.Name, "Nope")
        store.saveSettings()
        advanceUntilIdle()
        assertTrue(core.patches.isEmpty())
    }

    @Test
    fun anAttentionItemCarriesItsTargetAndLock() = runTest {
        val attention = AttentionRow(
            level = AttentionLevel.Warning,
            title = "Disk almost full",
            detail = "5% left",
            action = "View storage",
            target = AttentionTarget.Page(InstanceAdminSection.Settings),
            enabled = true,
        )
        val core = FakeBackend().apply { dashboards = Load.Ready(DashboardModel(attention = listOf(attention))) }
        val store = InstanceAdminStore(core, this)
        store.read()
        store.open(InstanceAdminSection.Dashboard)
        val model = (store.model.value.dashboard as Load.Ready).value
        assertEquals(attention, model.attention.single())
    }

    @Test
    fun aSlowActionHoldsItsDialogAndItsButton() = runTest {
        val core = FakeBackend().apply { actionGate = CompletableDeferred() }
        val store = InstanceAdminStore(core, this)
        store.openUser("u1")
        store.askPanel(UserPanel.Ban)
        store.confirm()
        runCurrent()
        assertTrue(store.model.value.user.busy)
        core.actionGate!!.complete(Unit)
        advanceUntilIdle()
        assertTrue(!store.model.value.user.busy)
        assertEquals(1, core.bans.size)
    }

    @Test
    fun everyUserActionReportsARefusalAndStaysOpen() = runTest {
        val core = FakeBackend().apply { actionFails = true }
        val store = InstanceAdminStore(core, this)
        // Unban.
        core.user = Load.Ready(row.copy(banned = true))
        store.openUser("u1")
        store.unban()
        advanceUntilIdle()
        assertTrue(store.model.value.user.error != null)
        // Owner.
        core.user = Load.Ready(row)
        store.openUser("u1")
        store.askPanel(UserPanel.Owner)
        store.confirm()
        advanceUntilIdle()
        assertEquals(UserPanel.Owner, store.model.value.user.panel)
        assertTrue(store.model.value.user.error != null)
        // Reset password.
        store.askPanel(UserPanel.ResetPassword)
        store.setPassword("a-long-password")
        store.confirm()
        advanceUntilIdle()
        assertEquals(UserPanel.ResetPassword, store.model.value.user.panel)
        assertTrue(store.model.value.user.error != null)
        // Delete.
        store.askPanel(UserPanel.Delete)
        store.confirm()
        advanceUntilIdle()
        assertEquals("u1", store.model.value.openUserId)
        assertEquals(UserPanel.Delete, store.model.value.user.panel)
        assertTrue(store.model.value.user.error != null)
    }

    @Test
    fun aFailedNextPageKeepsTheListAndLetsItBeAskedAgain() = runTest {
        val core = FakeBackend().apply { more = true; actionFails = true }
        val store = InstanceAdminStore(core, this)
        store.read()
        store.open(InstanceAdminSection.Users)
        store.loadMore()
        advanceUntilIdle()
        assertTrue(!store.model.value.users.loadingMore)
        assertEquals(Load.Ready(listOf(row)), store.model.value.users.rows)
        assertTrue(store.model.value.users.more)
        assertTrue(store.model.value.users.moreError!!.contains("Missing permissions"))
        core.actionFails = false
        store.loadMore()
        assertNull(store.model.value.users.moreError)
        advanceUntilIdle()
        assertEquals(2, core.moreReads)
        assertNull(store.model.value.users.moreError)
    }

    @Test
    fun aUserGoneWhileItsActionIsOnItsWayDropsTheResult() = runTest {
        val core = FakeBackend().apply { actionGate = CompletableDeferred() }
        val store = InstanceAdminStore(core, this)
        store.openUser("u1")
        store.askPanel(UserPanel.Ban)
        store.confirm()
        runCurrent()
        store.closeUser()
        core.actionGate!!.complete(Unit)
        advanceUntilIdle()
        assertNull(store.model.value.openUserId)
        assertTrue(store.model.value.user.error == null)
    }

    @Test
    fun anActionRunningWhenTheSameUserPageReopensKeepsItBusy() = runTest {
        val core = FakeBackend().apply { actionGate = CompletableDeferred() }
        val store = InstanceAdminStore(core, this)
        store.openUser("u1")
        store.askPanel(UserPanel.Ban)
        store.confirm()
        runCurrent()
        assertTrue(store.model.value.user.busy)
        // A rotation: the page closes and opens again while the request is still on its way.
        store.closeUser()
        store.openUser("u1")
        assertTrue(store.model.value.user.busy)
        core.actionGate!!.complete(Unit)
        advanceUntilIdle()
        assertTrue(!store.model.value.user.busy)
        assertEquals(1, core.bans.size)
    }

    @Test
    fun aRowWhoseActionCoreRefusesSendsNothing() = runTest {
        val blocked = row.copy(
            actions = UserActionsModel(ban = InstanceAdminText.TARGET_OWNER, roles = InstanceAdminText.RANK),
        )
        val core = FakeBackend().apply {
            user = Load.Ready(blocked)
            roles = Load.Ready(InstanceRolesModel(available = listOf(InstanceRoleItem("r1", "Admin", held = false))))
        }
        val store = InstanceAdminStore(core, this)
        store.openUser("u1")
        store.askPanel(UserPanel.Ban)
        store.confirm()
        store.toggleRole("r1", held = false)
        advanceUntilIdle()
        assertTrue(core.bans.isEmpty())
        assertTrue(core.assigned.isEmpty())
        assertEquals(UserPanel.Ban, store.model.value.user.panel)
    }

    @Test
    fun resettingForgetsTheRightsThePagesAndTheDraft() = runTest {
        val core = FakeBackend()
        val store = InstanceAdminStore(core, this)
        store.read()
        store.open(InstanceAdminSection.Settings)
        store.changeField(SettingsField.Name, "Lumen Lab")
        store.openUser("u1")
        store.askPanel(UserPanel.Ban)
        store.setSearch("ada")
        store.reset()
        assertEquals(InstanceAdminState(), store.model.value)
        // The next session reads the server's values again, not the last account's draft or base.
        store.read()
        store.open(InstanceAdminSection.Settings)
        val form = (store.model.value.settings as Load.Ready).value
        assertEquals("Lumen", form.name)
        assertTrue(!form.dirty)
    }
}
