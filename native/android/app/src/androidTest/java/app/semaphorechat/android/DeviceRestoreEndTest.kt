// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.Manifest
import android.os.Build
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import app.semaphorechat.android.screens.StartState
import java.io.File
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assume.assumeTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/**
 * A start whose restore brings no session back, as [SemaphoreHost] wires it, with the real
 * Keystore store: an empty store ends push and the pushed ring; one that can't be read ends
 * neither.
 */
@OptIn(ExperimentalTestApi::class)
@RunWith(AndroidJUnit4::class)
class DeviceRestoreEndTest {
    @get:Rule
    val compose = deviceComposeRule()

    private val context = InstrumentationRegistry.getInstrumentation().targetContext
    private val secrets = File(context.noBackupFilesDir, "secrets")
    private val strictSecrets = File(context.noBackupFilesDir, "e2ee-secrets")

    @After
    fun leaveNothingBehind() {
        runBlocking { SemaphoreHost.shutdownForTest() }
        secrets.deleteRecursively()
        strictSecrets.deleteRecursively()
        PrefsPushStore(context).clear()
        LastPushedRing.clear()
        RingTokens.clear()
    }

    /** Signs in, ends the process's session and breaks the store with [damage]; then starts again. */
    private fun restartAfter(damage: (File) -> Unit): PushOwner {
        val server = InstrumentationRegistry.getArguments().getString("server")
        assumeTrue("native/scripts/android-device-test.sh passes -e server", server != null)
        runBlocking { SemaphoreHost.shutdownForTest() }
        secrets.deleteRecursively()
        strictSecrets.deleteRecursively()
        // Else a fresh install's permission dialog covers the screens.
        if (Build.VERSION.SDK_INT >= 33) {
            InstrumentationRegistry.getInstrumentation().uiAutomation
                .grantRuntimePermission(context.packageName, Manifest.permission.POST_NOTIFICATIONS)
        }
        // No remembered server: the connect screen starts empty.
        File(context.noBackupFilesDir, "core").deleteRecursively()
        ActivityScenario.launch(MainActivity::class.java).use {
            DeviceSignIn.signIn(compose, server!!)
        }
        runBlocking { SemaphoreHost.shutdownForTest() }
        val owner = PushOwner(server!!, "me")
        PrefsPushStore(context).owner = owner
        val now = System.currentTimeMillis()
        LastPushedRing.put(Ring("dm-held", "Priya", "u-priya", "Priya", false, now, now + RING_MS, "tok"))
        RingTokens.put("dm-held", "tok")
        val sealed = secrets.listFiles().orEmpty().filter { it.name.endsWith(".sealed") }
        assertEquals("the server's device id, the shared one and its server, and the refresh token", 4, sealed.size)
        sealed.forEach(damage)
        val session = runBlocking { SemaphoreHost.get(context) }
        val deadline = System.nanoTime() + DeviceSignIn.timeoutMs * 1_000_000
        while (session.model.start.value.let { it !is StartState.Starting && it !is StartState.Unreachable }) {
            check(System.nanoTime() < deadline) { "the restore did not end: ${session.model.start.value}" }
            Thread.sleep(50)
        }
        return owner
    }

    @Test
    fun anEmptyStoreEndsPushAndTheHeldRing() {
        restartAfter { it.delete() }
        assertNull(PrefsPushStore(context).owner)
        assertNull(LastPushedRing.held)
        assertNull(RingTokens.get("dm-held"))
    }

    @Test
    fun aStoreThatCantBeReadEndsNeither() {
        // A folder in the file's place: the read fails, as a Keystore error does.
        val owner = restartAfter { file ->
            file.delete()
            file.mkdir()
        }
        val start = runBlocking { SemaphoreHost.get(context) }.model.start.value
        assertEquals(StartState.STORE_UNREADABLE, (start as? StartState.Unreachable)?.code)
        assertEquals(owner, PrefsPushStore(context).owner)
        assertNotNull(LastPushedRing.held)
        assertEquals("tok", RingTokens.get("dm-held"))
    }
}
