// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import app.semaphorechat.android.kit.voice.PictureSize
import android.app.Application
import android.media.AudioManager
import androidx.activity.ComponentActivity
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.lifecycle.Lifecycle
import app.semaphorechat.android.kit.voice.VideoSurface
import app.semaphorechat.android.screens.TestProblem
import app.semaphorechat.android.voice.MediaSettings
import io.livekit.android.renderer.TextureViewRenderer
import kotlin.coroutines.CoroutineContext
import kotlinx.coroutines.CoroutineDispatcher
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.annotation.Config

/** The mic and camera test over a fake recorder and camera: whatever ends it, both are released. */
@RunWith(NativeSharingTestRunner::class)
@Config(sdk = [34], application = Application::class)
class DeviceTestRobolectricTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private class FakeMic(private val opens: Boolean = true) : MicSource {
        var held = false
        var opened = 0
        var frames: ((FloatArray, Int) -> Unit)? = null
        var ended: (() -> Unit)? = null

        override fun start(onFrame: (FloatArray, Int) -> Unit, onEnd: () -> Unit): Boolean {
            held = opens
            opened++
            frames = onFrame
            ended = onEnd
            return opens
        }

        override fun stop() {
            held = false
        }
    }

    private class FakeCamera(private val opens: Boolean = true) : CameraSource {
        /** The camera held now: true for front. */
        var held: Boolean? = null
        val log = mutableListOf<String>()
        var events: CameraEvents? = null
        val surface = object : VideoSurface {
            override val size: PictureSize? get() = null

            override fun sized(size: PictureSize) = Unit

            override fun attach(renderer: TextureViewRenderer) = Unit
            override fun detach(renderer: TextureViewRenderer) = Unit
        }

        override fun canFlip() = true

        override fun start(front: Boolean, events: CameraEvents): Boolean {
            check(held == null) { "opened while the other camera is held" }
            if (!opens) return false
            held = front
            this.events = events
            log += "open ${if (front) "front" else "back"}"
            return true
        }

        override fun stop() {
            held = null
            log += "release"
        }
    }

    /** The devices' work, run when the test says so: what is queued has not happened yet. */
    private class QueuedWork : CoroutineDispatcher() {
        private val queued = ArrayDeque<Runnable>()

        override fun dispatch(context: CoroutineContext, block: Runnable) {
            queued.addLast(block)
        }

        fun run() {
            while (queued.isNotEmpty()) queued.removeFirst().run()
        }
    }

    private val mic = FakeMic()
    private val camera = FakeCamera()
    private val work = QueuedWork()
    private var busy = false
    private var settings = MediaSettings()
    private val test = DeviceTest(mic, camera, { settings }, { busy }, work)

    private fun startBoth() {
        test.startMic()
        test.startCamera()
        work.run()
        assertTrue(mic.held)
        assertEquals(true, camera.held)
    }

    private fun assertReleased() {
        work.run()
        assertFalse("the mic is held", mic.held)
        assertNull("the camera is held", camera.held)
        assertFalse(test.state.value.micOn)
        assertFalse(test.state.value.cameraOn)
        assertNull(test.state.value.video)
    }

    @Test
    fun theLevelFollowsTheMicThroughTheCallsProcessorAndStopForgetsIt() {
        assertNull(test.level())
        settings = MediaSettings(sensitivity = 30, inputVolume = 50)
        test.startMic()
        work.run()
        val loud = FloatArray(480) { if (it % 40 < 20) 20_000f else -20_000f }
        var frame = loud.copyOf()
        repeat(20) {
            frame = loud.copyOf()
            mic.frames!!(frame, frame.size)
        }
        val heard = test.level()!!
        assertTrue("level ${heard.level}", heard.level > 30f)
        assertTrue(heard.sending)
        assertEquals("the input volume was applied to the frame handed in", 10_000f, frame[0], 200f)
        test.stop()
        assertNull(test.level())
        assertReleased()
    }

    @Test
    fun aBusyPhoneRefusesBothAndSaysWhy() {
        busy = true
        test.startMic()
        test.startCamera()
        assertEquals(TestProblem.Busy, test.state.value.micProblem)
        assertEquals(TestProblem.Busy, test.state.value.cameraProblem)
        assertReleased()
        assertEquals(0, mic.opened)
    }

    @Test
    fun theDevicesAreNotTouchedOnTheCallingThreadAndAnOvertakenStartOpensNothing() {
        test.startMic()
        test.startCamera()
        assertEquals("not opened yet", 0, mic.opened)
        assertTrue(camera.log.isEmpty())
        test.stop()
        assertReleased()
        assertEquals(0, mic.opened)
        assertFalse(camera.log.any { it.startsWith("open") })
    }

    @Test
    fun theCameraShowsOnItsFirstFrame() {
        test.startCamera()
        work.run()
        assertTrue(test.state.value.cameraOn)
        assertNull(test.state.value.video)
        camera.events!!.on(camera.surface)
        assertSame(camera.surface, test.state.value.video)
    }

    @Test
    fun aCameraThatFailsLaterIsReleasedAndSaysSo() {
        test.startCamera()
        work.run()
        camera.events!!.failed()
        assertEquals(TestProblem.Failed, test.state.value.cameraProblem)
        assertReleased()
    }

    @Test
    fun aCameraThatClosesByItselfIsReleasedAndAnOldOnesNewsIsIgnored() {
        test.startCamera()
        work.run()
        val old = camera.events!!
        old.stopped()
        assertNull(test.state.value.cameraProblem)
        assertReleased()
        test.startCamera()
        work.run()
        old.failed()
        old.on(camera.surface)
        assertTrue(test.state.value.cameraOn)
        assertNull(test.state.value.video)
        assertNull(test.state.value.cameraProblem)
    }

    @Test
    fun aMicThatStopsByItselfIsReleasedAndSaysSo() {
        test.startMic()
        work.run()
        mic.ended!!()
        assertEquals(TestProblem.Failed, test.state.value.micProblem)
        assertReleased()
    }

    @Test
    fun flippingReleasesTheOpenCameraBeforeOpeningTheOther() {
        test.startCamera()
        work.run()
        assertTrue(test.state.value.canFlip)
        test.flip()
        work.run()
        assertEquals(false, camera.held)
        assertEquals(listOf("open front", "release", "open back"), camera.log)
        test.stopCamera()
        assertReleased()
    }

    @Test
    fun aDeviceThatWontOpenSaysSoAndHoldsNothing() {
        val broken = DeviceTest(FakeMic(opens = false), FakeCamera(opens = false), { settings }, { false }, work)
        broken.startMic()
        broken.startCamera()
        work.run()
        assertEquals(TestProblem.Failed, broken.state.value.micProblem)
        assertEquals(TestProblem.Failed, broken.state.value.cameraProblem)
        assertFalse(broken.state.value.micOn)
        assertFalse(broken.state.value.cameraOn)
    }

    @Test
    fun aCallThatChangesThePhonesAudioModeReleasesBoth() {
        rule.setContent { DeviceTestEffects(test, inCall = false) }
        rule.waitForIdle()
        rule.runOnUiThread { startBoth() }
        rule.runOnUiThread {
            rule.activity.getSystemService(AudioManager::class.java).mode = AudioManager.MODE_IN_CALL
        }
        rule.waitForIdle()
        assertReleased()
    }

    @Test
    fun leavingThePageReleasesBoth() {
        var shown by mutableStateOf(true)
        rule.setContent { if (shown) DeviceTestEffects(test, inCall = false) }
        rule.waitForIdle()
        rule.runOnUiThread { startBoth() }
        shown = false
        rule.waitForIdle()
        assertReleased()
    }

    @Test
    fun goingToTheBackgroundReleasesBoth() {
        rule.setContent { DeviceTestEffects(test, inCall = false) }
        rule.waitForIdle()
        rule.runOnUiThread { startBoth() }
        rule.activityRule.scenario.moveToState(Lifecycle.State.CREATED)
        assertReleased()
    }

    @Test
    fun aRecreationReleasesBoth() {
        rule.setContent { DeviceTestEffects(test, inCall = false) }
        rule.waitForIdle()
        rule.runOnUiThread { startBoth() }
        rule.activityRule.scenario.recreate()
        assertReleased()
    }

    @Test
    fun aCallStartingOrRingingReleasesBoth() {
        var inCall by mutableStateOf(false)
        rule.setContent { DeviceTestEffects(test, inCall) }
        rule.waitForIdle()
        rule.runOnUiThread { startBoth() }
        inCall = true
        rule.waitForIdle()
        assertReleased()
    }
}
