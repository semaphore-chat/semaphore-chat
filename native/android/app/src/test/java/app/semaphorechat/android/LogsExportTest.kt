// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import java.io.File
import java.nio.file.Files
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** The log export's cache cleanup and the `about.txt` text, with no Android or native runtime. */
class LogsExportTest {
    @Test
    fun prepareExportFileReplacesEarlierExports() {
        val cache = Files.createTempDirectory("semaphore-logs-export").toFile()
        try {
            val dir = File(cache, LOGS_EXPORT_DIR).apply { mkdirs() }
            File(dir, "semaphore-logs-old.zip").writeText("old")
            File(dir, "stale").apply { mkdirs() }.resolve("leftover.txt").writeText("stale")

            val file = prepareExportFile(cache, "semaphore-logs-20261216-120000.zip")

            assertEquals("semaphore-logs-20261216-120000.zip", file.name)
            assertEquals(LOGS_EXPORT_DIR, file.parentFile?.name)
            assertTrue(file.parentFile?.isDirectory == true)
            assertFalse(File(dir, "semaphore-logs-old.zip").exists())
            assertFalse(File(dir, "stale").exists())
        } finally {
            cache.deleteRecursively()
        }
    }

    @Test
    fun aboutTextNamesTheBuildDeviceLevelAndDebugState() {
        val off = logsAboutText("1.2.3", "15", 35, "Google Pixel 8", "info", debugLogging = false)
        assertTrue(off.contains("1.2.3"))
        assertTrue(off.contains("Android 15 (SDK 35)"))
        assertTrue(off.contains("Google Pixel 8"))
        assertTrue(off.contains("Log level: info"))
        assertTrue(off.contains("Debug logging: off"))

        val on = logsAboutText("1.2.3", "15", 35, "Google Pixel 8", "debug", debugLogging = true)
        assertTrue(on.contains("Log level: debug"))
        assertTrue(on.contains("Debug logging: on"))
    }
}
