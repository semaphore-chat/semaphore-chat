// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.app.Application
import android.util.Log
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowLog

/** [AppLog]'s seam: with no native library installed it only writes to logcat, and a sink hears
 * the same lines once NativeLib has one. On [NativeSharingTestRunner] like every Robolectric test
 * here: it sorts first, and the sandbox it makes is the one the later tests at SDK 34 reuse. */
@RunWith(NativeSharingTestRunner::class)
@Config(sdk = [34], application = Application::class)
class AppLogTest {
    @Before
    fun clearSinkAndLog() {
        AppLog.installSink(null)
        ShadowLog.clear()
    }

    @After
    fun restoreSink() {
        AppLog.installSink(null)
    }

    @Test
    fun withoutANativeSinkItStillWritesToLogcat() {
        AppLog.i("SemaphoreTest", "hello")
        AppLog.w("SemaphoreTest", "careful", IllegalStateException("bad"))

        val logs = ShadowLog.getLogs()
        assertTrue(logs.any { it.tag == "SemaphoreTest" && it.msg == "hello" && it.type == Log.INFO })
        val warning = logs.single { it.tag == "SemaphoreTest" && it.msg == "careful" }
        assertEquals(Log.WARN, warning.type)
        assertNotNull(warning.throwable)
    }

    @Test
    fun anInstalledSinkReceivesEveryLevelAndTheThrowable() {
        val seen = mutableListOf<Triple<AppLogLevel, String, String>>()
        AppLog.installSink { level, tag, message -> seen += Triple(level, tag, message) }

        AppLog.d("SemaphoreTest", "debug")
        AppLog.i("SemaphoreTest", "info")
        AppLog.w("SemaphoreTest", "warn")
        AppLog.e("SemaphoreTest", "error", IllegalStateException("bad"))

        assertEquals(
            listOf(AppLogLevel.Debug, AppLogLevel.Info, AppLogLevel.Warn, AppLogLevel.Error),
            seen.map { it.first },
        )
        assertEquals(listOf("SemaphoreTest", "SemaphoreTest", "SemaphoreTest", "SemaphoreTest"), seen.map { it.second })
        assertTrue(seen[3].third.contains("error"))
        assertTrue(seen[3].third.contains("IllegalStateException"))
        assertEquals(4, ShadowLog.getLogs().count { it.tag == "SemaphoreTest" })
    }

    @Test
    fun aSinkThatThrowsDoesNotBreakTheCaller() {
        AppLog.installSink { _, _, _ -> throw IllegalStateException("native not ready") }
        AppLog.i("SemaphoreTest", "still safe")
        assertTrue(ShadowLog.getLogs().any { it.tag == "SemaphoreTest" && it.msg == "still safe" })
    }
}
