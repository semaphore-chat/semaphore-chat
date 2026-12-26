// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.app.Application
import androidx.activity.ComponentActivity
import androidx.compose.runtime.getValue
import androidx.compose.runtime.collectAsState
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.getUnclippedBoundsInRoot
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.height
import androidx.compose.ui.unit.width
import app.semaphorechat.android.kit.KitPalette
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.kit.layout.WidthRange
import app.semaphorechat.android.screens.ChannelLevel
import app.semaphorechat.android.screens.CommunitySection
import app.semaphorechat.android.screens.CommunitySettingsTags
import app.semaphorechat.android.screens.Frame
import app.semaphorechat.android.screens.InstanceAdminSection
import app.semaphorechat.android.screens.InstanceAdminTags
import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.Route
import app.semaphorechat.android.screens.SettingsSection
import app.semaphorechat.android.screens.SettingsText
import app.semaphorechat.android.screens.frameOf
import java.nio.file.Files
import java.util.concurrent.ConcurrentHashMap
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.annotation.Config
import uniffi.semaphore.CoreEvent
import uniffi.semaphore.InstancePermissionsView
import uniffi.semaphore.SemaphoreCoreInterface
import uniffi.semaphore.ViewKey
import uniffi.semaphore.WallClock
import uniffi.semaphore_mobile.MobileConfig
import uniffi.semaphore_mobile.MobileHost
import uniffi.semaphore_mobile.SecretStore
import uniffi.semaphore_mobile.start

/**
 * The real [SettingsPagesHost] on two panes (Wide) over a real [AppModel] and core against
 * semaphore-fake-server's showcase (native/scripts/android.sh passes it): a tap on another section
 * in the list while a page, or a page under the top one, holds unsaved changes stays where the
 * changes are and flags them; Users read again when tapped twice; a right that goes lands on the
 * first section still open, once.
 */
@RunWith(NativeSharingTestRunner::class)
@Config(sdk = [34], application = Application::class, qualifiers = "w1280dp-h800dp-xhdpi")
class SettingsPagesHostRobolectricTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private val server: String? = System.getProperty("semaphore.fakeServer")
    private val palette = KitPalette.fromPacked(List(16) { 0x808080FFL }, dark = true)

    private class MemorySecrets : SecretStore {
        val values = ConcurrentHashMap<String, String>()
        override fun load(key: String): String? = values[key]
        override fun save(key: String, value: String) {
            values[key] = value
        }
        override fun delete(key: String) {
            values.remove(key)
        }
    }

    private class MemoryLastCommunity : LastCommunity {
        val values = ConcurrentHashMap<String, String>()
        override fun get(server: String): String? = values[server]
        override fun set(server: String, communityId: String) {
            values[server] = communityId
        }
    }

    private object Clock : WallClock {
        override fun nowMs(): ULong = System.currentTimeMillis().toULong()
    }

    @Volatile
    private var usersRead = true
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
    private lateinit var pipe: EventPipe
    private lateinit var model: AppModel
    private lateinit var core: SemaphoreCoreInterface

    /**
     * Held for the whole test: it owns the runtime core's requests run on, and [core] does not keep
     * it alive. Collected mid-test, it stops that runtime, and every later read stays Loading.
     */
    private var host: MobileHost? = null

    @After
    fun stop() {
        scope.cancel()
        host?.shutdown()
    }

    private fun until(what: String, timeoutMs: Long = 45_000, condition: () -> Boolean) {
        val deadline = System.nanoTime() + timeoutMs * 1_000_000
        while (!condition()) {
            check(System.nanoTime() < deadline) { "timed out waiting for $what: ${state()}" }
            rule.runOnIdle {}
            Thread.sleep(20)
        }
    }

    /** What a wait that timed out was looking at: the instance admin's store, core's own answer, the stack. */
    private fun state(): String {
        val admin = model.store.instanceAdmin.model.value
        val users = admin.users
        val rows = (users.rows as? Load.Ready)?.let { "Ready(${it.value.size})" } ?: users.rows.toString()
        val permissions = core.instancePermissions().state::class.simpleName
        return "session ${core.session()::class.simpleName}, connection ${core.connection()}, core's permissions $permissions; " +
            "instance admin section ${admin.section}, rights ${admin.rights}, users ${users.query} rows $rows more error ${users.moreError}; " +
            "stack ${model.navigator.stack.value}; sessions ${model.store.settings.sessions.model.value}, watched ${model.store.settings.sessions.watched}"
    }

    /** Signed in at the fake server, the real host drawn on the app's own stack, as Screens does. */
    private fun show() {
        assumeTrue("android.sh passes the fake server", server != null)
        pipe = EventPipe()
        uniffi.semaphore.uniffiCallbackInterfaceCoreListener.register(uniffi.semaphore.UniffiLib)
        uniffi.semaphore.uniffiCallbackInterfaceKeepAwakeHost.register(uniffi.semaphore.UniffiLib)
        uniffi.semaphore.uniffiCallbackInterfaceMediaEngineHost.register(uniffi.semaphore.UniffiLib)
        uniffi.semaphore.uniffiCallbackInterfaceWallClock.register(uniffi.semaphore.UniffiLib)
        uniffi.semaphore_mobile.uniffiCallbackInterfaceSecretStore.register(uniffi.semaphore_mobile.UniffiLib)
        val started = runBlocking {
            start(
                MobileConfig(Files.createTempDirectory("semaphore-settings-pages").toFile().path, "Semaphore-Android/0.0.0 (JVM test)", "JVM pages test", "0.0.0"),
                MemorySecrets(),
                Clock,
                pipe,
                null,
            )
        }
        host = started
        val real = started.core()
        // The owner holds every right; the last test takes one away.
        core = object : SemaphoreCoreInterface by real {
            override fun instancePermissions(): InstancePermissionsView {
                val view = real.instancePermissions()
                return if (usersRead) view else view.copy(admin = view.admin.copy(usersRead = false))
            }
        }
        val store = CoreStore(core, scope, pipe.events)
        model = AppModel(core, store, scope, MemoryLastCommunity(), started.lastServer())
        runBlocking { core.signIn(server!!, "me", "pw") }
        until("the signed-in Lounge") { (model.navigator.top as? Route.Community)?.id != null }
        model.setWidthRange(WidthRange.Wide)
        rule.setContent {
            SemaphoreTheme(palette) {
                KitRoot {
                    val stack by model.navigator.stack.collectAsState()
                    val frame = frameOf(stack) as? Frame.SettingsPages
                    if (frame != null) SettingsPagesHost(model, frame, stack, null, {}, null)
                }
            }
        }
        rule.waitForIdle()
    }

    private fun tap(tag: String) {
        // The row is composed a moment after the store has the right that shows it.
        until("one node tagged $tag") { rule.onAllNodesWithTag(tag).fetchSemanticsNodes().size == 1 }
        rule.onNodeWithTag(tag).performClick()
        rule.waitForIdle()
    }

    private fun flagged() = rule.onNodeWithText(SettingsText.CAREFUL).assertExists()

    /** Taps the account card, once it is drawn. */
    private fun tapAccountCard() {
        val me = (model.store.session.value as uniffi.semaphore.SessionState.SignedIn).me.username
        // The open page beside the list may name you too: the card is the one that takes a press.
        val card = androidx.compose.ui.test.hasText("@$me") and androidx.compose.ui.test.hasClickAction()
        until("the account card") { runCatching { rule.onNode(card).assertExists() }.isSuccess }
        rule.onNode(card).performClick()
    }

    @Test
    fun theAccountCardOpensYourOwnProfile() {
        show()
        model.openSettings()
        rule.waitForIdle()
        tapAccountCard()
        until("the profile sheet") {
            runCatching { rule.onNodeWithText(app.semaphorechat.android.screens.ProfileText.EDIT).assertExists() }.isSuccess
        }
    }

    /** The account card, then Edit profile on the sheet it opens. */
    private fun editProfileFromTheCard() {
        tapAccountCard()
        val edit = app.semaphorechat.android.screens.ProfileText.EDIT
        until("the profile sheet") { runCatching { rule.onNodeWithText(edit).assertExists() }.isSuccess }
        rule.onNodeWithText(edit).performClick()
        rule.waitForIdle()
    }

    @Test
    fun editProfileReplacesTheOpenSectionAsTheListDoes() {
        show()
        model.openSettings()
        model.openSettingsSection(SettingsSection.Appearance)
        rule.waitForIdle()

        editProfileFromTheCard()

        until("the profile section") { model.navigator.top == Route.Settings(SettingsSection.Profile) }
        val sections = model.navigator.stack.value.filterIsInstance<Route.Settings>().mapNotNull { it.section }
        assertEquals(listOf(SettingsSection.Profile), sections)
    }

    @Test
    fun editProfileDoesNotLeaveADirtyPage() {
        show()
        val notifications = model.store.settings.notifications
        model.openSettings()
        model.openSettingsSection(SettingsSection.Notifications)
        until("the notification settings") { notifications.form.value is Load.Ready }
        val before = (notifications.form.value as Load.Ready).value
        notifications.change(before.values.copy(channelLevel = if (before.values.channelLevel == ChannelLevel.All) ChannelLevel.Nothing else ChannelLevel.All))
        until("the unsaved bar") { runCatching { rule.onNodeWithTag("settings-unsaved-bar").assertExists() }.isSuccess }

        editProfileFromTheCard()

        assertEquals(Route.Settings(SettingsSection.Notifications), model.navigator.top)
        assertTrue("the bar is flagged", (notifications.form.value as Load.Ready).value.flagged)
    }

    @Test
    fun aDirtyNotificationsPageWithPushSetupOverItIsNotLeftByATapInTheList() {
        show()
        val notifications = model.store.settings.notifications
        model.openSettings()
        model.openSettingsSection(SettingsSection.Notifications)
        until("the notification settings") { notifications.form.value is Load.Ready }
        val before = (notifications.form.value as Load.Ready).value
        notifications.change(before.values.copy(channelLevel = if (before.values.channelLevel == ChannelLevel.All) ChannelLevel.Nothing else ChannelLevel.All))
        // The page has drawn its bar: what it tells the list is current when something is pushed over it.
        until("the unsaved bar") { runCatching { rule.onNodeWithTag("settings-unsaved-bar").assertExists() }.isSuccess }
        model.navigator.push(Route.PushSetup)
        until("push setup on top") { model.navigator.top == Route.PushSetup }
        rule.waitForIdle()

        tap("settings-row-${SettingsSection.Appearance.name}")

        until("back on Notifications") { model.navigator.top == Route.Settings(SettingsSection.Notifications) }
        val form = (notifications.form.value as Load.Ready).value
        assertTrue("the draft is still there", form.dirty)
        assertTrue("and the bar is flagged", form.flagged)
        flagged()
    }

    @Test
    fun aDirtyCommunityRoleEditorWithMembersOverItIsNotLeftByATapInTheList() {
        show()
        val community = core.communities().first().id
        model.navigator.openCommunitySettings(community)
        model.navigator.openCommunitySection(community, CommunitySection.Roles)
        // After its page is on the stack: a store made before is dropped by the next stack change
        // the app handles, and the page would edit another one.
        val roles = model.store.communityRoles(community)
        until("the community's roles") { (roles.model.value.roles as? Load.Ready)?.value?.roles?.any { it.editable } == true }
        val role = (roles.model.value.roles as Load.Ready).value.roles.first { it.editable }
        model.navigator.openRoleSettings(community, role.id)
        until("the editor") { roles.model.value.editForm(role.id) is Load.Ready }
        // A default role's name is fixed, a permission is not.
        val action = (roles.model.value.roles as Load.Ready).value.grantable.first()
        val wanted = if (action in role.actions) role.actions.toSet() - action else role.actions.toSet() + action
        roles.setAction(role.id, action, action !in role.actions)
        until("a draft") { (roles.model.value.editForm(role.id) as? Load.Ready)?.value?.dirty == true }
        until("the unsaved bar") { runCatching { rule.onNodeWithTag("settings-unsaved-bar").assertExists() }.isSuccess }
        model.navigator.openRoleMembers(community, role.id)
        until("members on top") { model.navigator.top == Route.RoleMembers(community, role.id) }
        rule.waitForIdle()

        tap(CommunitySettingsTags.section(CommunitySection.Members))

        until("back on the role") { model.navigator.top == Route.RoleSettings(community, role.id) }
        val form = (roles.model.value.editForm(role.id) as Load.Ready).value
        assertTrue("the draft is still there", form.dirty)
        assertEquals(wanted, form.draft.actions)
        flagged()
    }

    @Test
    fun aDirtyInstanceRoleEditorIsNotLeftByATapInTheList() {
        show()
        val admin = model.store.instanceAdmin
        model.navigator.openInstanceAdmin()
        until("the rights") { admin.model.value.rights != null }
        model.navigator.openInstanceAdminSection(InstanceAdminSection.Roles)
        model.navigator.openInstanceAdminRole(null)
        until("the new role's editor") { admin.model.value.roles.editor != null && !admin.model.value.roles.editorLoading }
        admin.setRoleName("Support")
        admin.toggleRoleAction(admin.model.value.roles.editor!!.grantable.first(), true)
        until("the unsaved bar") { runCatching { rule.onNodeWithTag("settings-unsaved-bar").assertExists() }.isSuccess }
        val editor = model.navigator.top

        tap(InstanceAdminTags.section(InstanceAdminSection.Users))

        assertEquals("the editor stays", editor, model.navigator.top)
        assertEquals("Support", admin.model.value.roles.editor?.name)
        flagged()
    }

    @Test
    fun usersTappedTwiceAfterASearchShowsTheFullList() {
        show()
        val admin = model.store.instanceAdmin
        model.navigator.openInstanceAdmin()
        until("the rights") { admin.model.value.rights != null }
        tap(InstanceAdminTags.section(InstanceAdminSection.Users))
        fun rows() = (admin.model.value.users.rows as? Load.Ready)?.value
        until("the users") { rows()?.isNotEmpty() == true }
        val all = rows()!!.size

        admin.setSearch("no-one-is-called-this")
        until("no match") { rows()?.isEmpty() == true }
        tap(InstanceAdminTags.section(InstanceAdminSection.Users))

        until("the full list again") { rows()?.size == all }
        assertEquals("", admin.model.value.users.query.search)
    }

    @Test
    fun theRightToTheOpenSectionGoingLandsOnTheFirstOpenSectionOnce() {
        show()
        val admin = model.store.instanceAdmin
        model.navigator.openInstanceAdmin()
        until("the rights") { admin.model.value.rights != null }
        tap(InstanceAdminTags.section(InstanceAdminSection.Users))
        until("Users open") { model.navigator.top == Route.InstanceAdmin(InstanceAdminSection.Users) }

        usersRead = false
        pipe.onEvent(CoreEvent.ViewChanged(ViewKey.InstancePermissions))
        until("the first open section") { model.navigator.top == Route.InstanceAdmin(InstanceAdminSection.Dashboard) }

        // No loop: the stack stays what it settled on.
        val settled = model.navigator.stack.value
        repeat(10) {
            rule.waitForIdle()
            Thread.sleep(50)
        }
        assertEquals(settled, model.navigator.stack.value)
    }

    @Test
    fun aSessionsQuestionOpensOverTheWholeWindowAndCancels() {
        show()
        // Another device is signed in too, so the page has a question to ask. Its page is open
        // before anything takes its store (a store made before is dropped by the next stack change).
        // Many devices: the button sits below the fold of the page, as it does once the shared fake
        // server holds the sessions of every sign-in the other tests made (the CI failure).
        fun addSession(id: String, name: String, ip: String) {
            val control = java.net.URL("$server/__control/add_session").openConnection() as java.net.HttpURLConnection
            control.requestMethod = "POST"
            control.doOutput = true
            control.setRequestProperty("Content-Type", "application/json")
            control.outputStream.use { it.write("""{"deviceName":"$name","ipAddress":"$ip","id":"$id"}""".toByteArray()) }
            check(control.responseCode == 200) { "the fake server refused add_session: ${control.responseCode}" }
            control.inputStream.close()
        }
        repeat(15) { addSession("7b8a3f10-0000-4000-8000-%012d".format(it + 100), "Laptop $it", "203.0.113.${it + 20}") }
        addSession("7b8a3f10-0000-4000-8000-0000000000a2", "Other phone", "203.0.113.9")
        model.openSettings()
        model.openSettingsSection(SettingsSection.Sessions)
        until("the other device listed") { runCatching { rule.onNodeWithTag("sign-out-others").assertExists() }.isSuccess }

        // Off screen with this many devices: scrolled to, as a thumb would.
        rule.onNodeWithTag("sign-out-others").performScrollTo()
        tap("sign-out-others")

        val panel = SemanticsMatcher.expectValue(SemanticsProperties.PaneTitle, SettingsText.SIGN_OUT_OTHERS_TITLE)
        fun inQuestion(text: String) = rule.onNode(hasText(text) and hasAnyAncestor(panel))
        until("the question") { runCatching { inQuestion(SettingsText.SIGN_OUT_OTHERS_CONFIRM).assertExists() }.isSuccess }
        inQuestion(SettingsText.SIGN_OUT_OTHERS_CONFIRM).assertIsDisplayed()
        val bounds = inQuestion(SettingsText.SIGN_OUT_OTHERS_CONFIRM).getUnclippedBoundsInRoot()
        assertTrue("the button has a real size: $bounds", bounds.height > 20.dp && bounds.width > 20.dp)

        inQuestion("Cancel").performClick()
        rule.waitForIdle()
        until("the question gone") { runCatching { rule.onNode(panel).assertExists() }.isFailure }
        rule.onNodeWithTag("sign-out-others").assertExists()
    }
}
