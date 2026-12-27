// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import app.semaphorechat.android.screens.EntranceSoundState
import app.semaphorechat.android.screens.Route
import java.nio.file.Files
import java.util.concurrent.ConcurrentHashMap
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assume.assumeTrue
import org.junit.Test
import uniffi.semaphore.ConnectionState
import uniffi.semaphore.SessionState
import uniffi.semaphore.WallClock
import uniffi.semaphore_mobile.MobileConfig
import uniffi.semaphore_mobile.SecretStore
import uniffi.semaphore_mobile.start

/** The "Entrance sound" sheet as [CoreStore] opens it, on the real core against semaphore-fake-server. */
class EntranceSoundFlowJvmTest {
    private val server: String? = System.getProperty("semaphore.fakeServer")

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

    private object Clock : WallClock {
        override fun nowMs(): ULong = System.currentTimeMillis().toULong()
    }

    private fun until(what: String, timeoutMs: Long = 15_000, condition: () -> Boolean) {
        val deadline = System.nanoTime() + timeoutMs * 1_000_000
        while (!condition()) {
            check(System.nanoTime() < deadline) { "timed out waiting for $what" }
            Thread.sleep(10)
        }
    }

    @Test(timeout = 90_000)
    fun aPickIsSavedAndTheSheetClosesWhenTheAppGoesElsewhere() {
        assumeTrue("android.sh passes the fake server", server != null)
        val pipe = EventPipe()
        val host = runBlocking {
            start(
                MobileConfig(
                    dataDir = Files.createTempDirectory("semaphore-entrance").toFile().path,
                    userAgent = "Semaphore-Android/0.0.0 (JVM test)",
                    deviceName = "JVM entrance test",
                    appVersion = "0.0.0",
                ),
                MemorySecrets(),
                Clock,
                pipe,
                null,
            )
        }
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
        try {
            val core = host.core()
            runBlocking { core.signIn(server!!, "me", "pw") }
            until("sign-in and the socket") {
                core.session() is SessionState.SignedIn && core.connection() == ConnectionState.CONNECTED
            }
            until("the communities") { core.communities().isNotEmpty() }
            val community = core.communities().first().id
            val store = CoreStore(core, scope, pipe.events)
            val stack = listOf<Route>(Route.Community(community))

            store.openEntranceSound(community, stack)
            val sheet = store.entranceSound.value!!
            until("the sounds") { sheet.model.value.state == EntranceSoundState.Ready }
            assertNull(sheet.model.value.selected)
            val sound = sheet.model.value.sounds.first().id
            sheet.pick(sound)
            until("the pick") { core.entranceSound(community).selected == sound }

            store.keepEntranceSound(stack)
            assertEquals("still there on the same screen", sheet, store.entranceSound.value)
            store.keepEntranceSound(stack + Route.Inbox)
            assertNull(store.entranceSound.value)

            // Opened again, it shows the saved choice; then None; then the community is lost.
            store.openEntranceSound(community, stack)
            val again = store.entranceSound.value!!
            until("the saved choice") { again.model.value.selected == sound }
            again.pick(null)
            until("None") { core.entranceSound(community).selected == null }
            store.forgetEntranceSound("another")
            assertEquals(again, store.entranceSound.value)
            store.forgetEntranceSound(community)
            assertNull(store.entranceSound.value)
        } finally {
            scope.cancel()
            pipe.close()
            host.shutdown()
        }
    }
}
