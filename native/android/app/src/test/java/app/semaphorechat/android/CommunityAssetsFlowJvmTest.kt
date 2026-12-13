// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import java.nio.file.Files
import java.util.Base64
import java.util.concurrent.ConcurrentHashMap
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.fail
import org.junit.Assume.assumeTrue
import org.junit.Test
import uniffi.semaphore.ConnectionState
import uniffi.semaphore.CoreException
import uniffi.semaphore.SessionState
import uniffi.semaphore.WallClock
import uniffi.semaphore_mobile.MobileConfig
import uniffi.semaphore_mobile.SecretStore
import uniffi.semaphore_mobile.start

/**
 * Settings > Custom emoji and Soundboard's calls through [CoreCommunityAssets] against
 * semaphore-fake-server: a refused change reads as the server's own words (core's view op), not
 * the thrown error's "CONFLICT (409): " form.
 */
class CommunityAssetsFlowJvmTest {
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

    /** A 1x1 PNG. */
    private val png = Base64.getDecoder().decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==")

    @Test
    fun aDuplicateShortcodeIsRefusedInTheServersWords() {
        assumeTrue("android.sh passes the fake server", server != null)
        val pipe = EventPipe()
        val host = runBlocking {
            start(
                MobileConfig(
                    dataDir = Files.createTempDirectory("semaphore-assets").toFile().path,
                    userAgent = "Semaphore-Android/0.0.0 (JVM test)",
                    deviceName = "JVM assets test",
                    appVersion = "0.0.0",
                ),
                MemorySecrets(),
                Clock,
                pipe,
                null,
            )
        }
        try {
            val core = host.core()
            runBlocking { core.signIn(server!!, "me", "pw") }
            until("sign-in and the socket") {
                core.session() is SessionState.SignedIn && core.connection() == ConnectionState.CONNECTED
            }
            until("the communities") { core.communities().isNotEmpty() }
            val community = core.communities().first().id
            val assets = CoreCommunityAssets(core)
            val file = CheckedFile("blob.png", "image/png", png)
            runBlocking { assets.addEmoji(community, "jvm_blob", file) }
            try {
                runBlocking { assets.addEmoji(community, "jvm_blob", file) }
                fail("the second jvm_blob was accepted")
            } catch (failure: CoreException.Refused) {
                // The server's refusal, its sentence as it is (#1305).
                assertEquals("An emoji named \":jvm_blob:\" already exists in this community", failure.refusalMessage)
            }
            // Gone again, so the other tests on this server see the showcase's emoji only.
            until("jvm_blob listed") { core.customEmoji(community).emojis.any { it.name == "jvm_blob" } }
            val made = core.customEmoji(community).emojis.single { it.name == "jvm_blob" }.id
            runBlocking { assets.deleteEmoji(community, made) }
        } finally {
            pipe.close()
            host.shutdown()
        }
    }
}
