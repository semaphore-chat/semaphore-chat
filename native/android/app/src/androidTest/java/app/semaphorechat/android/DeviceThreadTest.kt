// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createEmptyComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.swipe
import androidx.compose.ui.test.swipeUp
import androidx.compose.ui.geometry.Offset
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import app.semaphorechat.android.kit.chat.ChatKitText
import app.semaphorechat.android.kit.chat.ComposerText
import app.semaphorechat.android.screens.ChatText
import app.semaphorechat.android.screens.ThreadText
import java.io.File
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/**
 * A thread on the emulator, through the real activity and screens against the fake server
 * native/scripts/android-device-test.sh runs: #general's "5 replies" opens the thread with its
 * parent and replies, a reply goes out from the thread's composer, Follow/Unfollow toggles, and
 * Back returns to the channel.
 */
@OptIn(ExperimentalTestApi::class)
@RunWith(AndroidJUnit4::class)
class DeviceThreadTest {
    @get:Rule
    val compose = createEmptyComposeRule()

    private val context = InstrumentationRegistry.getInstrumentation().targetContext
    private val arguments = InstrumentationRegistry.getArguments()

    @Before
    fun initNativeLib() {
        NativeLib.init(context)
    }

    /** The permission prompt would cover the screens this drives: it counts as asked already. */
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

    private fun waitFor(matcher: androidx.compose.ui.test.SemanticsMatcher, timeoutMs: Long = DeviceSignIn.timeoutMs) {
        compose.waitUntilAtLeastOneExists(matcher, timeoutMs)
    }

    /**
     * The [parent] row is loaded and its replies link lies inside the message list, in its upper
     * two thirds: clear of the list's edges, where a row can be composed but not drawn, and of
     * "Jump to latest", which floats over the bottom of the list.
     */
    private fun repliesOnScreen(parent: androidx.compose.ui.test.SemanticsMatcher): Boolean {
        if (compose.onAllNodes(parent).fetchSemanticsNodes().isEmpty()) return false
        val link = compose.onAllNodes(hasTestTag(ChatKitText.REPLIES_TAG)).fetchSemanticsNodes().singleOrNull() ?: return false
        val list = compose.onNode(hasTestTag(ChatText.LIST_TAG)).fetchSemanticsNode().boundsInRoot
        val bounds = link.boundsInRoot
        return bounds.height > 0f && bounds.top >= list.top && bounds.bottom <= list.top + list.height * 2f / 3f
    }

    @Test
    fun aThreadOpensFromItsRepliesSendsAndFollowsThenGoesBack() {
        val server = argument("server")
        runBlocking { SemaphoreHost.shutdownForTest() }
        listOf("core", "secrets", "last-community").forEach { File(context.noBackupFilesDir, it).deleteRecursively() }

        val scenario = ActivityScenario.launch(MainActivity::class.java)
        DeviceSignIn.signIn(compose, server)

        // Couch Co-op opens first; its #general.
        waitFor(hasText("general") and hasClickAction())
        compose.onNode(hasText("general") and hasClickAction()).whenStill(compose).performClick()
        waitFor(hasTestTag(ChatText.LIST_TAG))

        // The showcase's parent is above the rows the earlier device tests sent (thirty fillers and
        // more). A slow swipe of a third of the list, so no fling carries the parent past between
        // two looks: a fast swipeDown() could skip it when the older pages arrived quickly.
        //
        // Swiped until its "5 replies" is on screen, not merely in the semantics tree: the lazy
        // list keeps a row just past the viewport's edge composed, with bounds that are not where
        // it is drawn (seen at the list's bottom edge, under "Jump to latest", while the row was
        // above the top). A tap there opened nothing. How many rows #general has decides which
        // swipe brings the parent in, so a row added by another device test (#1210's shade reply)
        // was enough to make the old "it exists" check stop on that phantom.
        val parent = hasText("are we doing friday or not")
        var swipes = 0
        while (!repliesOnScreen(parent)) {
            compose.onNode(hasTestTag(ChatText.LIST_TAG)).whenStill(compose).performTouchInput {
                swipe(Offset(centerX, centerY - height / 6f), Offset(centerX, centerY + height / 6f), durationMillis = 400)
            }
            compose.waitForIdle()
            check(++swipes < 120) { "never reached the parent message" }
        }
        compose.onNode(hasTestTag(ChatKitText.REPLIES_TAG)).whenStill(compose).performClick()

        // The thread: its heading, the parent at the top, the replies under it.
        waitFor(hasText(ThreadText.TITLE))
        waitFor(parent)
        compose.onNode(parent).assertIsDisplayed()

        // "me" wrote one of the showcase's replies, so follows the thread: Follow/Unfollow
        // toggles both ways. (Before replying: the fake server's clock stands still, and a reply
        // and a choice made in the same millisecond would tie.)
        waitFor(hasContentDescription(ThreadText.UNFOLLOW))
        compose.onNode(hasContentDescription(ThreadText.UNFOLLOW)).whenStill(compose).performClick()
        waitFor(hasContentDescription(ThreadText.FOLLOW))
        compose.onNode(hasContentDescription(ThreadText.FOLLOW)).whenStill(compose).performClick()
        waitFor(hasContentDescription(ThreadText.UNFOLLOW))

        // A reply from the thread's composer.
        compose.onNodeWithTag(ComposerText.FIELD_TAG).performTextInput("a device thread reply")
        compose.onNode(hasContentDescription(ComposerText.SEND) and hasClickAction()).whenStill(compose).performClick()
        // The thread reads top-down: the reply lands at the bottom.
        val sent = hasText("a device thread reply")
        var down = 0
        while (compose.onAllNodes(sent).fetchSemanticsNodes().isEmpty()) {
            compose.onNode(hasTestTag(ThreadText.LIST_TAG)).whenStill(compose).performTouchInput { swipeUp() }
            compose.waitForIdle()
            check(++down < 12) { "the sent reply never appeared" }
        }

        // Back to the channel: the thread's heading is gone.
        scenario.onActivity { it.onBackPressedDispatcher.onBackPressed() }
        compose.waitForIdle()
        assertTrue(compose.onAllNodes(hasText(ThreadText.TITLE)).fetchSemanticsNodes().isEmpty())
        waitFor(parent)

        scenario.close()
        runBlocking { SemaphoreHost.shutdownForTest() }
    }
}
