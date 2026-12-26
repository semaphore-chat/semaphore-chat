// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import android.Manifest
import android.app.Application
import androidx.activity.ComponentActivity
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.lifecycle.Lifecycle
import androidx.test.core.app.ApplicationProvider
import app.semaphorechat.android.kit.KitPalette
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.kit.collectOnMain
import app.semaphorechat.android.screens.VoiceCallText
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import uniffi.semaphore.CoreEvent
import uniffi.semaphore.CoreListener
import uniffi.semaphore.SemaphoreCore
import uniffi.semaphore.WallClock
import uniffi.semaphore.codeSignInWords

/** The scanner's screen: its camera follows the screen and the permission, and Back releases it. */
@RunWith(NativeSharingTestRunner::class)
@Config(sdk = [34], application = Application::class)
class CodeScanRouteRobolectricTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private object Clock : WallClock {
        override fun nowMs(): ULong = 1_000u
    }

    private object Quiet : CoreListener {
        override fun onEvent(event: CoreEvent) = Unit
    }

    private class FakeCamera : CameraSource {
        @Volatile
        var held = false

        override fun canFlip() = true

        override fun start(front: Boolean, events: CameraEvents): Boolean {
            held = true
            return true
        }

        override fun stop() {
            held = false
        }
    }

    private val camera = FakeCamera()
    private val words = codeSignInWords()
    private val core = SemaphoreCore(Clock, Quiet)
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
    private val model = AppModel(
        core,
        CoreStore(core, scope, EventPipe().events),
        scope,
        object : LastCommunity {
            override fun get(server: String): String? = null
            override fun set(server: String, communityId: String) = Unit
        },
        null,
    )

    @After
    fun stop() {
        SemaphoreHost.cameraForTest = null
        scope.cancel()
    }

    private fun showScanner(granted: Boolean) {
        val app = ApplicationProvider.getApplicationContext<Application>()
        if (granted) shadowOf(app).grantPermissions(Manifest.permission.CAMERA)
        SemaphoreHost.cameraForTest = { camera }
        model.codeSignIn.openScanning()
        rule.setContent {
            SemaphoreTheme(KitPalette.fromPacked(List(20) { 0x808080FFL }, dark = true)) {
                KitRoot {
                    val entry = model.codeSignIn.state.collectOnMain().value
                    if (entry != null) CodeSignInRoute(model, entry)
                }
            }
        }
    }

    private fun waitForCamera(held: Boolean) = rule.waitUntil(10_000) { camera.held == held }

    private fun back() {
        rule.runOnUiThread { rule.activity.onBackPressedDispatcher.onBackPressed() }
        rule.waitForIdle()
    }

    @Test
    fun theCameraRunsOnlyWhileTheScreenIsVisible() {
        showScanner(granted = true)
        waitForCamera(true)
        rule.activityRule.scenario.moveToState(Lifecycle.State.CREATED)
        waitForCamera(false)
        rule.activityRule.scenario.moveToState(Lifecycle.State.RESUMED)
        waitForCamera(true)
        back()
        assertNull(model.codeSignIn.state.value)
        waitForCamera(false)
    }

    @Test
    fun aRefusedCameraSaysSoAndIsCheckedAgainOnReturn() {
        showScanner(granted = false)
        rule.onNode(hasText(words.cameraNeeded)).assertExists()
        rule.onNode(hasText(words.typeTheCode) and hasClickAction()).assertExists()
        rule.onNode(hasText(VoiceCallText.OPEN_SETTINGS) and hasClickAction()).assertExists()
        assertEquals(false, camera.held)

        rule.activityRule.scenario.moveToState(Lifecycle.State.CREATED)
        shadowOf(ApplicationProvider.getApplicationContext<Application>()).grantPermissions(Manifest.permission.CAMERA)
        rule.activityRule.scenario.moveToState(Lifecycle.State.RESUMED)
        waitForCamera(true)
        rule.onNode(hasText(words.scanPrompt)).assertExists()
    }
}
