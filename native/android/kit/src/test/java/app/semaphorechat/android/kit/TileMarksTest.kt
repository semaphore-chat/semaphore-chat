// Semaphore Chat's Android Compose kit. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.kit

import androidx.activity.ComponentActivity
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.size
import androidx.compose.ui.Modifier
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.unit.dp
import app.semaphorechat.android.kit.stories.FakeVideoSurface
import app.semaphorechat.android.kit.stories.STORY_THEMES
import app.semaphorechat.android.kit.voice.GridBucket
import app.semaphorechat.android.kit.voice.LIVE_MARK_TAG
import app.semaphorechat.android.kit.voice.TileMarks
import app.semaphorechat.android.kit.voice.VoiceParticipant
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [34])
class TileMarksTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    @Test
    fun theLiveChipKeepsItsWidthBesideThreeMuteMarks() {
        val sharer = VoiceParticipant("sam", "Sam", screenTrack = "screen")
        val marked = sharer.copy(video = FakeVideoSurface, serverMuted = true, deafened = true, muted = true, volumePercent = 0)
        rule.setContent {
            SemaphoreTheme(STORY_THEMES.first().palette) {
                KitRoot {
                    Column {
                        // A crowd's tile at phone width.
                        Box(Modifier.size(107.dp)) { TileMarks(sharer, GridBucket.Crowd) }
                        Box(Modifier.size(107.dp)) { TileMarks(marked, GridBucket.Crowd) }
                    }
                }
            }
        }
        val (plain, beside) = rule.onAllNodesWithTag(LIVE_MARK_TAG).fetchSemanticsNodes().map { it.boundsInRoot }
        assertEquals(plain.width, beside.width, 0.5f)
        // Under the marks' line, not over it.
        val marksBottom = with(rule.density) { (107 + 8 + 16).dp.toPx() }
        assertTrue("$beside", beside.top >= marksBottom)
    }
}
