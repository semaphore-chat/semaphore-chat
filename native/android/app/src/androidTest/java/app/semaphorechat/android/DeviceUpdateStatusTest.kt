// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.app.PendingIntent
import android.content.Intent
import android.content.pm.PackageManager
import android.content.pm.PackageInstaller
import android.os.Build
import android.os.ParcelFileDescriptor
import android.os.SystemClock
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import java.io.File
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeFalse
import org.junit.Assume.assumeTrue
import org.junit.Test
import org.junit.runner.RunWith

/**
 * The install status receiver on a real system: the status sent through the app's own
 * PendingIntent (how the installer sends it) arrives, one from another uid (the shell) does not.
 */
@RunWith(AndroidJUnit4::class)
class DeviceUpdateStatusTest {
    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val context = instrumentation.targetContext

    /**
     * Android's prompt never answered: it says nothing more, and only the session shows that nothing
     * goes on. The app's own APK, and no permission to install it, so nothing is ever installed.
     */
    @Test
    fun anUnansweredInstallPromptIsNoticed() {
        assumeFalse("this app may install packages here", UpdateInstaller.canInstall(context))
        assumeTrue("an idle session says nothing before Android 14", Build.VERSION.SDK_INT >= 34)
        val results = LinkedBlockingQueue<InstallResult>()
        val apk = File(context.cacheDir, "prompt-test.apk")
        File(context.applicationInfo.sourceDir).copyTo(apk, overwrite = true)
        val installer = UpdateInstaller(context, launchConfirmation = {}, onResult = { results.add(it) })
        try {
            instrumentation.runOnMainSync { installer.install(apk) }
            assertEquals(InstallResult.AwaitingUser, results.poll(60, TimeUnit.SECONDS))
            val until = SystemClock.elapsedRealtime() + 10_000
            while (!installer.stalled() && SystemClock.elapsedRealtime() < until) SystemClock.sleep(50)
            assertTrue("the install came to nothing", installer.stalled())
        } finally {
            instrumentation.runOnMainSync { installer.discard() }
            apk.delete()
        }
        // Android drops an abandoned session a moment later.
        val sessions = context.packageManager.packageInstaller
        val until = SystemClock.elapsedRealtime() + 10_000
        while (sessions.mySessions.isNotEmpty() && SystemClock.elapsedRealtime() < until) SystemClock.sleep(50)
        assertEquals("sessions left (id, active)", emptyList<Any>(), sessions.mySessions.map { it.sessionId to it.isActive })
    }

    @Test
    fun onlyTheAppsOwnStatusArrives() {
        val results = LinkedBlockingQueue<InstallResult>()
        val session = 4242

        fun watch() = instrumentation.runOnMainSync {
            UpdateInstaller(context, launchConfirmation = {}, onResult = { results.add(it) }).watch(session)
        }
        // What the receiver asks of a sender below API 33: granted to this app at install.
        assertEquals(
            PackageManager.PERMISSION_GRANTED,
            context.checkSelfPermission("${context.packageName}.DYNAMIC_RECEIVER_NOT_EXPORTED_PERMISSION"),
        )
        watch()
        val command = "am broadcast -a ${UpdateInstaller.ACTION_INSTALL_STATUS} -p ${context.packageName}" +
            " --ei ${PackageInstaller.EXTRA_SESSION_ID} $session" +
            " --ei ${PackageInstaller.EXTRA_STATUS} ${PackageInstaller.STATUS_SUCCESS}"
        ParcelFileDescriptor.AutoCloseInputStream(instrumentation.uiAutomation.executeShellCommand(command))
            .use { it.readBytes() }
        assertNull("a status from another uid", results.poll(3, TimeUnit.SECONDS))

        val status = Intent(UpdateInstaller.ACTION_INSTALL_STATUS).setPackage(context.packageName)
            .putExtra(PackageInstaller.EXTRA_SESSION_ID, session)
            .putExtra(PackageInstaller.EXTRA_STATUS, PackageInstaller.STATUS_FAILURE_ABORTED)
        val flags = PendingIntent.FLAG_UPDATE_CURRENT or
            if (Build.VERSION.SDK_INT >= 31) PendingIntent.FLAG_MUTABLE else 0
        PendingIntent.getBroadcast(context, session, status, flags).send()
        assertEquals(
            InstallResult.Failed(UpdateInstaller.installFailureMessage(PackageInstaller.STATUS_FAILURE_ABORTED, null)),
            results.poll(10, TimeUnit.SECONDS),
        )
    }
}
