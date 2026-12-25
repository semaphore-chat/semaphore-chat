// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import android.app.Application
import android.app.PictureInPictureParams
import android.graphics.Rect
import android.util.Rational
import androidx.compose.ui.unit.IntRect
import app.semaphorechat.android.kit.voice.PictureSize
import app.semaphorechat.android.kit.voice.VideoSurface
import app.semaphorechat.android.kit.voice.VoiceParticipant
import app.semaphorechat.android.screens.CallControlsModel
import app.semaphorechat.android.screens.CallPage
import app.semaphorechat.android.screens.CallStatus
import app.semaphorechat.android.screens.ControlAction
import app.semaphorechat.android.screens.ControlModel
import app.semaphorechat.android.screens.ControlState
import app.semaphorechat.android.screens.VoiceCallModel
import io.livekit.android.renderer.TextureViewRenderer
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config

/** [CallWindow] against a fake activity: how Android 8 to 11 and 12+ are told to enter, and what. */
@RunWith(NativeSharingTestRunner::class)
@Config(sdk = [34], application = Application::class)
class CallWindowRobolectricTest {
    private val app = RuntimeEnvironment.getApplication()

    private object Video : VideoSurface {
        override val size: PictureSize? get() = null

        override fun sized(size: PictureSize) = Unit

        override fun attach(renderer: TextureViewRenderer) = Unit
        override fun detach(renderer: TextureViewRenderer) = Unit
    }

    private val watched = VoiceParticipant("u2", "Priya", screenTrack = "s", screenVideo = Video, screenWatched = true)

    private fun call(
        people: List<VoiceParticipant> = listOf(watched),
        status: CallStatus = CallStatus.Connected,
        mic: ControlModel = ControlModel(ControlState.On, ControlAction.TurnOff, "Mute"),
        cameraOn: Boolean = false,
    ) = VoiceCallModel(
        "Lobby",
        status,
        people,
        cameraOn = cameraOn,
        controls = CallControlsModel(mic = mic, camera = ControlModel(ControlState.On, ControlAction.TurnOff, "Turn off camera")),
    )

    private val grid = CallPage(null, null)
    private val large = CallPage(null, IntRect(0, 100, 1000, 900))

    private fun window(host: FakePip) = CallWindow(host, app)

    @Test
    fun onAndroid12ItEntersByItselfWhileTheRuleHolds() {
        val host = FakePip()
        val window = window(host)
        window.call(call())
        assertTrue("nothing off the call page", host.params.isEmpty())
        window.page(grid)
        assertTrue(host.params.last().isAutoEnterEnabled)
        window.leaving()
        assertEquals("Android enters", 0, host.entered)
        window.page(null)
        assertFalse(host.params.last().isAutoEnterEnabled)
        window.page(grid)
        window.call(null)
        assertFalse(host.params.last().isAutoEnterEnabled)
    }

    @Test
    @Config(sdk = [30])
    fun onAndroid11LeavingEntersWhileTheRuleHolds() {
        // setAutoEnterEnabled does not exist on this level: calling it would throw here.
        val host = FakePip()
        val window = window(host)
        window.leaving()
        window.call(call(listOf(VoiceParticipant("u2", "Priya"))))
        window.page(grid)
        window.leaving()
        assertEquals("no picture, no window", 0, host.entered)
        window.call(call())
        assertEquals(1, host.params.size)
        window.leaving()
        assertEquals(1, host.entered)
        window.page(null)
        window.leaving()
        assertEquals(1, host.entered)
    }

    @Test
    @Config(sdk = [30])
    fun aPermissionDialogIsNotLeavingOnAndroid11() {
        val host = FakePip()
        val window = window(host)
        window.page(grid)
        window.call(call())
        window.holdOff()
        window.leaving()
        assertEquals(0, host.entered)
        window.resumed()
        window.leaving()
        assertEquals(1, host.entered)
    }

    @Test
    fun aPermissionDialogIsNotLeavingOnAndroid12() {
        val host = FakePip()
        val window = window(host)
        window.page(grid)
        window.call(call())
        window.holdOff()
        assertFalse(host.params.last().isAutoEnterEnabled)
        window.resumed()
        assertTrue(host.params.last().isAutoEnterEnabled)
    }

    @Test
    @Config(sdk = [30])
    fun aPhoneWithoutItARefusalAndAnExceptionDoNothing() {
        val without = FakePip(supported = false)
        window(without).apply {
            page(grid)
            call(call())
            leaving()
        }
        assertTrue(without.params.isEmpty())
        assertEquals(0, without.entered)

        val refusing = FakePip().apply { answer = false }
        window(refusing).apply {
            page(grid)
            call(call())
            leaving()
        }
        assertEquals(1, refusing.entered)

        val failing = FakePip().apply { fails = true }
        window(failing).apply {
            page(grid)
            call(call())
            leaving()
        }
        assertEquals(1, failing.entered)
    }

    @Test
    fun paramsAreSentOnAChangeOfShapeButtonsOrPlaceAndOnlyThen() {
        val host = FakePip()
        val window = window(host)
        window.page(large)
        window.call(call())
        val first = host.params.last()
        assertEquals(Rational(16, 9), first.aspectRatio)
        assertEquals(Rect(0, 219, 1000, 781), first.sourceRectHint)

        window.call(call())
        window.page(large)
        window.shape(PictureSize(1600, 901))
        assertEquals("unchanged, or under 2 %", 1, host.params.size)

        window.shape(PictureSize(720, 1280))
        assertEquals(Rational(720, 1280), host.params.last().aspectRatio)
        window.call(call(cameraOn = true))
        assertEquals(3, host.params.last().actions.size)
        window.page(grid)
        assertEquals("the grid clears the rectangle", Rect(), host.params.last().sourceRectHint ?: Rect())
    }

    @Test
    fun theButtonsAreTheNotificationsOwnIntentsInThePagesWords() {
        val host = FakePip()
        val window = window(host)
        window.page(grid)
        window.call(call(cameraOn = true))
        val actions = host.params.last().actions
        assertEquals(listOf("Mute", "Turn off camera", "Leave call"), actions.map { it.title.toString() })
        assertEquals(
            listOf(CallIntents.toggleMute(app), CallIntents.cameraOff(app), CallIntents.leave(app)),
            actions.map { it.actionIntent },
        )
        assertEquals(
            "the notification's",
            CallIntents.leave(app),
            CallNotification.build(app, "Lobby", micAllowed = true, muted = false).extras
                .getParcelable("android.hangUpIntent", android.app.PendingIntent::class.java),
        )

        window.call(call(mic = ControlModel(ControlState.Blocked, ControlAction.Resume, "Resume")))
        assertEquals(CallIntents.resume(app), host.params.last().actions.first().actionIntent)
    }

    @Test
    fun closingAfterItWasExpandedDoesNotFinishTheApp() {
        val host = FakePip()
        val window = window(host)
        window.modeChanged(true)
        window.modeChanged(false)
        window.close()
        assertEquals(0, host.closed)
        window.modeChanged(true)
        window.close()
        assertEquals(1, host.closed)
    }

    @Test
    fun aRefusedMicIsADisabledButtonThatSaysWhy() {
        val host = FakePip()
        val window = window(host)
        window.page(grid)
        window.call(call(mic = ControlModel(ControlState.Failed, ControlAction.TurnOn, "Unmute", "No microphone")))
        val mic = host.params.last().actions.first()
        assertFalse(mic.isEnabled)
        assertEquals("No microphone", mic.contentDescription.toString())
    }
}

/** An activity that records what [CallWindow] asks of it. */
internal class FakePip(override val supported: Boolean = true) : PipHost {
    val params = mutableListOf<PictureInPictureParams>()
    var entered = 0
    var closed = 0
    var answer = true
    var fails = false

    override fun setParams(params: PictureInPictureParams) {
        if (fails) error("no")
        this.params += params
    }

    override fun enter(params: PictureInPictureParams): Boolean {
        entered++
        if (fails) error("no")
        return answer
    }

    override fun close() {
        closed++
    }
}
