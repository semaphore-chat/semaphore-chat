// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import android.Manifest
import android.app.NotificationManager
import android.content.Context
import android.content.Intent
import android.graphics.Color
import android.hardware.display.DisplayManager
import android.os.ParcelFileDescriptor
import android.view.Display
import android.view.Surface
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.performClick
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.filters.SdkSuppress
import androidx.test.platform.app.InstrumentationRegistry
import app.semaphorechat.android.fakecontrol.fakeControl
import app.semaphorechat.android.kit.voice.FocusedShareText
import app.semaphorechat.android.kit.voice.WatchText
import app.semaphorechat.android.kit.voice.shareTileAction
import app.semaphorechat.android.screens.LoungeText
import app.semaphorechat.android.screens.ShareText
import app.semaphorechat.android.screens.VoiceCallText
import java.io.File
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assume.assumeTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import uniffi.semaphore.VoiceStatus

/**
 * The call's picture-in-picture window on the emulator, with a real LiveKit call and another
 * participant sharing grey frames: leaving from the call page shrinks into the window, its
 * buttons reach the call, coming back shows what was left, closing it keeps the call, and a ring
 * while it is up is a notification.
 */
@OptIn(ExperimentalTestApi::class)
@RunWith(AndroidJUnit4::class)
class DevicePictureInPictureTest {
    @get:Rule
    val compose = deviceComposeRule()

    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val context: Context = instrumentation.targetContext
    private val arguments = InstrumentationRegistry.getArguments()
    private val timeoutMs = DeviceSignIn.timeoutMs

    private val room get() = argument("voiceChannel")
    private val liveKit by lazy { LiveKitAdmin(argument("livekitUrl"), argument("livekitKey"), argument("livekitSecret")) }

    private var sharer: ScreenSharer? = null
    private var scenario: ActivityScenario<MainActivity>? = null

    private fun argument(name: String): String {
        val value = arguments.getString(name)
        assumeTrue("native/scripts/android-device-test.sh passes -e $name", value != null)
        return value!!
    }

    @Before
    fun freshStart() {
        context.getSharedPreferences(NotificationPermission.PREFS, Context.MODE_PRIVATE)
            .edit().putBoolean(NotificationPermission.ASKED, true).commit()
        instrumentation.uiAutomation.grantRuntimePermission(context.packageName, Manifest.permission.POST_NOTIFICATIONS)
        context.getSystemService(NotificationManager::class.java).cancelAll()
        // The fake server counts its ids afresh for each test; the app remembers the ones it alerted.
        context.getSharedPreferences("friend-request-alerts", Context.MODE_PRIVATE).edit().clear().commit()
        runBlocking { SemaphoreHost.shutdownForTest() }
        listOf("core", "secrets", "e2ee-secrets", "last-community").forEach { File(context.noBackupFilesDir, it).deleteRecursively() }
    }

    @After
    fun endEverything() {
        sharer?.stop()
        runCatching { CallIntents.leave(context).send() }
        until("the call service stopped") { !CallService.running }
        ShareStore.get(context).dropAll()
        scenario?.close()
    }

    @Test
    fun theShareGoesToTheWindowAndComesBackAsItWasLeft() {
        val scenario = joinAndWatchTheShare()
        val session = checkNotNull(SemaphoreHost.current())

        home()
        until("in the window") { inWindow(scenario) }
        until("the window draws the share") { drawsGrey(scenario) }
        // Past the 3 s the page's own renderers stay.
        val since = System.currentTimeMillis()
        until("past the overlap") { System.currentTimeMillis() - since > 5_000 }
        assertEquals("still received", 1, session.subscribedVideoTracks(ScreenSharer.IDENTITY))
        until("still drawn without the page's renderers") { drawsGrey(scenario) }

        CallIntents.toggleMute(context).send()
        until("the server sees the mute") {
            LiveKitAdmin.micTrack(liveKit.participants(room).firstOrNull { it.optString("identity") == argument("voiceIdentity") })
                ?.optBoolean("muted") == true
        }

        reopen()
        until("full size") { !inWindow(scenario) }
        DeviceUi.waitUntilAtLeastOneExists(compose, shownLarge(), timeoutMs)

        compose.onNode(hasContentDescription(FocusedShareText.FULLSCREEN)).whenStill(compose).performClick()
        DeviceUi.waitUntilAtLeastOneExists(compose, hasTestTag(VoiceCallText.FULLSCREEN_TAG), timeoutMs)
        until("landscape") { rotation() != Surface.ROTATION_0 }
        home()
        until("in the window from fullscreen") { inWindow(scenario) }
        until("the home screen stays upright") { rotation() == Surface.ROTATION_0 }
        reopen()
        until("full size again") { !inWindow(scenario) }
        until("landscape again") { rotation() != Surface.ROTATION_0 }
        DeviceUi.waitUntilAtLeastOneExists(compose, hasTestTag(VoiceCallText.FULLSCREEN_TAG), timeoutMs)

        home()
        until("in the window to leave") { inWindow(scenario) }
        CallIntents.leave(context).send()
        until("the server sees us leave") {
            liveKit.participants(room).none { it.optString("identity") == argument("voiceIdentity") }
        }
        until("the window goes") { scenario.state == androidx.lifecycle.Lifecycle.State.DESTROYED }
        this.scenario = ActivityScenario.launch(MainActivity::class.java)
        DeviceUi.waitUntilAtLeastOneExists(compose, hasText(LoungeText.VOICE), timeoutMs)
    }

    @Test
    fun aRingInTheWindowIsANotificationAndAShareOpensAtFullSize() {
        val server = argument("server")
        val dm = argument("dmGroup")
        val priya = argument("author")
        val scenario = joinAndWatchTheShare()
        val manager = context.getSystemService(NotificationManager::class.java)

        home()
        until("in the window") { inWindow(scenario) }
        fakeControl(server, "dm_call_join", """{"dmGroupId":"$dm","userId":"$priya"}""")
        // Posted only for a ring the app does not show itself, so there is no banner.
        until("the ring is a notification") {
            manager.activeNotifications.any { it.tag == scoped(IncomingCallNotification.tag(dm)) }
        }
        fakeControl(server, "dm_call_leave", """{"dmGroupId":"$dm","userId":"$priya"}""")
        until("the ring stopped") { SemaphoreHost.current()?.incoming?.ring?.value == null }

        // Over the socket, to a core told it is not readable.
        // A person of the scenario (`entity_uuid` of "u-samira"): the server knows only those.
        val sender = scenarioId("u-samira")
        fakeControl(server, "friend_request", """{"senderId":"$sender"}""")
        until("the friend request is a notification") {
            manager.activeNotifications.any { it.tag?.let(Servers::untagged)?.startsWith("friend-request:") == true }
        }
        fakeControl(server, "friend_request", """{"senderId":"$sender","kind":"cancel"}""")

        var launched: Intent? = null
        scenario.onActivity { launched = it.intent }
        context.startActivity(
            Intent(Intent.ACTION_SEND)
                .setClass(context, ShareActivity::class.java)
                .setType("text/plain")
                .putExtra(Intent.EXTRA_TEXT, "Shared while in the window")
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
        )
        until("full size") { !inWindow(scenario) }
        DeviceUi.waitUntilAtLeastOneExists(compose, hasText(ShareText.TITLE), timeoutMs)
        // ActivityScenario knows its activity by the launch intent, which the share replaced.
        scenario.onActivity { it.intent = launched }
    }

    @Test
    fun closingTheWindowKeepsTheCall() {
        val scenario = joinAndWatchTheShare()
        val core = checkNotNull(SemaphoreHost.current()).host.core()
        home()
        until("in the window") { inWindow(scenario) }
        var task = 0
        scenario.onActivity { task = it.taskId }
        shell("am stack remove $task")
        until("the window is closed") { scenario.state == androidx.lifecycle.Lifecycle.State.DESTROYED }
        until("in the background") { !SemaphoreHost.inForeground }
        assertEquals(VoiceStatus.CONNECTED, core.voice().status)
        assertEquals(true, CallService.running)
    }

    @Test
    fun leavingWithNoPictureOpensNoWindow() {
        val scenario = join()
        val core = checkNotNull(SemaphoreHost.current()).host.core()
        home()
        until("in the background") { !SemaphoreHost.inForeground }
        assertFalse(inWindow(scenario))
        assertEquals(VoiceStatus.CONNECTED, core.voice().status)
    }

    /** The fake server's id for a scenario entity: a UUIDv5 in its namespace. */
    private fun scenarioId(name: String): String {
        val namespace = java.util.UUID.fromString("5e3a9b0e-0000-4000-8000-656e74697479")
        val bytes = java.nio.ByteBuffer.allocate(16)
            .putLong(namespace.mostSignificantBits)
            .putLong(namespace.leastSignificantBits)
            .array()
        val hash = java.security.MessageDigest.getInstance("SHA-1").digest(bytes + name.toByteArray(Charsets.UTF_8))
        hash[6] = ((hash[6].toInt() and 0x0f) or 0x50).toByte()
        hash[8] = ((hash[8].toInt() and 0x3f) or 0x80).toByte()
        val buffer = java.nio.ByteBuffer.wrap(hash, 0, 16)
        return java.util.UUID(buffer.long, buffer.long).toString()
    }

    private fun join(): ActivityScenario<MainActivity> {
        val scenario = ActivityScenario.launch(MainActivity::class.java)
        this.scenario = scenario
        DeviceSignIn.signIn(compose, argument("server"))
        DeviceUi.waitUntilAtLeastOneExists(compose, hasText("Squad Up"), timeoutMs)
        compose.onAllNodes(hasText("Join") and hasClickAction())[0].whenStill(compose).performClick()
        DeviceUi.waitUntilAtLeastOneExists(compose, hasText("Join voice"), timeoutMs)
        compose.onAllNodes(hasText("Join voice") and hasClickAction())[0].whenStill(compose).performClick()
        DeviceUi.waitUntilAtLeastOneExists(compose, hasText("Connected"), timeoutMs)
        return scenario
    }

    @Test
    @SdkSuppress(minSdkVersion = 30)
    fun theWindowTakesThePicturesShape() {
        val scenario = joinAndWatchTheShare(width = 360, height = 640)
        home()
        until("in the window") { inWindow(scenario) }
        // Taller than wide: only the frames' own shape does that (without it the window is 16:9).
        // And small: before the window has its new size, the whole portrait screen is tall too.
        until("a portrait window") {
            var tall = false
            scenario.onActivity {
                val view = it.window.decorView
                val screen = it.windowManager.maximumWindowMetrics.bounds
                tall = view.height > view.width && view.height < screen.height() * 3 / 4
            }
            tall
        }
    }

    private fun joinAndWatchTheShare(width: Int = 640, height: Int = 360): ActivityScenario<MainActivity> {
        val scenario = join()
        sharer = ScreenSharer.start(context, liveKit, room, width, height)
        val live = SemanticsMatcher("the sharer's Live mark") { node ->
            node.config.getOrNull(SemanticsActions.CustomActions).orEmpty()
                .any { it.label == WatchText.watchScreen(ScreenSharer.NAME) }
        }
        DeviceUi.waitUntilAtLeastOneExists(compose, live, timeoutMs)
        val action = compose.onNode(live).fetchSemanticsNode().config[SemanticsActions.CustomActions]
            .first { it.label == WatchText.watchScreen(ScreenSharer.NAME) }
        compose.runOnUiThread { action.action() }
        DeviceUi.waitUntilAtLeastOneExists(compose, shownLarge(), timeoutMs)
        // Shown large before its frames are subscribed: until then there is no picture, so no window.
        until("the share is playing") {
            SemaphoreHost.current()?.voice?.call?.value?.participants
                ?.any { it.id == ScreenSharer.IDENTITY && it.screenVideo != null } == true
        }
        compose.waitForIdle()
        return scenario
    }

    private fun shownLarge() = hasContentDescription("${ScreenSharer.NAME}'s screen") and
        SemanticsMatcher("shown large") { it.config.getOrNull(SemanticsActions.OnClick)?.label == shareTileAction(focused = true) }

    private fun until(what: String, condition: () -> Boolean) {
        runCatching { DeviceUi.waitUntil(compose, timeoutMs) { condition() } }
            .onFailure { throw AssertionError("timed out waiting for $what", it) }
    }

    private fun inWindow(scenario: ActivityScenario<MainActivity>): Boolean {
        var inWindow = false
        scenario.onActivity { inWindow = it.isInPictureInPictureMode }
        return inWindow
    }

    /** Whether the window shows the sharer's grey frames, a quarter of the way across it. */
    private fun drawsGrey(scenario: ActivityScenario<MainActivity>): Boolean {
        val at = IntArray(2)
        var width = 0
        var height = 0
        scenario.onActivity {
            it.window.decorView.getLocationOnScreen(at)
            width = it.window.decorView.width
            height = it.window.decorView.height
        }
        val shot = instrumentation.uiAutomation.takeScreenshot() ?: return false
        val x = at[0] + width / 4
        val y = at[1] + height / 2
        if (width == 0 || x !in 0 until shot.width || y !in 0 until shot.height) return false
        val pixel = shot.getPixel(x, y)
        return listOf(Color.red(pixel), Color.green(pixel), Color.blue(pixel)).all { it in 115..145 }
    }

    private fun rotation(): Int = context.getSystemService(DisplayManager::class.java).getDisplay(Display.DEFAULT_DISPLAY).rotation

    private fun home() = shell("input keyevent KEYCODE_HOME")

    private fun reopen() = shell("am start -a android.intent.action.MAIN -c android.intent.category.LAUNCHER -n ${context.packageName}/.MainActivity")

    private fun shell(command: String): String {
        val pfd = instrumentation.uiAutomation.executeShellCommand(command)
        return ParcelFileDescriptor.AutoCloseInputStream(pfd).bufferedReader().use { it.readText() }
    }
}
