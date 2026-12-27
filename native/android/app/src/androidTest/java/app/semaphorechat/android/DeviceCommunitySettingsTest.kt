// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.fakecontrol.fakeControl
import app.semaphorechat.android.kit.chat.ReactionText
import app.semaphorechat.android.kit.chat.ImageLoad
import android.content.ClipDescription
import android.content.ClipboardManager
import android.os.Build
import android.graphics.Bitmap
import android.view.View
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.assertIsOn
import androidx.compose.ui.test.assertIsSelected
import androidx.compose.ui.semantics.SemanticsProperties.ToggleableState as Toggle
import androidx.compose.ui.state.ToggleableState
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollToNode
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTextReplacement
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import app.semaphorechat.android.screens.ChannelAccessTags
import app.semaphorechat.android.screens.ChannelPage
import app.semaphorechat.android.screens.ChannelPermissionsTags
import app.semaphorechat.android.screens.ChannelPermissionsText
import app.semaphorechat.android.screens.PresetCard
import app.semaphorechat.android.screens.Route
import app.semaphorechat.android.screens.ChannelSettingsTags
import app.semaphorechat.android.screens.ChannelText
import app.semaphorechat.android.screens.CommunityAssetsTags
import app.semaphorechat.android.screens.EmojiText
import app.semaphorechat.android.screens.CommunitySection
import app.semaphorechat.android.screens.CommunitySettingsTags
import app.semaphorechat.android.screens.InviteText
import app.semaphorechat.android.screens.LoungeTags
import app.semaphorechat.android.screens.LoungeText
import app.semaphorechat.android.screens.MembersSettingsTags
import app.semaphorechat.android.screens.MembersSettingsText
import app.semaphorechat.android.screens.MembersText
import app.semaphorechat.android.screens.MentionGroupText
import app.semaphorechat.android.screens.ModAction
import app.semaphorechat.android.screens.ModerationDialogKind
import app.semaphorechat.android.screens.ModerationText
import app.semaphorechat.android.screens.RoleAssignTags
import app.semaphorechat.android.screens.PrivateMembersText
import app.semaphorechat.android.screens.OverviewText
import app.semaphorechat.android.screens.RoleSettingsTags
import app.semaphorechat.android.screens.RoleText
import app.semaphorechat.android.screens.SettingsTags
import app.semaphorechat.android.screens.SoundText
import app.semaphorechat.android.screens.WebhookText
import java.io.ByteArrayOutputStream
import java.io.File
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.runBlocking
import uniffi.semaphore.ChannelPreset
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import uniffi.semaphore.LoadState

/**
 * The community menu and its settings on the emulator, against the fake server
 * android-device-test.sh runs, in Couch Co-op:
 * - me, the instance owner: Invite people makes (or reuses) a link, Copy puts it on the
 *   clipboard, Community settings > Invites deletes it, and Overview renames the community.
 * - pri, a Member: the menu has Leave community only.
 * - dropbear, in the "mods" role (CREATE_INVITE, no admin): Invite people and Leave community,
 *   and Community settings with Invites as its one section (the web's rule: a section the user
 *   can use opens the settings).
 * - me again (#1187): Create channel from the home's "+" opens the new channel; Settings >
 *   Channels renames it and sets its slowmode, moves it up and deletes it.
 * - me again (#1187, part 2): a private channel's Members adds pri and removes her; its
 *   Webhooks makes one, whose URL asks before Back drops it and copies as sensitive, and
 *   deletes it.
 * - me again (#1188): Settings > Roles creates a role with a permission, moves it, renames it and
 *   deletes it from its editor.
 * - me again (#1189, part 2): Settings > Custom emoji uploads a picked PNG under a shortcode, is
 *   refused a second one under the same shortcode in the server's words, and deletes it; Settings >
 *   Soundboard previews a picked WAV, adds it, plays it from the list and deletes it.
 * - me again (#1188, part B): a new role's Members adds pri and removes her; then pri's Manage
 *   roles, from her long press in the members sheet, gives her the role and takes it away.
 */
@OptIn(ExperimentalTestApi::class)
@RunWith(AndroidJUnit4::class)
class DeviceCommunitySettingsTest {
    @get:Rule
    val compose = deviceComposeRule()

    private val context = InstrumentationRegistry.getInstrumentation().targetContext
    private val arguments = InstrumentationRegistry.getArguments()

    @Before
    fun initNativeLib() {
        NativeLib.init(context)
    }

    @Before
    fun noNotificationPrompt() {
        context.getSharedPreferences(NotificationPermission.PREFS, android.content.Context.MODE_PRIVATE)
            .edit().putBoolean(NotificationPermission.ASKED, true).commit()
    }

    private fun argument(name: String): String {
        val value = arguments.getString(name)
        assumeTrue("native/scripts/android-device-test.sh passes -e $name", value != null)
        return value!!
    }

    private fun waitFor(matcher: SemanticsMatcher, timeoutMs: Long = DeviceSignIn.timeoutMs) {
        DeviceUi.waitUntilAtLeastOneExists(compose, matcher, timeoutMs)
    }

    private fun gone(matcher: SemanticsMatcher) = DeviceUi.waitUntilDoesNotExist(compose, matcher, DeviceSignIn.timeoutMs)

    /** A Community settings section, scrolled to first: the list runs past the fold on a phone. */
    private fun openSection(section: CommunitySection) =
        DeviceUi.tapListRow(compose, hasTestTag(CommunitySettingsTags.section(section)), DeviceSignIn.timeoutMs)

    private fun tap(matcher: SemanticsMatcher) {
        waitFor(matcher)
        compose.onNode(matcher).whenStill(compose).performClick()
    }

    private fun scrollTo(matcher: SemanticsMatcher) {
        waitFor(matcher)
        compose.onNode(matcher).performScrollTo()
    }

    /** The fake server's control API ([fakeControl]). */
    private fun control(server: String, name: String, json: String) {
        fakeControl(server, name, json)
    }

    private fun closeAndAwaitDetach(scenario: ActivityScenario<MainActivity>) {
        val detached = CountDownLatch(1)
        scenario.onActivity { activity ->
            activity.window.decorView.addOnAttachStateChangeListener(object : View.OnAttachStateChangeListener {
                override fun onViewAttachedToWindow(v: View) = Unit
                override fun onViewDetachedFromWindow(v: View) = detached.countDown()
            })
        }
        scenario.close()
        check(detached.await(30, TimeUnit.SECONDS)) { "the closed activity's window was never detached" }
        runBlocking { SemaphoreHost.shutdownForTest() }
    }

    /** A fresh app signed in as [user]. */
    private fun signedInAs(server: String, user: String): ActivityScenario<MainActivity> {
        runBlocking { SemaphoreHost.shutdownForTest() }
        listOf("core", "secrets", "e2ee-secrets", "last-community").forEach { File(context.noBackupFilesDir, it).deleteRecursively() }
        val scenario = ActivityScenario.launch(MainActivity::class.java)
        DeviceSignIn.signIn(compose, server, user = user)
        return scenario
    }

    private val menu = hasContentDescription(LoungeText.menuLabel(DeviceSignIn.FIRST_COMMUNITY))
    private val leave = hasTestTag("community-leave")
    private val invite = hasTestTag(CommunitySettingsTags.MENU_INVITE)
    private val settings = hasTestTag(CommunitySettingsTags.MENU_SETTINGS)

    /** Opens the menu and waits for its rights (the rows wait for them): Leave is there at once. */
    private fun openMenu(expectInvite: Boolean) {
        tap(menu)
        waitFor(leave)
        waitFor(hasTestTag(CommunitySettingsTags.MENU_READY))
        if (expectInvite) waitFor(invite)
    }

    private fun back(scenario: ActivityScenario<MainActivity>) {
        scenario.onActivity { it.onBackPressedDispatcher.onBackPressed() }
    }

    private fun texts(matcher: SemanticsMatcher): List<String> =
        compose.onNode(matcher).fetchSemanticsNode().config.getOrNull(SemanticsProperties.Text)?.map { it.text }.orEmpty()

    /** Overview's name to [name], saved with the unsaved-changes bar's Save. */
    private fun rename(name: String) {
        val field = hasSetTextAction() and hasAnyAncestor(hasTestTag(CommunitySettingsTags.OVERVIEW_NAME))
        waitFor(hasTestTag(CommunitySettingsTags.OVERVIEW_NAME))
        // The kit's field merges its editable text into the tagged node: reach it unmerged.
        compose.onNode(field, useUnmergedTree = true).performTextReplacement(name)
        tap(hasTestTag(SettingsTags.SAVE))
        waitFor(hasText(OverviewText.SAVED))
        gone(hasTestTag(SettingsTags.SAVE))
    }

    /** The text inside the kit field tagged [tag] replaced by [text] (the field merges it into the tagged node). */
    private fun type(tag: String, text: String) {
        val field = hasSetTextAction() and hasAnyAncestor(hasTestTag(tag))
        DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) {
            compose.onAllNodes(field, useUnmergedTree = true).fetchSemanticsNodes().isNotEmpty()
        }
        compose.onNode(field, useUnmergedTree = true).performTextReplacement(text)
    }

    /** The open row sheet's "Position 3 of 7", as (3, 7): the sheet merges its text, so it is one of the sheet's lines. */
    private fun position(): Pair<Int, Int> {
        val line = hasText("Position ", substring = true) and hasAnyAncestor(hasTestTag(ChannelSettingsTags.SHEET))
        waitFor(line)
        val (at, of) = texts(line).first { it.startsWith("Position ") }.removePrefix("Position ").split(" of ")
        return at.toInt() to of.toInt()
    }

    @Test
    @MainOnly // CommunityChannelsStoreTest, ChannelSettingsScreensTest
    fun anOwnerCreatesEditsMovesAndDeletesAChannel() {
        val server = argument("server")
        val owner = signedInAs(server, "me")
        // The home's "+" on "Channels": a text channel made there opens.
        tap(hasTestTag(LoungeTags.CREATE_CHANNEL))
        type(ChannelSettingsTags.CREATE_NAME, "device-made")
        tap(hasTestTag(ChannelSettingsTags.CREATE_SUBMIT))
        gone(hasTestTag(ChannelSettingsTags.CREATE_SHEET))
        waitFor(hasText("device-made", substring = true))
        back(owner)
        waitFor(menu)

        // Settings > Channels: it's there, last of the text channels.
        openMenu(expectInvite = true)
        tap(settings)
        openSection(CommunitySection.Channels)
        val made = hasText("device-made") and hasClickAction()
        tap(made)
        val (at, of) = position()
        assertEquals("a new channel goes last", of, at)

        // Move up: one place, and the sheet stays open on it.
        tap(hasTestTag(ChannelSettingsTags.MOVE_UP))
        DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) { position() == (at - 1) to of }

        // Edit channel: a new name and 30 seconds' slowmode, saved.
        tap(hasTestTag(ChannelSettingsTags.EDIT))
        type(ChannelSettingsTags.EDIT_NAME, "device-renamed")
        tap(hasTestTag(ChannelSettingsTags.EDIT_SLOWMODE))
        tap(hasText("30 seconds") and hasClickAction())
        tap(hasTestTag(SettingsTags.SAVE))
        waitFor(hasText(ChannelText.SAVED))
        gone(hasTestTag(SettingsTags.SAVE))
        back(owner)
        waitFor(hasText(ChannelText.slowmodeOn("30 seconds")))

        // Delete it from its row: asked first, then gone from the list.
        val renamed = hasText("device-renamed") and hasClickAction()
        tap(renamed)
        tap(hasTestTag(ChannelSettingsTags.DELETE))
        tap(hasText(ChannelText.DELETE) and hasClickAction() and !hasTestTag(ChannelSettingsTags.DELETE))
        gone(renamed)
        closeAndAwaitDetach(owner)
    }

    /** The Permissions page open now: its channel, from the navigator's stack. */
    private fun permissionsChannel(): String? = SemaphoreHost.current()?.model?.navigator?.stack?.value
        ?.lastOrNull { it is Route.ChannelSettings && it.page == ChannelPage.Permissions }
        ?.let { (it as Route.ChannelSettings).channelId }

    private fun preset(card: PresetCard) = hasText(card.title) and hasClickAction()

    @Test
    @MainOnly // ChannelPermissionsStoreTest, ChannelPermissionsScreensTest
    fun anOwnerMakesGeneralReadOnlyAndBackToNormal() {
        val server = argument("server")
        val owner = signedInAs(server, "me")
        var channelId: String? = null
        try {
            openMenu(expectInvite = true)
            tap(settings)
            openSection(CommunitySection.Channels)
            tap(hasText("general") and hasClickAction())
            tap(hasTestTag(ChannelSettingsTags.PERMISSIONS))
            waitFor(preset(PresetCard.ReadOnly))
            channelId = permissionsChannel()
            assertTrue("the Permissions page is on the stack", channelId != null)
            // Normal to start with: no posters.
            compose.onNode(preset(PresetCard.Normal)).assertIsSelected()

            // Read-only, with the default posters, saved with the bar.
            tap(preset(PresetCard.ReadOnly))
            waitFor(hasText(ChannelPermissionsText.POSTERS))
            tap(hasTestTag(SettingsTags.SAVE))
            waitFor(hasText(ChannelPermissionsText.SAVED))
            gone(hasTestTag(SettingsTags.SAVE))

            // Opened again, the server's set reads as Read-only.
            back(owner)
            waitFor(hasTestTag(ChannelSettingsTags.row(channelId!!)))
            tap(hasText("general") and hasClickAction())
            tap(hasTestTag(ChannelSettingsTags.PERMISSIONS))
            waitFor(hasText(ChannelPermissionsText.POSTERS))
            compose.onNode(preset(PresetCard.ReadOnly)).assertIsSelected()

            // The advanced page edits the same draft; Back keeps it, Reset drops it.
            tap(hasTestTag(ChannelPermissionsTags.ADVANCED))
            waitFor(hasTestTag(ChannelPermissionsTags.action("CREATE_REACTION")))
            tap(hasContentDescription("Allow") and hasAnyAncestor(hasTestTag(ChannelPermissionsTags.action("PIN_MESSAGE"))))
            waitFor(hasTestTag(SettingsTags.SAVE))
            back(owner)
            waitFor(hasTestTag(SettingsTags.SAVE))
            tap(hasTestTag(SettingsTags.RESET))
            gone(hasTestTag(SettingsTags.SAVE))

            // Back to Normal.
            tap(preset(PresetCard.Normal))
            tap(hasTestTag(SettingsTags.SAVE))
            waitFor(hasText(ChannelPermissionsText.SAVED))
            gone(hasText(ChannelPermissionsText.POSTERS))
            compose.onNode(preset(PresetCard.Normal)).assertIsSelected()
            // Read-only reads back with attach off; Normal picked from it lets members attach again.
            compose.onNode(hasTestTag(ChannelPermissionsTags.ATTACH)).assertIsOn()
        } finally {
            // The rest of the run expects #general as the scenario has it: no overrides.
            val id = channelId
            val core = SemaphoreHost.current()?.host?.core()
            if (id != null && core != null) {
                runCatching {
                    runBlocking {
                        core.accessDraft(id)?.let { core.saveChannelAccess(it.copy(preset = ChannelPreset.NORMAL, membersCanAttach = true, view = emptyList(), rows = emptyList())) }
                    }
                }
            }
            closeAndAwaitDetach(owner)
        }
    }

    /** The home's members sheet, tried again if a tap lands while the restored route settles (DeviceModerationTest's). */
    private fun openMembers() {
        val list = hasTestTag(MembersText.LIST_TAG)
        val open = hasClickAction() and (hasText(" online", substring = true) or hasText(MembersText.OPEN))
        repeat(3) { attempt ->
            if (compose.onAllNodes(list, useUnmergedTree = true).fetchSemanticsNodes().isNotEmpty()) return
            tap(open)
            try {
                DeviceUi.waitUntil(compose, 10_000) { compose.onAllNodes(list, useUnmergedTree = true).fetchSemanticsNodes().isNotEmpty() }
                return
            } catch (e: AssertionError) {
                if (attempt == 2) throw e
            }
        }
    }

    @Test
    @MainOnly // RoleAssignStoreTest, RoleAssignScreensTest
    fun anOwnerGivesARoleFromItsMembersAndFromAMembersManageRoles() {
        val server = argument("server")
        val pri = argument("author")
        val owner = signedInAs(server, "me")
        try {
            openMenu(expectInvite = true)
            tap(settings)
            openSection(CommunitySection.Roles)

            // A role to give: a name and one permission.
            tap(hasTestTag(RoleSettingsTags.CREATE))
            type(RoleSettingsTags.EDIT_NAME, "device-assign")
            val pin = hasTestTag(RoleSettingsTags.action("PIN_MESSAGE"))
            waitFor(pin)
            compose.onNode(pin).performScrollTo()
            compose.onNode(pin).whenStill(compose).performClick()
            tap(hasTestTag(SettingsTags.SAVE))
            gone(hasTestTag(RoleSettingsTags.EDIT_NAME))
            val made = hasText("device-assign") and hasClickAction()

            // Its row > Members: add pri, she shows as holding it; remove her, she's back among the rest.
            tap(made)
            tap(hasTestTag(RoleSettingsTags.MEMBERS))
            type(RoleAssignTags.SEARCH, "pri")
            tap(hasTestTag(RoleAssignTags.add(pri)))
            waitFor(hasTestTag(RoleAssignTags.holder(pri)))
            gone(hasTestTag(RoleAssignTags.add(pri)))
            tap(hasTestTag(RoleAssignTags.remove(pri)))
            gone(hasTestTag(RoleAssignTags.holder(pri)))
            waitFor(hasTestTag(RoleAssignTags.add(pri)))
            back(owner)
            waitFor(hasTestTag(RoleSettingsTags.CREATE))
            back(owner)
            back(owner)
            waitFor(menu)

            // pri's long press in the members sheet > Manage roles: tick the role, then untick it.
            openMembers()
            val list = hasTestTag(MembersText.LIST_TAG)
            compose.onNode(list, useUnmergedTree = true).performScrollToNode(hasText("pri"))
            // The home behind the sheet names pri too (a voice room's row): the sheet's one.
            val priRow = hasText("pri") and hasAnyAncestor(list)
            DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) { compose.onAllNodes(priRow, useUnmergedTree = true).fetchSemanticsNodes().size == 1 }
            compose.onNode(priRow, useUnmergedTree = true).whenStill(compose).performTouchInput { longClick() }
            tap(hasTestTag(ModerationText.MANAGE_ROLES_TAG) and hasClickAction())
            val box = hasText("device-assign") and hasClickAction()
            waitFor(box and SemanticsMatcher.expectValue(Toggle, ToggleableState.Off))
            compose.onNode(box).performScrollTo()
            tap(box)
            waitFor(box and SemanticsMatcher.expectValue(Toggle, ToggleableState.On) and isEnabledNode())
            tap(box)
            waitFor(box and SemanticsMatcher.expectValue(Toggle, ToggleableState.Off) and isEnabledNode())
            back(owner)

            // Tidy: the role goes, so the other tests' role counts hold.
            waitFor(menu)
            openMenu(expectInvite = true)
            tap(settings)
            openSection(CommunitySection.Roles)
            tap(made)
            tap(hasTestTag(RoleSettingsTags.DELETE))
            tap(hasText(RoleText.DELETE) and hasClickAction() and !hasTestTag(RoleSettingsTags.DELETE))
            gone(made)
            closeAndAwaitDetach(owner)
        } finally {
            // A failure part way leaves the role for the other tests' counts: core drops it (if it's still there).
            dropRole("device-assign")
        }
    }

    /** Deletes the first community's role [name] through core, if a session is up and the role is there. */
    private fun dropRole(name: String) = runCatching {
        val core = SemaphoreHost.current()?.host?.core() ?: return@runCatching
        val community = core.communities().firstOrNull { it.name == DeviceSignIn.FIRST_COMMUNITY } ?: return@runCatching
        DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) { core.roles(community.id).state !is LoadState.Loading }
        val role = core.roles(community.id).roles.firstOrNull { it.name == name } ?: return@runCatching
        runBlocking { core.deleteRole(community.id, role.id) }
    }

    private fun isEnabledNode() = SemanticsMatcher("is enabled") {
        !it.config.contains(androidx.compose.ui.semantics.SemanticsProperties.Disabled)
    }

    /** The open roles row sheet's "Position 3 of 7", as (3, 7). */
    private fun rolePosition(): Pair<Int, Int> {
        val line = hasText("Position ", substring = true) and hasAnyAncestor(hasTestTag(RoleSettingsTags.SHEET))
        waitFor(line)
        val (at, of) = texts(line).first { it.startsWith("Position ") }.removePrefix("Position ").split(" of ")
        return at.toInt() to of.toInt()
    }

    @Test
    @MainOnly // CommunityRolesStoreTest, RoleSettingsScreensTest
    fun anOwnerCreatesMovesRenamesAndDeletesARole() {
        val server = argument("server")
        val owner = signedInAs(server, "me")
        openMenu(expectInvite = true)
        tap(settings)
        openSection(CommunitySection.Roles)

        // Create role: a name and one permission; the page closes and the list has it.
        tap(hasTestTag(RoleSettingsTags.CREATE))
        type(RoleSettingsTags.EDIT_NAME, "device-role")
        val pin = hasTestTag(RoleSettingsTags.action("PIN_MESSAGE"))
        waitFor(pin)
        compose.onNode(pin).performScrollTo()
        compose.onNode(pin).whenStill(compose).performClick()
        tap(hasTestTag(SettingsTags.SAVE))
        gone(hasTestTag(RoleSettingsTags.EDIT_NAME))
        val made = hasText("device-role") and hasClickAction()
        tap(made)

        // One place, and the sheet stays open on it once core's list shows it.
        val (at, of) = rolePosition()
        if (at > 1) {
            tap(hasTestTag(RoleSettingsTags.MOVE_UP))
            DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) { rolePosition() == (at - 1) to of }
        } else {
            tap(hasTestTag(RoleSettingsTags.MOVE_DOWN))
            DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) { rolePosition() == (at + 1) to of }
        }

        // Edit role: a new name, saved.
        tap(hasTestTag(RoleSettingsTags.EDIT))
        type(RoleSettingsTags.EDIT_NAME, "device-renamed-role")
        tap(hasTestTag(SettingsTags.SAVE))
        waitFor(hasText(RoleText.SAVED))
        gone(hasTestTag(SettingsTags.SAVE))

        // Delete it from its editor: asked first, then the page closes and the list is without it.
        compose.onNode(hasTestTag(RoleSettingsTags.EDIT_DELETE)).performScrollTo()
        compose.onNode(hasTestTag(RoleSettingsTags.EDIT_DELETE)).whenStill(compose).performClick()
        tap(hasText(RoleText.DELETE) and hasClickAction() and !hasTestTag(RoleSettingsTags.EDIT_DELETE))
        gone(hasTestTag(RoleSettingsTags.EDIT_NAME))
        waitFor(hasTestTag(RoleSettingsTags.CREATE))
        gone(hasText("device-renamed-role") and hasClickAction())
        closeAndAwaitDetach(owner)
    }

    @Test
    fun anOwnerManagesAPrivateChannelsMembersAndItsWebhooks() {
        val server = argument("server")
        val pri = argument("author")
        val owner = signedInAs(server, "me")
        // A private text channel, from the home's "+".
        tap(hasTestTag(LoungeTags.CREATE_CHANNEL))
        type(ChannelSettingsTags.CREATE_NAME, "device-private")
        tap(hasTestTag(ChannelSettingsTags.CREATE_PRIVATE))
        tap(hasTestTag(ChannelSettingsTags.CREATE_SUBMIT))
        gone(hasTestTag(ChannelSettingsTags.CREATE_SHEET))
        waitFor(hasText("device-private", substring = true))
        back(owner)
        waitFor(menu)

        // Settings > Private channels > its Members: add pri, then remove her (asked first).
        openMenu(expectInvite = true)
        tap(settings)
        openSection(CommunitySection.PrivateChannels)
        tap(hasText("device-private") and hasClickAction())
        type(ChannelAccessTags.SEARCH, "pri")
        tap(hasTestTag(ChannelAccessTags.add(pri)))
        waitFor(hasTestTag(ChannelAccessTags.member(pri)))
        tap(hasTestTag(ChannelAccessTags.remove(pri)))
        tap(hasText(PrivateMembersText.REMOVE) and hasClickAction())
        gone(hasTestTag(ChannelAccessTags.member(pri)))
        back(owner)
        back(owner)

        // Settings > Channels > its row > Webhooks: make one; its URL is shown once.
        openSection(CommunitySection.Channels)
        val row = hasText("device-private") and hasClickAction()
        tap(row)
        tap(hasTestTag(ChannelSettingsTags.WEBHOOKS))
        type(ChannelAccessTags.WEBHOOK_NAME, "device-hook")
        tap(hasTestTag(ChannelAccessTags.WEBHOOK_CREATE))
        waitFor(hasTestTag(ChannelAccessTags.SECRET))
        // Back with it never copied: asked first; Cancel keeps it.
        back(owner)
        waitFor(hasText(WebhookText.CLOSE_BODY))
        tap(hasText("Cancel") and hasClickAction())
        gone(hasText(WebhookText.CLOSE_BODY))
        tap(hasTestTag(ChannelAccessTags.SECRET_COPY))
        var clip = ""
        var sensitive = false
        DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) {
            owner.onActivity { activity ->
                val clipboard = activity.getSystemService(ClipboardManager::class.java)
                clip = clipboard?.primaryClip?.getItemAt(0)?.text?.toString().orEmpty()
                sensitive = clipboard?.primaryClipDescription?.extras?.getBoolean(ClipDescription.EXTRA_IS_SENSITIVE) == true
            }
            "/api/webhooks/" in clip
        }
        assertTrue("an absolute URL: $clip", clip.startsWith("http"))
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) assertTrue("copied as sensitive", sensitive)
        // Copied: Done closes it without asking.
        tap(hasTestTag(ChannelAccessTags.SECRET_DONE))
        gone(hasTestTag(ChannelAccessTags.SECRET))
        tap(hasContentDescription(WebhookText.deleteLabel("device-hook")))
        tap(hasText(WebhookText.DELETE) and hasClickAction())
        gone(hasContentDescription(WebhookText.deleteLabel("device-hook")))

        // Tidy up: the channel goes.
        back(owner)
        tap(row)
        tap(hasTestTag(ChannelSettingsTags.DELETE))
        tap(hasText(ChannelText.DELETE) and hasClickAction() and !hasTestTag(ChannelSettingsTags.DELETE))
        gone(row)
        closeAndAwaitDetach(owner)
    }

    @Test
    @MainOnly // CommunityAdminStoreTest, CommunityOverviewStoreTest, CommunityLeaveJvmTest
    fun anOwnerInvitesCopiesDeletesAndRenamesAMemberOnlyLeavesAndAModInvites() {
        val server = argument("server")

        // me: Invite people's link, copied.
        val owner = signedInAs(server, "me")
        openMenu(expectInvite = true)
        waitFor(settings)
        tap(invite)
        // The sheet's panel merges its text: the link is one of the sheet's lines.
        val sheet = hasText("/#/join/", substring = true) and hasAnyAncestor(hasTestTag(CommunitySettingsTags.INVITE_SHEET))
        waitFor(sheet)
        val url = texts(sheet).first { "/#/join/" in it }
        val code = url.substringAfterLast('/')
        tap(hasTestTag(CommunitySettingsTags.INVITE_COPY))
        var clip = ""
        DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) {
            owner.onActivity { activity ->
                clip = activity.getSystemService(ClipboardManager::class.java)?.primaryClip?.getItemAt(0)?.text?.toString().orEmpty()
            }
            clip == url
        }
        assertEquals(url, clip)
        back(owner)
        gone(hasTestTag(CommunitySettingsTags.INVITE_SHEET))

        // Community settings > Invites: the link is listed; deleting it takes it out.
        openMenu(expectInvite = true)
        tap(settings)
        openSection(CommunitySection.Invites)
        val row = hasTestTag(CommunitySettingsTags.invite(code))
        tap(row)
        tap(hasTestTag(CommunitySettingsTags.INVITE_DELETE))
        tap(hasText(InviteText.DELETE) and hasClickAction() and !hasTestTag(CommunitySettingsTags.INVITE_DELETE))
        gone(row)

        // Overview: a new name saves, and shows on the community's settings; then the old one back.
        back(owner)
        openSection(CommunitySection.Overview)
        rename("Couch Co-op HQ")
        back(owner)
        waitFor(hasText("Couch Co-op HQ"))
        openSection(CommunitySection.Overview)
        rename(DeviceSignIn.FIRST_COMMUNITY)
        closeAndAwaitDetach(owner)

        // pri, a Member: Leave community only.
        control(server, "sign_in_as", """{"username":"pri","userId":"${argument("author")}"}""")
        val member = signedInAs(server, "pri")
        openMenu(expectInvite = false)
        // Once her rights are known, the menu is final.
        waitFor(hasTestTag(CommunitySettingsTags.MENU_READY))
        assertTrue(compose.onAllNodes(invite).fetchSemanticsNodes().isEmpty())
        assertTrue(compose.onAllNodes(settings).fetchSemanticsNodes().isEmpty())
        closeAndAwaitDetach(member)

        // dropbear, a mod with CREATE_INVITE: Invite people and Leave (and settings > Invites).
        control(server, "sign_in_as", """{"username":"dropbear","userId":"${argument("mod")}"}""")
        val mod = signedInAs(server, "dropbear")
        openMenu(expectInvite = true)
        waitFor(settings)
        closeAndAwaitDetach(mod)
    }

    /** A WAV of [seconds] of quiet 8 kHz 8-bit mono: a clip the emulator's player and length reader both read. */
    private fun wav(seconds: Int): ByteArray {
        val samples = 8_000 * seconds
        return ByteBuffer.allocate(44 + samples).order(ByteOrder.LITTLE_ENDIAN).apply {
            put("RIFF".toByteArray()); putInt(36 + samples); put("WAVE".toByteArray())
            put("fmt ".toByteArray()); putInt(16); putShort(1); putShort(1); putInt(8_000); putInt(8_000); putShort(1); putShort(8)
            put("data".toByteArray()); putInt(samples)
            repeat(samples) { put(128.toByte()) }
        }.array()
    }

    @Test
    fun anOwnerUploadsAndDeletesCustomEmojiAndPreviewsAddsAndDeletesASound() {
        val server = argument("server")
        val owner = signedInAs(server, "me")
        val session = checkNotNull(SemaphoreHost.current())
        // Sign-in lands before the lists do.
        DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) {
            session.host.core().communities().any { it.name == DeviceSignIn.FIRST_COMMUNITY }
        }
        val communityId = session.host.core().communities().first { it.name == DeviceSignIn.FIRST_COMMUNITY }.id
        openMenu(expectInvite = true)
        tap(settings)
        openSection(CommunitySection.CustomEmoji)
        waitFor(hasTestTag(CommunityAssetsTags.EMOJI_UPLOAD))

        // The photo picker's answer, as the host hands it over: a real PNG.
        val bitmap = Bitmap.createBitmap(32, 32, Bitmap.Config.ARGB_8888).apply { eraseColor(android.graphics.Color.MAGENTA) }
        val png = ByteArrayOutputStream().also { bitmap.compress(Bitmap.CompressFormat.PNG, 100, it) }.toByteArray()
        val emoji = session.model.store.customEmoji(communityId)
        emoji.pick(PickedFile("Device Blob.png", png.size.toLong(), "image/png") { png })
        // The shortcode comes from the file's name; Upload sends it and the list draws it.
        waitFor(hasSetTextAction() and hasText("device_blob"))
        tap(hasTestTag(CommunityAssetsTags.EMOJI_SUBMIT))
        gone(hasTestTag(CommunityAssetsTags.EMOJI_SUBMIT))
        waitFor(hasText(":device_blob:"))
        // Its picture, from the session's image cache: drawn in the row, not the fallback glyph.
        val made = session.host.core().customEmoji(communityId).emojis.single { it.name == "device_blob" }
        DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) { session.images.image(made.fileId, false, null).value is ImageLoad.Ready }
        gone(hasText(ReactionText.CUSTOM_EMOJI) and hasAnyAncestor(hasTestTag(CommunityAssetsTags.emoji(made.id))))

        // The same shortcode again: the server refuses it, in its words, and the sheet stays.
        emoji.pick(PickedFile("Device Blob.png", png.size.toLong(), "image/png") { png })
        tap(hasTestTag(CommunityAssetsTags.EMOJI_SUBMIT))
        waitFor(hasText("An emoji named \":device_blob:\" already exists in this community"))
        back(owner)
        gone(hasTestTag(CommunityAssetsTags.EMOJI_SUBMIT))

        // Delete, asked first.
        tap(hasContentDescription(EmojiText.deleteLabel("device_blob")))
        tap(hasText(EmojiText.DELETE) and hasClickAction())
        gone(hasText(":device_blob:"))
        back(owner)

        // Settings > Soundboard: a picked 3-second WAV, heard before it goes up, then added.
        openSection(CommunitySection.Soundboard)
        waitFor(hasTestTag(CommunityAssetsTags.SOUND_ADD))
        val clip = wav(3)
        session.model.store.soundboardAdmin(communityId).pick(PickedFile("device horn.wav", clip.size.toLong(), "audio/x-wav") { clip })
        waitFor(hasSetTextAction() and hasText("device horn"))
        tap(hasContentDescription(SoundText.play("device horn.wav")))
        tap(hasContentDescription(SoundText.stop("device horn.wav")))
        waitFor(hasContentDescription(SoundText.play("device horn.wav")))
        tap(hasTestTag(CommunityAssetsTags.SOUND_SUBMIT))
        gone(hasTestTag(CommunityAssetsTags.SOUND_SUBMIT))
        waitFor(hasText("device horn"))

        // Played from the list (fetched from the server), stopped, then deleted.
        tap(hasContentDescription(SoundText.play("device horn")))
        tap(hasContentDescription(SoundText.stop("device horn")))
        waitFor(hasContentDescription(SoundText.play("device horn")))
        tap(hasContentDescription(SoundText.deleteLabel("device horn")))
        tap(hasText(SoundText.DELETE) and hasClickAction())
        gone(hasText("device horn"))
        closeAndAwaitDetach(owner)
    }

    /**
     * Settings > Members and Settings > Mention groups, as the owner: zara kicked from her row's
     * actions and added back with Add members; a mention group made with her, renamed, deleted.
     */
    @Test
    @MainOnly // MembersAdminStoresTest, MembersSettingsScreensTest
    fun anOwnerAddsAMemberAndManagesAMentionGroup() {
        val server = argument("server")
        val owner = signedInAs(server, "me")
        openMenu(expectInvite = true)
        tap(settings)
        openSection(CommunitySection.Members)

        // Her row (the filter finds her), then Kick from its actions.
        type(MembersSettingsTags.FILTER, "zara")
        val memberRow = SemanticsMatcher("a member's row") { node ->
            node.config.getOrNull(SemanticsProperties.TestTag)?.startsWith(MembersSettingsTags.member("")) == true
        }
        val zaraRow = memberRow and hasText("zara", substring = true, ignoreCase = true) and hasClickAction()
        tap(zaraRow)
        val kick = hasTestTag(ModerationText.rowTag(ModAction.Kick)) and hasClickAction()
        tap(kick)
        val dialog = hasTestTag(ModerationText.DIALOG_TAG)
        waitFor(dialog)
        tap(hasText(ModerationText.confirm(ModerationDialogKind.Kick)) and hasClickAction() and hasAnyAncestor(dialog))
        gone(dialog)
        waitFor(hasText(MembersSettingsText.NO_MATCH))

        // Add members: found by username, added, and back in the list.
        type(MembersSettingsTags.SEARCH, "zara")
        tap(hasText(MembersSettingsText.ADD_BUTTON) and hasClickAction())
        waitFor(hasText(MembersSettingsText.ADDED))
        gone(hasText(MembersSettingsText.NO_MATCH))
        back(owner)

        // Mention groups: a new one with zara in it.
        openSection(CommunitySection.MentionGroups)
        tap(hasTestTag(MembersSettingsTags.GROUP_CREATE))
        type(MembersSettingsTags.GROUP_NAME, "device-group")
        type(MembersSettingsTags.GROUP_SEARCH, "zara")
        tap(hasTestTag(MembersSettingsTags.GROUP_ALL))
        waitFor(hasText(MentionGroupText.selected(1)))
        // At the form's foot, below the fold on a phone: scrolled to first.
        scrollTo(hasTestTag(MembersSettingsTags.GROUP_SUBMIT))
        tap(hasTestTag(MembersSettingsTags.GROUP_SUBMIT))
        val made = hasText(MentionGroupText.handle("device-group")) and hasClickAction()
        waitFor(made)
        waitFor(hasText(MentionGroupText.members(1)))

        // Renamed from its editor's bar.
        tap(made)
        type(MembersSettingsTags.GROUP_NAME, "device-crew")
        tap(hasTestTag(SettingsTags.SAVE))
        val renamed = hasText(MentionGroupText.handle("device-crew")) and hasClickAction()
        waitFor(renamed)

        // Deleted, asked first: gone from the list.
        tap(renamed)
        scrollTo(hasTestTag(MembersSettingsTags.GROUP_DELETE))
        tap(hasTestTag(MembersSettingsTags.GROUP_DELETE))
        tap(hasText(MentionGroupText.DELETE) and hasClickAction() and !hasTestTag(MembersSettingsTags.GROUP_DELETE))
        gone(renamed)
        closeAndAwaitDetach(owner)
    }
}
