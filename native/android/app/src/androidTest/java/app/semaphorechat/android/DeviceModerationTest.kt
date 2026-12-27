// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.view.View
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performScrollToNode
import androidx.compose.ui.test.performTextReplacement
import androidx.compose.ui.test.performTouchInput
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import io.livekit.android.AudioOptions
import io.livekit.android.LiveKit
import io.livekit.android.LiveKitOverrides
import io.livekit.android.audio.NoAudioHandler
import io.livekit.android.room.Room
import app.semaphorechat.android.fakecontrol.fakeControl
import app.semaphorechat.android.screens.CommunitySection
import app.semaphorechat.android.screens.CommunitySettingsTags
import app.semaphorechat.android.screens.LogKind
import app.semaphorechat.android.screens.LoungeText
import app.semaphorechat.android.screens.ModerationSettingsText
import app.semaphorechat.android.screens.ModerationTab
import androidx.compose.ui.test.hasContentDescription
import app.semaphorechat.android.screens.MembersText
import app.semaphorechat.android.screens.ModAction
import app.semaphorechat.android.screens.ModerationDialogKind
import app.semaphorechat.android.screens.ModerationText
import app.semaphorechat.android.screens.MUTE_FOR_ME
import app.semaphorechat.android.screens.VIEW_PROFILE
import app.semaphorechat.android.screens.ProfileText
import java.io.File
import java.nio.ByteBuffer
import java.security.MessageDigest
import java.util.UUID
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withContext
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/**
 * Moderation on the emulator (#1190), through the real activity and screens, the FFI and the fake
 * server's moderation routes, in Couch Co-op. The scenario's `me` owns the instance, and an owner
 * passes every permission check, so the test signs in as pri instead: an ordinary user, made a
 * Moderator (KICK_USER and TIMEOUT_USER, not BAN_USER) with the fake's `act_as` control, and put
 * back at the end:
 * - a long press on zara's row in the members sheet: Kick and Timeout, no Ban (a Moderator can't);
 *   Timeout, then (re-read from the server) Remove timeout;
 * - Samira, the community's admin, outranks a Moderator: her actions show, off, with why;
 * - zara's profile: Kick with a reason, and the profile closes once she is gone.
 *
 * And from a real call (`lk-stack.sh`'s LiveKit, diego (whom no other test moderates) as a second client of it): her sheet's rows
 * are a Moderator's in the call's community, Timeout and Remove timeout go through dialogs over
 * the sheet, View profile has the same group, and the sheet closes when she leaves.
 *
 * And Settings > Moderation (#1190, part 2), as pri made a Community Admin (VIEW_BAN_LIST,
 * UNBAN_USER and VIEW_MODERATION_LOGS, no BAN_USER): a ban the owner made (the fake's
 * `moderate_as`) is listed, Unban with a reason lifts it, and the log records it.
 */
// ModerationStoreTest, ModerationSettingsStoreTest, CallModerationRobolectricTest
@MainOnly
@OptIn(ExperimentalTestApi::class)
@RunWith(AndroidJUnit4::class)
class DeviceModerationTest {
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

    private fun waitFor(matcher: SemanticsMatcher) = DeviceUi.waitUntilAtLeastOneExists(compose, matcher, DeviceSignIn.timeoutMs)

    private fun gone(matcher: SemanticsMatcher) = DeviceUi.waitUntilDoesNotExist(compose, matcher, DeviceSignIn.timeoutMs)

    /** A Community settings section, scrolled to first: the list runs past the fold on a phone. */
    private fun openSection(section: CommunitySection) =
        DeviceUi.tapListRow(compose, hasTestTag(CommunitySettingsTags.section(section)), DeviceSignIn.timeoutMs)

    private fun tap(matcher: SemanticsMatcher) {
        waitFor(matcher)
        compose.onNode(matcher).whenStill(compose).performClick()
    }

    /** The scenario's readable id as the fake server serves it (`entity_uuid`: a UUIDv5). */
    private fun entity(readable: String): String {
        val namespace = ByteBuffer.allocate(16).putLong(0x5e3a9b0e00004000L).putLong(-0x7fff9a918b968b87L).array()
        val hash = MessageDigest.getInstance("SHA-1").digest(namespace + readable.toByteArray(Charsets.UTF_8))
        hash[6] = ((hash[6].toInt() and 0x0f) or 0x50).toByte()
        hash[8] = ((hash[8].toInt() and 0x3f) or 0x80).toByte()
        val buffer = ByteBuffer.wrap(hash, 0, 16)
        return UUID(buffer.long, buffer.long).toString()
    }

    /** The fake server's control API ([fakeControl]). */
    private fun control(server: String, name: String, json: String) {
        fakeControl(server, name, json)
    }

    private fun actAs(server: String, community: String, user: String, role: String) =
        control(server, "act_as", """{"communityId":"$community","userId":"$user","roleIds":["${entity(role)}"]}""")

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

    /** The members list: inside the sheet's merged node, so it is reached in the unmerged tree. */
    private val list = hasTestTag(MembersText.LIST_TAG)
    private fun member(name: String) = hasText(name) and hasClickAction()

    private fun waitUnmerged(matcher: SemanticsMatcher, timeoutMs: Long = DeviceSignIn.timeoutMs) =
        DeviceUi.waitUntil(compose, timeoutMs) { compose.onAllNodes(matcher, useUnmergedTree = true).fetchSemanticsNodes().isNotEmpty() }

    private fun listShown() = compose.onAllNodes(list, useUnmergedTree = true).fetchSemanticsNodes().isNotEmpty()
    private fun row(action: ModAction) = hasTestTag(ModerationText.rowTag(action)) and hasClickAction()
    private val dialog = hasTestTag(ModerationText.DIALOG_TAG)
    private fun confirm(kind: ModerationDialogKind) = hasText(ModerationText.confirm(kind)) and hasClickAction() and hasAnyAncestor(dialog)

    /**
     * Opens the home's members sheet. Right after sign-in the home's route can still settle (the
     * restored community), which starts its sheets closed again: a tap that lands then is lost,
     * so it is tried again, three times at most.
     */
    private fun openMembers() {
        val open = hasClickAction() and (hasText(" online", substring = true) or hasText(MembersText.OPEN))
        repeat(3) { attempt ->
            if (listShown()) return
            tap(open)
            try {
                waitUnmerged(list, 10_000)
                return
            } catch (e: AssertionError) {
                if (attempt == 2) throw e
            }
        }
    }

    /** Scrolls the members sheet to [name]'s row and long-presses it. */
    private fun longPress(name: String) {
        compose.onNode(list, useUnmergedTree = true).performScrollToNode(hasText(name))
        waitFor(member(name))
        compose.onNode(member(name)).whenStill(compose).performTouchInput { longClick() }
    }

    /** No row for [action] anywhere on screen (merged or not). */
    private fun noRow(action: ModAction) {
        assertTrue(compose.onAllNodes(hasTestTag(ModerationText.rowTag(action)), useUnmergedTree = true).fetchSemanticsNodes().isEmpty())
    }

    @Test
    fun aModeratorTimesOutAndLiftsItFromTheMembersAndKicksFromTheProfile() {
        val server = argument("server")
        val community = argument("community")
        val pri = argument("author")
        actAs(server, community, pri, "role-moderator-c-couch")
        control(server, "sign_in_as", """{"username":"pri","userId":"$pri"}""")
        runBlocking { SemaphoreHost.shutdownForTest() }
        listOf("core", "secrets", "e2ee-secrets", "last-community").forEach { File(context.noBackupFilesDir, it).deleteRecursively() }
        val scenario = ActivityScenario.launch(MainActivity::class.java)
        try {
            DeviceSignIn.signIn(compose, server, user = "pri")
            openMembers()

            // zara's long press: Kick and Timeout, and no Ban, which a Moderator lacks.
            longPress("zara")
            waitFor(row(ModAction.Kick))
            waitFor(row(ModAction.Timeout))
            noRow(ModAction.Ban)
            // Timeout, at its default length, with no reason.
            tap(row(ModAction.Timeout))
            waitFor(dialog)
            tap(confirm(ModerationDialogKind.Timeout))
            gone(dialog)

            // Back on the members sheet; her actions again, now read with the timeout.
            longPress("zara")
            waitFor(hasText(ModerationText.timedOut(""), substring = true))
            tap(row(ModAction.RemoveTimeout))
            tap(confirm(ModerationDialogKind.RemoveTimeout))
            gone(dialog)

            // Samira runs the community: a Moderator can't touch her, and is told why.
            longPress("Samira")
            waitFor(row(ModAction.Kick))
            compose.onNode(row(ModAction.Kick)).assertIsNotEnabled()
            compose.onNode(row(ModAction.Timeout)).assertIsNotEnabled()
            noRow(ModAction.Ban)
            waitFor(hasText(ModerationText.RANK))
            scenario.onActivity { it.onBackPressedDispatcher.onBackPressed() }
            waitUnmerged(list)

            // zara's profile: Kick, with a reason; she's gone, and so is her profile.
            compose.onNode(list, useUnmergedTree = true).performScrollToNode(hasText("zara"))
            tap(member("zara"))
            waitFor(hasTestTag(ProfileText.SHEET_TAG))
            // The group is at the profile's foot, below the fold on a phone: a tap aimed there
            // would land on the scrim and close the sheet.
            waitFor(row(ModAction.Kick))
            compose.onNode(row(ModAction.Kick)).performScrollTo()
            noRow(ModAction.Ban)
            tap(row(ModAction.Kick))
            waitFor(dialog)
            val reason = hasSetTextAction() and hasAnyAncestor(hasTestTag(ModerationText.REASON_TAG))
            waitUnmerged(reason)
            compose.onNode(reason, useUnmergedTree = true).performTextReplacement("device test")
            tap(confirm(ModerationDialogKind.Kick))
            gone(dialog)
            gone(hasTestTag(ProfileText.SHEET_TAG))
        } finally {
            // The rest of the run expects pri as the scenario has her.
            actAs(server, community, pri, "role-member-c-couch")
            closeAndAwaitDetach(scenario)
        }
    }

    @Test
    fun aModeratorTimesOutAndLiftsItFromTheCall() {
        val server = argument("server")
        val community = argument("community")
        val pri = argument("author")
        val room = argument("voiceChannel")
        val liveKit = LiveKitAdmin(argument("livekitUrl"), argument("livekitKey"), argument("livekitSecret"))
        actAs(server, community, pri, "role-moderator-c-couch")
        control(server, "sign_in_as", """{"username":"pri","userId":"$pri"}""")
        runBlocking { SemaphoreHost.shutdownForTest() }
        listOf("core", "secrets", "e2ee-secrets", "last-community").forEach { File(context.noBackupFilesDir, it).deleteRecursively() }
        val scenario = ActivityScenario.launch(MainActivity::class.java)
        var diego: Room? = null
        try {
            DeviceSignIn.signIn(compose, server, user = "pri")
            waitFor(hasText(LoungeText.VOICE))
            waitFor(hasText("Squad Up"))
            // The first voice room's Join is Squad Up's.
            waitFor(hasText("Join") and hasClickAction())
            compose.onAllNodes(hasText("Join") and hasClickAction())[0].whenStill(compose).performClick()
            waitFor(hasText("Join voice"))
            compose.onAllNodes(hasText("Join voice") and hasClickAction())[0].whenStill(compose).performClick()
            waitFor(hasText("Connected"))
            diego = joinAs(liveKit, room, entity("u-diego"), "diego")

            val tile = hasContentDescription("diego", substring = true, ignoreCase = true) and hasClickAction()
            waitFor(tile)
            compose.onAllNodes(tile)[0].whenStill(compose).performTouchInput { longClick() }
            waitFor(row(ModAction.Timeout))
            waitFor(row(ModAction.Kick))
            noRow(ModAction.Ban)
            compose.onNode(row(ModAction.Timeout)).performScrollTo()
            tap(row(ModAction.Timeout))
            waitFor(dialog)
            tap(confirm(ModerationDialogKind.Timeout))
            gone(dialog)

            // The same sheet, read again from the server.
            waitFor(row(ModAction.RemoveTimeout))
            compose.onNode(row(ModAction.RemoveTimeout)).performScrollTo()
            tap(row(ModAction.RemoveTimeout))
            tap(confirm(ModerationDialogKind.RemoveTimeout))
            gone(dialog)
            waitFor(row(ModAction.Timeout))

            // View profile: the call's community, so the same group.
            compose.onNode(hasText(VIEW_PROFILE) and hasClickAction()).performScrollTo()
            compose.onNode(hasText(VIEW_PROFILE) and hasClickAction()).whenStill(compose).performClick()
            waitFor(hasTestTag(ProfileText.SHEET_TAG))
            waitFor(row(ModAction.Kick))
            scenario.onActivity { it.onBackPressedDispatcher.onBackPressed() }
            gone(hasTestTag(ProfileText.SHEET_TAG))

            // Her options again; she leaves, and the sheet goes with her.
            compose.onAllNodes(tile)[0].whenStill(compose).performTouchInput { longClick() }
            waitFor(hasText(MUTE_FOR_ME))
            diego.disconnect()
            gone(hasText(MUTE_FOR_ME))
            tap(hasContentDescription("Leave call"))
            DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) { !CallService.running }
        } finally {
            diego?.let {
                it.disconnect()
                it.release()
            }
            actAs(server, community, pri, "role-member-c-couch")
            closeAndAwaitDetach(scenario)
        }
    }

    /** Another client in the call's LiveKit room as [identity], publishing nothing. */
    private fun joinAs(server: LiveKitAdmin, room: String, identity: String, name: String): Room = runBlocking {
        val joined = LiveKit.create(
            context.applicationContext,
            overrides = LiveKitOverrides(audioOptions = AudioOptions(audioHandler = NoAudioHandler(), disableCommunicationModeWorkaround = true)),
        )
        // As the app's own room (LiveKitRoomGateway).
        joined.enableMetrics = false
        withContext(Dispatchers.Main) { joined.connect(server.url, server.joinToken(room, identity, name)) }
        joined
    }

    @Test
    fun anAdminSeesABanInSettingsAndLiftsIt() {
        val server = argument("server")
        val community = argument("community")
        val pri = argument("author")
        val noah = entity("u-noah")
        // The ban to lift: the instance owner's (past rank, as the server lets them, #1278).
        control(server, "moderate_as", """{"moderatorId":"${entity("me")}","action":"ban","communityId":"$community","userId":"$noah","reason":"device test"}""")
        actAs(server, community, pri, "role-community-admin-c-couch")
        control(server, "sign_in_as", """{"username":"pri","userId":"$pri"}""")
        runBlocking { SemaphoreHost.shutdownForTest() }
        listOf("core", "secrets", "e2ee-secrets", "last-community").forEach { File(context.noBackupFilesDir, it).deleteRecursively() }
        val scenario = ActivityScenario.launch(MainActivity::class.java)
        try {
            DeviceSignIn.signIn(compose, server, user = "pri")
            // The community menu, once its rights are known; Community settings; Moderation.
            tap(hasContentDescription(LoungeText.menuLabel(DeviceSignIn.FIRST_COMMUNITY)))
            waitFor(hasTestTag(CommunitySettingsTags.MENU_READY))
            tap(hasTestTag(CommunitySettingsTags.MENU_SETTINGS))
            openSection(CommunitySection.Moderation)

            // Bans, the first tab: noah, with the reason, and Unban.
            val banned = hasTestTag(ModerationSettingsText.banTag(noah))
            waitFor(banned)
            waitFor(hasText("Reason: device test"))
            tap(hasTestTag(ModerationSettingsText.unbanTag(noah)))
            waitFor(dialog)
            val reason = hasSetTextAction() and hasAnyAncestor(hasTestTag(ModerationText.REASON_TAG))
            waitUnmerged(reason)
            compose.onNode(reason, useUnmergedTree = true).performTextReplacement("served their time")
            tap(confirm(ModerationDialogKind.Unban))
            gone(dialog)
            // Core reads the list again after the server answers: noah is gone from it.
            gone(banned)
            waitFor(hasText(ModerationSettingsText.NO_BANS))

            // The log has it, newest first.
            tap(hasContentDescription(ModerationTab.Log.label) and hasClickAction())
            waitFor(hasText(LogKind.Unban.label))
            waitFor(hasText("Reason: served their time", substring = true))
        } finally {
            actAs(server, community, pri, "role-member-c-couch")
            closeAndAwaitDetach(scenario)
        }
    }
}
