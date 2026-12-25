// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import app.semaphorechat.android.kit.voice.PictureSize
import androidx.activity.ComponentActivity
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.test.getBoundsInRoot
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.unit.dp
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.layout.PhonePane
import app.semaphorechat.android.kit.stories.STORY_THEMES
import app.semaphorechat.android.kit.voice.VideoSurface
import app.semaphorechat.android.kit.voice.VoiceParticipant
import io.livekit.android.renderer.TextureViewRenderer
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/**
 * A call's video tile through every unfold and fold of its window (MainActivity handles the size
 * change itself): the real [VoiceCallScreen] in the Lounge's centre keeps its renderer, so the
 * track is attached once and never detached, and the video does not blink.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w1280dp-h800dp-xhdpi")
class VoiceUnfoldTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private var width by mutableStateOf(PHONE)
    private var height by mutableStateOf(700)

    private class Recording : VideoSurface {
        val attached = mutableListOf<TextureViewRenderer>()
        var detached = 0

        override val size: PictureSize? get() = null

        override fun sized(size: PictureSize) = Unit

        override fun attach(renderer: TextureViewRenderer) {
            attached += renderer
        }

        override fun detach(renderer: TextureViewRenderer) {
            detached++
        }
    }

    @Test
    fun aVideoTileKeepsItsRendererAcrossEveryUnfoldAndFold() {
        val video = Recording()
        val none: () -> Unit = {}
        val call = VoiceCallModel(
            "Lounge",
            CallStatus.Connected,
            listOf(
                VoiceParticipant("me", "Me", self = true),
                VoiceParticipant("bob", "Bob", cameraTrack = "cam-bob", cameraWatched = true, video = video),
            ),
        )
        rule.setContent {
            SemaphoreTheme(STORY_THEMES.first().palette) {
                Box(Modifier.size(width.dp, height.dp)) {
                    KitRoot {
                        LoungeLayout(
                            communities = Load.Ready(listOf(CommunitySummary("c1", "Lumen Studio"))),
                            current = "c1",
                            inboxCurrent = false,
                            inboxCount = 0,
                            allOpen = false,
                            sheetQuery = "",
                            onSheetQuery = {},
                            onOpenCommunity = {},
                            onOpenInbox = {},
                            onOpenAll = {},
                            onCloseAll = {},
                            leftLabel = LoungePaneText.CHANNELS,
                            left = { Text("the channel list") },
                            centre = { VoiceCallScreen(call, none, none, none, none, none, onResume = none) },
                            onRetry = {},
                            phonePane = PhonePane.Centre,
                        )
                    }
                }
            }
        }
        rule.waitForIdle()
        assertEquals(1, video.attached.size)
        val renderer = video.attached[0]
        for (to in listOf(COMPACT, PHONE, WIDE, PHONE)) {
            rule.runOnIdle { width = to }
            rule.waitForIdle()
            assertEquals("attached once, at $to dp", 1, video.attached.size)
            assertEquals("never detached, at $to dp", 0, video.detached)
            assertNotNull("the same renderer is still in the view tree at $to dp", renderer.parent)
        }
    }

    @Test
    fun aLargeCameraAndTheStripKeepTheirRenderersThroughEveryFoldAndRotation() {
        val large = Recording()
        val small = Recording()
        val none: () -> Unit = {}
        val call = VoiceCallModel(
            "Lounge",
            CallStatus.Connected,
            listOf(
                VoiceParticipant("me", "Me", self = true),
                VoiceParticipant("bob", "Bob", cameraTrack = "cam-bob", cameraWatched = true, video = large),
                VoiceParticipant("amy", "Amy", cameraTrack = "cam-amy", cameraWatched = true, video = small),
            ),
        )
        rule.setContent {
            SemaphoreTheme(STORY_THEMES.first().palette) {
                Box(Modifier.size(width.dp, height.dp)) {
                    KitRoot {
                        VoiceCallScreen(call, none, none, none, none, none, onResume = none, focusedCamera = "bob")
                    }
                }
            }
        }
        rule.waitForIdle()
        fun strip() = rule.onNodeWithContentDescription("Amy").getBoundsInRoot()
        fun largeTile() = rule.onNodeWithContentDescription("Bob").getBoundsInRoot()
        assertTrue("under it, upright", strip().top >= largeTile().bottom)
        // On its side, unfolded, folded again.
        for ((w, h) in listOf(800 to 360, 673 to 700, 800 to 360, PHONE to 700)) {
            rule.runOnIdle {
                width = w
                height = h
            }
            rule.waitForIdle()
            if (h == 360) assertTrue("beside it, on its side", strip().left >= largeTile().right)
            for (video in listOf(large, small)) {
                assertEquals("attached once, at $w x $h", 1, video.attached.size)
                assertEquals("never detached, at $w x $h", 0, video.detached)
            }
        }
    }

    private companion object {
        const val PHONE = 392
        const val COMPACT = 800
        const val WIDE = 1250
    }
}
