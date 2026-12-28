// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import android.app.Application
import androidx.activity.ComponentActivity
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshots.Snapshot
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.lifecycle.Lifecycle
import androidx.test.core.app.ApplicationProvider
import app.semaphorechat.android.kit.KitPalette
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.screens.CallSoundboardModel
import app.semaphorechat.android.screens.EntranceSoundState
import app.semaphorechat.android.screens.EntranceSoundTags
import app.semaphorechat.android.screens.Route
import app.semaphorechat.android.screens.SettingsSection
import app.semaphorechat.android.kit.layout.WidthRange
import app.semaphorechat.android.kit.UiDispatcher
import app.semaphorechat.android.screens.frameOf
import java.nio.file.Files
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicBoolean
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.annotation.Config
import uniffi.semaphore.CoreEvent
import uniffi.semaphore.EntranceSoundView
import uniffi.semaphore.EntranceState
import uniffi.semaphore.RemovalCause
import uniffi.semaphore.SemaphoreCoreInterface
import uniffi.semaphore.SoundboardSound
import uniffi.semaphore.ViewKey
import uniffi.semaphore.WallClock
import uniffi.semaphore_mobile.MobileConfig
import uniffi.semaphore_mobile.MobileHost
import uniffi.semaphore_mobile.SecretStore
import uniffi.semaphore_mobile.start

/**
 * What joins the "Entrance sound" sheet to the app: the screens' own buttons and switch, the
 * app model's closing of it, and the host's ends of its preview. A real core against
 * semaphore-fake-server, and a player that never starts.
 */
@RunWith(NativeSharingTestRunner::class)
@Config(sdk = [34], application = Application::class, qualifiers = "w411dp-h2000dp-xhdpi")
class EntranceSoundWiringRobolectricTest {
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

    /** Takes a play and never ends it, so the store goes on showing "Stop". */
    private object Holding : SoundPreviewer {
        override fun play(bytes: ByteArray, stillWanted: () -> Boolean, onStart: () -> Unit, onEnd: (error: String?) -> Unit) = Unit
        override fun stop() = Unit
    }

    /** A sound already chosen, and nothing saved: the fake server's state is every test's. */
    private object Chosen : EntranceSoundBackend {
        override fun view(communityId: String) = EntranceSoundView(
            communityId, EntranceState.READY, listOf(SoundboardSound("s1", "Airhorn", null, "f1")), "s1", "note", null,
        )
        override fun clearError(communityId: String) = Unit
        override suspend fun set(communityId: String, soundId: String?) = Unit
        override suspend fun file(fileId: String): ByteArray = byteArrayOf(1)
    }

    /** The sounds arrive, and core says so, while the sheet is still being made. */
    private inner class ArrivesWhileOpening : EntranceSoundBackend by Chosen {
        private val first = AtomicBoolean(true)
        override fun view(communityId: String): EntranceSoundView {
            if (!first.getAndSet(false)) return Chosen.view(communityId)
            pipe.onEvent(CoreEvent.ViewChanged(ViewKey.EntranceSound(communityId)))
            // Time for the store's collector to take the event.
            Thread.sleep(500)
            return Chosen.view(communityId).copy(state = EntranceState.LOADING, sounds = emptyList(), selected = null)
        }
    }

    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
    private var host: MobileHost? = null
    private lateinit var pipe: EventPipe
    private lateinit var core: SemaphoreCoreInterface
    private lateinit var voice: VoiceStore
    private lateinit var model: AppModel
    private lateinit var settings: VoiceSettingsStore

    @After
    fun stop() {
        scope.cancel()
        host?.shutdown()
    }

    private fun until(what: String, condition: () -> Boolean) {
        val deadline = System.nanoTime() + 45_000_000_000
        while (!condition()) {
            check(System.nanoTime() < deadline) { "timed out waiting for $what: stack ${model.navigator.stack.value}" }
            Snapshot.sendApplyNotifications()
            rule.runOnIdle {}
            Thread.sleep(20)
        }
        rule.waitForIdle()
    }

    private val community: String get() = (model.navigator.top as Route.Community).id!!

    private fun signIn(entrance: EntranceSoundBackend = Chosen) {
        assumeTrue("android.sh passes the fake server", server != null)
        pipe = EventPipe()
        uniffi.semaphore.uniffiCallbackInterfaceCoreListener.register(uniffi.semaphore.UniffiLib)
        uniffi.semaphore.uniffiCallbackInterfaceKeepAwakeHost.register(uniffi.semaphore.UniffiLib)
        uniffi.semaphore.uniffiCallbackInterfaceMediaEngineHost.register(uniffi.semaphore.UniffiLib)
        uniffi.semaphore.uniffiCallbackInterfaceWallClock.register(uniffi.semaphore.UniffiLib)
        uniffi.semaphore_mobile.uniffiCallbackInterfaceSecretStore.register(uniffi.semaphore_mobile.UniffiLib)
        val started = runBlocking {
            start(
                MobileConfig(Files.createTempDirectory("semaphore-entrance-wiring").toFile().path, "Semaphore-Android/0.0.0 (JVM test)", "JVM entrance test", "0.0.0"),
                MemorySecrets(),
                Clock,
                pipe,
                null,
            )
        }
        host = started
        core = started.core()
        voice = VoiceStore(
            core = VoiceStoreTest.FakeVoiceCore(),
            events = MutableSharedFlow<CoreEvent>(extraBufferCapacity = 16),
            scope = scope,
            platform = VoiceStoreTest.FakePlatform(),
            voiceHost = VoiceHost(scope) { },
            dispatcher = UiDispatcher,
            inForeground = { true },
            cameraAllowed = { true },
        )
        settings = VoiceSettingsStore(PrefsVoiceSettingsStorage(ApplicationProvider.getApplicationContext<Application>()), apply = {})
        model = appModel(CoreStore(core, scope, pipe.events, assets = AssetPlatform(entrancePreviewer = { Holding }, entrance = { entrance })), started.lastServer())
        runBlocking { core.signIn(server!!, "me", "pw") }
        until("the signed-in Lounge") { (model.navigator.top as? Route.Community)?.id != null }
    }

    private fun appModel(store: CoreStore, lastServer: String?) =
        AppModel(core, store, scope, NoLastCommunity, lastServer, voice = voice, voiceSettings = settings)

    private fun show(content: @androidx.compose.runtime.Composable () -> Unit) {
        rule.setContent { SemaphoreTheme(palette) { KitRoot { content() } } }
        rule.waitForIdle()
    }

    private val sheet: EntranceSoundStore? get() = model.store.entranceSound.value

    private fun open(): EntranceSoundStore {
        model.store.openEntranceSound(community, model.navigator.stack.value)
        return sheet!!
    }

    private fun play(store: EntranceSoundStore) {
        store.togglePreview()
        assertTrue(store.model.value.playing)
        // Drawn: the host's effects are in place.
        until("the Stop button") { rule.onAllNodesWithText(ENTRANCE_WORDS.stop).fetchSemanticsNodes().isNotEmpty() }
    }

    @Test(timeout = 90_000)
    fun soundsThatArriveWhileTheSheetOpensAreShown() {
        signIn(ArrivesWhileOpening())
        val store = open()
        until("the sounds") { store.model.value.state == EntranceSoundState.Ready }
        assertEquals("s1", store.model.value.selected)
    }

    @Test(timeout = 90_000)
    fun anotherScreenClosesTheSheet() {
        signIn()
        open()
        model.navigator.push(Route.Inbox)
        until("the sheet closed") { sheet == null }
    }

    @Test(timeout = 90_000)
    fun aCommunityThatGoesTakesItsSheetWithIt() {
        signIn()
        val id = community
        open()
        val stack = model.navigator.stack.value
        pipe.onEvent(CoreEvent.CommunityRemoved(id, "Lumen", RemovalCause.Kicked(null)))
        until("the sheet closed") { sheet == null }
        assertEquals("not by a move", stack, model.navigator.stack.value)
    }

    @Test(timeout = 90_000)
    fun theHostStopsThePreviewInTheBackground() {
        signIn()
        show { EntranceSoundHost(model) }
        val store = open()
        play(store)
        rule.activityRule.scenario.moveToState(Lifecycle.State.CREATED)
        assertFalse(store.model.value.playing)
        rule.activityRule.scenario.moveToState(Lifecycle.State.RESUMED)
    }

    @Test(timeout = 90_000)
    fun theHostStopsThePreviewWhenItLeavesTheScreenAndKeepsTheSheet() {
        signIn()
        var on by mutableStateOf(true)
        show { if (on) EntranceSoundHost(model) }
        val store = open()
        play(store)
        on = false
        until("the preview stopped") { !store.model.value.playing }
        assertNotNull(sheet)
    }

    @Test(timeout = 90_000)
    fun anotherServerInItsPlaceClosesTheSheet() {
        signIn()
        val other = appModel(CoreStore(core, scope, EventPipe().events), null)
        var shown by mutableStateOf(model)
        show { EntranceSoundHost(shown) }
        open()
        shown = other
        until("the sheet closed") { sheet == null }
    }

    @Test(timeout = 90_000)
    fun theCommunityMenusRowOpensThatCommunitysSheet() {
        signIn()
        model.setWidthRange(WidthRange.Phone)
        show { Screens(model, LinkOpener(launch = {}, inApp = { false })) {} }
        until("the menu button") { rule.onAllNodesWithTag("community-menu").fetchSemanticsNodes().isNotEmpty() }
        rule.onNodeWithTag("community-menu").performClick()
        until("the row") { rule.onAllNodesWithTag(EntranceSoundTags.MENU).fetchSemanticsNodes().isNotEmpty() }
        rule.onNodeWithTag(EntranceSoundTags.MENU).performClick()
        until("the sheet") { sheet != null }
        assertEquals(community, sheet!!.communityId)
    }

    @Test(timeout = 90_000)
    fun theCallSoundboardsButtonOpensTheCallsCommunity() {
        signIn()
        assertNull(sheet)
        val soundboard = CallSoundboardStore("c-of-the-call", CoreCallSoundboard(core), scope)
        val state = CallSoundboardState(available = true, sheet = CallSoundboardModel(entrance = "Entrance sound"))
        show {
            val stack = model.navigator.stack.value
            val shown = rememberOpenSheets(stack.last(), model.account)
            SheetsHost(
                model = model,
                voice = voice,
                frame = frameOf(stack),
                sheetRoute = stack.last(),
                range = WidthRange.Phone,
                topRoute = stack.last(),
                shown = shown,
                call = null,
                prejoin = null,
                joinError = null,
                onJoin = {},
                soundboard = soundboard,
                soundboardState = state,
                soundboardShown = true,
                openProfile = {},
                panel = null,
                contents = rememberPanelContents(model, shown, {}, {}),
            )
        }
        rule.onNodeWithTag(EntranceSoundTags.FOOT).performClick()
        until("the sheet") { sheet != null }
        assertEquals("c-of-the-call", sheet!!.communityId)
    }

    @Test(timeout = 90_000)
    fun tappingTheSettingsSwitchKeepsTheChoice() {
        signIn()
        show { SettingsHost(model, Route.Settings(SettingsSection.Voice)) }
        val words = ENTRANCE_WORDS.switch
        assertEquals(true, settings.settings.value.entranceSounds)
        rule.onNodeWithText(words).performScrollTo().performClick()
        rule.waitForIdle()
        assertEquals(false, settings.settings.value.entranceSounds)
    }
}
