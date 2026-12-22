// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import androidx.compose.ui.text.input.TextFieldValue
import app.semaphorechat.android.screens.ChatFace
import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.Route
import app.semaphorechat.android.screens.ShareTarget
import java.io.File
import java.nio.file.Files
import java.util.concurrent.ConcurrentHashMap
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import uniffi.semaphore.WallClock
import uniffi.semaphore_mobile.MobileConfig
import uniffi.semaphore_mobile.SecretStore
import uniffi.semaphore_mobile.start

/**
 * A share landing in a conversation (#1178), through AppModel over CoreStore and the real core
 * against semaphore-fake-server: the channel opens with the text after its draft and the file in
 * its tray, nothing sent; the copy is deleted once sent; a DM the same; the direct-share shortcut
 * names a conversation the account has; the recent list follows what was opened and is cleared at
 * sign-out.
 */
class ShareFlowJvmTest {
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

    private class MemoryLastCommunity : LastCommunity {
        val values = ConcurrentHashMap<String, String>()
        override fun get(server: String): String? = values[server]
        override fun set(server: String, communityId: String) {
            values[server] = communityId
        }
    }

    private object Clock : WallClock {
        override fun nowMs(): ULong = System.currentTimeMillis().toULong()
    }

    private val timeoutMs: Long = if (System.getenv("CI") == "true") 60_000 else 15_000

    private fun until(what: String, condition: () -> Boolean) {
        val deadline = System.nanoTime() + timeoutMs * 1_000_000
        while (!condition()) {
            check(System.nanoTime() < deadline) { "timed out waiting for $what" }
            Thread.sleep(10)
        }
    }

    private fun copy(dir: File, name: String, bytes: ByteArray): SharedFile {
        dir.mkdirs()
        val file = File(dir, name).apply { writeBytes(bytes) }
        return SharedFile(name, "text/plain", file)
    }

    @Test
    fun aShareOpensItsConversationWithTheContentUnsent() {
        assumeTrue("android.sh passes the fake server", server != null)
        val url = server!!
        val pipe = EventPipe()
        val host = runBlocking {
            start(
                MobileConfig(Files.createTempDirectory("semaphore-share").toFile().path, "Semaphore-Android/0.0.0 (JVM test)", "JVM share test", "0.0.0"),
                MemorySecrets(),
                Clock,
                pipe,
                null,
            )
        }
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
        val store = CoreStore(host.core(), scope, pipe.events)
        val recents = RecentConversations.InMemory()
        val model = AppModel(host.core(), store, scope, MemoryLastCommunity(), host.lastServer(), recents = recents)
        val copies = Files.createTempDirectory("share-copies").toFile()
        try {
            model.onUrlChange(url)
            model.connect()
            until("the probe") { !model.connect.value.probing }
            model.continueInsecure()
            model.onUsernameChange("me")
            model.onPasswordChange("pw")
            model.signIn()
            until("the signed-in Lounge") { (model.navigator.top as? Route.Community)?.id != null }
            val community = (store.communities.value as Load.Ready).value.first { it.id.isNotEmpty() }.id
            val channels = store.watch(community)
            until("the channels") { channels.value is Load.Ready }
            val general = (channels.value as Load.Ready).value.text.first { it.name == "general" }.id
            val target = ShareTarget.Channel(community, general)

            // The direct-share shortcut (the notification's tag) names the channel; an unknown one nothing.
            assertEquals(target, model.shareTargetOf("channel:$general"))
            assertNull(model.shareTargetOf("channel:no-such-channel"))
            assertNull(model.shareTargetOf("thread:$general"))
            assertTrue(model.canShareTo(target))
            assertFalse(model.canShareTo(ShareTarget.Channel(community, "no-such-channel")))
            assertFalse(model.canShareTo(ShareTarget.Dm("no-such-dm")))

            // A draft already there keeps its words; the shared text follows on its own line.
            val composer = model.composer(community, general)
            composer.onDraftChange(TextFieldValue("Before "))
            val shared = copy(copies, "notes.txt", "hello".toByteArray())
            val outgoing = File(copies, "outgoing")
            model.openShared(target, "Shared words", listOf(shared.picked(outgoing)), 10L * 1024 * 1024, problem = "Couldn't read \"other\"")
            assertEquals(Route.Channel(community, general), model.navigator.top)
            assertEquals("Before\nShared words", composer.draft.text)
            assertEquals(listOf("notes.txt"), composer.state.value.files.map { it.name })
            assertEquals("Couldn't read \"other\"", composer.state.value.fileProblem)
            until("the channel in the recent list") { recents.keys.value.firstOrNull() == target.key }

            // Nothing was sent: the chat has no message with the words until Send.
            val chat = model.chat(general, community)
            chat.open()
            until("the channel's messages") { chat.state.value.face == ChatFace.Ready }
            assertEquals(listOf("notes.txt"), listOf(File(outgoing, "notes.txt")).filter { it.exists() }.map { it.name })
            assertFalse("moved, not copied", shared.file.exists())
            composer.send()
            // Core uploads from the copy and deletes it once the server has it attached.
            until("the copy deleted once sent") { !File(outgoing, "notes.txt").exists() }
            assertTrue(composer.state.value.files.isEmpty())

            // A copy taken off the tray is deleted too.
            val removed = copy(copies, "gone.txt", "x".toByteArray())
            model.openShared(target, null, listOf(removed.picked(outgoing)), null)
            composer.removeFile(0)
            assertTrue(outgoing.listFiles().orEmpty().isEmpty())

            // A DM: its conversation over the inbox, the text in its composer.
            store.watchInbox()
            until("the conversations") { store.inbox.dms.value.isNotEmpty() }
            val dm = store.inbox.dms.value.keys.first()
            assertEquals(ShareTarget.Dm(dm), model.shareTargetOf("dm:$dm"))
            model.openShared(ShareTarget.Dm(dm), "To you", emptyList(), null)
            assertEquals(Route.Dm(dm), model.navigator.top)
            assertEquals("To you", model.dmComposer(dm).draft.text)
            until("the DM in the recent list") { recents.keys.value.firstOrNull() == ShareTarget.Dm(dm).key }

            // Signing out forgets the recent list.
            runBlocking { host.core().signOut() }
            until("the recent list cleared") { recents.keys.value.isEmpty() }
        } finally {
            host.flush(2_000u)
            scope.cancel()
            host.shutdown()
            copies.deleteRecursively()
        }
    }
}
