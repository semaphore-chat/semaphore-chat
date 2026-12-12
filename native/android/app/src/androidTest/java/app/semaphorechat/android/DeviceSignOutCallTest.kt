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
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createEmptyComposeRule
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import app.semaphorechat.android.screens.SignInText
import java.io.File
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotSame
import org.junit.Assume.assumeTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import uniffi.semaphore.VoiceJoinOptions
import uniffi.semaphore.VoiceStatus

/**
 * Each session's LiveKit room is released when it ends (#1260): sign out, sign in again, and a
 * call against the LiveKit stack of `native/scripts/android-device-test.sh` still connects, on the
 * new session's own room.
 */
@OptIn(ExperimentalTestApi::class)
@RunWith(AndroidJUnit4::class)
class DeviceSignOutCallTest {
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
    fun aCallConnectsAfterSigningOutAndInAgain() {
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
            first.close()
            runBlocking { SemaphoreHost.shutdownForTest() }
            listOf("core", "secrets", "last-community").forEach { File(context.noBackupFilesDir, it).deleteRecursively() }

            second = ActivityScenario.launch(MainActivity::class.java)
            DeviceSignIn.signIn(compose, server)
            val after = checkNotNull(SemaphoreHost.current())
            assertNotSame("a new session after signing in again", before, after)
            val core = after.host.core()
            runBlocking { core.joinVoiceWith(room, VoiceJoinOptions(muted = true, deafened = false)) }
            DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) { core.voice().status == VoiceStatus.CONNECTED }
            assertEquals(VoiceStatus.CONNECTED, core.voice().status)
            runBlocking { core.leaveVoice() }
            DeviceUi.waitUntil(compose, DeviceSignIn.timeoutMs) { core.voice().status == VoiceStatus.DISCONNECTED }
        } finally {
            runCatching { second?.close() }
            runCatching { first.close() }
            runBlocking { SemaphoreHost.shutdownForTest() }
        }
    }
}
