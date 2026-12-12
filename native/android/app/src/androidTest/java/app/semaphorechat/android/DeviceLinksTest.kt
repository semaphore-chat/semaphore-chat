// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createEmptyComposeRule
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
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
 * `semaphore://` links on the emulator (#1177), each opened the way another app opens one: `am
 * start -a android.intent.action.VIEW -d <link>`, so the manifest's filter is what resolves it.
 * Cold and signed out, a channel link waits for the sign-in and then opens; warm, a DM link, the
 * DM list, a community this account is not in (it says so and stays), and a malformed link (it
 * does nothing).
 */
@OptIn(ExperimentalTestApi::class)
@RunWith(AndroidJUnit4::class)
class DeviceLinksTest {
    @get:Rule
    val compose = createEmptyComposeRule()

    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val context = instrumentation.targetContext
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

    /** What another app does: an implicit VIEW intent, resolved by the manifest. */
    private fun amStart(link: String) {
        val command = "am start -a android.intent.action.VIEW -c android.intent.category.BROWSABLE -d $link"
        instrumentation.uiAutomation.executeShellCommand(command).close()
    }

    private fun top(): Route? = SemaphoreHost.current()?.model?.navigator?.top

    private fun waitForRoute(what: String, route: Route) {
        DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) { top() == route }
        assertEquals(what, route, top())
    }

    @Test
    fun linksFromAnotherAppOpenTheirPlaces() {
        val server = argument("server")
        val community = argument("community")
        val channel = argument("channel")
        val dmGroup = argument("dmGroup")
        runBlocking { SemaphoreHost.shutdownForTest() }
        listOf("core", "secrets", "last-community").forEach { File(context.noBackupFilesDir, it).deleteRecursively() }

        // Cold and signed out: the app opens on Connect, and the channel opens after the sign-in.
        amStart("semaphore://community/$community/channel/$channel")
        DeviceSignIn.signIn(compose, server, target = hasText(DeviceSignIn.FIRST_COMMUNITY) or hasText("general"))
        waitForRoute("the linked channel, after the sign-in", Route.Channel(community, channel))

        // Warm: a DM, then the DM list.
        amStart("semaphore://direct-messages/$dmGroup")
        waitForRoute("the linked DM", Route.Dm(dmGroup))
        amStart("semaphore://direct-messages")
        waitForRoute("the DM list", Route.Inbox)

        // A community this account is not in: nothing opens, and it says so.
        amStart("semaphore://community/$community")
        waitForRoute("the linked community", Route.Community(community))
        amStart("semaphore://community/00000000-0000-4000-8000-00000000dead")
        DeviceUi.waitUntilAtLeastOneExists(compose, hasText(LINK_NO_ACCESS), DeviceSignIn.timeoutMs)
        assertEquals(Route.Community(community), top())

        // Malformed: ignored.
        amStart("semaphore://community/..%2F..%2Fetc")
        amStart("semaphore://community:80/$community")
        compose.waitForIdle()
        assertEquals(Route.Community(community), top())
        runBlocking { SemaphoreHost.shutdownForTest() }
    }
}
