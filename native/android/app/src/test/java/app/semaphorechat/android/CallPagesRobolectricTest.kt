// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.kit.KitText
import androidx.compose.ui.test.assertIsDisplayed
import uniffi.semaphore.VoiceView
import android.app.Application
import androidx.activity.ComponentActivity
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithContentDescription
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import app.semaphorechat.android.kit.KitPalette
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.kit.UiDispatcher
import app.semaphorechat.android.screens.CallDetailsText
import app.semaphorechat.android.screens.Route
import app.semaphorechat.android.screens.SettingsSection
import java.nio.file.Files
import java.util.concurrent.ConcurrentHashMap
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assume.assumeTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.annotation.Config
import uniffi.semaphore.CoreEvent
import uniffi.semaphore.VideoTrackView
import uniffi.semaphore.ViewKey
import uniffi.semaphore.WallClock
import uniffi.semaphore_mobile.MobileConfig
import uniffi.semaphore_mobile.MobileHost
import uniffi.semaphore_mobile.SecretStore
import uniffi.semaphore_mobile.start

/**
 * A call's page with other pages over it, on the app's real [Screens]: a real [AppModel] signed in
 * to semaphore-fake-server (native/scripts/android.sh passes it) and a [VoiceStore] over a fake
 * voice core.
 */
@RunWith(NativeSharingTestRunner::class)
@Config(sdk = [34], application = Application::class, qualifiers = "w360dp-h800dp-xhdpi")
class CallPagesRobolectricTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private val server: String? = System.getProperty("semaphore.fakeServer")
    private val palette = KitPalette.fromPacked(List(17) { 0x808080FFL }, dark = true)

    private class MemorySecrets : SecretStore {
        val values = ConcurrentHashMap<String, String>()
        override fun load(key: String): String? = values[key]
        override fun save(key: String, value: String) {
            values[key] = value
        }
        override fun delete(key: String) {
            values.remove(key)
        }
    }

    private object NoLastCommunity : LastCommunity {
        override fun get(server: String): String? = null
        override fun set(server: String, communityId: String) = Unit
    }

    private object Clock : WallClock {
        override fun nowMs(): ULong = System.currentTimeMillis().toULong()
    }

    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
    private val events = MutableSharedFlow<CoreEvent>(extraBufferCapacity = 16)
    private var host: MobileHost? = null
    private lateinit var model: AppModel
    private lateinit var voice: VoiceStore

    private val call = connected(
        participants = listOf(
            participant("u-me", "Me", self = true),
            participant("u-sam", "Sam", screenShare = VideoTrackView("s-sam", 1920u, 1080u)),
            participant("u-amy", "Amy", screenShare = VideoTrackView("s-amy", 1920u, 1080u)),
        ),
    )
    private val core = VoiceStoreTest.FakeVoiceCore(view = call)

    @After
    fun stop() {
        scope.cancel()
        host?.shutdown()
    }

    private fun until(what: String, condition: () -> Boolean) {
        val deadline = System.nanoTime() + 45_000_000_000
        while (!condition()) {
            check(System.nanoTime() < deadline) { "timed out waiting for $what: stack ${model.navigator.stack.value}" }
            rule.runOnIdle {}
            Thread.sleep(20)
        }
        rule.waitForIdle()
    }

    /** Signed in, in a call with two shares, on its page. */
    private fun show(shown: VoiceView = call) {
        assumeTrue("android.sh passes the fake server", server != null)
        val pipe = EventPipe()
        uniffi.semaphore.uniffiCallbackInterfaceCoreListener.register(uniffi.semaphore.UniffiLib)
        uniffi.semaphore.uniffiCallbackInterfaceKeepAwakeHost.register(uniffi.semaphore.UniffiLib)
        uniffi.semaphore.uniffiCallbackInterfaceMediaEngineHost.register(uniffi.semaphore.UniffiLib)
        uniffi.semaphore.uniffiCallbackInterfaceWallClock.register(uniffi.semaphore.UniffiLib)
        uniffi.semaphore_mobile.uniffiCallbackInterfaceSecretStore.register(uniffi.semaphore_mobile.UniffiLib)
        val started = runBlocking {
            start(
                MobileConfig(Files.createTempDirectory("semaphore-call-pages").toFile().path, "Semaphore-Android/0.0.0 (JVM test)", "JVM call pages test", "0.0.0"),
                MemorySecrets(),
                Clock,
                pipe,
                null,
            )
        }
        host = started
        // The join leaves the fake with the same call.
        core.endsDuringJoin = shown
        val real = started.core()
        voice = VoiceStore(
            core = core,
            events = events,
            scope = scope,
            platform = VoiceStoreTest.FakePlatform(),
            voiceHost = VoiceHost(scope) { },
            dispatcher = UiDispatcher,
            inForeground = { true },
            cameraAllowed = { true },
        )
        model = AppModel(real, CoreStore(real, scope, pipe.events), scope, NoLastCommunity, started.lastServer(), voice = voice)
        runBlocking { real.signIn(server!!, "me", "pw") }
        until("the signed-in Lounge") { (model.navigator.top as? Route.Community)?.id != null }
        rule.setContent {
            SemaphoreTheme(palette) {
                KitRoot { Screens(model, LinkOpener(launch = {}, inApp = { false })) {} }
            }
        }
        voice.openPrejoin("c-couch", "vc-squad", micDenied = false)
        until("the pre-join") { voice.prejoin.value != null }
        voice.joinPrejoin(muted = false, micAllowed = true)
        until("the call page") { model.navigator.top is Route.Voice }
        until("the shares' tiles") { has("Sam's screen") && has("Amy's screen") }
    }

    private fun has(description: String) =
        rule.onAllNodesWithContentDescription(description).fetchSemanticsNodes().isNotEmpty()

    private fun press(description: String) {
        rule.onNodeWithContentDescription(description).performClick()
        rule.waitForIdle()
    }

    private fun large(description: String) = rule.onAllNodesWithContentDescription(description).fetchSemanticsNodes()
        .singleOrNull()?.config?.getOrElseNullable(SemanticsActions.OnClick) { null }?.label == "Back to all tiles"

    private fun openSettingsFromTheCallMenu() {
        press(CallDetailsText.MORE)
        rule.onNodeWithText(DEVICE_WORDS.voiceAndVideoSettings).performClick()
        until("Voice & video over the call") { model.navigator.top == Route.Settings(SettingsSection.Voice) }
        rule.onNodeWithText(DEVICE_WORDS.onlyShowSharing).assertDoesNotExist()
    }

    private fun back() {
        rule.runOnUiThread { rule.activity.onBackPressedDispatcher.onBackPressed() }
        rule.waitForIdle()
    }

    private fun calls() = model.navigator.stack.value.filter { it is Route.Voice || it is Route.DmCall }

    private fun screenWatched(id: String) = voice.call.value!!.participants.first { it.id == id }.screenWatched

    private fun endCall() {
        core.view = disconnected()
        events.tryEmit(CoreEvent.ViewChanged(ViewKey.Voice))
        until("the call gone") { voice.call.value == null }
    }

    // The app tells the server it shows the replay notice: this is what draws it.
    @Test
    fun theAppDrawsTheReplayNoticeOnTheCallPageAndOverOtherPages() {
        val sentence = "Sam's replay includes voices"
        show(call.copy(replayNotices = listOf(uniffi.semaphore.ReplayNotice("u-sam", "Sam", sentence))))
        rule.onNodeWithText(sentence).assertIsDisplayed()
        openSettingsFromTheCallMenu()
        rule.onNodeWithText(sentence).assertIsDisplayed()
        press(KitText.DISMISS)
        until("core told") { core.replayDismissals == listOf(listOf("u-sam")) }
    }

    @Test
    fun backFromTheSettingsReturnsToTheStreamThatWasLarge() {
        show()
        press("Sam's screen")
        assertEquals(true, large("Sam's screen"))
        openSettingsFromTheCallMenu()
        back()
        until("the call page") { model.navigator.top is Route.Voice && has("Sam's screen") }
        assertEquals("still large", true, large("Sam's screen"))
        // And the share left for another still stops, as before the visit.
        press("Amy's screen")
        until("Amy's share large") { large("Amy's screen") }
        until("Sam's share stopped") { !screenWatched("u-sam") }
    }

    @Test
    fun aCallThatEndsUnderTheSettingsTakesItsPageFromUnderThem() {
        show()
        openSettingsFromTheCallMenu()
        endCall()
        until("no call page in the stack") { calls().isEmpty() }
        assertEquals("the settings stay on top", Route.Settings(SettingsSection.Voice), model.navigator.top)
        back()
        assertEquals(Route.Community::class, model.navigator.top::class)
    }

    @Test
    fun theCallBarOverTheSettingsGoesBackToTheCallsPage() {
        show()
        openSettingsFromTheCallMenu()
        model.openCurrentCall()
        until("the call page") { model.navigator.top is Route.Voice }
        assertEquals("one page for the call", 1, calls().size)
    }
}
