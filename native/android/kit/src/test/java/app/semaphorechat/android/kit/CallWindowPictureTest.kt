// Semaphore Chat's Android Compose kit. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.kit

import android.content.Context
import android.os.Looper
import androidx.activity.ComponentActivity
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.unit.dp
import androidx.test.core.app.ApplicationProvider
import app.semaphorechat.android.kit.stories.STORY_THEMES
import app.semaphorechat.android.kit.voice.GridBucket
import app.semaphorechat.android.kit.voice.LocalPicturesOff
import app.semaphorechat.android.kit.voice.PictureRenderer
import app.semaphorechat.android.kit.voice.PictureSize
import app.semaphorechat.android.kit.voice.ScreenShareTile
import app.semaphorechat.android.kit.voice.VideoSurface
import app.semaphorechat.android.kit.voice.VideoTile
import app.semaphorechat.android.kit.voice.VoiceParticipant
import io.livekit.android.renderer.TextureViewRenderer
import kotlin.concurrent.thread
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class CallWindowPictureTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    @Test
    fun theRendererReportsTheUprightSizeOnTheMainThread() {
        val sizes = mutableListOf<Pair<PictureSize, Boolean>>()
        val renderer = rule.runOnUiThread {
            PictureRenderer(ApplicationProvider.getApplicationContext<Context>()) {
                sizes += it to (Looper.myLooper() == Looper.getMainLooper())
            }
        }
        listOf(0, 90, 180, 270).forEach { rotation ->
            thread { renderer.onFrameResolutionChanged(640, 480, rotation) }.join()
        }
        shadowOf(Looper.getMainLooper()).idle()

        val wide = PictureSize(640, 480) to true
        val tall = PictureSize(480, 640) to true
        assertEquals(listOf(wide, tall, wide, tall), sizes)
    }

    @Test
    fun noRendererWhilePicturesAreOff() {
        var attached = 0
        var detached = 0
        val surface = object : VideoSurface {
            override val size: PictureSize? get() = null

            override fun sized(size: PictureSize) = Unit

            override fun attach(renderer: TextureViewRenderer) { attached++ }
            override fun detach(renderer: TextureViewRenderer) { detached++ }
        }
        val person = VoiceParticipant("bob", "Bob", video = surface, screenTrack = "s", screenVideo = surface, screenWatched = true)
        var off by mutableStateOf(true)
        rule.setContent {
            SemaphoreTheme(STORY_THEMES.first().palette) {
                KitRoot {
                    CompositionLocalProvider(LocalPicturesOff provides off) {
                        androidx.compose.foundation.layout.Column {
                            VideoTile(person, GridBucket.Solo, surface, Modifier.size(100.dp))
                            ScreenShareTile(person, Modifier.size(100.dp))
                        }
                    }
                }
            }
        }
        rule.waitForIdle()
        assertEquals(0, attached)

        rule.runOnUiThread { off = false }
        rule.waitForIdle()
        assertEquals(2, attached)

        rule.runOnUiThread { off = true }
        rule.waitForIdle()
        assertEquals(2, detached)
    }
}
