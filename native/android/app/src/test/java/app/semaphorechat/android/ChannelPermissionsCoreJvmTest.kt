// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import app.semaphorechat.android.kit.TriStateValue
import app.semaphorechat.android.screens.ChannelAdminItem
import app.semaphorechat.android.screens.ChannelPermissionsText
import app.semaphorechat.android.screens.Load
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import uniffi.semaphore.ChannelKind
import uniffi.semaphore.CoreEvent
import uniffi.semaphore.CoreListener
import uniffi.semaphore.SessionState
import uniffi.semaphore.WallClock
import uniffi.semaphore_mobile.MobileConfig
import uniffi.semaphore_mobile.SecretStore
import uniffi.semaphore_mobile.start
import java.nio.file.Files
import java.util.concurrent.ConcurrentHashMap

/** The Permissions store over the real core and the fake server: the draft, a save and a refused one. */
class ChannelPermissionsCoreJvmTest {
    private val server: String? = System.getProperty("semaphore.fakeServer")

    private object Clock : WallClock {
        override fun nowMs(): ULong = System.currentTimeMillis().toULong()
    }

    private object Quiet : CoreListener {
        override fun onEvent(event: CoreEvent) = Unit
    }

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

    @Test
    fun twoAdminsEditingAtOnceKeepBothChanges() {
        assumeTrue("android.sh passes the fake server", server != null)
        val host = runBlocking {
            start(MobileConfig(Files.createTempDirectory("perms").toFile().path, "Semaphore-Android/0.0.0 (JVM test)", "JVM permissions test", "0.0.0"), MemorySecrets(), Clock, Quiet, null)
        }
        val core = host.core()
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
        var made: String? = null
        try {
            runBlocking { core.signIn(server!!, "me", "pw") }
            until("sign-in") { core.session() is SessionState.SignedIn }
            // Not the one the other tests read: the fake server is theirs too.
            fun texts() = core.communities().flatMap { core.channels(it.id) }
                .filter { it.kind == ChannelKind.TEXT && !it.isPrivate && it.name != "general" && it.id != System.getProperty("semaphore.channelId") }
            until("the channels") { texts().isNotEmpty() }
            val row = texts().last()
            val community = row.communityId
            val id = row.id
            made = id
            val channel = ChannelAdminItem(id, row.name, managePermissions = true)
            val backend = CoreChannelPermissions(core)
            val mine = ChannelPermissionsStore(id, community, backend, scope)
            val theirs = ChannelPermissionsStore(id, community, backend, scope)
            fun page(store: ChannelPermissionsStore) = store.run { read(); model.value.page(channel) }
            until("the editor") { page(mine).access != null && page(theirs).access != null }
            val role = (page(mine).info as Load.Ready).value.roles.last { it.belowMe }

            mine.setPrivate(true)
            mine.setViewRole(role.id, true)
            assertTrue(page(mine).access!!.viewRoles.first { it.id == role.id }.checked)
            theirs.setTarget(role.id)
            theirs.setOverride("CREATE_REACTION", TriStateValue.Deny)
            assertTrue(page(theirs).canSave)
            theirs.save()
            until("their save") { page(theirs).notice == ChannelPermissionsText.SAVED }

            mine.save()
            until("the refusal, and theirs under my draft") {
                val now = page(mine)
                now.conflict != null && !now.readingAgain && now.canSave
            }
            mine.save()
            until("my save") { page(mine).notice == ChannelPermissionsText.SAVED }
            mine.setTarget(role.id)
            until("both changes stored") {
                val now = page(mine)
                val reactions = now.matrix?.groups.orEmpty().flatMap { it.rows }.firstOrNull { it.action == "CREATE_REACTION" }
                !now.dirty && now.access!!.isPrivate && reactions?.state == TriStateValue.Deny &&
                    now.access!!.viewRoles.first { it.id == role.id }.checked
            }
        } finally {
            // Left as it was found: public, with no overrides.
            runCatching {
                made?.let { id ->
                    core.accessDraft(id)?.let {
                        runBlocking { core.saveChannelAccess(it.copy(isPrivate = false, view = emptyList(), rows = emptyList())) }
                    }
                }
            }
            scope.cancel()
            host.shutdown()
        }
    }

    private fun until(what: String, condition: () -> Boolean) {
        val deadline = System.nanoTime() + 20_000_000_000
        while (!condition()) {
            check(System.nanoTime() < deadline) { "timed out waiting for $what" }
            Thread.sleep(20)
        }
    }
}
