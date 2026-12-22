// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import androidx.test.core.app.ApplicationProvider
import java.io.File
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** The composers' copies an earlier process left are swept once, never one this process holds (#1222). */
@RunWith(RobolectricTestRunner::class)
// A plain Application: the app's own loads the native library, which this needs none of.
@Config(sdk = [34], application = android.app.Application::class)
class OutgoingSweepRobolectricTest {
    @Test
    fun theFirstUseSweepsAndLaterOnesLeaveCopiesAlone() {
        val context = ApplicationProvider.getApplicationContext<android.app.Application>()
        val left = File(outgoingDir(context).apply { mkdirs() }, "left").apply { writeText("old") }
        ShareStore.forgetForTest()
        ShareStore.get(context)
        assertFalse(left.exists())
        val held = File(outgoingDir(context).apply { mkdirs() }, "held").apply { writeText("new") }
        ShareStore.get(context)
        assertTrue(held.exists())
    }
}
