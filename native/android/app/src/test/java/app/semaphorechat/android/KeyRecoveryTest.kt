// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.security.keystore.KeyPermanentlyInvalidatedException
import android.security.keystore.UserNotAuthenticatedException
import java.io.File
import java.nio.file.Files
import java.security.InvalidKeyException
import java.security.ProviderException
import java.security.UnrecoverableKeyException
import javax.crypto.AEADBadTagException
import javax.crypto.IllegalBlockSizeException
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** [KeyRecovery]'s retries and its count. */
@RunWith(RobolectricTestRunner::class)
// A plain Application: the app's own loads the native library, which this needs none of.
@Config(sdk = [34], application = android.app.Application::class)
class KeyRecoveryTest {
    private val marker = File(Files.createTempDirectory("keys").toFile(), "secrets/key-failing")
    private var resets = 0
    private var sinceBoot = 60_000L
    private var pauses = 0
    private val broken = { InvalidKeyException("Keystore operation failed") }

    /** As a new process has it: only the marker is shared. */
    private fun recovery() = KeyRecovery(marker, { resets++ }, sinceBootMs = { sinceBoot }, pause = { pauses++ })

    /** Fails the first [times] calls with [error], then answers. */
    private fun failing(times: Int, error: () -> Exception = broken): () -> String {
        var left = times
        return { if (left-- > 0) throw error() else "secret" }
    }

    /** One call that fails however often it is tried. */
    private fun fails(error: () -> Exception = broken) {
        assertThrows(Exception::class.java) { recovery().run<String> { throw error() } }
    }

    private fun hours(count: Int) = count * 60L * 60 * 1000

    @Test
    fun aPassingErrorIsTriedAgain() {
        val passing = listOf(
            broken,
            { UnrecoverableKeyException("Failed to obtain information about key") },
            { ProviderException("busy") },
            { IllegalBlockSizeException() },
            { UserNotAuthenticatedException() },
        )
        for (error in passing) assertEquals("secret", recovery().run(failing(2, error)))
        assertEquals(10, pauses)
        assertEquals(0, resets)
    }

    @Test
    fun anErrorThatStaysFailsTheCall() {
        repeat(50) { fails() }
        assertEquals(0, resets)
    }

    @Test
    fun goneIsNotTriedAgain() {
        val gone = listOf(
            { KeyPermanentlyInvalidatedException() },
            { IllegalBlockSizeException().apply { initCause(KeyPermanentlyInvalidatedException()) } },
            // What KeyStore.getKey makes of the first.
            { UnrecoverableKeyException("User changed or deleted their auth credentials") },
        )
        for (error in gone) assertEquals("secret", recovery().run(failing(1, error)))
        assertEquals(3, resets)
        assertEquals(0, pauses)
    }

    @Test
    fun theCountEnds() {
        repeat(4) {
            // Together these are one.
            repeat(10) { fails() }
            sinceBoot += hours(1)
        }
        assertEquals(0, resets)
        var made = false
        val recovery = KeyRecovery(marker, { made = true }, sinceBootMs = { sinceBoot }, pause = {})
        assertEquals("new", recovery.run { if (made) "new" else throw broken() })
    }

    @Test
    fun theCountIsOfCallsNotTime() {
        repeat(4) {
            fails()
            sinceBoot += hours(24 * 7)
        }
        assertEquals(0, resets)
    }

    @Test
    fun aSuccessStartsTheCountAgain() {
        repeat(4) {
            fails()
            sinceBoot += hours(1)
        }
        recovery().run(failing(0))
        repeat(4) {
            fails()
            sinceBoot += hours(1)
        }
        assertEquals(0, resets)
    }

    @Test
    fun busyIsNotCounted() {
        repeat(20) {
            fails { ProviderException("busy") }
            fails { IllegalBlockSizeException() }
            fails { UserNotAuthenticatedException() }
            sinceBoot += hours(2)
        }
        assertEquals(0, resets)
    }

    @Test
    fun theCountGoesOnAcrossReboots() {
        sinceBoot = hours(500)
        repeat(20) {
            fails()
            sinceBoot = 60_000L + it * 1_000
        }
        assertEquals(0, resets)
        sinceBoot = hours(1) + 60_000
        repeat(3) {
            fails()
            sinceBoot += hours(1)
        }
        assertEquals(0, resets)
        assertEquals("secret", recovery().run(failing(3)))
        assertEquals(1, resets)
    }

    @Test
    fun anyOtherErrorIsPassedOn() {
        assertThrows(IllegalStateException::class.java) { recovery().run(failing(1) { IllegalStateException("disk") }) }
        assertNull(keyFailure(AEADBadTagException()))
        assertEquals(0, pauses)
        assertEquals(0, resets)
    }
}
