// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import java.net.HttpURLConnection
import java.net.URI
import java.nio.file.Files
import java.util.concurrent.ConcurrentHashMap
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import uniffi.semaphore.E2eeAnswer
import uniffi.semaphore.E2eePhase
import uniffi.semaphore.E2eeSignOut
import uniffi.semaphore.WallClock
import uniffi.semaphore.e2eePressGuardMs
import uniffi.semaphore.e2eeWords
import uniffi.semaphore_mobile.MobileConfig
import uniffi.semaphore_mobile.SecretStore
import uniffi.semaphore_mobile.start

/** Encrypted chats' view and taps through the bindings, against semaphore-fake-server. */
class E2eeViewCoreJvmTest {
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

    private fun control(name: String, body: String) {
        val connection = URI("$server/__control/$name").toURL().openConnection() as HttpURLConnection
        connection.requestMethod = "POST"
        connection.doOutput = true
        connection.setRequestProperty("Content-Type", "application/json")
        connection.outputStream.use { it.write(body.toByteArray()) }
        assertEquals("$name answered", 200, connection.responseCode)
        connection.disconnect()
    }

    private fun until(what: String, detail: () -> String, condition: () -> Boolean) {
        val deadline = System.nanoTime() + 15_000L * 1_000_000
        while (!condition()) {
            check(System.nanoTime() < deadline) { "timed out waiting for $what: ${detail()}" }
            Thread.sleep(10)
        }
    }

    @Test
    fun theFirstDeviceIsListedAndIsAskedBeforeSigningOut() {
        assumeTrue("android.sh passes the fake server", server != null)
        val pipe = EventPipe()
        val secrets = MemorySecrets()
        control("set_encrypted_dms", """{"on":true}""")
        try {
            val host = runBlocking {
                start(
                    MobileConfig(Files.createTempDirectory("semaphore-e2ee").toFile().path, "Semaphore-Android/0.0.0 (JVM test)", "JVM e2ee test", "0.0.0"),
                    secrets,
                    Clock,
                    pipe,
                    null,
                )
            }
            try {
                val core = host.core()
                runBlocking { core.signIn(server!!, "me", "pw") }
                until("a list", { core.e2ee().toString() }) {
                    core.e2ee().phase == E2eePhase.Listed && core.e2ee().devices.isNotEmpty()
                }
                until("its name", { core.e2ee().toString() }) {
                    core.e2ee().devices.single().name != "A new device"
                }
                val view = core.e2ee()
                assertTrue(view.devices.single().thisDevice)
                assertEquals(view.deviceId, view.devices.single().id)
                assertEquals(null, view.question)
                assertEquals(null, view.line)
                assertTrue(secrets.values.keys.any { it.startsWith("e2ee:") })

                runBlocking {
                    assertEquals(E2eeAnswer.Stale, core.e2eeAsk("nobody"))
                    assertEquals(E2eeAnswer.Stale, core.e2eeYes("nobody", 1uL, false))
                    assertEquals(E2eeAnswer.Stale, core.e2eeCloseQuestion("nobody", 1uL))
                    assertEquals(E2eeAnswer.LastDevice, core.e2eeSignOut(E2eeSignOut.ASK))
                }
                assertEquals("Is this you?", e2eeWords().rowAsk)
                assertEquals(500uL, e2eePressGuardMs())
            } finally {
                pipe.close()
                host.shutdown()
            }
        } finally {
            control("set_encrypted_dms", """{"on":false}""")
        }
    }
}
