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

/** The device's switch for a server without the synced setting: on until turned off, as the web reads an unset one. */
@RunWith(NativeSharingTestRunner::class)
@Config(sdk = [34], application = Application::class)
class PrefsRemoteContentTest {
    private fun prefs() = PrefsRemoteContent(
        RuntimeEnvironment.getApplication().getSharedPreferences(PrefsRemoteContent.FILE, Context.MODE_PRIVATE),
    )

    @Test
    fun unsetIsOn() {
        assertTrue(prefs().deviceSwitch)
    }

    @Test
    fun anExplicitOffStaysOff() {
        prefs().deviceSwitch = false
        assertFalse(prefs().deviceSwitch)
        prefs().deviceSwitch = true
        assertTrue(prefs().deviceSwitch)
    }
}
