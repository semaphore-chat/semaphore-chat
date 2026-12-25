// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import androidx.activity.ComponentActivity
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithContentDescription
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.performClick
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.kit.stories.STORY_THEMES
import app.semaphorechat.android.kit.voice.StreamKind
import app.semaphorechat.android.kit.voice.VideoTileRequest
import app.semaphorechat.android.kit.voice.VoiceParticipant
import app.semaphorechat.android.kit.voice.WatchText
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.unit.IntRect
import app.semaphorechat.android.kit.voice.FocusedShareText
import org.junit.Assert.assertNull
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/**
 * The large view of a share belongs to that share: once it ends, the same person sharing again
 * opens in the grid rather than reopening large on its own.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class VoiceFocusTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private val none: () -> Unit = {}

    private val me = VoiceParticipant("me", "Me", self = true)
    private val bobSharing = VoiceParticipant("bob", "Bob", screenTrack = "screen-bob", screenWatched = true)
    private val bobUnwatched = VoiceParticipant("bob", "Bob", screenTrack = "screen-bob")
    private val bobCamera = VoiceParticipant("bob", "Bob", cameraTrack = "cam-bob")
    private val bob = VoiceParticipant("bob", "Bob")

    @Test
    fun aShareThatEndsDoesNotReopenLargeWhenItComesBack() {
        var model by mutableStateOf(
            VoiceCallModel("Lounge", CallStatus.Connected, listOf(me, bobSharing)),
        )
        rule.setContent {
            SemaphoreTheme(STORY_THEMES.first().palette) {
                KitRoot {
                    VoiceCallScreen(model, none, none, none, none, none, onResume = none)
                }
            }
        }

        rule.onNodeWithContentDescription("Bob's screen").performClick()
        rule.waitForIdle()
        assertEquals("the share opens large", "Back to all tiles", shareAction())

        // Bob stops sharing: the large view closes.
        rule.runOnUiThread { model = model.copy(participants = listOf(me, bob)) }
        rule.waitForIdle()
        rule.onAllNodesWithContentDescription("Bob's screen").assertCountEquals(0)

        // He shares again: the grid, not the large view he was in before.
        rule.runOnUiThread { model = model.copy(participants = listOf(me, bobSharing)) }
        rule.waitForIdle()
        assertEquals("a new share opens in the grid", "View large", shareAction())
    }

    @Test
    fun leavingTheCallViewWatchesNothing() {
        var shown by mutableStateOf(true)
        val sent = mutableListOf<List<app.semaphorechat.android.kit.voice.VideoTileRequest>>()
        rule.setContent {
            SemaphoreTheme(STORY_THEMES.first().palette) {
                KitRoot {
                    if (shown) {
                        VoiceCallScreen(
                            VoiceCallModel("Lounge", CallStatus.Connected, listOf(me, bobSharing)),
                            none, none, none, none, none,
                            onVideoTiles = { sent += it },
                            onResume = none,
                        )
                    }
                }
            }
        }
        rule.waitForIdle()
        assertEquals("the share on screen is demanded", "screen-bob", sent.last().single().trackSid)

        // Large and back: the stream is never dropped on the way.
        rule.onNodeWithContentDescription("Bob's screen").performClick()
        rule.waitForIdle()
        rule.onNodeWithContentDescription("Bob's screen").performClick()
        rule.waitForIdle()
        assertTrue("no empty demand while the view is open", sent.none { it.isEmpty() })

        rule.runOnUiThread { shown = false }
        rule.waitForIdle()
        assertEquals("leaving the view demands nothing", emptyList<Any>(), sent.last())
    }

    @Test
    fun anUnwatchedShareDemandsNothingAndAPressWatchesItAndOpensItLarge() {
        val watches = mutableListOf<Triple<String, StreamKind, Boolean>>()
        val sent = mutableListOf<List<VideoTileRequest>>()
        rule.setContent {
            SemaphoreTheme(STORY_THEMES.first().palette) {
                KitRoot {
                    VoiceCallScreen(
                        VoiceCallModel("Lounge", CallStatus.Connected, listOf(me, bobUnwatched)),
                        none, none, none, none, none,
                        onVideoTiles = { sent += it },
                        participants = ParticipantActions(watch = { id, kind, on -> watches += Triple(id, kind, on) }),
                        onResume = none,
                    )
                }
            }
        }
        rule.waitForIdle()
        assertTrue("nothing is demanded before Watch", sent.all { it.isEmpty() })
        assertEquals(WatchText.watchScreen("Bob"), shareAction())

        rule.onNodeWithContentDescription("Bob's screen").performClick()
        rule.waitForIdle()

        assertEquals(listOf(Triple("bob", StreamKind.Screen, true)), watches)
        assertEquals("the share opens large", "Back to all tiles", shareAction())
    }

    @Test
    fun stopWatchingTheLargeShareGoesBackToTheGrid() {
        val watches = mutableListOf<Triple<String, StreamKind, Boolean>>()
        var model by mutableStateOf(VoiceCallModel("Lounge", CallStatus.Connected, listOf(me, bobSharing)))
        rule.setContent {
            SemaphoreTheme(STORY_THEMES.first().palette) {
                KitRoot {
                    VoiceCallScreen(
                        model,
                        none, none, none, none, none,
                        focusedShare = "bob",
                        participants = ParticipantActions(watch = { id, kind, on -> watches += Triple(id, kind, on) }),
                        onResume = none,
                    )
                }
            }
        }
        rule.onNodeWithContentDescription(WatchText.STOP_WATCHING_STREAM).performClick()
        rule.waitForIdle()
        assertEquals(listOf(Triple("bob", StreamKind.Screen, false)), watches)
        // The store's next model has the share unwatched: the grid offers Watch again.
        rule.runOnUiThread { model = model.copy(participants = listOf(me, bobUnwatched)) }
        rule.waitForIdle()
        assertEquals(WatchText.watchScreen("Bob"), shareAction())
    }

    @Test
    fun anUnwatchedCameraIsAnAvatarWithWatch() {
        val watches = mutableListOf<Triple<String, StreamKind, Boolean>>()
        val sent = mutableListOf<List<VideoTileRequest>>()
        var model by mutableStateOf(VoiceCallModel("Lounge", CallStatus.Connected, listOf(me, bobCamera)))
        rule.setContent {
            SemaphoreTheme(STORY_THEMES.first().palette) {
                KitRoot {
                    VoiceCallScreen(
                        model,
                        none, none, none, none, none,
                        onVideoTiles = { sent += it },
                        participants = ParticipantActions(watch = { id, kind, on -> watches += Triple(id, kind, on) }),
                        onResume = none,
                    )
                }
            }
        }
        rule.waitForIdle()
        assertTrue("an unwatched camera is not demanded", sent.all { it.isEmpty() })

        // TalkBack reaches Watch as an action on the tile.
        val tile = rule.onNodeWithContentDescription("Bob").fetchSemanticsNode()
        val action = tile.config[SemanticsActions.CustomActions].single()
        assertEquals(WatchText.watchCamera("Bob"), action.label)
        rule.runOnUiThread { action.action() }
        rule.waitForIdle()
        assertEquals(listOf(Triple("bob", StreamKind.Camera, true)), watches)

        rule.runOnUiThread { model = model.copy(participants = listOf(me, bobCamera.copy(cameraWatched = true))) }
        rule.waitForIdle()
        assertEquals("a watched camera is demanded", "cam-bob", sent.last().single().trackSid)
        assertFalse(
            "a watched camera offers no Watch",
            rule.onNodeWithContentDescription("Bob").fetchSemanticsNode().config.contains(SemanticsActions.CustomActions),
        )
    }

    private val amySharing = VoiceParticipant("amy", "Amy", screenTrack = "screen-amy")

    /** Presses a person tile's Live action: TalkBack's way to the mark. */
    private fun pressLive(tile: String, name: String) {
        val action = rule.onNodeWithContentDescription(tile).fetchSemanticsNode().config[SemanticsActions.CustomActions]
            .single { it.label == WatchText.watchScreen(name) }
        rule.runOnUiThread { action.action() }
        rule.waitForIdle()
    }

    private fun call(model: () -> VoiceCallModel, watches: MutableList<Triple<String, StreamKind, Boolean>>, openShare: () -> String? = { null }, opened: () -> Unit = {}) {
        rule.setContent {
            SemaphoreTheme(STORY_THEMES.first().palette) {
                KitRoot {
                    VoiceCallScreen(
                        model(),
                        none, none, none, none, none,
                        participants = ParticipantActions(watch = { id, kind, on -> watches += Triple(id, kind, on) }),
                        openShare = openShare(),
                        onShareOpened = opened,
                        onResume = none,
                    )
                }
            }
        }
        rule.waitForIdle()
    }

    private fun shownLarge(name: String): Boolean =
        rule.onAllNodesWithContentDescription("$name's screen").fetchSemanticsNodes()
            .any { it.config[SemanticsActions.OnClick].label == "Back to all tiles" }

    @Test
    fun theLiveMarkOnASharersTileWatchesAndOpensTheirShare() {
        val watches = mutableListOf<Triple<String, StreamKind, Boolean>>()
        call({ VoiceCallModel("Lounge", CallStatus.Connected, listOf(me, bobUnwatched)) }, watches)
        pressLive("Bob, live", "Bob")
        assertEquals(listOf(Triple("bob", StreamKind.Screen, true)), watches)
        assertTrue(shownLarge("Bob"))
    }

    @Test
    fun withSeveralSharesTheStripUnderTheLargeOneMovesBetweenThem() {
        val watches = mutableListOf<Triple<String, StreamKind, Boolean>>()
        var people by mutableStateOf(listOf(me, bobUnwatched, amySharing.copy(screenWatched = false)))
        rule.setContent {
            SemaphoreTheme(STORY_THEMES.first().palette) {
                KitRoot {
                    VoiceCallScreen(
                        VoiceCallModel("Lounge", CallStatus.Connected, people),
                        none, none, none, none, none,
                        participants = ParticipantActions(watch = { id, kind, on ->
                            watches += Triple(id, kind, on)
                            people = people.map { if (it.id == id) it.copy(screenWatched = on) else it }
                        }),
                        onResume = none,
                    )
                }
            }
        }
        fun press(name: String) {
            rule.onNodeWithContentDescription("$name's screen").performClick()
            rule.waitForIdle()
        }

        press("Bob")
        assertTrue(shownLarge("Bob"))

        press("Amy")
        assertTrue("Amy's takes its place", shownLarge("Amy"))

        press("Bob")
        assertTrue("and back", shownLarge("Bob"))

        // Back to the grid: the share is still watched.
        press("Bob")
        assertFalse(shownLarge("Bob"))

        assertEquals(
            listOf(
                Triple("bob", StreamKind.Screen, true),
                // The one left stops: it would otherwise play on, sound included.
                Triple("bob", StreamKind.Screen, false),
                Triple("amy", StreamKind.Screen, true),
                Triple("amy", StreamKind.Screen, false),
                Triple("bob", StreamKind.Screen, true),
            ),
            watches,
        )
    }

    @Test
    fun aShareAskedForFromOutsideOpensLargeOnce() {
        val watches = mutableListOf<Triple<String, StreamKind, Boolean>>()
        var wanted by mutableStateOf<String?>("bob")
        var answered = 0
        call({ VoiceCallModel("Lounge", CallStatus.Connected, listOf(me, bobUnwatched)) }, watches, { wanted }) {
            answered++
            wanted = null
        }
        assertTrue(shownLarge("Bob"))
        assertEquals(listOf(Triple("bob", StreamKind.Screen, true)), watches)
        assertEquals(1, answered)
    }

    @Test
    fun aShareAskedForThatEndedLeavesTheGrid() {
        val watches = mutableListOf<Triple<String, StreamKind, Boolean>>()
        var answered = 0
        call({ VoiceCallModel("Lounge", CallStatus.Connected, listOf(me, bob)) }, watches, { "bob" }) { answered++ }
        assertEquals(1, answered)
        assertEquals(emptyList<Triple<String, StreamKind, Boolean>>(), watches)
    }

    /** The action Bob's share tile offers: "View large" in the grid, "Back to all tiles" focused. */
    private fun shareAction(): String? =
        rule.onNodeWithContentDescription("Bob's screen")
            .fetchSemanticsNode()
            .config[SemanticsActions.OnClick]
            .label

    @Test
    fun thePageIsReportedForTheGridTheLargeStreamsAndFullscreen() {
        var shown by mutableStateOf(true)
        var model by mutableStateOf(
            VoiceCallModel(
                "Lounge",
                CallStatus.Connected,
                listOf(me, bobSharing, bobCamera.copy(id = "cal", name = "Cal", cameraWatched = true)),
            ),
        )
        val focus = CallFocus()
        val pages = mutableListOf<CallPage?>()
        rule.setContent {
            SemaphoreTheme(STORY_THEMES.first().palette) {
                KitRoot {
                    if (shown) VoiceCallScreen(model, none, none, none, none, none, onResume = none, focus = focus, onPage = { pages += it })
                }
            }
        }
        rule.waitForIdle()
        assertEquals("the grid", listOf<CallPage?>(CallPage(null, null)), pages)

        rule.runOnUiThread { focus.show(LargeStream("bob", StreamKind.Screen)) }
        rule.waitForIdle()
        val share = pages.last()!!
        assertEquals(LargeStream("bob", StreamKind.Screen), share.large)
        val root = rule.onRoot().fetchSemanticsNode().size
        val shareBounds = share.bounds!!
        assertTrue("the large box alone: $shareBounds in $root", shareBounds.width > 0 && shareBounds.height < root.height)

        // Someone speaking redraws the page: the same page is not reported again.
        val count = pages.size
        rule.runOnUiThread { model = model.copy(participants = model.participants.map { it.copy(speaking = true) }) }
        rule.waitForIdle()
        assertEquals(count, pages.size)

        rule.runOnUiThread { focus.show(LargeStream("cal", StreamKind.Camera)) }
        rule.waitForIdle()
        assertEquals(LargeStream("cal", StreamKind.Camera), pages.last()!!.large)
        assertTrue(pages.last()!!.bounds!!.width > 0)

        rule.runOnUiThread { focus.show(LargeStream("bob", StreamKind.Screen)) }
        rule.waitForIdle()
        rule.onNodeWithContentDescription(FocusedShareText.FULLSCREEN).performClick()
        rule.waitForIdle()
        val full = pages.last()!!
        assertEquals(LargeStream("bob", StreamKind.Screen), full.large)
        assertEquals("the whole overlay", IntRect(0, 0, root.width, root.height), full.bounds)

        rule.runOnUiThread { shown = false }
        rule.waitForIdle()
        assertNull(pages.last())
    }
}
