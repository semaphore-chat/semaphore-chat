// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import androidx.compose.ui.test.ComposeTimeoutException
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.onLast
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextInput
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import app.semaphorechat.android.screens.FriendsData
import app.semaphorechat.android.screens.FriendsTab
import app.semaphorechat.android.screens.FriendsText
import app.semaphorechat.android.screens.InboxText
import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.Route
import java.io.File
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assume.assumeTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/**
 * Friends on the emulator (#1174), through the real activity and screens, the FFI and the fake
 * server's friends routes (the showcase scenario: friends, one request from chlo, one sent to
 * tomatillo): the inbox's Friends entry with its badge, accepting the request on Pending, adding
 * mateo by username, and blocking and unblocking a friend from their profile.
 *
 * The fake server serves one signed-in user, so the other side of each request is the scenario's,
 * not a second live client.
 */
// FriendsStoreTest, FriendsScreenTest
@MainOnly
@OptIn(ExperimentalTestApi::class)
@RunWith(AndroidJUnit4::class)
class DeviceFriendsTest {
    @get:Rule
    val compose = deviceComposeRule()

    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val context = instrumentation.targetContext
    private val arguments = InstrumentationRegistry.getArguments()

    @Before
    fun initNativeLib() {
        NativeLib.init(context)
    }

    private fun argument(name: String): String {
        val value = arguments.getString(name)
        assumeTrue("native/scripts/android-device-test.sh passes -e $name", value != null)
        return value!!
    }

    private fun waitFor(matcher: SemanticsMatcher) = DeviceUi.waitUntilAtLeastOneExists(compose, matcher, DeviceSignIn.timeoutMs)

    /**
     * Waits for state the screens drive: the inbox's Friends entry starts the friends read from a
     * LaunchedEffect, which runs only when a frame does. The compose rule's clock moves only while
     * the test waits through it, so this pumps frames; a Thread.sleep loop would leave the new
     * screen's effects unlaunched and the read never started.
     */
    private fun until(what: String, condition: () -> Boolean) {
        try {
            compose.waitUntil(DeviceSignIn.timeoutMs) { condition() }
        } catch (timeout: ComposeTimeoutException) {
            throw DeviceUi.timedOut(compose, "timed out waiting for $what", timeout)
        }
    }

    private fun click(matcher: SemanticsMatcher) {
        waitFor(matcher)
        compose.onNode(matcher).whenStill(compose).performClick()
    }

    private fun friends(model: AppModel): FriendsData? = (model.store.friends.model.value.data as? Load.Ready)?.value

    @Test
    fun aRequestIsAcceptedSomeoneIsAddedAndAFriendIsBlockedAndUnblocked() {
        val server = argument("server")
        runBlocking { SemaphoreHost.shutdownForTest() }
        listOf("core", "secrets", "e2ee-secrets", "last-community").forEach { File(context.noBackupFilesDir, it).deleteRecursively() }
        val scenario = ActivityScenario.launch(MainActivity::class.java)
        try {
            DeviceSignIn.signIn(compose, server)
            val model = checkNotNull(SemaphoreHost.current()).model

            // The dock's Inbox; above its tabs, the Friends entry with chlo's request on its badge.
            click(hasContentDescription(InboxText.TITLE, substring = true) and hasClickAction())
            until("the friends read") { friends(model)?.incoming?.size == 1 }
            waitFor(hasContentDescription(FriendsText.requests(1), substring = true))
            click(hasTestTag(FriendsText.ENTRY_TAG))
            until("Friends on top") { model.navigator.top == Route.Friends }

            // Pending (no count on the tab: the Incoming header carries it): chlo's request, accepted.
            click(hasContentDescription(FriendsText.tab(FriendsTab.Pending)) and hasClickAction())
            click(hasContentDescription("${FriendsText.ACCEPT} chlo"))
            until("chlo a friend") { friends(model)?.let { data -> data.incoming.isEmpty() && data.friends.any { it.person.username == "chlo" } } == true }

            // Add friend: mateo by username.
            click(hasContentDescription(FriendsText.ADD_FRIEND) and hasClickAction())
            // By its name: the Pending tab under the sheet has a search field too.
            val username = hasSetTextAction() and hasContentDescription(FriendsText.USERNAME)
            waitFor(username)
            compose.onNode(username).performTextInput("mateo")
            click(hasText(FriendsText.ADD) and hasClickAction())
            until("the request to mateo") { friends(model)?.outgoing?.any { it.person.username == "mateo" } == true }
            waitFor(hasText(FriendsText.SENT))
            scenario.onActivity { it.onBackPressedDispatcher.onBackPressed() }
            assertEquals(Route.Friends, model.navigator.top)

            // dropbear's profile from the All tab: Block, confirmed.
            click(hasContentDescription(FriendsText.tab(FriendsTab.All)) and hasClickAction())
            click(hasText("dropbear") and hasClickAction())
            click(hasText(FriendsText.BLOCK) and hasClickAction())
            waitFor(hasText(FriendsText.blockTitle("dropbear")))
            compose.onAllNodes(hasText(FriendsText.BLOCK) and hasClickAction()).onLast().whenStill(compose).performClick()
            until("dropbear blocked") {
                friends(model)?.let { data -> data.blocked.any { it.person.username == "dropbear" } && data.friends.none { it.person.username == "dropbear" } } == true
            }
            // Unblock, on the same profile.
            click(hasText(FriendsText.UNBLOCK) and hasClickAction())
            until("dropbear unblocked") { friends(model)?.blocked?.none { it.person.username == "dropbear" } == true }
        } finally {
            runCatching { scenario.close() }
            runBlocking { SemaphoreHost.shutdownForTest() }
        }
    }
}
