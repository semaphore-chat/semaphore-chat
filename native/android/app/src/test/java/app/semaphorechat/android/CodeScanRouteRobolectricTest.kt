// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import android.Manifest
import android.app.Application
import android.media.AudioManager
import android.os.Looper
import android.view.WindowManager
import androidx.activity.ComponentActivity
import androidx.compose.runtime.snapshots.Snapshot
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
import kotlinx.coroutines.flow.MutableStateFlow
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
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

        var events: CameraEvents? = null

        override fun canFlip() = true

        override fun start(front: Boolean, events: CameraEvents): Boolean {
            this.events = events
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
    private val ringing = MutableStateFlow<Ring?>(null)
    private val model = AppModel(
        core,
        CoreStore(core, scope, EventPipe().events),
        scope,
        object : LastCommunity {
            override fun get(server: String): String? = null
            override fun set(server: String, communityId: String) = Unit
        },
        null,
        ringing = ringing,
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

    private fun waitForCamera(held: Boolean) = rule.waitUntil(10_000) {
        // A write to the screen's state recomposes it once it is applied. Compose posts that to the
        // main looper on a dispatcher all tests of the JVM share, which posts nothing more after a
        // test that ended with a post still waiting: applied here, whatever ran before.
        Snapshot.sendApplyNotifications()
        // What a flow hands the screen is posted to the main looper.
        shadowOf(Looper.getMainLooper()).idle()
        camera.held == held
    }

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

    private fun leaveAndReturn(to: Lifecycle.State) {
        rule.activityRule.scenario.moveToState(to)
        rule.activityRule.scenario.moveToState(Lifecycle.State.RESUMED)
    }

    private val secure: Boolean
        get() = rule.activity.window.attributes.flags and WindowManager.LayoutParams.FLAG_SECURE != 0

    @Test
    fun aFailedCameraIsTriedAgainWhenTheAppGetsFocusBack() {
        showScanner(granted = true)
        waitForCamera(true)
        rule.runOnUiThread { camera.events!!.failed() }
        waitForCamera(false)
        rule.onNode(hasText(words.cameraFailed)).assertExists()
        // Split screen: paused and resumed, never stopped.
        leaveAndReturn(Lifecycle.State.STARTED)
        waitForCamera(true)
    }

    @Test
    fun aCallThatRingsDuringAScanTakesTheCameraUntilItEnds() {
        showScanner(granted = true)
        waitForCamera(true)
        ringing.value = Ring("dm", "Ana", "u1", "Ana", false, 0, 60_000)
        waitForCamera(false)
        rule.onNode(hasText(words.cameraInCall)).assertExists()
        ringing.value = null
        waitForCamera(true)
    }

    /** Below Android 12 nothing tells of the phone's mode: it is read again on each return. */
    @Test
    @Config(sdk = [30], application = Application::class)
    fun aPhoneCallThatEndedIsNoticedOnReturnOnAndroid11() {
        val audio = ApplicationProvider.getApplicationContext<Application>().getSystemService(AudioManager::class.java)
        audio.mode = AudioManager.MODE_IN_CALL
        showScanner(granted = true)
        rule.onNode(hasText(words.cameraInCall)).assertExists()
        assertEquals(false, camera.held)
        audio.mode = AudioManager.MODE_NORMAL
        leaveAndReturn(Lifecycle.State.STARTED)
        waitForCamera(true)
    }

    @Test
    fun theCodeScreensStayOutOfRecents() {
        showScanner(granted = true)
        rule.waitForIdle()
        assertTrue(secure)
        back()
        assertFalse(secure)
    }

    @Test
    fun typingBeforeAServerIsSaidUntilAnAddressIsEntered() {
        model.useAnotherServer()
        model.typeInsteadOfScanning()
        assertEquals(words.typeNeedsServer, model.connect.value.typeFirst)
        model.onUrlChange("127.0.0.1:1")
        assertEquals(words.typeNeedsServer, model.connect.value.typeFirst)
        model.connect()
        assertNull(model.connect.value.typeFirst)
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
