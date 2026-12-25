// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import android.app.Application
import android.util.Rational
import app.semaphorechat.android.kit.UiEffect
import app.semaphorechat.android.kit.chat.ImageLoad
import app.semaphorechat.android.kit.voice.PictureSize
import app.semaphorechat.android.kit.voice.VideoSurface
import app.semaphorechat.android.kit.voice.VideoTileRequest
import app.semaphorechat.android.kit.voice.VoiceParticipant
import app.semaphorechat.android.screens.CallPage
import app.semaphorechat.android.screens.CallStatus
import app.semaphorechat.android.screens.VoiceCallModel
import app.semaphorechat.android.telecom.Answer
import app.semaphorechat.android.telecom.Answers
import app.semaphorechat.android.voice.GatewayLifetime
import app.semaphorechat.android.voice.guardedSurface
import io.livekit.android.renderer.TextureViewRenderer
import kotlinx.coroutines.flow.MutableStateFlow
import org.robolectric.RuntimeEnvironment
import android.os.Looper
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.requiredSize
import androidx.compose.material3.Text
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.layout.LocalWidthRange
import app.semaphorechat.android.kit.layout.WidthRange
import java.time.Duration
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config

/** What the app behind the small window does: kept, not drawn, nothing joined, closed when over. */
@RunWith(NativeSharingTestRunner::class)
@Config(sdk = [34], application = Application::class, qualifiers = "w1200dp-h800dp")
class InWindowRobolectricTest {
    @get:Rule
    val compose = createComposeRule()

    @Test
    fun theAppKeepsItsStateSizeAndColumnsWhileFrozenAndReturns() {
        var frozen by mutableStateOf(false)
        var side by mutableStateOf(900)
        var composedAs = 0
        var size = IntSize.Zero
        var range: WidthRange? = null
        var made = 0
        compose.setContent {
            CoreTheme(DEFAULT_APPEARANCE) {
                Box(Modifier.requiredSize(side.dp, 600.dp)) {
                    FrozenWhile(frozen) {
                        KitRoot(Modifier.onSizeChanged { size = it }) {
                            range = LocalWidthRange.current
                            composedAs = remember { ++made }
                            Text("the app")
                        }
                    }
                }
            }
        }
        compose.waitForIdle()
        val before = size
        val columns = range
        compose.onNodeWithText("the app").assertExists()

        frozen = true
        side = 200
        compose.waitForIdle()
        assertEquals(before, size)
        assertEquals("three columns stay three", columns, range)
        compose.onNodeWithText("the app").assertDoesNotExist()

        frozen = false
        side = 900
        compose.waitForIdle()
        assertEquals(before, size)
        assertEquals(1, composedAs)
        compose.onNodeWithText("the app").assertExists()
        assertNotNull(columns)
    }

    @Test
    fun anAnswerJoinsOnlyOnceTheAppIsFullSize() {
        var inWindow by mutableStateOf(true)
        var answer by mutableStateOf<String?>(null)
        val joined = mutableListOf<String>()
        compose.setContent {
            AnswerEffect(answer, inWindow) {
                joined += it
                answer = null
            }
        }
        answer = "dm-1"
        compose.waitForIdle()
        assertEquals(emptyList<String>(), joined)
        inWindow = false
        compose.waitForIdle()
        assertEquals(listOf("dm-1"), joined)
    }

    @Test
    fun theWindowClosesASecondAfterTheCallIsGoneButNotOnAMove() {
        var over by mutableStateOf(false)
        var closed by mutableIntStateOf(0)
        compose.setContent { CloseWhenOver(over) { closed++ } }
        // The wait is the main looper's, not the Compose clock's.
        fun pass(ms: Long) {
            compose.waitForIdle()
            shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(ms))
        }
        over = true
        pass(500)
        over = false
        pass(1_500)
        assertEquals("a move to another room", 0, closed)
        over = true
        pass(500)
        assertEquals(0, closed)
        pass(700)
        assertEquals(1, closed)
    }

    // ----- the whole of InWindow -------------------------------------------------------------

    /** A track's frames as the app keeps them, behind the gateway's own wrapper. */
    private class Frames : VideoSurface {
        override var size: PictureSize? by mutableStateOf(null)
            private set

        override fun sized(size: PictureSize) {
            this.size = size
        }

        override fun attach(renderer: TextureViewRenderer) = Unit
        override fun detach(renderer: TextureViewRenderer) = Unit
    }

    private val surfaces = listOf("a", "b", "c").map { guardedSurface(Frames(), GatewayLifetime({}, {}, {}, {})) }

    private fun cameras(speaking: String? = null) = VoiceCallModel(
        "Lobby",
        CallStatus.Connected,
        listOf("a", "b", "c").mapIndexed { i, id ->
            VoiceParticipant(id, id, speaking = id == speaking, cameraTrack = "track-$id", video = surfaces[i], cameraWatched = true)
        },
    )

    private val host = FakePip()
    private val window = CallWindow(host, RuntimeEnvironment.getApplication())
    private val calls = MutableStateFlow<VoiceCallModel?>(cameras())
    private val answers = MutableStateFlow<Any?>(null)
    private val sent = mutableListOf<List<String>>()

    private fun compose() {
        val demands = TileDemands { tiles -> sent += tiles.map { it.trackSid } }
        compose.setContent {
            CoreTheme(DEFAULT_APPEARANCE) {
                InWindow(window, calls, answers, demands, { _, _ -> MutableStateFlow(ImageLoad.Failed) }) { _, pageDemands ->
                    // The page's grid asks for every camera.
                    UiEffect(pageDemands) {
                        pageDemands.page(listOf("a", "b", "c").map { VideoTileRequest("track-$it", 100, 100, false) })
                    }
                }
            }
        }
        compose.waitForIdle()
        window.page(CallPage(null, null))
        compose.waitForIdle()
    }

    /** The main looper's time, which the holds and waits run on. */
    private fun pass(ms: Long) {
        compose.waitForIdle()
        shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(ms))
        compose.waitForIdle()
    }

    private val page = listOf("track-a", "track-b", "track-c")

    @Test
    fun theWindowAsksForItsOnePictureAndThePageGetsItsOwnBack() {
        compose()
        assertEquals(page, sent.last())
        window.modeChanged(true)
        pass(100)
        assertEquals(listOf("track-a"), sent.last())
        window.modeChanged(false)
        pass(100)
        assertEquals(page, sent.last())
    }

    @Test
    fun anotherSpeakerTakesThePictureOnlyAfterAMomentAndItsShapeFollows() {
        compose()
        window.modeChanged(true)
        pass(100)
        calls.value = cameras(speaking = "b")
        pass(1_000)
        assertEquals("a cough moves nothing", listOf("track-a"), sent.last())
        pass(800)
        assertEquals(listOf("track-b"), sent.last())

        surfaces[1].sized(PictureSize(720, 1280))
        pass(300)
        assertEquals("not before it has held", Rational(16, 9), host.params.last().aspectRatio)
        pass(400)
        assertEquals(Rational(720, 1280), host.params.last().aspectRatio)
    }

    @Test
    fun itNeverClosesWhileAnAnswerIsUnderWay() {
        compose()
        window.modeChanged(true)
        try {
            answers.value = "the model's answer"
            calls.value = null
            pass(3_000)
            assertEquals(0, host.closed)

            Answers.state.value = Answer(Ring("dm", "Priya", "u", "Priya", false, 0, 1), video = false)
            answers.value = null
            pass(3_000)
            assertEquals("Telecom's answer", 0, host.closed)

            Answers.state.value = null
            pass(1_500)
            assertEquals(1, host.closed)
        } finally {
            Answers.state.value = null
        }
    }
}
