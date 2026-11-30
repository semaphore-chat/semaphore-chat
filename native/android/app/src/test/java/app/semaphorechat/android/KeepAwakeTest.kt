// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.app.Application
import android.net.wifi.WifiManager
import android.os.PowerManager
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowPowerManager

/** [KeepAwake]: both locks while a call runs, and nothing after two acquisitions or two stops. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = Application::class)
class KeepAwakeTest {
    private val app = RuntimeEnvironment.getApplication()
    private val power = app.getSystemService(PowerManager::class.java)
    private val wifi = app.getSystemService(WifiManager::class.java)
    private val keepAwake = KeepAwake(app)

    @Before
    fun forgetPreviousRun() = ShadowPowerManager.clearWakeLocks()

    @After
    fun releaseEverything() {
        keepAwake.set(false)
        ShadowPowerManager.clearWakeLocks()
    }

    @Test
    fun acquireAndReleaseAreIdempotent() {
        assertTrue(keepAwake.set(true))
        val wake = checkNotNull(ShadowPowerManager.getLatestWakeLock())
        assertTrue(wake.isHeld)
        assertEquals(1, shadowOf(wifi).activeLockCount)

        assertTrue("acquiring again took", keepAwake.set(true))
        assertTrue(wake.isHeld)
        assertEquals("not a second Wi-Fi lock", 1, shadowOf(wifi).activeLockCount)

        assertTrue(keepAwake.set(false))
        assertFalse(wake.isHeld)
        assertEquals(0, shadowOf(wifi).activeLockCount)

        assertTrue("releasing again is a no-op", keepAwake.set(false))
        assertFalse(wake.isHeld)
        assertEquals(0, shadowOf(wifi).activeLockCount)
    }

    @Test
    fun bothLocksAreReleasedOnStop() {
        keepAwake.set(true)
        val wake = checkNotNull(ShadowPowerManager.getLatestWakeLock())
        assertTrue(wake.isHeld)
        assertEquals(1, shadowOf(wifi).activeLockCount)

        keepAwake.set(false)
        assertFalse("the CPU may sleep again", wake.isHeld)
        assertEquals("the Wi-Fi lock is gone too", 0, shadowOf(wifi).activeLockCount)
    }
}
