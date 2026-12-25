// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import android.app.Activity
import android.app.Application
import app.semaphorechat.android.screens.UpdateInfo
import app.semaphorechat.android.screens.UpdateState
import app.semaphorechat.android.screens.UpdateText
import java.io.File
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config

/** Installing ends the process: what a call or an upload does to each way of starting it. */
@RunWith(NativeSharingTestRunner::class)
@Config(sdk = [34], application = Application::class)
class UpdateInstallHoldTest {
    private val update = UpdateInfo("9.0.0", "https://example.test/app.apk", "0".repeat(64), 1, null)
    private var call = false
    private var upload = false
    private var downloads = 0

    /** Run while the APK downloads. */
    private var meanwhile = {}

    @Volatile
    private var installs = 0

    private val context = RuntimeEnvironment.getApplication()
    private val activity: Activity by lazy { Robolectric.buildActivity(Activity::class.java).get() }

    private val controller by lazy {
        UpdateController(
            context,
            scope = CoroutineScope(Dispatchers.Unconfined),
            inCall = { call },
            uploading = { upload },
            fetch = { _, _, _ ->
                downloads++
                meanwhile()
                File(context.cacheDir, "update.apk").apply { writeText("x") }
            },
            verify = { _, _ -> null },
            handOver = { _, _ -> installs++ },
        )
    }

    @Before
    fun allowInstalls() = shadowOf(context.packageManager).setCanRequestPackageInstalls(true)

    /** The APK is checked on an IO thread. */
    private fun waitFor(condition: () -> Boolean) {
        val deadline = System.nanoTime() + 10_000_000_000
        while (!condition()) {
            check(System.nanoTime() < deadline) { "timed out in ${controller.state.value}" }
            Thread.yield()
        }
    }

    private val refused = UpdateState.Failed(update, UpdateText.LEAVE_CALL)

    @Test
    fun withNothingRunningItInstalls() {
        controller.beginInstall(activity, update)
        waitFor { installs == 1 }
        assertFalse(controller.uploadQuestion.value)
    }

    @Test
    fun aCallRefusesTheInstall() {
        call = true
        controller.beginInstall(activity, update)
        assertEquals(refused, controller.state.value)
        assertEquals(0, downloads)
    }

    @Test
    fun aCallRefusesTheInstallAfterThePermissionPage() {
        controller.machine.needsPermission(update)
        call = true
        controller.onPermissionResult(activity)
        assertEquals(refused, controller.state.value)
        assertEquals(0, downloads)
    }

    @Test
    fun aCallThatStartsDuringTheDownloadRefusesTheInstall() {
        meanwhile = { call = true }
        controller.beginInstall(activity, update)
        waitFor { controller.state.value == refused }
        assertEquals(0, installs)
    }

    @Test
    fun anUploadAsksFirstAndCancelInstallsNothing() {
        upload = true
        controller.beginInstall(activity, update)
        assertTrue(controller.uploadQuestion.value)
        assertEquals(UpdateState.Available(update), controller.state.value)
        controller.cancelInstall()
        assertFalse(controller.uploadQuestion.value)
        controller.confirmInstall(activity)
        assertEquals(0, downloads)
    }

    @Test
    fun confirmingWithAnUploadRunningInstallsWithoutAskingAgain() {
        upload = true
        controller.beginInstall(activity, update)
        controller.confirmInstall(activity)
        waitFor { installs == 1 }
        assertFalse(controller.uploadQuestion.value)
    }

    @Test
    fun anUploadThatStartsDuringTheDownloadAsksAndKeepsTheDownload() {
        meanwhile = { upload = true }
        controller.beginInstall(activity, update)
        waitFor { controller.uploadQuestion.value }
        assertEquals(0, installs)
        controller.confirmInstall(activity)
        waitFor { installs == 1 }
        assertEquals(1, downloads)
    }

    @Test
    fun aCallThatStartsWhileAskedStillRefuses() {
        upload = true
        controller.beginInstall(activity, update)
        call = true
        controller.confirmInstall(activity)
        assertEquals(refused, controller.state.value)
        assertEquals(0, downloads)
    }
}
