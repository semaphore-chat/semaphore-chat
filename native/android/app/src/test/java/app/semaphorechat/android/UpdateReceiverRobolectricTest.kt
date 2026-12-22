// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.app.Application
import android.content.pm.PackageManager
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config

/** Below API 33 there is no not-exported flag: the install status receiver asks a permission. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [30], application = Application::class)
class UpdateReceiverRobolectricTest {
    @Test
    fun theStatusReceiverTakesOnlyThisAppsBroadcasts() {
        val app = RuntimeEnvironment.getApplication()
        val permission = "${app.packageName}.DYNAMIC_RECEIVER_NOT_EXPORTED_PERMISSION"
        // Robolectric doesn't grant install-time permissions; Android does.
        shadowOf(app).grantPermissions(permission)
        UpdateInstaller(app, launchConfirmation = {}, onResult = {}).watch(7)
        val registered = shadowOf(app).registeredReceivers.single {
            it.intentFilter.hasAction(UpdateInstaller.ACTION_INSTALL_STATUS)
        }
        assertEquals(permission, registered.broadcastPermission)
        // Declared by this app, so our own PendingIntent's sender holds it.
        val own = app.packageManager.getPackageInfo(app.packageName, PackageManager.GET_PERMISSIONS)
        assertEquals(1, own.permissions.orEmpty().count { it.name == permission })
        assertEquals(1, own.requestedPermissions.orEmpty().count { it == permission })
    }
}
