// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import android.app.Application
import android.view.ViewGroup
import androidx.activity.ComponentActivity
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.core.graphics.Insets
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import app.semaphorechat.android.kit.KitPalette
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.voice.CallBar
import app.semaphorechat.android.screens.ChatConnection
import app.semaphorechat.android.screens.RECONNECTING_SHOWN_AFTER_MS
import app.semaphorechat.android.screens.TopChromeLayout
import app.semaphorechat.android.screens.settledConnection
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.annotation.Config

private const val STATUS_BAR = 96

/** The call bar and the rows with it sit above the page: they never cover its header. */
@RunWith(NativeSharingTestRunner::class)
@Config(sdk = [34], application = Application::class, qualifiers = "w411dp-h891dp-xhdpi")
class TopChromeLayoutRobolectricTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private val barShown = mutableStateOf(true)

    @Composable
    private fun Page() {
        SemaphoreTheme(KitPalette.fromPacked(List(16) { 0x808080FFL }, dark = true)) {
            KitRoot {
                TopChromeLayout(
                    chrome = {
                        if (barShown.value) {
                            Box(Modifier.testTag("bar")) {
                                CallBar("Lounge", "Connected", muted = false, deafened = false, onMute = {}, onDeafen = {}, onLeave = {}, onResume = {})
                            }
                        }
                    },
                ) {
                    Box(Modifier.fillMaxSize().safeDrawingPadding()) {
                        Text("general", Modifier.fillMaxWidth().testTag("header"))
                    }
                }
            }
        }
    }

    private fun show() {
        rule.setContent { Page() }
        rule.waitForIdle()
        rule.runOnUiThread {
            // Straight to Compose's view: the window's own decor would answer with no insets.
            val content = rule.activity.findViewById<ViewGroup>(android.R.id.content)
            ViewCompat.dispatchApplyWindowInsets(
                (content.getChildAt(0) as ViewGroup).getChildAt(0),
                WindowInsetsCompat.Builder()
                    .setInsets(WindowInsetsCompat.Type.statusBars(), Insets.of(0, STATUS_BAR, 0, 0))
                    .build(),
            )
        }
        rule.waitForIdle()
    }

    private fun bounds(tag: String) = rule.onNodeWithTag(tag).fetchSemanticsNode().boundsInRoot

    private fun headerStartsBelowTheBar() {
        show()
        val bar = bounds("bar")
        assertTrue("the bar clears the status bar: ${bar.top}", bar.top >= STATUS_BAR)
        // Straight under the bar: below it, and with no second status-bar inset.
        assertEquals(bar.bottom, bounds("header").top, 1f)
        // With no row the page keeps its own inset.
        barShown.value = false
        rule.waitForIdle()
        assertEquals(STATUS_BAR.toFloat(), bounds("header").top, 1f)
    }

    @Test
    fun portrait() = headerStartsBelowTheBar()

    @Test
    @Config(qualifiers = "w891dp-h411dp-land-xhdpi")
    fun landscape() = headerStartsBelowTheBar()

    @Test
    fun aShortReconnectIsNotMentionedAndOfflineIsAtOnce() {
        val connection = mutableStateOf(ChatConnection.Reconnecting)
        var said = ChatConnection.Offline
        rule.mainClock.autoAdvance = false
        rule.setContent { said = settledConnection(connection.value) }
        rule.mainClock.advanceTimeBy(RECONNECTING_SHOWN_AFTER_MS / 2)
        assertEquals(ChatConnection.Live, said)
        rule.mainClock.advanceTimeBy(RECONNECTING_SHOWN_AFTER_MS)
        assertEquals(ChatConnection.Reconnecting, said)
        connection.value = ChatConnection.Offline
        rule.mainClock.advanceTimeByFrame()
        rule.mainClock.advanceTimeByFrame()
        assertEquals(ChatConnection.Offline, said)
        // The next reconnect gets its own time.
        connection.value = ChatConnection.Reconnecting
        rule.mainClock.advanceTimeByFrame()
        rule.mainClock.advanceTimeByFrame()
        assertEquals(ChatConnection.Live, said)
    }
}
