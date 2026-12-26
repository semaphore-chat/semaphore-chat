// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import android.app.Application
import androidx.activity.ComponentActivity
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.StateRestorationTester
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import app.semaphorechat.android.kit.KitPalette
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.kit.collectOnMain
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import org.junit.After
import org.junit.Assert.assertNull
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.annotation.Config
import uniffi.semaphore.CoreEvent
import uniffi.semaphore.CoreListener
import uniffi.semaphore.SemaphoreCore
import uniffi.semaphore.SemaphoreCoreInterface
import uniffi.semaphore.CodeSignInStep
import uniffi.semaphore.CodeSignInView
import uniffi.semaphore.WallClock

/** The code screen's route: its Back ends the attempt, and a recreated screen shows the same one. */
@RunWith(NativeSharingTestRunner::class)
@Config(sdk = [34], application = Application::class)
class CodeSignInRouteRobolectricTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private object Clock : WallClock {
        override fun nowMs(): ULong = 1_000u
    }

    private object Quiet : CoreListener {
        override fun onEvent(event: CoreEvent) = Unit
    }

    // Not the waiting step: its digits are a PrivateText, which Robolectric's sandbox and the
    // shared bindings would each load for themselves.
    private val connecting = CodeSignInView(
        "Connecting to chat.example.com", "", null, CodeSignInStep.Connecting("chat.example.com"),
    )

    @Volatile
    private var view = connecting

    private val core = object : SemaphoreCoreInterface by SemaphoreCore(Clock, Quiet) {
        override fun codeSignIn(): CodeSignInView = view
        override fun cancelCodeSignIn() {
            view = CodeSignInView("", "", null, CodeSignInStep.Idle)
        }
    }

    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
    private val model = AppModel(
        core,
        CoreStore(core, scope, EventPipe().events),
        scope,
        object : LastCommunity {
            override fun get(server: String): String? = null
            override fun set(server: String, communityId: String) = Unit
        },
        null,
    )

    @After
    fun stop() {
        scope.cancel()
    }

    @Test
    fun aRecreationKeepsTheAttemptAndBackEndsIt() {
        val restoration = StateRestorationTester(rule)
        restoration.setContent {
            SemaphoreTheme(KitPalette.fromPacked(List(16) { 0x808080FFL }, dark = true)) {
                KitRoot {
                    val entry = model.codeSignIn.state.collectOnMain().value
                    if (entry != null) CodeSignInRoute(model, entry)
                }
            }
        }
        rule.waitUntil(10_000) { rule.onAllNodes(hasText(connecting.title)).fetchSemanticsNodes().isNotEmpty() }
        restoration.emulateSavedInstanceStateRestore()
        rule.onNode(hasText(connecting.title)).assertExists()
        rule.runOnUiThread { rule.activity.onBackPressedDispatcher.onBackPressed() }
        rule.waitForIdle()
        assertNull(model.codeSignIn.state.value)
        rule.onNode(hasText(connecting.title)).assertDoesNotExist()
    }
}
