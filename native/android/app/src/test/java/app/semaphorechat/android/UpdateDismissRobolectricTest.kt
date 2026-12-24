// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import android.app.Application
import android.os.Build
import app.semaphorechat.android.screens.UpdateInfo
import app.semaphorechat.android.screens.UpdateState
import app.semaphorechat.android.screens.updateRowShown
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.util.ReflectionHelpers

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

    // An ABI the feed knows: else the controller never checks.
    @Before
    fun arm64() = ReflectionHelpers.setStaticField(Build::class.java, "SUPPORTED_ABIS", arrayOf("arm64-v8a"))

    /** A release build whose feed answers with [answer]; checks run on the calling thread. */
    private fun checking(answer: suspend () -> UpdateInfo?) = UpdateController(
        RuntimeEnvironment.getApplication(),
        scope = CoroutineScope(Dispatchers.Unconfined),
        enabled = true,
        feedUrl = "https://example.test/latest.json",
        check = { _, _, _, _, _ -> answer() },
    )

    @Test
    fun closingTheRowWhileThePermissionIsMissingStillOffersANewerRelease() {
        val controller = checking { release("1.1.0") }
        controller.machine.needsPermission(release("1.0.0"))
        controller.dismiss()
        // Nothing waits for a grant any more, so a later one installs nothing.
        assertEquals(UpdateState.Available(release("1.0.0")), controller.state.value)
        controller.checkNow()
        assertEquals(UpdateState.Available(release("1.1.0")), controller.state.value)
    }

    @Test
    fun anOfferedReleaseStaysUpWhileItIsCheckedAgain() {
        var answer = CompletableDeferred<UpdateInfo?>()
        val controller = checking { answer.await() }
        val offered = UpdateState.Available(release("1.0.0"))
        controller.machine.checked(offered.update)
        controller.checkNow()
        assertEquals(offered, controller.machine.state)
        answer.completeExceptionally(IllegalStateException("no network"))
        assertEquals(offered, controller.machine.state)
        // Update pressed while a check is out: its answer leaves the download alone.
        answer = CompletableDeferred()
        controller.checkNow()
        controller.machine.downloadStarted(offered.update)
        answer.complete(release("1.1.0"))
        assertEquals(UpdateState.Downloading(offered.update, 0, 1), controller.machine.state)
    }

    @Test
    fun aFailedCheckIsJustCleared() {
        val controller = controller()
        controller.machine.failed(null, "no network")
        controller.dismiss()
        assertEquals(UpdateState.Idle, controller.machine.state)
    }
}
