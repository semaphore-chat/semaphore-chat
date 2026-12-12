// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.content.Context
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.junit4.createEmptyComposeRule
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import app.semaphorechat.android.screens.SignInText
import java.io.File
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotSame
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import uniffi.semaphore.VoiceJoinOptions
import uniffi.semaphore.VoiceStatus

/**
 * A call connects against the LiveKit stack of `native/scripts/android-device-test.sh` in the two
 * ways an account's room is reused (#1260):
 *  - in the app, signing out keeps the session and its room: sign in again on the same session
 *    and the call connects;
 *  - when a session is closed (only the device tests do, with `shutdownForTest`), its room is
 *    released, and a new session's room, made after that, still connects.
 */
@OptIn(ExperimentalTestApi::class)
@RunWith(AndroidJUnit4::class)
class DeviceSessionRoomTest {
    @get:Rule
    val compose = createEmptyComposeRule()

    private val context: Context = InstrumentationRegistry.getInstrumentation().targetContext
    private val arguments = InstrumentationRegistry.getArguments()
    private val room = arguments.getString("voiceChannel").orEmpty()

    @Before
    fun freshStart() {
        context.getSharedPreferences(NotificationPermission.PREFS, Context.MODE_PRIVATE)
            .edit().putBoolean(NotificationPermission.ASKED, true).commit()
        runBlocking { SemaphoreHost.shutdownForTest() }
        listOf("core", "secrets", "last-community").forEach { File(context.noBackupFilesDir, it).deleteRecursively() }
    }

    @Test
    fun aCallConnectsOnARoomMadeAfterTheClosedSessionsRoomWasReleased() {
        val server = arguments.getString("server")
        assumeTrue("native/scripts/android-device-test.sh passes the server and the LiveKit stack", server != null && room.isNotEmpty())
        val first = ActivityScenario.launch(MainActivity::class.java)
        var second: ActivityScenario<MainActivity>? = null
        try {
            DeviceSignIn.signIn(compose, server!!)
            val before = checkNotNull(SemaphoreHost.current())
            runBlocking { before.host.core().signOut() }
            DeviceUi.waitUntilAtLeastOneExists(compose, hasText(SignInText.SIGN_IN) and hasClickAction(), DeviceSignIn.timeoutMs)
            // The session ends and its gateway's room is released, as when the process's session is
            // closed; the next sign-in builds a session, gateway and LiveKit room of its own.
            closeAndAwaitDetach(first)
            runBlocking { SemaphoreHost.shutdownForTest() }
            listOf("core", "secrets", "last-community").forEach { File(context.noBackupFilesDir, it).deleteRecursively() }

            second = ActivityScenario.launch(MainActivity::class.java)
            DeviceSignIn.signIn(compose, server)
            assertTrue("the closed session's room was released", before.gatewayReleased)
            val after = checkNotNull(SemaphoreHost.current())
            assertFalse("the new session's room is live", after.gatewayReleased)
            assertNotSame("a new session after signing in again", before, after)
            val core = after.host.core()
            runBlocking { core.joinVoiceWith(room, VoiceJoinOptions(muted = true, deafened = false)) }
            DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) { core.voice().status == VoiceStatus.CONNECTED }
            assertEquals(VoiceStatus.CONNECTED, core.voice().status)
            runBlocking { core.leaveVoice() }
            DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) { core.voice().status == VoiceStatus.DISCONNECTED }
        } finally {
            runCatching { second?.let(::closeAndAwaitDetach) }
            runCatching { first.close() }
            runBlocking { SemaphoreHost.shutdownForTest() }
        }
    }

    @Test
    fun aCallConnectsAfterSigningOutAndInAgainOnTheSameSession() {
        val server = arguments.getString("server")
        assumeTrue("native/scripts/android-device-test.sh passes the server and the LiveKit stack", server != null && room.isNotEmpty())
        val scenario = ActivityScenario.launch(MainActivity::class.java)
        try {
            DeviceSignIn.signIn(compose, server!!)
            val session = checkNotNull(SemaphoreHost.current())
            runBlocking { session.host.core().signOut() }
            DeviceUi.waitUntilAtLeastOneExists(compose, hasText(SignInText.SIGN_IN) and hasClickAction(), DeviceSignIn.timeoutMs)

            // The sign-in form again, on the same session: the server is remembered.
            val fields = compose.onAllNodes(hasSetTextAction())
            fields[0].performTextInput("me")
            fields[1].performTextInput("pw")
            compose.onNode(hasText(SignInText.SIGN_IN) and hasClickAction()).whenStill(compose).performClick()
            DeviceUi.waitUntilAtLeastOneExists(compose, hasText(DeviceSignIn.FIRST_COMMUNITY), DeviceSignIn.timeoutMs)

            assertSame("signing out in the app keeps the session", session, SemaphoreHost.current())
            assertFalse("and its room", session.gatewayReleased)
            val core = session.host.core()
            runBlocking { core.joinVoiceWith(room, VoiceJoinOptions(muted = true, deafened = false)) }
            DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) { core.voice().status == VoiceStatus.CONNECTED }
            assertEquals(VoiceStatus.CONNECTED, core.voice().status)
            runBlocking { core.leaveVoice() }
            DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) { core.voice().status == VoiceStatus.DISCONNECTED }
        } finally {
            runCatching { closeAndAwaitDetach(scenario) }
            runBlocking { SemaphoreHost.shutdownForTest() }
        }
    }

    /** Closes the activity and returns once its window detached: the next test's compose must not reach the old layout. */
    private fun closeAndAwaitDetach(scenario: ActivityScenario<MainActivity>) {
        val detached = java.util.concurrent.CountDownLatch(1)
        scenario.onActivity { activity ->
            activity.window.decorView.addOnAttachStateChangeListener(object : android.view.View.OnAttachStateChangeListener {
                override fun onViewAttachedToWindow(v: android.view.View) = Unit
                override fun onViewDetachedFromWindow(v: android.view.View) = detached.countDown()
            })
        }
        scenario.close()
        check(detached.await(30, java.util.concurrent.TimeUnit.SECONDS)) { "the closed activity's window was never detached" }
    }
}
