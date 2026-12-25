// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import app.semaphorechat.android.kit.voice.PictureSize
import android.view.View
import androidx.activity.ComponentActivity
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.getBoundsInRoot
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.onAllNodesWithContentDescription
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performTouchInput
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.kit.stories.STORY_THEMES
import app.semaphorechat.android.kit.voice.FocusedShareText
import app.semaphorechat.android.kit.voice.MUTE_STREAM
import app.semaphorechat.android.kit.voice.UNMUTE_STREAM
import app.semaphorechat.android.kit.voice.StreamKind
import app.semaphorechat.android.kit.voice.TILE_SOUND_TAG
import app.semaphorechat.android.kit.voice.TileSound
import app.semaphorechat.android.kit.voice.VIDEO_BADGES_TAG
import app.semaphorechat.android.kit.voice.VideoSurface
import app.semaphorechat.android.kit.voice.VideoTileRequest
import app.semaphorechat.android.kit.voice.VoiceParticipant
import app.semaphorechat.android.kit.voice.WatchText
import io.livekit.android.renderer.TextureViewRenderer
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/** A camera shown large, as on Discord, and the screen kept on while video shows. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h800dp-xhdpi")
class VoiceCameraTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private val none: () -> Unit = {}

    private class Recording : VideoSurface {
        val renderers = mutableListOf<TextureViewRenderer>()

        override val size: PictureSize? get() = null

        override fun sized(size: PictureSize) = Unit

        override fun attach(renderer: TextureViewRenderer) {
            renderers += renderer
        }

        override fun detach(renderer: TextureViewRenderer) {
            renderers -= renderer
        }
    }

    private val bobVideo = Recording()
    private val me = VoiceParticipant("me", "Me", self = true)
    private val bob = VoiceParticipant("bob", "Bob")
    private val bobCamera = bob.copy(cameraTrack = "cam-bob", cameraWatched = true, video = bobVideo)
    private val amyVideo = Recording()
    private val amySharing = VoiceParticipant(
        "amy",
        "Amy",
        screenTrack = "screen-amy",
        screenVideo = amyVideo,
        screenWatched = true,
    )

    private val watches = mutableListOf<Triple<String, StreamKind, Boolean>>()
    private val opened = mutableListOf<String>()
    private val muted = mutableListOf<Pair<String, Boolean>>()
    private val sent = mutableListOf<List<VideoTileRequest>>()
    private var people by mutableStateOf(listOf<VoiceParticipant>())
    private var status by mutableStateOf(CallStatus.Connected)
    private var shown by mutableStateOf(true)
    private var onlySharing by mutableStateOf(false)
    private lateinit var view: View

    /** True: a Watch is answered in the same frame, as the store on its own thread can. */
    private var answers = false

    /** The call view. A Watch changes nothing until the test says the store answered. */
    private fun show(vararg start: VoiceParticipant, camera: String? = null) {
        people = start.toList()
        rule.setContent {
            view = LocalView.current
            SemaphoreTheme(STORY_THEMES.first().palette) {
                KitRoot {
                    if (shown) {
                        VoiceCallScreen(
                            VoiceCallModel("Lounge", status, people).copy(onlySharing = onlySharing),
                            none, none, none, none, none,
                            onVideoTiles = { sent += it },
                            participants = ParticipantActions(
                                open = { opened += it },
                                muteStream = { id, on -> muted += id to on },
                                watch = { id, kind, on ->
                                    watches += Triple(id, kind, on)
                                    if (answers) answer(id, kind, on)
                                },
                            ),
                            focusedCamera = camera,
                            onResume = none,
                        )
                    }
                }
            }
        }
        rule.waitForIdle()
    }

    private fun answer(id: String, kind: StreamKind, on: Boolean) {
        people = people.map {
            when {
                it.id != id -> it
                kind == StreamKind.Camera -> it.copy(cameraWatched = on, video = if (on) bobVideo else null)
                else -> it.copy(screenWatched = on)
            }
        }
    }

    private fun node(description: String) = rule.onNodeWithContentDescription(description)

    private fun press(description: String) {
        node(description).performClick()
        rule.waitForIdle()
    }

    private fun longPress(description: String) {
        node(description).performTouchInput { longClick() }
        rule.waitForIdle()
    }

    private fun action(description: String): String? =
        node(description).fetchSemanticsNode().config[SemanticsActions.OnClick].label

    private fun large(description: String) = action(description) == "Back to all tiles"

    private fun change(change: () -> Unit) {
        rule.runOnUiThread(change)
        rule.waitForIdle()
    }

    @Test
    fun aTapOnACameraMakesItLargeAndATapGoesBackWhileALongPressOpensTheOptions() {
        show(me, bobCamera)
        assertEquals("View large", action("Bob"))

        press("Bob")
        assertTrue(large("Bob"))
        assertEquals("a tap opens no options", emptyList<String>(), opened)

        longPress("Bob")
        assertEquals(listOf("bob"), opened)
        assertTrue("a long press stays large", large("Bob"))

        press("Bob")
        assertFalse(large("Bob"))

        longPress("Bob")
        assertEquals("the grid's long press is the options too", listOf("bob", "bob"), opened)
        assertEquals("View large", action("Bob"))
        assertEquals("nothing was watched or stopped", emptyList<Any>(), watches)
    }

    @Test
    fun aTileWithOnlyAnAvatarStillOpensTheOptionsOnATap() {
        show(me, bob)
        press("Bob")
        assertEquals(listOf("bob"), opened)
        assertFalse(large("Bob"))
    }

    @Test
    fun yourOwnCameraCanBeLargeAndIsAskedForAtFullSize() {
        val mine = me.copy(cameraTrack = "cam-me", video = Recording())
        show(mine, bobCamera)
        press("You")
        assertTrue(large("You"))
        val demands = sent.last().associateBy { it.trackSid }
        assertEquals(2, sent.last().size)
        assertTrue("yours is the large one", demands.getValue("cam-me").focused)
        assertFalse("the strip's stay small", demands.getValue("cam-bob").focused)
        assertTrue(demands.getValue("cam-me").widthPx > demands.getValue("cam-bob").widthPx * 2)
        assertEquals(emptyList<Any>(), watches)
    }

    @Test
    fun theStripSwapsBetweenACameraAndAShareAndGoingToACameraStopsNothing() {
        show(me, bobCamera, amySharing)
        press("Amy's screen")
        assertTrue(large("Amy's screen"))

        press("Bob")
        assertTrue("Bob's camera takes its place", large("Bob"))
        assertFalse(large("Amy's screen"))
        assertEquals("the share is still watched", emptyList<Any>(), watches)
        rule.onAllNodesWithContentDescription("Bob").assertCountEquals(1)
        rule.onAllNodesWithContentDescription(FocusedShareText.FULLSCREEN).assertCountEquals(0)
        rule.onAllNodesWithContentDescription(WatchText.STOP_WATCHING_STREAM).assertCountEquals(0)

        press("Amy's screen")
        assertTrue(large("Amy's screen"))
        assertEquals(emptyList<Any>(), watches)
    }

    @Test
    fun watchInTheStripAlsoMakesTheCameraLarge() {
        val unwatched = bob.copy(cameraTrack = "cam-bob")
        show(me, unwatched, amySharing)
        press("Amy's screen")
        // TalkBack reaches the strip tile's Watch as an action on the tile.
        val watch = node("Bob").fetchSemanticsNode().config[SemanticsActions.CustomActions].single()
        assertEquals(WatchText.watchCamera("Bob"), watch.label)
        change { watch.action() }
        assertEquals(listOf(Triple("bob", StreamKind.Camera, true)), watches)
        assertTrue("large before the store answers", large("Bob"))

        change { people = listOf(me, bobCamera, amySharing) }
        assertTrue(large("Bob"))
        assertEquals("cam-bob", sent.last().single { it.focused }.trackSid)

        // Stop watching, from the options sheet: the large view closes.
        change { people = listOf(me, unwatched, amySharing) }
        assertFalse(large("Bob"))
    }

    @Test
    fun theLargeCameraClosesWhenTheCameraEndsOrThePersonLeaves() {
        show(me, bobCamera)
        press("Bob")
        change { people = listOf(me, bob) }
        assertFalse(large("Bob"))
        change { people = listOf(me, bobCamera) }
        assertEquals("the camera coming back opens in the grid", "View large", action("Bob"))

        press("Bob")
        change { people = listOf(me) }
        change { people = listOf(me, bobCamera) }
        assertEquals("View large", action("Bob"))
    }

    @Test
    fun theLargeCameraShowsTheWholePicture() {
        show(me, bobCamera, camera = "bob")
        val renderer = bobVideo.renderers.single()
        // A landscape camera in a tall space: letterboxed, not filled and cropped.
        change { renderer.onFrameResolutionChanged(1280, 720, 0) }
        assertEquals(16f / 9f, renderer.width.toFloat() / renderer.height, 0.02f)
    }

    /** A landscape share in a tall space: the whole picture, letterboxed, never cropped. */
    private fun assertWholeShare() {
        val renderer = amyVideo.renderers.single()
        change { renderer.onFrameResolutionChanged(1280, 720, 0) }
        assertEquals(16f / 9f, renderer.width.toFloat() / renderer.height, 0.02f)
    }

    @Test
    fun aShareInTheGridShowsTheWholePicture() {
        show(me, amySharing)
        assertWholeShare()
    }

    @Test
    fun aShareShownLargeShowsTheWholePicture() {
        show(me, amySharing)
        rule.onNodeWithContentDescription("Amy's screen").performClick()
        rule.waitForIdle()
        assertWholeShare()
    }

    @Test
    fun aFullscreenShareShowsTheWholePicture() {
        show(me, amySharing)
        rule.onNodeWithContentDescription("Amy's screen").performClick()
        rule.onNodeWithContentDescription(FocusedShareText.FULLSCREEN).performClick()
        rule.waitForIdle()
        assertWholeShare()
    }

    @Test
    fun theLargeAndFullscreenShareMuteTheirSound() {
        show(me, amySharing.copy(shareAudio = true))
        rule.onNodeWithContentDescription("Amy's screen").performClick()
        rule.onNodeWithContentDescription(MUTE_STREAM).performClick()
        assertEquals(listOf("amy" to true), muted)
        // Muted shows as such, and the press lifts it.
        change { people = listOf(me, amySharing.copy(shareAudio = true, streamVolumePercent = 0)) }
        rule.onNodeWithContentDescription(MUTE_STREAM).assertDoesNotExist()
        rule.onNodeWithContentDescription(UNMUTE_STREAM).performClick()
        assertEquals("amy" to false, muted.last())

        rule.onNodeWithContentDescription(FocusedShareText.FULLSCREEN).performClick()
        rule.onNodeWithContentDescription(UNMUTE_STREAM).performClick()
        assertEquals(3, muted.size)
        change { people = listOf(me, amySharing.copy(shareAudio = true)) }
        rule.onNodeWithContentDescription(MUTE_STREAM).performClick()
        assertEquals("amy" to true, muted.last())
    }

    @Test
    fun aShareWithoutSoundHasNoSpeakerButton() {
        show(me, amySharing)
        rule.onNodeWithContentDescription("Amy's screen").performClick()
        rule.onNodeWithContentDescription(MUTE_STREAM).assertDoesNotExist()
        rule.onNodeWithContentDescription(FocusedShareText.FULLSCREEN).performClick()
        rule.onNodeWithContentDescription(MUTE_STREAM).assertDoesNotExist()
        rule.onNodeWithContentDescription(UNMUTE_STREAM).assertDoesNotExist()
    }

    @Test
    fun onlySharingFiltersTheGridAndTheStripButNeverTheLargeOne() {
        onlySharing = true
        val cat = VoiceParticipant("cat", "Cat")
        show(me, bobCamera, cat, amySharing)
        rule.onNodeWithContentDescription("Cat").assertDoesNotExist()
        rule.onNodeWithContentDescription("You").assertDoesNotExist()
        assertTrue("the count is the call's", rule.onAllNodesWithText("· 4 here").fetchSemanticsNodes().isNotEmpty())
        press("Bob")
        assertTrue(large("Bob"))
        rule.onNodeWithContentDescription("Cat").assertDoesNotExist()
        rule.onNodeWithContentDescription("Amy's screen").assertExists()
        rule.onNodeWithContentDescription("Amy's screen").performClick()
        rule.waitForIdle()
        rule.onNodeWithContentDescription("Amy's screen").assertExists()
        rule.onNodeWithContentDescription("Cat").assertDoesNotExist()
        // Off again: everyone is back.
        change { onlySharing = false }
        rule.onNodeWithContentDescription("Cat").assertExists()
    }

    @Test
    fun theCallMenuSwitchesTheFilterAndOpensTheVoiceSettings() {
        val asked = mutableListOf<Boolean>()
        var settings = 0
        rule.setContent {
            SemaphoreTheme(STORY_THEMES.first().palette) {
                KitRoot {
                    CallMenuSheet(
                        open = true,
                        onCallDetails = none,
                        onClose = none,
                        onlySharing = false,
                        onOnlySharing = { asked += it },
                        onVoiceSettings = { settings++ },
                        words = TEST_DEVICE_WORDS,
                    )
                }
            }
        }
        rule.onNodeWithText(TEST_DEVICE_WORDS.onlyShowSharing).performClick()
        rule.onNodeWithText(TEST_DEVICE_WORDS.voiceAndVideoSettings).performClick()
        assertEquals(listOf(true), asked)
        assertEquals(1, settings)
    }

    @Test
    fun theScreenStaysOnOnlyWhileATileShowsAPicture() {
        show(me, bob)
        assertFalse("sound only", view.keepScreenOn)

        change { people = listOf(me, bobCamera) }
        assertTrue("a camera", view.keepScreenOn)
        change { people = listOf(me, amySharing) }
        assertTrue("a share", view.keepScreenOn)
        change { people = listOf(me.copy(cameraTrack = "cam-me", video = Recording())) }
        assertTrue("your own camera", view.keepScreenOn)
        change { people = listOf(me, bob.copy(cameraTrack = "cam-bob")) }
        assertFalse("a camera not watched has no picture", view.keepScreenOn)

        change { people = listOf(me, bobCamera) }
        change { status = CallStatus.Disconnected }
        assertFalse("the call ended", view.keepScreenOn)

        change { status = CallStatus.Connected }
        assertTrue(view.keepScreenOn)
        change { shown = false }
        assertFalse("left the call page", view.keepScreenOn)
    }

    @Test
    @Config(qualifiers = "w800dp-h360dp-land-xhdpi")
    fun inLandscapeTheStripStandsBesideTheLargeOne() {
        show(me, bobCamera, camera = "bob")
        val largeTile = node("Bob").getBoundsInRoot()
        val mine = node("You").getBoundsInRoot()
        assertTrue("beside: $largeTile $mine", mine.left >= largeTile.right)
    }

    @Test
    fun aWatchAnsweredAtOnceStillLetsStopWatchingCloseTheNextCamera() {
        val carol = VoiceParticipant("carol", "Carol", cameraTrack = "cam-carol")
        show(me, bobCamera, carol, camera = "bob")
        answers = true
        val watch = node("Carol").fetchSemanticsNode().config[SemanticsActions.CustomActions].single()
        change { watch.action() }
        assertTrue(large("Carol"))

        // Stop watching, from the options sheet.
        change { answer("carol", StreamKind.Camera, false) }
        assertFalse(large("Carol"))
    }

    @Test
    fun aShareLeftThroughACameraStopsWhenAnotherOpens() {
        val carl = VoiceParticipant("carl", "Carl", screenTrack = "screen-carl")
        show(me, bobCamera, amySharing, carl)
        press("Amy's screen")
        press("Bob")
        assertEquals("the camera stops nothing", emptyList<Any>(), watches)
        press("Carl's screen")
        assertEquals(
            listOf(Triple("amy", StreamKind.Screen, false), Triple("carl", StreamKind.Screen, true)),
            watches,
        )
    }

    @Test
    fun goingBackToTheGridKeepsBothSharesWatched() {
        val carl = VoiceParticipant("carl", "Carl", screenTrack = "screen-carl")
        show(me, amySharing, carl)
        press("Amy's screen")
        press("Amy's screen")
        press("Carl's screen")
        assertEquals(listOf(Triple("carl", StreamKind.Screen, true)), watches)
    }

    @Test
    fun aRejoinThatListsNobodyKeepsTheLargeView() {
        show(me, bobCamera)
        press("Bob")
        change {
            status = CallStatus.Reconnecting
            people = emptyList()
        }
        change {
            status = CallStatus.Connected
            people = listOf(me, bobCamera)
        }
        assertTrue(large("Bob"))
    }

    @Test
    fun aStreamThatDidNotSurviveARejoinClosesOnceConnected() {
        show(me, bobCamera)
        press("Bob")
        change {
            status = CallStatus.Reconnecting
            people = emptyList()
        }
        change {
            status = CallStatus.Connected
            people = listOf(me, bob)
        }
        change { people = listOf(me, bobCamera) }
        assertEquals("View large", action("Bob"))
    }

    @Test
    fun systemBackLeavesALargeCamera() {
        show(me, bobCamera, camera = "bob")
        change { rule.activity.onBackPressedDispatcher.onBackPressed() }
        assertFalse(large("Bob"))
    }

    @Test
    fun talkBacksLongPressOnALargeCameraOpensTheOptions() {
        show(me, bobCamera, camera = "bob")
        node("Bob").performSemanticsAction(SemanticsActions.OnLongClick)
        rule.waitForIdle()
        assertEquals(listOf("bob"), opened)
    }

    // Native graphics: the other mode fakes a text's width, and the chip comes out tiny.
    @Test
    @GraphicsMode(GraphicsMode.Mode.NATIVE)
    fun aLongSoundNameStaysClearOfTheMuteMarksOnALargeCamera() {
        show(me, bobCamera.copy(muted = true, deafened = true, sound = TileSound(null, "x".repeat(50))), camera = "bob")
        val chip = rule.onNodeWithTag(TILE_SOUND_TAG, useUnmergedTree = true).getBoundsInRoot()
        val marks = rule.onNodeWithTag(VIDEO_BADGES_TAG, useUnmergedTree = true).getBoundsInRoot()
        assertTrue("chip $chip, marks $marks", chip.right <= marks.left)
    }
}
