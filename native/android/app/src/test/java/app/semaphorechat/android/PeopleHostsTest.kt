// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import android.app.Application
import android.os.Looper
import androidx.activity.ComponentActivity
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import app.semaphorechat.android.kit.KitPalette
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.screens.PickPerson
import app.semaphorechat.android.screens.PickerMode
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicInteger
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** The picker's host: a create on its way keeps the sheet open, and lands on the main thread. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = Application::class, qualifiers = "w360dp-h800dp-xhdpi")
class PeopleHostsTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private val palette = KitPalette.fromPacked(List(16) { 0x808080FFL }, dark = true)

    /** A create the test holds open, so the sheet stays in its submitting state. */
    private class HeldDirectory(private val created: CompletableDeferred<String>) : PeopleDirectory {
        override suspend fun search(query: String, limit: UInt): List<uniffi.semaphore.UserView> = emptyList()

        override suspend fun createDm(userIds: List<String>): String = created.await()

        override suspend fun addMembers(dmId: String, userIds: List<String>) = Unit

        override suspend fun leave(dmId: String) = Unit
    }

    @Test
    fun aCreateOnItsWayKeepsThePickerOpenAndFinishesOnTheMainThread() {
        val created = CompletableDeferred<String>()
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
        val store = PeoplePickerStore(HeldDirectory(created), scope, PickerMode.NewMessage)
        store.toggle(PickPerson("u-ava", "Ava", "ava"))
        val closed = AtomicInteger()
        val done = AtomicBoolean()
        val doneOnMain = AtomicBoolean()
        try {
            rule.setContent {
                SemaphoreTheme(palette) {
                    KitRoot {
                        PeoplePickerHost(
                            store,
                            onClose = { closed.incrementAndGet() },
                            onDone = {
                                done.set(true)
                                doneOnMain.set(Looper.myLooper() == Looper.getMainLooper())
                            },
                        )
                    }
                }
            }
            rule.onNodeWithText("Message").performClick()
            rule.waitUntil(5_000L) { store.model.value.submitting }

            // While the create may have reached the server: the X, and Back, do nothing.
            rule.onNodeWithContentDescription("Close").performClick()
            rule.runOnUiThread { rule.activity.onBackPressedDispatcher.onBackPressed() }
            rule.waitForIdle()
            assertEquals("a close while creating", 0, closed.get())

            created.complete("dm-1")
            // The callback hops to the main looper; the test's paused looper only drains on idle.
            val deadline = System.nanoTime() + 5_000_000_000L
            while (!done.get() && System.nanoTime() < deadline) {
                rule.runOnIdle {}
                Thread.sleep(10)
            }
            assertTrue("the create resolved", done.get())
            assertTrue("the create resolved on the main thread", doneOnMain.get())
            assertEquals("and the sheet stayed open until it did", 0, closed.get())
        } finally {
            scope.cancel()
        }
    }
}
