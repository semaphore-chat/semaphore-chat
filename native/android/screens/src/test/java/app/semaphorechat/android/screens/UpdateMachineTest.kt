// Semaphore Chat's Android screens. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** The update state machine, and when a check is due, without a device. */
class UpdateMachineTest {
    private val update = UpdateInfo(
        version = "0.12.0",
        url = "https://example.org/semaphore-chat-native-0.12.0-android-arm64.apk",
        sha256 = "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08",
        size = 30_345_720,
        notesUrl = "https://example.org/releases/tag/v0.12.0",
    )

    @Test
    fun aCheckBecomingAnUpdateThenDownloadingVerifyingAndInstalling() {
        val machine = UpdateMachine()
        assertEquals(UpdateState.Idle, machine.state)
        machine.checkStarted()
        assertEquals(UpdateState.Checking, machine.state)
        machine.checked(update)
        assertEquals(UpdateState.Available(update), machine.state)
        machine.downloadStarted(update)
        assertEquals(UpdateState.Downloading(update, 0, update.size), machine.state)
        machine.downloadProgress(update, 1024, update.size)
        assertEquals(UpdateState.Downloading(update, 1024, update.size), machine.state)
        machine.downloaded(update)
        assertEquals(UpdateState.Verifying(update), machine.state)
        machine.verified(update)
        assertEquals(UpdateState.Installing(update), machine.state)
    }

    @Test
    fun aFeedWithNothingNewIsUpToDate() {
        val machine = UpdateMachine()
        machine.checkStarted()
        machine.checked(null)
        assertEquals(UpdateState.UpToDate, machine.state)
    }

    @Test
    fun aMissingInstallPermissionPausesBeforeInstalling() {
        val machine = UpdateMachine()
        machine.checked(update)
        machine.downloadStarted(update)
        machine.downloaded(update)
        machine.verified(update)
        machine.needsPermission(update)
        assertEquals(UpdateState.NeedsPermission(update), machine.state)
        // A check while the permission is missing leaves the waiting update alone.
        machine.checkStarted()
        assertEquals(UpdateState.NeedsPermission(update), machine.state)
    }

    @Test
    fun aHashMismatchFailsTheUpdate() {
        val machine = UpdateMachine()
        machine.checked(update)
        machine.downloadStarted(update)
        machine.downloaded(update)
        val problem = "The download was damaged, so it wasn't installed. Try again."
        machine.failed(update, problem)
        assertEquals(UpdateState.Failed(update, problem), machine.state)
        // Retry starts again from a check, not from the failed state.
        machine.checkStarted()
        assertEquals(UpdateState.Checking, machine.state)
    }

    @Test
    fun aDownloadInProgressIsNotResetByAScheduledCheck() {
        val machine = UpdateMachine()
        machine.checked(update)
        machine.downloadStarted(update)
        machine.downloadProgress(update, 512, update.size)
        machine.checkStarted()
        assertEquals(UpdateState.Downloading(update, 512, update.size), machine.state)
    }

    @Test
    fun progressIsClampedToWhatIsKnown() {
        val machine = UpdateMachine()
        machine.checked(update)
        machine.downloadProgress(update, -5, -1)
        assertEquals(UpdateState.Downloading(update, 0, 0), machine.state)
    }

    @Test
    fun aCheckIsDueOnlyWhenAutomaticAndSixHoursHavePassed() {
        val now = 1_800_000_000_000L
        assertTrue(updateCheckDue(automatic = true, enabled = true, lastChecked = 0, now = now))
        assertFalse(updateCheckDue(automatic = false, enabled = true, lastChecked = 0, now = now))
        assertFalse(updateCheckDue(automatic = true, enabled = false, lastChecked = 0, now = now))
        assertFalse(
            updateCheckDue(
                automatic = true,
                enabled = true,
                lastChecked = now - UPDATE_CHECK_INTERVAL_MS + 1,
                now = now,
            ),
        )
        assertTrue(
            updateCheckDue(
                automatic = true,
                enabled = true,
                lastChecked = now - UPDATE_CHECK_INTERVAL_MS,
                now = now,
            ),
        )
        // A clock that went backwards does not wait out the difference forever.
        assertTrue(updateCheckDue(automatic = true, enabled = true, lastChecked = now + 1, now = now))
    }

    @Test
    fun theBannerTextsNameTheVersionAndProgress() {
        assertEquals("Update available (0.12.0)", UpdateText.available("0.12.0"))
        assertEquals("Downloading update… 50%", UpdateText.downloading(50, 100))
        assertEquals("Downloading update…", UpdateText.downloading(1, 0))
    }
}
