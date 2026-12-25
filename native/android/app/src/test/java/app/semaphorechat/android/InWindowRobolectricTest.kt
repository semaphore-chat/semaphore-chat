// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import android.app.Application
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
}
