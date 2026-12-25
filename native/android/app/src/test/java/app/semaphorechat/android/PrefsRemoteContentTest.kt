// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import android.app.Application
import android.content.Context
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config

/** A refused "off" outlives the process: it is read back from the device's preferences. */
@RunWith(NativeSharingTestRunner::class)
@Config(sdk = [34], application = Application::class)
class PrefsRemoteContentTest {
    private fun prefs() = PrefsRemoteContent(
        RuntimeEnvironment.getApplication().getSharedPreferences(PrefsRemoteContent.FILE, Context.MODE_PRIVATE),
    )

    @Test
    fun aPendingOffIsKeptPerAccountUntilCleared() {
        assertFalse(prefs().pendingOff("a"))
        prefs().setPendingOff("a", true)
        assertTrue(prefs().pendingOff("a"))
        assertFalse(prefs().pendingOff("b"))
        prefs().setPendingOff("a", false)
        assertFalse(prefs().pendingOff("a"))
    }
}
