// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.unit.Density
import androidx.compose.ui.platform.LocalDensity
import app.semaphorechat.android.kit.voice.CallBarText
import app.semaphorechat.android.kit.KitText
import app.semaphorechat.android.screens.ReplayNoticeItem
import app.semaphorechat.android.screens.ReplayNotices
import android.app.Application
import android.view.ViewGroup
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.height
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.unit.dp
import app.semaphorechat.android.kit.LocalSheetWatch
import app.semaphorechat.android.kit.Overlay
import app.semaphorechat.android.kit.Sheet
import app.semaphorechat.android.kit.SheetWatch
import app.semaphorechat.android.screens.NewSignInNotice
import androidx.activity.ComponentActivity
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.MutableState
import androidx.compose.runtime.snapshots.Snapshot
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.core.graphics.Insets
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import app.semaphorechat.android.kit.KitPalette
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.voice.CallBar
import app.semaphorechat.android.kit.voice.IncomingCallBanner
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
        SemaphoreTheme(KitPalette.fromPacked(List(17) { 0x808080FFL }, dark = true)) {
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

    private fun show(statusBar: Int = STATUS_BAR, keyboard: Int = 0, page: @Composable () -> Unit = { Page() }) {
        rule.setContent { page() }
        rule.waitForIdle()
        rule.runOnUiThread {
            // Straight to Compose's view: the window's own decor would answer with no insets.
            val content = rule.activity.findViewById<ViewGroup>(android.R.id.content)
            ViewCompat.dispatchApplyWindowInsets(
                (content.getChildAt(0) as ViewGroup).getChildAt(0),
                WindowInsetsCompat.Builder()
                    .setInsets(WindowInsetsCompat.Type.statusBars(), Insets.of(0, statusBar, 0, 0))
                    .setInsets(WindowInsetsCompat.Type.ime(), Insets.of(0, 0, 0, keyboard))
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

    @Composable
    private fun Themed(content: @Composable () -> Unit) {
        SemaphoreTheme(KitPalette.fromPacked(List(17) { 0x808080FFL }, dark = true)) { KitRoot { content() } }
    }

    // A phone on its side with the keyboard up has little height: the rows scroll in their share.
    @Test
    @Config(qualifiers = "w891dp-h411dp-land-xhdpi")
    fun theRowsLeaveTheHeaderAndComposerTheirRoomOverTheKeyboard() {
        val keyboard = 400
        show(statusBar = 48, keyboard = keyboard) {
            Themed {
                TopChromeLayout(
                    chrome = {
                        CallBar("Lounge", "Connected", muted = false, deafened = false, onMute = {}, onDeafen = {}, onLeave = {}, onResume = {})
                        NewSignInNotice("Your account was signed in to on another device, from 203.0.113.7. If this wasn't you, sign it out in Settings > Sessions. Then change your password if you can.", {}, {})
                    },
                ) {
                    Column(Modifier.fillMaxSize().safeDrawingPadding()) {
                        Box(Modifier.fillMaxWidth().height(56.dp).testTag("header"))
                        Spacer(Modifier.weight(1f))
                        Box(Modifier.fillMaxWidth().height(56.dp).testTag("composer"))
                    }
                }
            }
        }
        val header = bounds("header")
        val composer = bounds("composer")
        assertEquals(112f, header.height, 1f)
        assertEquals(112f, composer.height, 1f)
        assertTrue("composer $composer under header $header", composer.top >= header.bottom)
        assertTrue("composer above the keyboard: $composer", composer.bottom <= 822 - keyboard)
    }

    // The largest font on a small phone, a long list of people recording.
    private fun muteAndLeaveStayWholeUnderTheReplayCard(keyboard: Int) {
        val people = listOf("A person with a very long display name", "Priya Raman", "Sam Okafor", "Noor Haddad")
        val items = people.map { ReplayNoticeItem(it, "$it's replay includes voices") }
        show(statusBar = 48, keyboard = keyboard) {
            Themed {
                val density = LocalDensity.current
                CompositionLocalProvider(LocalDensity provides Density(density.density, fontScale = 2f)) {
                    TopChromeLayout(
                        chrome = {},
                        bar = { CallBar("Lounge", "Connected", muted = false, deafened = false, onMute = {}, onDeafen = {}, onLeave = {}, onResume = {}) },
                        notice = { short ->
                            ReplayNotices(items, "Replay includes voices: " + people.joinToString(), {}, {}, Modifier.testTag("card"), short)
                        },
                    ) {
                        Box(Modifier.fillMaxSize().safeDrawingPadding().testTag("page"))
                    }
                }
            }
        }
        val window = rule.onRoot().fetchSemanticsNode().boundsInRoot
        for (button in listOf(CallBarText.MUTE, CallBarText.LEAVE)) {
            val node = rule.onNodeWithContentDescription(button).fetchSemanticsNode()
            assertEquals("$button is clipped", node.size.height.toFloat(), node.boundsInRoot.height, 1f)
            assertTrue("$button is under the keyboard", node.boundsInRoot.bottom <= window.bottom - keyboard)
        }
        // Dismiss is at the card's top, so it shows whole even where the card has to scroll.
        val dismiss = rule.onNodeWithContentDescription(KitText.DISMISS).fetchSemanticsNode()
        assertEquals("Dismiss is clipped", dismiss.size.height.toFloat(), dismiss.boundsInRoot.height, 1f)
        val card = bounds("card")
        assertTrue("the card takes at most a third: $card", card.height <= window.height / 3 + 1)
        // There is little height at this font size: core's one line, with or without the keyboard.
        rule.onNodeWithText("Replay includes voices:", substring = true).assertIsDisplayed()
    }

    @Test
    @Config(qualifiers = "w360dp-h800dp-xhdpi")
    fun theReplayCardLeavesMuteAndLeaveAtTheLargestFont() = muteAndLeaveStayWholeUnderTheReplayCard(keyboard = 0)

    @Test
    @Config(qualifiers = "w360dp-h800dp-xhdpi")
    fun theReplayCardLeavesMuteAndLeaveOverTheKeyboard() = muteAndLeaveStayWholeUnderTheReplayCard(keyboard = 640)

    @Test
    @Config(qualifiers = "w360dp-h800dp-xhdpi")
    fun theReplayCardSaysEachPersonWhereThereIsHeightForIt() {
        show(statusBar = 48) {
            Themed {
                val items = listOf(ReplayNoticeItem("mike", "Mike's replay includes voices"))
                TopChromeLayout(chrome = {}, notice = { short -> ReplayNotices(items, "the line", {}, {}, short = short) }) {
                    Box(Modifier.fillMaxSize())
                }
            }
        }
        rule.onNodeWithText("Mike's replay includes voices").assertIsDisplayed()
    }

    // Without the keyboard there is room for a ringing call with its buttons.
    @Test
    @Config(qualifiers = "w800dp-h360dp-land-xhdpi")
    fun aRingingCallShowsWholeOnAPhoneOnItsSide() {
        show(statusBar = 48) {
            Themed {
                TopChromeLayout(
                    chrome = {},
                    urgent = { IncomingCallBanner("Priya Raman", isGroup = false, onJoin = {}, onDecline = {}, elsewhere = "Lounge") },
                ) { Box(Modifier.fillMaxSize()) }
            }
        }
        rule.onNodeWithText("Join").assertIsDisplayed()
        val join = rule.onNodeWithText("Join").fetchSemanticsNode()
        assertEquals("not clipped", join.size.height.toFloat(), join.boundsInRoot.height, 1f)
    }

    // A recreated activity composes the viewer and the rows at once.
    @Test
    fun anOverlayUpFromTheStartIsNotShrunk() {
        show {
            Themed {
                val watch = remember { SheetWatch() }
                CompositionLocalProvider(LocalSheetWatch provides watch) {
                    TopChromeLayout(chrome = { Text("call bar", Modifier.testTag("bar")) }) {
                        Overlay(fullscreen = true) { Box(Modifier.fillMaxSize().testTag("video")) }
                    }
                }
            }
        }
        rule.onNodeWithTag("bar").assertDoesNotExist()
        assertEquals(0f, bounds("video").top, 0f)
    }

    @Test
    fun aFullscreenOverlayKeepsItsSizeUnderOnlyTheUrgentRows() {
        var fullscreen by mutableStateOf(false)
        show {
            Themed {
                val watch = remember { SheetWatch() }
                CompositionLocalProvider(LocalSheetWatch provides watch) {
                    TopChromeLayout(
                        chrome = { Text("call bar", Modifier.testTag("bar")) },
                        urgent = { Text("Priya is calling", Modifier.testTag("ring")) },
                    ) {
                        Box(Modifier.fillMaxSize().testTag("page"))
                        if (fullscreen) Overlay(fullscreen = true) { Box(Modifier.fillMaxSize().testTag("video")) }
                    }
                }
            }
        }
        assertTrue(bounds("page").top >= bounds("bar").bottom)
        fullscreen = true
        rule.waitForIdle()
        rule.onNodeWithTag("bar").assertDoesNotExist()
        rule.onNodeWithTag("ring").assertIsDisplayed()
        assertEquals(0f, bounds("video").top, 0f)
        assertEquals(rule.onRoot().fetchSemanticsNode().boundsInRoot.height, bounds("video").height, 1f)
        assertTrue("the call is under the status bar", bounds("ring").top >= STATUS_BAR)
        fullscreen = false
        rule.waitForIdle()
        assertTrue(bounds("page").top >= bounds("bar").bottom)
    }

    // A recreated activity (dark mode with a sheet open) composes page and sheet at once: the
    // sheet must still take Back first.
    @Test
    fun anOpenSheetTakesBackBeforeThePage() {
        var sheetOpen by mutableStateOf(true)
        var pageBacks = 0
        show {
            Themed {
                TopChromeLayout(chrome = {}, over = { Sheet(sheetOpen, { sheetOpen = false }, "Members") {} }) {
                    BackHandler { pageBacks++ }
                    BoxWithConstraints { BackHandler { pageBacks++ } }
                }
            }
        }
        rule.runOnUiThread { rule.activity.onBackPressedDispatcher.onBackPressed() }
        rule.waitForIdle()
        assertEquals(false, sheetOpen)
        assertEquals(0, pageBacks)
    }

    // With the clock held, a write from the test's thread is only seen once it is applied.
    private fun become(connection: MutableState<ChatConnection>, next: ChatConnection) = rule.runOnUiThread {
        connection.value = next
        Snapshot.sendApplyNotifications()
    }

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
        become(connection, ChatConnection.Offline)
        rule.mainClock.advanceTimeByFrame()
        rule.mainClock.advanceTimeByFrame()
        assertEquals(ChatConnection.Offline, said)
        // The next reconnect gets its own time.
        become(connection, ChatConnection.Reconnecting)
        rule.mainClock.advanceTimeByFrame()
        rule.mainClock.advanceTimeByFrame()
        assertEquals(ChatConnection.Live, said)
    }
}
