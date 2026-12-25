// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import androidx.activity.ComponentActivity
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.assertIsOn
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.swipeLeft
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.stories.STORY_THEMES
import app.semaphorechat.android.kit.voice.VoiceParticipant
import app.semaphorechat.android.kit.voice.WatchText
import app.semaphorechat.android.kit.voice.description
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/**
 * Someone's options in a call: what opens the sheet (a tap of a person, a long press of a share,
 * the strip under a large share), what it offers on whom, and that it closes with them.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class ParticipantSheetTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private val none: () -> Unit = {}

    private val me = VoiceParticipant("me", "Me", self = true)
    private val bob = VoiceParticipant("bob", "Bob")
    private val bobSharing = bob.copy(screenTrack = "screen-bob", shareAudio = true)

    private val log = mutableListOf<String>()
    private var model by mutableStateOf(VoiceCallModel("Lounge", CallStatus.Connected, listOf(me, bob)))

    /** Actions that do to the model what the store would, and log the rest. */
    private val actions = ParticipantActions(
        open = { id ->
            log += "open $id"
            model = model.copy(sheet = ParticipantSheetState(id))
        },
        close = {
            log += "close"
            model = model.copy(sheet = null)
        },
        setVolume = { id, percent -> log += "volume $id $percent" },
        saveVolume = { id -> log += "save $id" },
        setMutedForMe = { id, muted -> log += "mute-for-me $id $muted" },
        setSoundboardMuted = { id, muted -> log += "mute-soundboard $id $muted" },
        viewProfile = { id -> log += "profile $id" },
        serverMute = { id, mute -> log += "server-mute $id $mute" },
        askRemove = { id ->
            log += "ask-remove $id"
            model = model.copy(sheet = model.sheet?.copy(removal = RemovalState()))
        },
        cancelRemove = { log += "cancel-remove" },
        confirmRemove = { log += "confirm-remove" },
        watch = { id, kind, on -> log += "watch $id $kind $on" },
    )

    private fun show(focused: String? = null, participants: ParticipantActions = actions) {
        rule.setContent {
            SemaphoreTheme(STORY_THEMES.first().palette) {
                KitRoot {
                    VoiceCallScreen(model, none, none, none, none, none, onResume = none, focusedShare = focused, participants = participants)
                }
            }
        }
    }

    @Test
    fun aTapOnSomeonesTileOpensTheirOptions() {
        show()
        rule.onNodeWithContentDescription(bob.description()).performClick()
        rule.waitForIdle()
        assertEquals(listOf("open bob"), log)
        rule.onNodeWithText(MUTE_FOR_ME).assertExists()
        rule.onNodeWithContentDescription(USER_VOLUME).assertExists()
        rule.onNodeWithText(VIEW_PROFILE).assertExists()
        // A member: no moderator actions, and no stream slider without share audio.
        rule.onNodeWithText(serverMuteLabel(false)).assertDoesNotExist()
        rule.onNodeWithText(REMOVE_FROM_CALL).assertDoesNotExist()
        rule.onNodeWithContentDescription(STREAM_VOLUME).assertDoesNotExist()
    }

    @Test
    fun theSheetWatchesAndStopsWatchingSomeonesStreams() {
        model = model.copy(participants = listOf(me, bob.copy(cameraTrack = "cam-bob", screenTrack = "screen-bob")), sheet = ParticipantSheetState("bob"))
        show()
        rule.onNodeWithText(WatchText.WATCH_CAMERA).performScrollTo().performClick()
        rule.onNodeWithText(WatchText.WATCH_STREAM).performScrollTo().performClick()
        assertEquals(listOf("watch bob Camera true", "watch bob Screen true"), log)

        log.clear()
        rule.runOnUiThread {
            model = model.copy(
                participants = listOf(me, bob.copy(cameraTrack = "cam-bob", screenTrack = "screen-bob", cameraWatched = true, screenWatched = true)),
            )
        }
        rule.waitForIdle()
        rule.onNodeWithText(WatchText.STOP_WATCHING_CAMERA).performScrollTo().performClick()
        rule.onNodeWithText(WatchText.STOP_WATCHING_STREAM).performScrollTo().performClick()
        assertEquals(listOf("watch bob Camera false", "watch bob Screen false"), log)
    }

    @Test
    fun muteSoundboardIsForSomeoneElseInAChannel() {
        model = model.copy(sheet = ParticipantSheetState("bob"))
        show()
        rule.onNodeWithText(MUTE_SOUNDBOARD).performScrollTo().performClick()
        assertEquals(listOf("mute-soundboard bob true"), log)
        rule.runOnUiThread { model = model.copy(participants = listOf(me, bob.copy(soundboardMuted = true))) }
        rule.onNodeWithText(MUTE_SOUNDBOARD).assertIsOn()
        rule.runOnUiThread { model = model.copy(hasSoundboard = false) }
        rule.onNodeWithText(MUTE_SOUNDBOARD).assertDoesNotExist()
        rule.runOnUiThread { model = model.copy(hasSoundboard = true, sheet = ParticipantSheetState("me")) }
        rule.onNodeWithText(VIEW_PROFILE).assertExists()
        rule.onNodeWithText(MUTE_SOUNDBOARD).assertDoesNotExist()
    }

    @Test
    fun nothingToWatchOffersNoWatchRows() {
        model = model.copy(sheet = ParticipantSheetState("bob"))
        show()
        rule.onNodeWithText(WatchText.WATCH_CAMERA).assertDoesNotExist()
        rule.onNodeWithText(WatchText.WATCH_STREAM).assertDoesNotExist()
    }

    @Test
    fun aLongPressOnSomeonesTileOpensTheirOptionsToo() {
        show()
        rule.onNodeWithContentDescription(bob.description()).performTouchInput { longClick() }
        rule.waitForIdle()
        assertEquals(listOf("open bob"), log)
    }

    @Test
    fun aTapOnAShareStillShowsItLargeAndALongPressOpensTheSharersOptions() {
        model = model.copy(participants = listOf(me, bobSharing))
        show()
        rule.onNodeWithContentDescription("Bob's screen").performClick()
        rule.waitForIdle()
        assertEquals("a tap watches the share and opens no sheet", listOf("watch bob Screen true"), log)
        log.clear()
        rule.onNodeWithContentDescription("Bob's screen").performTouchInput { longClick() }
        rule.waitForIdle()
        assertEquals(listOf("open bob"), log)
        // Their share carries audio: a slider for it.
        rule.onNodeWithContentDescription(STREAM_VOLUME).assertExists()
    }

    @Test
    fun theStripUnderALargeShareStillScrollsSidewaysAndItsTilesOpenOptions() {
        val crowd = (1..10).map { VoiceParticipant("p$it", "Person $it") }
        model = model.copy(participants = listOf(me, bobSharing) + crowd)
        show(focused = "bob")
        rule.waitForIdle()
        // The strip scrolls: a swipe across its tiles moves them, and opens no sheet.
        val last = crowd.last()
        val first = rule.onNodeWithContentDescription(me.description())
        val before = first.fetchSemanticsNode().boundsInRoot.left
        first.performTouchInput { swipeLeft() }
        rule.waitForIdle()
        val after = first.fetchSemanticsNode().boundsInRoot.left
        assertTrue("the strip moved left: $before -> $after", after < before)
        assertTrue("a swipe opens no sheet", log.isEmpty())
        rule.onNodeWithContentDescription(last.description()).performScrollTo()
        rule.onNodeWithContentDescription(last.description()).performClick()
        rule.waitForIdle()
        assertEquals(listOf("open ${last.id}"), log)
    }

    @Test
    fun yourOwnTileOffersOnlyYourProfile() {
        model = model.copy(moderation = CallModeration(canServerMute = true, canRemove = true))
        show()
        rule.onNodeWithContentDescription(me.description()).performClick()
        rule.waitForIdle()
        rule.onNodeWithText(VIEW_PROFILE).assertExists()
        rule.onNodeWithText(MUTE_FOR_ME).assertDoesNotExist()
        rule.onNodeWithText(serverMuteLabel(false)).assertDoesNotExist()
        rule.onNodeWithText(REMOVE_FROM_CALL).assertDoesNotExist()
    }

    @Test
    fun aModeratorCanServerMuteAndRemoveAfterAConfirm() {
        model = model.copy(moderation = CallModeration(canServerMute = true, canRemove = true), sheet = ParticipantSheetState("bob"))
        show()
        rule.onNodeWithText(serverMuteLabel(false)).performScrollTo().performClick()
        // The sheet scrolls on a short screen: Remove is the last thing in it.
        rule.onNodeWithText(REMOVE_FROM_CALL).performScrollTo().performClick()
        rule.waitForIdle()
        assertEquals(listOf("server-mute bob true", "ask-remove bob"), log)
        rule.onNodeWithText(removeTitle("Bob")).assertExists()
        rule.onNodeWithText("Remove").performClick()
        rule.waitForIdle()
        assertEquals("confirm-remove", log.last())
    }

    @Test
    fun someonePresenceSaysNoToHasNoModeratorActionsAndTheyGoWhileItIsOpen() {
        model = model.copy(moderation = CallModeration(canServerMute = true, canRemove = true), sheet = ParticipantSheetState("bob"))
        show()
        rule.onNodeWithText(REMOVE_FROM_CALL).assertExists()
        model = model.copy(participants = listOf(me, bob.copy(mayModerate = false)))
        rule.waitForIdle()
        rule.onNodeWithText(serverMuteLabel(false)).assertDoesNotExist()
        rule.onNodeWithText(REMOVE_FROM_CALL).assertDoesNotExist()
        rule.onNodeWithText(MUTE_FOR_ME).assertExists()
    }

    @Test
    fun muteForMeAndTheVolumeReachTheStore() {
        model = model.copy(sheet = ParticipantSheetState("bob"))
        show()
        rule.onNodeWithText(MUTE_FOR_ME).performClick()
        rule.onNodeWithContentDescription(USER_VOLUME).performSemanticsAction(SemanticsActions.SetProgress) { it(150f) }
        rule.waitForIdle()
        assertEquals(listOf("mute-for-me bob true", "volume bob 150", "save bob"), log)
    }

    @Test
    fun aMutedForMePersonShowsTheSwitchOn() {
        model = model.copy(participants = listOf(me, bob.copy(volumePercent = 0)), sheet = ParticipantSheetState("bob"))
        show()
        rule.onNodeWithText(MUTE_FOR_ME).assertIsOn()
    }

    @Test
    fun theSheetClosesWhenTheyLeave() {
        model = model.copy(sheet = ParticipantSheetState("bob"))
        show()
        rule.onNodeWithText(MUTE_FOR_ME).assertExists()
        model = model.copy(participants = listOf(me))
        rule.waitForIdle()
        rule.onNodeWithText(MUTE_FOR_ME).assertDoesNotExist()
        assertNull(sheetPerson(model))
    }

    @Test
    fun theHelpersSayWhatShows() {
        val mod = CallModeration(canServerMute = true, canRemove = true)
        assertFalse(showsVolumes(me))
        assertTrue(showsVolumes(bob))
        assertFalse(showsStreamVolume(bob))
        assertTrue(showsStreamVolume(bobSharing))
        assertFalse(showsServerMute(bob, CallModeration()))
        assertTrue(showsServerMute(bob, mod))
        assertFalse(showsRemove(me, mod))
        assertEquals("In the call", participantStateLine(bob))
        assertEquals(
            "Speaking · Muted by a moderator · Deafened",
            participantStateLine(bob.copy(speaking = true, serverMuted = true, muted = true, deafened = true)),
        )
        assertEquals("Server unmute", serverMuteLabel(true))
        assertEquals("Couldn't unmute Bob", serverMuteError("Bob", false))
    }

    @Test
    fun theExtraRowsAreForSomeoneElse() {
        val withExtras = ParticipantActions(
            open = actions.open,
            close = actions.close,
            extras = { person -> Text("Extra for ${person.id}") },
        )
        show(participants = withExtras)
        model = model.copy(sheet = ParticipantSheetState("bob"))
        rule.onNodeWithText("Extra for bob").assertExists()
        model = model.copy(sheet = ParticipantSheetState("me"))
        rule.onNodeWithText(VIEW_PROFILE).assertExists()
        rule.onNodeWithText("Extra for me").assertDoesNotExist()
    }
}
