// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import android.app.Application
import app.semaphorechat.android.screens.UpdateInfo
import app.semaphorechat.android.screens.UpdateState
import app.semaphorechat.android.screens.updateRowShown
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config

private fun release(version: String) = UpdateInfo(version, "https://example.test/app.apk", "0".repeat(64), 1, null)

/** The update row's close button, kept per version. */
@RunWith(NativeSharingTestRunner::class)
@Config(sdk = [34], application = Application::class)
class UpdateDismissRobolectricTest {
    private fun controller() = UpdateController(RuntimeEnvironment.getApplication())

    @Test
    fun aClosedVersionStaysHiddenAndANewerOneShows() {
        val first = controller()
        first.machine.checked(release("1.0.0"))
        first.dismiss()
        assertEquals("1.0.0", first.dismissed.value)
        // The next run reads it back.
        val next = controller().dismissed.value
        assertFalse(updateRowShown(UpdateState.Available(release("1.0.0")), next, inCall = false))
        assertTrue(updateRowShown(UpdateState.Available(release("1.1.0")), next, inCall = false))
    }

    @Test
    fun aFailedCheckIsJustCleared() {
        val controller = controller()
        controller.machine.failed(null, "no network")
        controller.dismiss()
        assertEquals(UpdateState.Idle, controller.machine.state)
    }
}
