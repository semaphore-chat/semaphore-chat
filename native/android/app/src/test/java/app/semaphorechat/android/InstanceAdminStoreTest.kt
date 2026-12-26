// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import app.semaphorechat.android.screens.RemoveLinkModel
import app.semaphorechat.android.screens.InstanceSignInModel
import app.semaphorechat.android.screens.CodeSwitchModel
import app.semaphorechat.android.screens.AttentionLevel
import app.semaphorechat.android.screens.AttentionRow
import app.semaphorechat.android.screens.AttentionTarget
import app.semaphorechat.android.screens.DashboardModel
import app.semaphorechat.android.screens.InfoLine
import app.semaphorechat.android.screens.InstanceAdminSection
import app.semaphorechat.android.screens.InstanceAdminText
import app.semaphorechat.android.screens.InstanceCommunitiesPage
import app.semaphorechat.android.screens.InstanceCommunityDetail
import app.semaphorechat.android.screens.InstanceCommunityRow
import app.semaphorechat.android.screens.InstanceInviteRow
import app.semaphorechat.android.screens.InstanceInviteStatus
import app.semaphorechat.android.screens.InstanceInvitesPage
import app.semaphorechat.android.screens.InstanceRoleItem
import app.semaphorechat.android.screens.InstanceRoleRow
import app.semaphorechat.android.screens.InstanceRolesModel
import app.semaphorechat.android.screens.InstanceRights
import app.semaphorechat.android.screens.InstanceStoragePage
import app.semaphorechat.android.screens.InstanceSettingsForm
import app.semaphorechat.android.screens.InstanceUserRow
import app.semaphorechat.android.screens.InviteCommunitiesState
import app.semaphorechat.android.screens.InviteCommunityChoice
import app.semaphorechat.android.screens.InviteCreateModel
import app.semaphorechat.android.screens.InviteExpiryChoice
import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.PermissionGroup
import app.semaphorechat.android.screens.RegistrationChoice
import app.semaphorechat.android.screens.RoleDraftValues
import app.semaphorechat.android.screens.RoleText
import app.semaphorechat.android.screens.RoleUserRow
import app.semaphorechat.android.screens.SettingsField
import app.semaphorechat.android.screens.StorageFilter
import app.semaphorechat.android.screens.UserActions
import app.semaphorechat.android.screens.UserActionsModel
import app.semaphorechat.android.screens.UserPanel
import app.semaphorechat.android.screens.ChatFormat
import app.semaphorechat.android.screens.UsersQuery
import app.semaphorechat.android.screens.UsersStatusFilter
import app.semaphorechat.android.screens.sections
import java.time.ZoneId
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger
import java.util.concurrent.atomic.AtomicReference
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.advanceUntilIdle
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.semaphore.AdminUserActions
import uniffi.semaphore.AdminAction
import uniffi.semaphore.AdminActionKind
import uniffi.semaphore.AdminActionState
import uniffi.semaphore.AdminOp
import uniffi.semaphore.ErrorView
import uniffi.semaphore.SignInSettingsView
import uniffi.semaphore.signInWords
import uniffi.semaphore.AdminUserQuery
import uniffi.semaphore.AdminUserRow
import uniffi.semaphore.CoreException
import uniffi.semaphore.LoadState
import uniffi.semaphore.UserView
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
        storage = true,
        communitiesRead = true,
        communitiesDelete = true,
        rolesRead = true,
        rolesWrite = true,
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

    private val community = InstanceCommunityRow(
        id = "c1",
        name = "Lumen",
        description = "A studio",
        avatarFileId = null,
        memberCount = 12,
        channelCount = 4,
        created = "Jan 1, 2026",
    )

    private val groups = listOf(
        PermissionGroup("Instance", listOf("READ_INSTANCE_SETTINGS", "UPDATE_INSTANCE_SETTINGS")),
        PermissionGroup("Users", listOf("READ_USER")),
    )

    private val role = InstanceRoleRow(
        id = "r1",
        name = "Support",
        actions = listOf("READ_USER"),
        isDefault = false,
        editable = true,
        deletable = true,
    )

    private enum class HeldRead { Dashboard, Communities, Storage, Invites, Roles }

    private inner class FakeBackend : InstanceAdminBackend {
        var heldRead: HeldRead? = null
        var codeSignInFails = false
        private val heldCalls = AtomicInteger(0)
        val firstHeld = CountDownLatch(1)
        val releaseHeld = CountDownLatch(1)
        val secondHeld = CountDownLatch(1)

        private fun <T> heldIf(kind: HeldRead, loading: T, ready: T): T {
            if (heldRead != kind) return ready
            return when (heldCalls.incrementAndGet()) {
                1 -> {
                    firstHeld.countDown()
                    if (!releaseHeld.await(HOLD_RELEASE_SECONDS, TimeUnit.SECONDS)) {
                        throw AssertionError("$kind: the held read was never released")
                    }
                    loading
                }
                2 -> {
                    secondHeld.countDown()
                    ready
                }
                else -> ready
            }
        }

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
        var generated = "aB3x9Qk2Lm7Pw4Rt"
        var generateFails = false
        val assigned = mutableListOf<Pair<String, String>>()
        val unassigned = mutableListOf<Pair<String, String>>()
        var actionFails = false
        var actionGate: CompletableDeferred<Unit>? = null
        val drafts = mutableListOf<InviteDraftValues>()
        var inviteCommunities = listOf(InviteCommunityChoice("c1", "Lumen"), InviteCommunityChoice("c2", "Default"))
        var inviteCommunitiesState = InviteCommunitiesState.Ready
        var createFails = false
        var createGate: CompletableDeferred<Unit>? = null
        val deletedInvites = mutableListOf<String>()
        var deleteFails = false
        var patches = mutableListOf<SettingsPatchValues>()
        var saveFails = false
        var communityReads = 0
        var communitySearches = mutableListOf<String>()
        var communities: CommunitiesRead = CommunitiesRead(Load.Ready(listOf(community)), more = false)
        var moreCommunitiesReads = 0
        var communityDetailReads = 0
        var communityDetail: Load<InstanceCommunityDetail> = Load.Ready(InstanceCommunityDetail(community, 40))
        val forceDeletes = mutableListOf<String>()
        var forceDeleteFails = false
        var rolesReads = 0
        var instanceRoles: InstanceRolesRead = InstanceRolesRead(Load.Ready(listOf(role)), setOf("READ_INSTANCE_SETTINGS", "UPDATE_INSTANCE_SETTINGS", "READ_USER"), groups)
        val createdRoles = mutableListOf<RoleDraftValues>()
        val updatedRoles = mutableListOf<Pair<String, RoleDraftValues>>()
        val deletedRoles = mutableListOf<String>()
        var roleWriteFails = false
        /** The server's answer to a role update: it kept another admin's changes. */
        var roleMerged = false
        var roleUsersReads = 0
        var roleUsers: Load<List<RoleUserRow>> = Load.Ready(listOf(RoleUserRow("u1", "Ada Lovelace")))
        var storageReads = 0
        val storagePercents = mutableListOf<Int>()
        var storage: StorageRead = StorageRead(
            Load.Ready(
                listOf(
                    app.semaphorechat.android.screens.StorageRowModel(
                        userId = "u1",
                        username = "ada",
                        usedBytes = 5L * 1024 * 1024 * 1024,
                        quotaBytes = 10L * 1024 * 1024 * 1024,
                        percent = 50.0,
                        fileCount = 3,
                    ),
                ),
            ),
            total = 1,
            more = false,
        )
        var moreStorageReads = 0
        val quotas = mutableListOf<Pair<String, Long>>()
        var quotaFails = false
        val recalculated = mutableListOf<String>()
        var recalcFails = false

        private suspend fun action(gate: Boolean = true) {
            if (gate) actionGate?.await()
            if (actionFails) throw CoreException.Server("FORBIDDEN", 403u, "Missing permissions", false, null)
        }

        override fun rights(): InstanceRights? {
            rightsReads++
            return rights
        }

        override fun dashboard(rights: InstanceRights): Load<DashboardModel> {
            dashboardReads++
            return heldIf(HeldRead.Dashboard, Load.Loading, dashboards)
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

        override fun generatePassword(): String {
            if (generateFails) throw CoreException.Failed("no random source")
            return generated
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

        override fun invites(rights: InstanceRights): Load<List<InstanceInviteRow>> = heldIf(HeldRead.Invites, Load.Loading, invites)

        override suspend fun createInvite(draft: InviteDraftValues): String {
            createGate?.await()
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

        override fun communities() = InviteCommunitiesRead(inviteCommunities, inviteCommunitiesState)

        override fun adminCommunities(search: String): CommunitiesRead {
            communityReads++
            communitySearches += search
            return heldIf(HeldRead.Communities, communities.copy(rows = Load.Loading), communities)
        }

        override suspend fun loadMoreCommunities(search: String) {
            moreCommunitiesReads++
            action(gate = false)
        }

        override fun community(communityId: String): Load<InstanceCommunityDetail> {
            communityDetailReads++
            return communityDetail
        }

        override suspend fun forceDeleteCommunity(communityId: String) {
            action()
            if (forceDeleteFails) throw CoreException.Refused("FORBIDDEN", "That community is not yours")
            forceDeletes += communityId
        }

        override fun instanceRoles(): InstanceRolesRead {
            rolesReads++
            return heldIf(HeldRead.Roles, instanceRoles.copy(rows = Load.Loading), instanceRoles)
        }

        override suspend fun createInstanceRole(draft: RoleDraftValues) {
            action()
            if (roleWriteFails) throw CoreException.Failed("Service Unavailable (503)")
            createdRoles += draft
        }

        override suspend fun updateInstanceRole(roleId: String, draft: RoleDraftValues): Boolean {
            action()
            if (roleWriteFails) throw CoreException.Failed("Service Unavailable (503)")
            updatedRoles += roleId to draft
            return roleMerged
        }

        override suspend fun deleteInstanceRole(roleId: String) {
            action()
            if (roleWriteFails) throw CoreException.Failed("Service Unavailable (503)")
            deletedRoles += roleId
        }

        override fun roleUsers(roleId: String): Load<List<RoleUserRow>> {
            roleUsersReads++
            return roleUsers
        }

        override fun storage(minPercent: Int): StorageRead {
            storageReads++
            storagePercents += minPercent
            return heldIf(HeldRead.Storage, StorageRead(Load.Loading, total = 0, more = false), storage)
        }

        override suspend fun loadMoreStorage(minPercent: Int) {
            moreStorageReads++
            action(gate = false)
        }

        override suspend fun setUserQuota(userId: String, quotaBytes: Long) {
            action()
            if (quotaFails) throw CoreException.Refused("FORBIDDEN", "Quota is too small")
            quotas += userId to quotaBytes
        }

        override suspend fun recalculateStorage(userId: String) {
            action()
            if (recalcFails) throw CoreException.Failed("Service Unavailable (503)")
            recalculated += userId
        }

        override fun settings() = settings
        var signInReads = 0
        var signIn = InstanceSignInModel("Caption", "Change", "https://c.example/#/admin/sign-in", "Failed", Load.Loading)
        val removedLinks = mutableListOf<String>()
        val codeSignIns = java.util.concurrent.CopyOnWriteArrayList<Boolean>()

        override suspend fun setCodeSignIn(on: Boolean) {
            codeSignIns += on
            if (codeSignInFails) throw CoreException.Refused("FORBIDDEN", "Not yours to change")
            signIn = signIn.copy(codeSwitch = signIn.codeSwitch?.copy(on = on))
        }

        override fun signInSettings(): InstanceSignInModel {
            signInReads++
            return signIn
        }
        override suspend fun removeProviderLink(userId: String) {
            action()
            removedLinks += userId
        }
        override suspend fun updateSettings(patch: SettingsPatchValues) {
            action(gate = false)
            if (saveFails) throw CoreException.Failed("Service Unavailable (503)")
            patches += patch
        }

        override fun now() = now
    }

    private fun InstanceRights.canSee(): List<InstanceAdminSection> = sections()

    /**
     * Holds a read's Loading snapshot until a second read is started. Without a read lock the
     * second read enters core and stores Ready first, then the stale Loading overwrites it; with
     * the read lock the second waits, so releasing the first lets both end on Ready.
     */
    private fun TestScope.aLateReadDoesNotOverwriteANewerOne(
        name: String,
        section: InstanceAdminSection,
        held: HeldRead,
        snapshot: (InstanceAdminStore) -> Load<*>,
    ) {
        val core = FakeBackend()
        val store = InstanceAdminStore(core, this)
        store.read()
        store.open(section)
        core.heldRead = held
        val firstFailure = AtomicReference<Throwable?>()
        val secondFailure = AtomicReference<Throwable?>()
        val first = Thread({
            try {
                store.refresh(emptySet(), requested = true)
            } catch (failure: Throwable) {
                firstFailure.set(failure)
            }
        }, "$name-first-read")
        val second = Thread({
            try {
                // Not through refresh(), which holds the lock itself: the page's own read must take it.
                store.retry()
            } catch (failure: Throwable) {
                secondFailure.set(failure)
            }
        }, "$name-second-read")
        try {
            first.start()
            assertTrue(
                "$name: the first read never took its Loading snapshot",
                core.firstHeld.await(HOLD_RELEASE_SECONDS, TimeUnit.SECONDS),
            )
            second.start()
            // Without the read lock the second read enters core while the first is held: wait for
            // it to store Ready before releasing the first, so the stale Loading lands last. With
            // the read lock it cannot enter yet, so release the first after the bounded wait.
            if (core.secondHeld.await(SECOND_READ_WAIT_MS, TimeUnit.MILLISECONDS)) {
                second.join(HOLD_RELEASE_SECONDS * 1000)
                assertFalse("$name: the second read did not finish", second.isAlive)
            }
        } finally {
            core.releaseHeld.countDown()
        }
        first.join(HOLD_RELEASE_SECONDS * 1000)
        assertFalse("$name: the first read did not finish", first.isAlive)
        second.join(HOLD_RELEASE_SECONDS * 1000)
        assertFalse("$name: the second read did not finish", second.isAlive)
        firstFailure.get()?.let { throw AssertionError("$name: the first read failed", it) }
        secondFailure.get()?.let { throw AssertionError("$name: the second read failed", it) }
        assertTrue("$name: the older Loading snapshot overwrote the newer Ready one", snapshot(store) is Load.Ready)
    }

    @Test
    fun aLateDashboardReadDoesNotOverwriteANewerOne() = runTest {
        aLateReadDoesNotOverwriteANewerOne("dashboard", InstanceAdminSection.Dashboard, HeldRead.Dashboard) {
            it.model.value.dashboard
        }
    }

    @Test
    fun aLateCommunitiesReadDoesNotOverwriteANewerOne() = runTest {
        aLateReadDoesNotOverwriteANewerOne("communities", InstanceAdminSection.Communities, HeldRead.Communities) {
            it.model.value.communities.rows
        }
    }

    @Test
    fun aLateStorageReadDoesNotOverwriteANewerOne() = runTest {
        aLateReadDoesNotOverwriteANewerOne("storage", InstanceAdminSection.Storage, HeldRead.Storage) {
            it.model.value.storage.rows
        }
    }

    @Test
    fun aLateInvitesReadDoesNotOverwriteANewerOne() = runTest {
        aLateReadDoesNotOverwriteANewerOne("invites", InstanceAdminSection.Invites, HeldRead.Invites) {
            it.model.value.invites.invites
        }
    }

    @Test
    fun aLateRolesReadDoesNotOverwriteANewerOne() = runTest {
        aLateReadDoesNotOverwriteANewerOne("roles", InstanceAdminSection.Roles, HeldRead.Roles) {
            it.model.value.roles.rows
        }
    }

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
    fun theSignInPageIsReadOnlyForAnOwnerAndAgainWhenCoreSaysSo() = runTest {
        val core = FakeBackend()
        val store = InstanceAdminStore(core, this)
        store.read()
        store.open(InstanceAdminSection.SignIn)
        assertEquals(0, core.signInReads)
        assertNull(store.model.value.signIn)

        core.rights = all.copy(signIn = true)
        store.refresh(setOf(ViewKey.InstancePermissions), requested = false)
        assertEquals(Load.Loading, store.model.value.signIn?.rows)
        core.signIn = core.signIn.copy(rows = Load.Ready(listOf(InfoLine("Issuer URL", "https://id.example"))))
        store.refresh(setOf(ViewKey.InstanceSettings), requested = false)
        assertEquals(core.signIn, store.model.value.signIn)
    }

    @Test
    fun theCodeSignInSwitchSendsOnlyAChangeAndOnlyWhereThereIsOne() = runTest {
        val core = FakeBackend()
        core.rights = all.copy(signIn = true)
        val store = InstanceAdminStore(core, this)
        store.read()
        store.open(InstanceAdminSection.SignIn)
        store.setCodeSignIn(false)
        testScheduler.runCurrent()
        assertEquals("a server without the feature", emptyList<Boolean>(), core.codeSignIns.toList())

        core.signIn = core.signIn.copy(codeSwitch = CodeSwitchModel("Sign in with a code", "Hint", on = true))
        store.refresh(setOf(ViewKey.InstanceSettings), requested = false)
        store.setCodeSignIn(true)
        store.setCodeSignIn(false)
        testScheduler.runCurrent()
        assertEquals(listOf(false), core.codeSignIns.toList())
        assertEquals(false, store.model.value.signIn?.codeSwitch?.on)
    }

    @Test
    fun aRefusedSwitchSaysSoUntilThePageIsLeft() = runTest {
        val core = FakeBackend()
        core.rights = all.copy(signIn = true)
        core.signIn = core.signIn.copy(codeSwitch = CodeSwitchModel("Sign in with a code", "Hint", on = true))
        core.codeSignInFails = true
        val store = InstanceAdminStore(core, this)
        store.read()
        store.open(InstanceAdminSection.SignIn)
        store.setCodeSignIn(false)
        testScheduler.runCurrent()
        val switch = { store.model.value.signIn!!.codeSwitch!! }
        assertEquals("Not yours to change", switch().error)
        assertEquals(true, switch().on)
        store.refresh(setOf(ViewKey.InstanceSettings), requested = false)
        assertEquals("kept over a read", "Not yours to change", switch().error)
        store.close(InstanceAdminSection.SignIn)
        store.open(InstanceAdminSection.SignIn)
        assertNull(switch().error)
    }

    /** Core keeps one failure for every instance-settings save: the switch shows only its own. */
    @Test
    fun aSaveThatFailedOnAnotherPageIsNotTheSwitchs() {
        val failed = AdminActionState(
            AdminAction(AdminActionKind.UPDATE_INSTANCE_SETTINGS, null),
            false,
            null,
            ErrorView("FORBIDDEN", "That name is taken", false, null),
        )
        val view = SignInSettingsView(
            LoadState.Ready,
            emptyList(),
            "https://x",
            true,
            AdminOp(false, null, null, null, listOf(failed), emptyList()),
        )
        assertNull(signInModel(view, signInWords()).codeSwitch!!.error)
    }

    @Test
    fun removingAProviderLinkAsksThenSendsAndSendsNothingOnceItIsGone() = runTest {
        val linked = row.copy(removeLink = RemoveLinkModel("Remove provider link", "Remove?", "Signs out.", "Remove link"))
        val core = FakeBackend().apply { user = Load.Ready(linked) }
        val store = InstanceAdminStore(core, this)
        store.openUser("u1")
        store.askPanel(UserPanel.RemoveLink)
        store.confirm()
        advanceUntilIdle()
        assertEquals(listOf("u1"), core.removedLinks)
        assertNull(store.model.value.user.panel)

        store.askPanel(UserPanel.RemoveLink)
        core.user = Load.Ready(row)
        store.retry()
        store.confirm()
        advanceUntilIdle()
        assertEquals(listOf("u1"), core.removedLinks)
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
    fun generatingAPasswordFillsAndShowsItAndClearingHidesIt() = runTest {
        val core = FakeBackend()
        val store = InstanceAdminStore(core, this)
        store.openUser("u1")
        store.askPanel(UserPanel.ResetPassword)
        store.generatePassword()
        assertEquals("aB3x9Qk2Lm7Pw4Rt", store.model.value.user.password)
        assertTrue(store.model.value.user.passwordVisible)
        store.setPasswordVisible(false)
        assertFalse(store.model.value.user.passwordVisible)
        store.generatePassword()
        store.cancelPanel()
        assertEquals("", store.model.value.user.password)
        assertFalse(store.model.value.user.passwordVisible)
        store.askPanel(UserPanel.ResetPassword)
        store.generatePassword()
        store.confirm()
        advanceUntilIdle()
        assertEquals(listOf("u1" to "aB3x9Qk2Lm7Pw4Rt"), core.passwords)
        assertEquals("", store.model.value.user.password)
        assertFalse(store.model.value.user.passwordVisible)
    }

    @Test
    fun aFailedGenerateSaysSoAndKeepsTheField() = runTest {
        val core = FakeBackend().apply { generateFails = true }
        val store = InstanceAdminStore(core, this)
        store.openUser("u1")
        store.askPanel(UserPanel.ResetPassword)
        store.setPassword("typed-password")
        store.setPasswordVisible(true)
        store.generatePassword()
        assertEquals(InstanceAdminText.GENERATE_FAILED, store.model.value.user.error)
        assertEquals("typed-password", store.model.value.user.password)
        assertTrue(store.model.value.user.passwordVisible)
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
    fun theBannedTileOpensUsersFilteredAndOtherOpensAreNot() = runTest {
        val core = FakeBackend()
        val store = InstanceAdminStore(core, this)
        store.read()
        store.open(InstanceAdminSection.Dashboard)
        store.openBannedUsers()
        assertEquals(InstanceAdminSection.Users, store.model.value.section)
        assertEquals(UsersQuery(status = UsersStatusFilter.Banned), store.model.value.users.query)
        assertEquals(UsersStatusFilter.Banned, core.queries.last().status)
        store.open(InstanceAdminSection.Dashboard)
        store.startUsers()
        store.open(InstanceAdminSection.Users)
        assertEquals(UsersQuery(), store.model.value.users.query)
        assertEquals(UsersQuery(), core.queries.last())
    }

    @Test
    fun usersTappedWhileOpenReadsAgainAfterTheReset() = runTest {
        val core = FakeBackend()
        val store = InstanceAdminStore(core, this)
        store.read()
        store.open(InstanceAdminSection.Users)
        store.setSearch("zed")
        advanceUntilIdle()
        assertEquals("zed", core.queries.last().search)
        store.startUsers()
        assertEquals(UsersQuery(), store.model.value.users.query)
        assertEquals("the list was read again for the empty search", UsersQuery(), core.queries.last())
    }

    @Test
    fun theBannedTileFromTheDashboardReadsTheFilteredList() = runTest {
        val core = FakeBackend()
        val store = InstanceAdminStore(core, this)
        store.read()
        store.open(InstanceAdminSection.Dashboard)
        store.openBannedUsers()
        // The Users page opens after it and finds its section already open: no other read is needed.
        store.open(InstanceAdminSection.Users)
        store.close(InstanceAdminSection.Dashboard)
        assertEquals(UsersStatusFilter.Banned, core.queries.last().status)
        assertEquals(InstanceAdminSection.Users, store.model.value.section)
    }

    @Test
    fun aRoleEditorKnowsWhatIsUnsavedAndResetsToTheSavedRole() = runTest {
        val core = FakeBackend()
        val store = InstanceAdminStore(core, this)
        store.read()
        store.open(InstanceAdminSection.Roles)
        store.openRole(null, isNew = true)
        assertTrue("an untouched new role holds nothing", !store.model.value.roles.editor!!.hasUnsaved())
        store.setRoleName("Moderator")
        assertTrue(store.model.value.roles.editor!!.hasUnsaved())
        store.flagRole()
        assertTrue(store.model.value.roles.editor!!.flagged)
        store.setRoleName("Moderators")
        assertTrue("an edit takes the flag down", !store.model.value.roles.editor!!.flagged)
        store.resetRole()
        assertTrue(!store.model.value.roles.editor!!.hasUnsaved())
        store.openRole("r1", isNew = false)
        val saved = store.model.value.roles.editor!!
        assertTrue(!saved.hasUnsaved())
        store.setRoleName("Support team")
        assertTrue(store.model.value.roles.editor!!.hasUnsaved())
        store.resetRole()
        assertEquals(saved.name, store.model.value.roles.editor!!.name)
        assertTrue(!store.model.value.roles.editor!!.hasUnsaved())
    }

    @Test
    fun theSettingsFormFlagsAndResets() = runTest {
        val core = FakeBackend()
        val store = InstanceAdminStore(core, this)
        store.read()
        store.open(InstanceAdminSection.Settings)
        val saved = (store.model.value.settings as Load.Ready).value
        store.changeField(SettingsField.Name, saved.name + " Lab")
        store.flagSettings()
        assertTrue((store.model.value.settings as Load.Ready).value.flagged)
        store.changeField(SettingsField.Name, saved.name + " Labs")
        assertTrue("an edit takes the flag down", !(store.model.value.settings as Load.Ready).value.flagged)
        store.resetSettings()
        val reset = (store.model.value.settings as Load.Ready).value
        assertEquals(saved.name, reset.name)
        assertTrue(!reset.dirty)
    }

    @Test
    fun aRotationOrComingBackFromAUserKeepsTheFilters() = runTest {
        val core = FakeBackend()
        val store = InstanceAdminStore(core, this)
        store.read()
        store.openBannedUsers()
        // What the host does for a rotation: the page goes and comes back.
        store.close(InstanceAdminSection.Users)
        store.open(InstanceAdminSection.Users)
        assertEquals(UsersQuery(status = UsersStatusFilter.Banned), store.model.value.users.query)
        // And for a user's page opened from the list, then Back.
        store.close(InstanceAdminSection.Users)
        store.openUser("u1")
        store.closeUser()
        store.open(InstanceAdminSection.Users)
        assertEquals(UsersQuery(status = UsersStatusFilter.Banned), store.model.value.users.query)
        assertEquals(UsersStatusFilter.Banned, core.queries.last().status)
    }

    @Test
    fun lastSeenComesFromCoreAndIsAbsentWhenThereIsNoActivity() = runTest {
        val format = ChatFormat(ZoneId.of("UTC"), use24Hour = true) { 0L }
        val coreRow = AdminUserRow(
            user = UserView("u1", "ada", "Ada Lovelace", null),
            email = null,
            isOwner = false,
            banned = false,
            bannedAtMs = null,
            createdAtMs = 0L,
            lastSeenMs = 0L,
            storageUsedBytes = 0uL,
            storageQuotaBytes = 0uL,
            actions = AdminUserActions(null, null, null, null, null, null, null),
        )
        assertEquals("Last seen Jan 1, 1970", userRow(coreRow, format).lastSeen)
        assertNull(userRow(coreRow.copy(lastSeenMs = null), format).lastSeen)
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
    fun anInviteWithNoCommunityJoinsTheInstanceOnly() = runTest {
        val core = FakeBackend()
        val store = InstanceAdminStore(core, this)
        store.read()
        store.open(InstanceAdminSection.Invites)
        store.openCreate()
        store.toggleCommunity("c2", false)
        store.submitCreate()
        advanceUntilIdle()
        assertEquals(listOf(InviteDraftValues(emptyList(), null, null)), core.drafts)
        assertNull(store.model.value.invites.create)
    }

    @Test
    fun anInviteWithNoCommunitiesToPickJoinsTheInstanceOnly() = runTest {
        val core = FakeBackend().apply { inviteCommunities = emptyList() }
        val store = InstanceAdminStore(core, this)
        store.read()
        store.open(InstanceAdminSection.Invites)
        store.openCreate()
        assertTrue(store.model.value.invites.create!!.picked.isEmpty())
        store.submitCreate()
        advanceUntilIdle()
        assertEquals(listOf(InviteDraftValues(emptyList(), null, null)), core.drafts)
    }

    @Test
    fun whileTheCommunitiesLoadCreateWaitsAndTheListFillsInWithTheDefaultPicks() = runTest {
        val core = FakeBackend().apply {
            inviteCommunities = emptyList()
            inviteCommunitiesState = InviteCommunitiesState.Loading
        }
        val store = InstanceAdminStore(core, this)
        store.read()
        store.open(InstanceAdminSection.Invites)
        store.openCreate()
        assertTrue(store.model.value.invites.create!!.communitiesLoading)
        store.submitCreate()
        advanceUntilIdle()
        assertTrue("Create is off while they load", core.drafts.isEmpty())
        core.inviteCommunities = listOf(InviteCommunityChoice("c1", "Lumen"), InviteCommunityChoice("c2", "Default"))
        core.inviteCommunitiesState = InviteCommunitiesState.Ready
        store.refresh(setOf(ViewKey.Communities), false)
        val create = store.model.value.invites.create!!
        assertEquals(2, create.communities.size)
        assertEquals(setOf("c2"), create.picked)
        store.submitCreate()
        advanceUntilIdle()
        assertEquals(listOf(InviteDraftValues(listOf("c2"), null, null)), core.drafts)
    }

    @Test
    fun aListThatArrivesLateKeepsWhatTheAdminPicked() = runTest {
        val core = FakeBackend().apply {
            inviteCommunities = emptyList()
            inviteCommunitiesState = InviteCommunitiesState.Failed
        }
        val store = InstanceAdminStore(core, this)
        store.read()
        store.open(InstanceAdminSection.Invites)
        store.openCreate()
        assertEquals(InviteCommunitiesState.Failed, store.model.value.invites.create!!.communitiesState)
        store.toggleCommunity("c1", true)
        core.inviteCommunities = listOf(InviteCommunityChoice("c1", "Lumen"), InviteCommunityChoice("c2", "Default"))
        core.inviteCommunitiesState = InviteCommunitiesState.Ready
        store.refresh(setOf(ViewKey.Communities), false)
        assertEquals(setOf("c1"), store.model.value.invites.create!!.picked)
    }

    @Test
    fun communitiesThatFailedToLoadStillLetCreateWork() = runTest {
        val core = FakeBackend().apply {
            inviteCommunities = emptyList()
            inviteCommunitiesState = InviteCommunitiesState.Failed
        }
        val store = InstanceAdminStore(core, this)
        store.read()
        store.open(InstanceAdminSection.Invites)
        store.openCreate()
        store.submitCreate()
        advanceUntilIdle()
        assertEquals(listOf(InviteDraftValues(emptyList(), null, null)), core.drafts)
    }

    @Test
    fun aNewInviteCopiesItsLinkUntilConsumed() = runTest {
        val core = FakeBackend()
        val store = InstanceAdminStore(core, this)
        store.read()
        store.open(InstanceAdminSection.Invites)
        store.openCreate()
        store.submitCreate()
        advanceUntilIdle()
        assertEquals("new", store.model.value.invites.copied)
        assertEquals("https://chat.example/#/join/new", store.model.value.invites.createdLink)
        store.consumeCreatedLink()
        assertNull(store.model.value.invites.createdLink)
    }

    @Test
    fun anInviteCreatedAfterLeavingInvitesIsNotCopied() = runTest {
        val gate = CompletableDeferred<Unit>()
        val core = FakeBackend().apply { createGate = gate }
        val store = InstanceAdminStore(core, this)
        store.read()
        store.open(InstanceAdminSection.Invites)
        store.openCreate()
        store.submitCreate()
        runCurrent()
        store.close(InstanceAdminSection.Invites)
        gate.complete(Unit)
        advanceUntilIdle()
        assertNull(store.model.value.invites.createdLink)
        assertNull(store.model.value.invites.copied)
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
        assertNull(store.model.value.invites.createdLink)
        assertNull(store.model.value.invites.copied)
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
    fun communitiesSearchPageAndLoadMore() = runTest {
        val core = FakeBackend().apply {
            communities = CommunitiesRead(Load.Ready(listOf(community)), more = true)
        }
        val store = InstanceAdminStore(core, this)
        store.read()
        store.open(InstanceAdminSection.Communities)
        assertEquals(Load.Ready(listOf(community)), store.model.value.communities.rows)
        assertTrue(store.model.value.communities.more)
        store.setCommunitySearch("lum")
        advanceTimeBy(300)
        runCurrent()
        assertEquals("lum", core.communitySearches.last())
        store.loadMoreCommunities()
        advanceUntilIdle()
        assertEquals(1, core.moreCommunitiesReads)
    }

    @Test
    fun aFailedCommunitiesPageShowsWhyAndTheNextPageCanBeAskedAgain() = runTest {
        val core = FakeBackend().apply {
            communities = CommunitiesRead(Load.Failed("Offline"), more = true)
        }
        val store = InstanceAdminStore(core, this)
        store.read()
        store.open(InstanceAdminSection.Communities)
        assertEquals(Load.Failed("Offline"), store.model.value.communities.rows)
        core.communities = CommunitiesRead(Load.Ready(listOf(community)), more = true)
        core.actionFails = true
        store.loadMoreCommunities()
        advanceUntilIdle()
        assertTrue(store.model.value.communities.moreError!!.contains("Missing permissions"))
        core.actionFails = false
        store.loadMoreCommunities()
        advanceUntilIdle()
        assertNull(store.model.value.communities.moreError)
        assertEquals(2, core.moreCommunitiesReads)
    }

    @Test
    fun communitiesAreReadOnlyWithTheirRight() = runTest {
        val core = FakeBackend().apply { rights = all.copy(communitiesRead = false) }
        val store = InstanceAdminStore(core, this)
        store.read()
        store.open(InstanceAdminSection.Communities)
        assertEquals(0, core.communityReads)
    }

    @Test
    fun aCommunityPageReadsItAndForceDeleteNeedsTheTypedName() = runTest {
        val core = FakeBackend()
        val store = InstanceAdminStore(core, this)
        store.read()
        store.openCommunity("c1")
        assertEquals(Load.Ready(InstanceCommunityDetail(community, 40)), store.model.value.community)
        store.askDeleteCommunity("c1")
        store.setDeletePhrase("Wrong")
        store.confirmDeleteCommunity()
        advanceUntilIdle()
        assertTrue(core.forceDeletes.isEmpty())
        assertEquals("c1", store.model.value.confirmDeleteCommunity)
        store.setDeletePhrase("  Lumen ")
        store.confirmDeleteCommunity()
        advanceUntilIdle()
        assertEquals(listOf("c1"), core.forceDeletes)
        assertNull(store.model.value.openCommunityId)
        assertEquals("c1", store.model.value.deletedCommunityId)
    }

    @Test
    fun aRefusedForceDeleteStaysInTheConfirm() = runTest {
        val core = FakeBackend().apply { forceDeleteFails = true }
        val store = InstanceAdminStore(core, this)
        store.read()
        store.openCommunity("c1")
        store.askDeleteCommunity("c1")
        store.setDeletePhrase("Lumen")
        store.confirmDeleteCommunity()
        advanceUntilIdle()
        assertEquals("c1", store.model.value.confirmDeleteCommunity)
        assertTrue(store.model.value.communityError!!.contains("not yours"))
        assertTrue(!store.model.value.deletingCommunity)
    }

    @Test
    fun aForceDeleteOnItsWayKeepsItsCommunityPageBusyAcrossAReopen() = runTest {
        val core = FakeBackend().apply { actionGate = CompletableDeferred() }
        val store = InstanceAdminStore(core, this)
        store.read()
        store.openCommunity("c1")
        store.askDeleteCommunity("c1")
        store.setDeletePhrase("Lumen")
        store.confirmDeleteCommunity()
        runCurrent()
        assertTrue(store.model.value.deletingCommunity)
        store.closeCommunity()
        store.openCommunity("c1")
        assertTrue(store.model.value.deletingCommunity)
        core.actionGate!!.complete(Unit)
        advanceUntilIdle()
        assertTrue(!store.model.value.deletingCommunity)
    }

    @Test
    fun aRoleIsCreatedFromItsGroupedPermissions() = runTest {
        val core = FakeBackend()
        val store = InstanceAdminStore(core, this)
        store.read()
        store.open(InstanceAdminSection.Roles)
        store.openRole(null, isNew = true)
        store.setRoleName(" Moderator ")
        store.toggleRoleAction("READ_USER", true)
        store.toggleRoleGroup("Instance")
        store.saveRole()
        advanceUntilIdle()
        assertEquals(
            listOf(RoleDraftValues("Moderator", listOf("READ_INSTANCE_SETTINGS", "UPDATE_INSTANCE_SETTINGS", "READ_USER"))),
            core.createdRoles,
        )
        assertNull(store.model.value.roles.editor)
    }

    @Test
    fun aMergedRoleSaveSendsWhatItOpenedWithAndSaysSo() = runTest {
        val core = FakeBackend().apply { roleMerged = true }
        val store = InstanceAdminStore(core, this)
        store.read()
        store.open(InstanceAdminSection.Roles)
        store.openRole("r1", isNew = false)
        val opened = store.model.value.roles.editor!!
        store.setRoleName("Support team")
        store.saveRole()
        advanceUntilIdle()
        val sent = core.updatedRoles.single().second
        assertEquals(opened.originalName, sent.baseName)
        assertEquals(opened.originalActions.sorted(), sent.baseActions)
        assertEquals(RoleText.MERGED, store.model.value.roles.notice)
        store.openRole("r1", isNew = false)
        assertEquals(null, store.model.value.roles.notice)
    }

    @Test
    fun anUntouchedRoleEditorFollowsTheReloadAndAChangedOneKeepsWhatItOpenedWith() = runTest {
        val core = FakeBackend()
        val store = InstanceAdminStore(core, this)
        store.read()
        store.open(InstanceAdminSection.Roles)
        store.openRole("r1", isNew = false)
        core.instanceRoles = rolesRead(role.copy(name = "Helpers"))
        store.read()
        assertEquals("Helpers", store.model.value.roles.editor?.name)
        store.setRoleName("Support team")
        core.instanceRoles = rolesRead(role.copy(name = "Moved again"))
        store.read()
        store.saveRole()
        advanceUntilIdle()
        assertEquals("Helpers", core.updatedRoles.single().second.baseName)
    }

    @Test
    fun resetAfterTheRoleMovedShowsItAsItIsNow() = runTest {
        val core = FakeBackend()
        val store = InstanceAdminStore(core, this)
        store.read()
        store.open(InstanceAdminSection.Roles)
        store.openRole("r1", isNew = false)
        store.setRoleName("Support team")
        core.instanceRoles = rolesRead(role.copy(name = "Helpers"))
        store.read()
        store.resetRole()
        assertEquals("Helpers", store.model.value.roles.editor?.name)
        assertEquals(false, store.model.value.roles.editor?.isDirty())
    }

    @Test
    fun aRefusedRoleSaveStaysOpenWithWhy() = runTest {
        val core = FakeBackend().apply { roleWriteFails = true }
        val store = InstanceAdminStore(core, this)
        store.read()
        store.open(InstanceAdminSection.Roles)
        store.openRole("r1", isNew = false)
        store.setRoleName("Support team")
        store.saveRole()
        advanceUntilIdle()
        val editor = store.model.value.roles.editor!!
        assertTrue(editor.error!!.contains("Service Unavailable"))
        assertTrue(!editor.busy)
        assertTrue(core.updatedRoles.isEmpty())
    }

    @Test
    fun roleEditsOnlyGrantWhatTheUserHolds() = runTest {
        val core = FakeBackend().apply {
            instanceRoles = InstanceRolesRead(Load.Ready(listOf(role)), setOf("READ_USER"), groups)
        }
        val store = InstanceAdminStore(core, this)
        store.read()
        store.open(InstanceAdminSection.Roles)
        store.openRole("r1", isNew = false)
        store.toggleRoleAction("READ_INSTANCE_SETTINGS", true)
        assertEquals(setOf("READ_USER"), store.model.value.roles.editor!!.actions)
        store.toggleRoleAction("READ_USER", false)
        assertTrue(store.model.value.roles.editor!!.actions.isEmpty())
    }

    @Test
    fun aRoleDeleteAsksThenReportsARefusal() = runTest {
        val core = FakeBackend().apply { roleWriteFails = true }
        val store = InstanceAdminStore(core, this)
        store.read()
        store.open(InstanceAdminSection.Roles)
        store.askDeleteRole("r1")
        store.confirmDeleteRole()
        advanceUntilIdle()
        assertEquals("r1", store.model.value.roles.confirmDelete)
        val row = (store.model.value.roles.rows as Load.Ready).value.single()
        assertTrue(row.error!!.contains("Service Unavailable"))
        core.roleWriteFails = false
        store.confirmDeleteRole()
        advanceUntilIdle()
        assertEquals(listOf("r1"), core.deletedRoles)
        assertNull(store.model.value.roles.confirmDelete)
    }

    private fun rolesRead(vararg rows: InstanceRoleRow) =
        InstanceRolesRead(Load.Ready(rows.toList()), setOf("READ_INSTANCE_SETTINGS", "UPDATE_INSTANCE_SETTINGS", "READ_USER"), groups)

    @Test
    fun aRoleMissingFromTheListLeavesItsPageWithoutLooping() = runTest {
        val core = FakeBackend()
        val store = InstanceAdminStore(core, this)
        store.read()
        store.open(InstanceAdminSection.Roles)
        store.openRole("gone", isNew = false)
        advanceUntilIdle()
        assertNull(store.model.value.roles.editor)
        assertTrue(!store.model.value.roles.editorLoading)
    }

    @Test
    fun aRoleWhoseListFailedLeavesItsPageAndTheListSaysWhy() = runTest {
        val core = FakeBackend().apply {
            instanceRoles = InstanceRolesRead(Load.Failed("The server didn't answer."), emptySet(), groups)
        }
        val store = InstanceAdminStore(core, this)
        store.read()
        store.open(InstanceAdminSection.Roles)
        store.openRole("r1", isNew = false)
        advanceUntilIdle()
        assertNull(store.model.value.roles.editor)
        assertTrue(!store.model.value.roles.editorLoading)
        assertEquals(Load.Failed("The server didn't answer."), store.model.value.roles.rows)
    }

    @Test
    fun aRolePageOpenedBeforeTheListOpensOnceItAnswers() = runTest {
        val core = FakeBackend().apply { instanceRoles = InstanceRolesRead(Load.Loading, emptySet(), groups) }
        val store = InstanceAdminStore(core, this)
        store.read()
        store.open(InstanceAdminSection.Roles)
        store.openRole("r1", isNew = false)
        assertTrue(store.model.value.roles.editorLoading)
        core.instanceRoles = rolesRead(role)
        store.refresh(setOf(ViewKey.InstanceRoles), requested = false)
        advanceUntilIdle()
        assertEquals("r1", store.model.value.roles.editor?.roleId)
        assertTrue(!store.model.value.roles.editorLoading)
    }

    @Test
    fun aDeletedRoleTakesItsOpenPageWithIt() = runTest {
        val core = FakeBackend()
        val store = InstanceAdminStore(core, this)
        store.read()
        store.open(InstanceAdminSection.Roles)
        store.openRole("r1", isNew = false)
        store.askDeleteRole("r1")
        store.confirmDeleteRole()
        advanceUntilIdle()
        assertEquals(listOf("r1"), core.deletedRoles)
        assertNull(store.model.value.roles.editor)
    }

    @Test
    fun aSaveFinishingOverAnotherRolesPageLeavesThatPageOpen() = runTest {
        val core = FakeBackend().apply {
            actionGate = CompletableDeferred()
            instanceRoles = rolesRead(role, role.copy(id = "r2", name = "Other"))
        }
        val store = InstanceAdminStore(core, this)
        store.read()
        store.open(InstanceAdminSection.Roles)
        store.openRole("r1", isNew = false)
        store.setRoleName("Support team")
        store.saveRole()
        runCurrent()
        store.openRole("r2", isNew = false)
        core.actionGate!!.complete(Unit)
        advanceUntilIdle()
        assertEquals(listOf("r1"), core.updatedRoles.map { it.first })
        assertEquals("r2", store.model.value.roles.editor?.roleId)
    }

    @Test
    fun aRoleWithPermissionsTheUserLacksCannotBeEdited() = runTest {
        val core = FakeBackend().apply { instanceRoles = rolesRead(role.copy(editable = false)) }
        val store = InstanceAdminStore(core, this)
        store.read()
        store.open(InstanceAdminSection.Roles)
        store.openRole("r1", isNew = false)
        assertTrue(!store.model.value.roles.editor!!.editable)
        store.setRoleName("Renamed")
        store.toggleRoleAction("READ_INSTANCE_SETTINGS", true)
        store.toggleRoleGroup("Users")
        store.saveRole()
        advanceUntilIdle()
        val editor = store.model.value.roles.editor!!
        assertEquals("Support", editor.name)
        assertEquals(setOf("READ_USER"), editor.actions)
        assertTrue(core.updatedRoles.isEmpty())
    }

    @Test
    fun aCommunityDeleteFinishingOverAnotherPageLeavesThatPageOpen() = runTest {
        val core = FakeBackend().apply { actionGate = CompletableDeferred() }
        val store = InstanceAdminStore(core, this)
        store.read()
        store.openCommunity("c1")
        store.askDeleteCommunity("c1")
        store.setDeletePhrase("Lumen")
        store.confirmDeleteCommunity()
        runCurrent()
        store.closeCommunity()
        store.openCommunity("c2")
        core.actionGate!!.complete(Unit)
        advanceUntilIdle()
        assertEquals(listOf("c1"), core.forceDeletes)
        assertEquals("c1", store.model.value.deletedCommunityId)
        assertEquals("c2", store.model.value.openCommunityId)
        assertTrue(store.model.value.community is Load.Ready)
        assertTrue(!store.model.value.deletingCommunity)
    }

    @Test
    fun aRoleDeleteOnItsWayMarksItsRowBusy() = runTest {
        val core = FakeBackend().apply { actionGate = CompletableDeferred() }
        val store = InstanceAdminStore(core, this)
        store.read()
        store.open(InstanceAdminSection.Roles)
        store.askDeleteRole("r1")
        store.confirmDeleteRole()
        runCurrent()
        assertTrue((store.model.value.roles.rows as Load.Ready).value.single().busy)
        core.actionGate!!.complete(Unit)
        advanceUntilIdle()
        assertTrue(!(store.model.value.roles.rows as Load.Ready).value.single().busy)
    }

    @Test
    fun aRoleUsersListStillLoadingIsLoadingNotEmpty() {
        assertEquals(Load.Loading, roleUsersLoad(LoadState.Loading, emptyList()))
        assertEquals(Load.Ready(emptyList<RoleUserRow>()), roleUsersLoad(LoadState.Ready, emptyList()))
        val ada = RoleUserRow("u1", "Ada")
        assertEquals(Load.Ready(listOf(ada)), roleUsersLoad(LoadState.Loading, listOf(ada)))
    }

    @Test
    fun aRotationKeepsTheRoleDraftButBackAndResetDropIt() = runTest {
        val core = FakeBackend()
        val store = InstanceAdminStore(core, this)
        store.read()
        store.open(InstanceAdminSection.Roles)
        store.openRole("r1", isNew = false)
        store.toggleRoleAction("READ_INSTANCE_SETTINGS", true)
        val draft = store.model.value.roles.editor!!.actions
        assertEquals(setOf("READ_USER", "READ_INSTANCE_SETTINGS"), draft)
        // The host reopens the same page after a rotation.
        store.openRole("r1", isNew = false)
        assertEquals(draft, store.model.value.roles.editor!!.actions)
        // Back drops it.
        store.closeRole()
        store.openRole("r1", isNew = false)
        assertEquals(setOf("READ_USER"), store.model.value.roles.editor!!.actions)
        store.toggleRoleAction("READ_INSTANCE_SETTINGS", true)
        store.reset()
        assertNull(store.model.value.roles.editor)
    }

    @Test
    fun aRolesUsersAreReadIntoItsDialog() = runTest {
        val core = FakeBackend()
        val store = InstanceAdminStore(core, this)
        store.read()
        store.open(InstanceAdminSection.Roles)
        store.openRoleUsers("r1")
        assertEquals("r1", store.model.value.roles.usersRoleId)
        assertEquals(Load.Ready(listOf(RoleUserRow("u1", "Ada Lovelace"))), store.model.value.roles.users)
        store.closeRoleUsers()
        assertNull(store.model.value.roles.usersRoleId)
    }

    @Test
    fun storageFollowsItsFilterAndPages() = runTest {
        val core = FakeBackend().apply { storage = storage.copy(more = true) }
        val store = InstanceAdminStore(core, this)
        store.read()
        store.open(InstanceAdminSection.Storage)
        assertEquals(listOf(0), core.storagePercents)
        store.setStorageFilter(StorageFilter.Over90)
        assertEquals(StorageFilter.Over90, store.model.value.storage.filter)
        assertEquals(90, core.storagePercents.last())
        core.actionFails = true
        store.loadMoreStorage()
        advanceUntilIdle()
        assertTrue(store.model.value.storage.moreError!!.contains("Missing permissions"))
    }

    @Test
    fun storageIsReadOnlyWithItsRight() = runTest {
        val core = FakeBackend().apply { rights = all.copy(storage = false) }
        val store = InstanceAdminStore(core, this)
        store.read()
        store.open(InstanceAdminSection.Storage)
        assertEquals(0, core.storageReads)
    }

    @Test
    fun aUsersQuotaIsSetAndARefusalStaysInTheDialog() = runTest {
        val core = FakeBackend().apply { quotaFails = true }
        val store = InstanceAdminStore(core, this)
        store.read()
        store.open(InstanceAdminSection.Storage)
        store.askQuota("u1")
        assertEquals("10", store.model.value.storage.quotaText)
        store.setQuotaText("x")
        store.saveQuota()
        advanceUntilIdle()
        assertTrue(core.quotas.isEmpty())
        store.setQuotaText("20")
        store.saveQuota()
        advanceUntilIdle()
        assertTrue(store.model.value.storage.quotaError != null)
        assertEquals("u1", store.model.value.storage.quotaFor)
        core.quotaFails = false
        store.saveQuota()
        advanceUntilIdle()
        assertEquals(listOf("u1" to 20L * 1024 * 1024 * 1024), core.quotas)
        assertNull(store.model.value.storage.quotaFor)
    }

    @Test
    fun recalculationSpinsOnItsRowAndAFailureStaysThere() = runTest {
        val core = FakeBackend().apply { actionGate = CompletableDeferred() }
        val store = InstanceAdminStore(core, this)
        store.read()
        store.open(InstanceAdminSection.Storage)
        store.recalculate("u1")
        runCurrent()
        assertTrue((store.model.value.storage.rows as Load.Ready).value.single().busy)
        core.recalcFails = true
        core.actionGate!!.complete(Unit)
        advanceUntilIdle()
        val row = (store.model.value.storage.rows as Load.Ready).value.single()
        assertTrue(!row.busy)
        assertTrue(row.error!!.contains("Service Unavailable"))
    }

    @Test
    fun theUserPageSetsAStorageQuota() = runTest {
        val core = FakeBackend()
        val store = InstanceAdminStore(core, this)
        store.openUser("u1")
        store.askPanel(UserPanel.Quota)
        assertEquals("0", store.model.value.user.quota)
        store.setUserQuotaText("25")
        store.confirm()
        advanceUntilIdle()
        assertEquals(listOf("u1" to 25L * 1024 * 1024 * 1024), core.quotas)
        assertNull(store.model.value.user.panel)
    }

    @Test
    fun theDashboardCarriesTheStorageFilterAndTheNewSections() = runTest {
        val attention = AttentionRow(
            AttentionLevel.Warning,
            "Almost full",
            null,
            "View storage",
            AttentionTarget.Page(InstanceAdminSection.Storage, 90),
            enabled = true,
        )
        val core = FakeBackend().apply { dashboards = Load.Ready(DashboardModel(attention = listOf(attention))) }
        val store = InstanceAdminStore(core, this)
        store.read()
        store.open(InstanceAdminSection.Dashboard)
        assertEquals(attention, (store.model.value.dashboard as Load.Ready).value.attention.single())
        store.openStorage(90)
        assertEquals(StorageFilter.Over90, store.model.value.storage.filter)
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

    private companion object {
        const val HOLD_RELEASE_SECONDS = 10L
        const val SECOND_READ_WAIT_MS = 500L
    }
}
