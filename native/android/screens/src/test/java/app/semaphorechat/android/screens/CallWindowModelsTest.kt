// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import androidx.compose.ui.unit.IntRect
import app.semaphorechat.android.kit.voice.CallTile
import app.semaphorechat.android.kit.voice.PictureSize
import app.semaphorechat.android.kit.voice.StreamKind
import app.semaphorechat.android.kit.voice.VideoSurface
import app.semaphorechat.android.kit.voice.VoiceParticipant
import io.livekit.android.renderer.TextureViewRenderer
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class CallWindowModelsTest {
    private object Frames : VideoSurface {
        override val size: PictureSize? get() = null

        override fun sized(size: PictureSize) = Unit

        override fun attach(renderer: TextureViewRenderer) = Unit
        override fun detach(renderer: TextureViewRenderer) = Unit
    }

    private val me = VoiceParticipant("me", "Me", self = true, cameraTrack = "cam-me", video = Frames)
    private val sharer = VoiceParticipant("ann", "Ann", screenTrack = "screen-ann", screenVideo = Frames, screenWatched = true)
    private val second = VoiceParticipant("bea", "Bea", screenTrack = "screen-bea", screenVideo = Frames, screenWatched = true)
    private val camera = VoiceParticipant("cal", "Cal", cameraTrack = "cam-cal", video = Frames, cameraWatched = true)
    private val talker = VoiceParticipant("dee", "Dee", cameraTrack = "cam-dee", video = Frames, cameraWatched = true)
    private val room = listOf(me, camera, talker, sharer, second)

    private fun picture(people: List<VoiceParticipant>, large: LargeStream? = null, last: String? = null) =
        windowPicture(people, large, last)

    @Test
    fun theLargeStreamComesFirstShareOrCamera() {
        assertEquals(CallTile.Screen(second), picture(room, LargeStream("bea", StreamKind.Screen), "dee"))
        assertEquals(CallTile.Person(camera), picture(room, LargeStream("cal", StreamKind.Camera), "dee"))
        assertEquals(CallTile.Person(me), picture(room, LargeStream("me", StreamKind.Camera)))
    }

    @Test
    fun aLargeStreamWithNoPictureFallsToTheNextStep() {
        val gone = LargeStream("zed", StreamKind.Screen)
        assertEquals(CallTile.Screen(sharer), picture(room, gone))
        assertEquals(CallTile.Screen(sharer), picture(room, LargeStream("cal", StreamKind.Screen)))
    }

    @Test
    fun thenTheFirstWatchedShareInTheRoomsOrder() {
        assertEquals(CallTile.Screen(sharer), picture(room, last = "dee"))
    }

    @Test
    fun thenTheLastSpeakersCamera() {
        assertEquals(CallTile.Person(talker), picture(listOf(me, camera, talker), last = "dee"))
    }

    @Test
    fun yourOwnAsLastSpeakerDoesNotPutYourCameraBeforeOthers() {
        assertEquals(CallTile.Person(camera), picture(listOf(me, camera, talker), last = "me"))
    }

    @Test
    fun thenAnyWatchedCamera() {
        assertEquals(CallTile.Person(camera), picture(listOf(me, camera, talker), last = "nobody"))
    }

    @Test
    fun yourOwnCameraIsLast() {
        assertEquals(CallTile.Person(me), picture(listOf(me, VoiceParticipant("eve", "Eve"))))
        assertNull(picture(listOf(me.copy(video = null))))
    }

    @Test
    fun anUnwatchedShareOrCameraIsNeverPicked() {
        // Frames without a watch, and a watch without frames.
        val people = listOf(
            sharer.copy(screenWatched = false),
            second.copy(screenVideo = null),
            camera.copy(cameraWatched = false),
            talker.copy(video = null),
        )
        assertNull(picture(people, LargeStream("ann", StreamKind.Screen), "cal"))
        assertNull(picture(people, LargeStream("cal", StreamKind.Camera), "dee"))
    }

    private val page = CallPage(null, null)

    private fun call(status: CallStatus, onHold: Boolean = false) = VoiceCallModel("Lounge", status, listOf(me), onHold = onHold)

    @Test
    fun allowedOnlyWhileConnectedOrReconnecting() {
        assertTrue(windowAllowed(call(CallStatus.Connected), page, true))
        assertTrue(windowAllowed(call(CallStatus.Reconnecting), page, true))
        assertFalse(windowAllowed(call(CallStatus.Connecting), page, true))
        assertFalse(windowAllowed(call(CallStatus.Disconnected), page, true))
        assertFalse(windowAllowed(null, page, true))
    }

    @Test
    fun notAllowedOnHoldOffThePageOrWithoutAPicture() {
        assertFalse(windowAllowed(call(CallStatus.Connected, onHold = true), page, true))
        assertFalse(windowAllowed(call(CallStatus.Connected), null, true))
        assertFalse(windowAllowed(call(CallStatus.Connected), page, false))
    }

    @Test
    fun theShapeIsThePicturesWithinAndroidsLimits() {
        assertEquals(PictureSize(1280, 720), windowRatio(PictureSize(1280, 720)))
        assertEquals(PictureSize(239, 100), windowRatio(PictureSize(3440, 1000)))
        assertEquals(PictureSize(100, 239), windowRatio(PictureSize(400, 2000)))
        assertEquals(PictureSize(478, 200), windowRatio(PictureSize(478, 200)))
        assertEquals(PictureSize(200, 478), windowRatio(PictureSize(200, 478)))
    }

    @Test
    fun sixteenByNineBeforeTheFirstFrame() {
        assertEquals(PictureSize(16, 9), windowRatio(null))
        assertEquals(PictureSize(16, 9), windowRatio(PictureSize(0, 0)))
    }

    @Test
    fun aNewShapeCountsOnlyPastTwoPerCent() {
        val square = PictureSize(100, 100)
        assertFalse(ratioChanged(square, PictureSize(102, 100)))
        assertFalse(ratioChanged(square, PictureSize(98, 100)))
        assertTrue(ratioChanged(square, PictureSize(103, 100)))
        assertTrue(ratioChanged(square, PictureSize(97, 100)))
        assertFalse(ratioChanged(PictureSize(1280, 720), PictureSize(640, 360)))
    }

    @Test
    fun theSourceRectangleIsCutToTheShapeAndCentred() {
        val bounds = IntRect(10, 20, 410, 620)
        // A wide picture in a tall box loses top and bottom; a tall one, the sides.
        assertEquals(IntRect(10, 220, 410, 420), sourceRect(bounds, PictureSize(2, 1)))
        assertEquals(IntRect(60, 20, 360, 620), sourceRect(bounds, PictureSize(1, 2)))
    }

    private fun controls(action: ControlAction, state: ControlState = ControlState.On) =
        CallControlsModel(mic = ControlModel(state, action, "Mic"))

    @Test
    fun everyMicActionHasItsButton() {
        val buttons = ControlAction.entries.associateWith { windowButtons(controls(it), cameraOn = false) }
        assertEquals(
            mapOf(
                ControlAction.None to listOf(WindowButton.MicBlocked, WindowButton.Leave),
                ControlAction.TurnOn to listOf(WindowButton.Unmute, WindowButton.Leave),
                ControlAction.TurnOff to listOf(WindowButton.Mute, WindowButton.Leave),
                ControlAction.Hold to listOf(WindowButton.Leave),
                ControlAction.AskPermission to listOf(WindowButton.Leave),
                ControlAction.Resume to listOf(WindowButton.Resume, WindowButton.Leave),
            ),
            buttons,
        )
    }

    @Test
    fun aFailedMicIsNotSwitchedOnFromTheWindowButCanStillBeMuted() {
        assertEquals(
            listOf(WindowButton.MicBlocked, WindowButton.Leave),
            windowButtons(controls(ControlAction.TurnOn, ControlState.Failed), cameraOn = false),
        )
        assertEquals(
            listOf(WindowButton.Mute, WindowButton.Leave),
            windowButtons(controls(ControlAction.TurnOff, ControlState.Failed), cameraOn = false),
        )
    }

    @Test
    fun turnOffCameraOnlyWhileItIsOnAndNeverMoreThanThree() {
        assertEquals(
            listOf(WindowButton.Mute, WindowButton.CameraOff, WindowButton.Leave),
            windowButtons(controls(ControlAction.TurnOff), cameraOn = true),
        )
        ControlAction.entries.forEach { assertTrue(windowButtons(controls(it), cameraOn = true).size <= 3) }
    }
}
