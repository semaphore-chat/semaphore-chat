// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.app.Application
import android.content.pm.PackageInstaller
import app.semaphorechat.android.screens.UpdateInfo
import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** The download's size and SHA-256 checks, and what a refused install says. No device. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = Application::class)
class UpdateFilesRobolectricTest {
    private val hello = "hello"
    private val helloDigest = "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824"

    private fun file(text: String): File =
        File.createTempFile("update", ".apk").apply {
            deleteOnExit()
            writeText(text)
        }

    private fun info(size: Long, digest: String) = UpdateInfo(
        version = "0.12.0",
        url = "https://example.org/a.apk",
        sha256 = digest,
        size = size,
        notesUrl = null,
    )

    @Test
    fun theExactFileTheFeedSignedPasses() {
        val apk = file(hello)
        assertEquals(helloDigest, UpdateFiles.sha256(apk))
        assertNull(UpdateFiles.problem(apk, info(apk.length(), helloDigest)))
        // Case in the feed's hex digits doesn't matter.
        assertNull(UpdateFiles.problem(apk, info(apk.length(), helloDigest.uppercase())))
    }

    @Test
    fun aTruncatedDownloadIsRefusedBeforeHashing() {
        val apk = file(hello)
        val problem = UpdateFiles.problem(apk, info(apk.length() + 1, helloDigest))
        assertNotNull(problem)
        assertTrue(problem!!, problem!!.contains("didn't finish"))
    }

    @Test
    fun aFileThatIsNotWhatWasSignedIsRefused() {
        val apk = file("hello, but changed")
        val problem = UpdateFiles.problem(apk, info(apk.length(), helloDigest))
        assertNotNull(problem)
        assertTrue(problem!!, problem!!.contains("damaged"))
    }

    @Test
    fun aMissingDownloadIsRefused() {
        val gone = File.createTempFile("update", ".apk").apply { delete() }
        assertNotNull(UpdateFiles.problem(gone, info(10, helloDigest)))
    }

    @Test
    fun aSignatureMismatchSaysSoPlainly() {
        val message = UpdateInstaller.installFailureMessage(
            PackageInstaller.STATUS_FAILURE_INCOMPATIBLE,
            "INSTALL_FAILED_UPDATE_INCOMPATIBLE: Package app.semaphorechat.android signatures do not match previously installed version",
        )
        assertTrue(message, message.contains("same key"))
        assertTrue(message, message.contains("Uninstall"))
    }

    @Test
    fun otherFailuresKeepAndroidSDetailWhereItHelps() {
        val invalid = UpdateInstaller.installFailureMessage(
            PackageInstaller.STATUS_FAILURE_INVALID,
            "INSTALL_FAILED_INVALID_APK: the package is corrupt",
        )
        assertTrue(invalid, invalid.contains("isn't valid"))
        val storage = UpdateInstaller.installFailureMessage(PackageInstaller.STATUS_FAILURE_STORAGE, null)
        assertTrue(storage, storage.contains("storage"))
    }
}
