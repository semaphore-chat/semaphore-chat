// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.content.Context
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import java.io.File
import java.security.KeyStore
import java.security.MessageDigest
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import uniffi.semaphore_mobile.SecretStoreException

/** [StrictSecretStore] over the real Android Keystore on the device. */
@RunWith(AndroidJUnit4::class)
class DeviceStrictSecretStoreTest {
    private val context: Context = InstrumentationRegistry.getInstrumentation().targetContext

    private fun sha256(text: String): String =
        MessageDigest.getInstance("SHA-256").digest(text.toByteArray(Charsets.UTF_8))
            .joinToString("") { "%02x".format(it) }

    private fun alias(key: String) = "semaphore-strict-v1-${sha256(key)}"

    private fun sealedFile(dir: File, key: String) = File(dir, sha256(key) + ".sealed")

    private fun tempDir(name: String): File {
        val dir = File(context.noBackupFilesDir, "device-test/strict-$name")
        dir.deleteRecursively()
        check(dir.mkdirs()) { "cannot create $dir" }
        return dir
    }

    private fun keystore(): KeyStore = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }

    private fun cleanUp(dir: File, vararg keys: String) {
        for (key in keys) runCatching { keystore().deleteEntry(alias(key)) }
        dir.deleteRecursively()
    }

    @Test
    fun saveAndLoadRoundTripInANewInstance() {
        val dir = tempDir("roundtrip")
        val key = "e2ee:device-roundtrip"
        val value = "key-" + "✓".repeat(700)
        try {
            val store = StrictSecretStore(dir)
            assertNull(store.load(key))
            store.save(key, value)
            assertEquals(value, store.load(key))
            assertEquals(value, StrictSecretStore(dir).load(key))
        } finally {
            cleanUp(dir, key)
        }
    }

    @Test
    fun aKeyDeletedBehindItsBackThrowsAndTheFileStays() {
        val dir = tempDir("key-deleted")
        val key = "e2ee:device-key-deleted"
        val store = StrictSecretStore(dir)
        try {
            store.save(key, "value")
            val file = sealedFile(dir, key)
            val bytes = file.readBytes()
            assertTrue(file.isFile)
            keystore().deleteEntry(alias(key))

            val failure = assertThrows(SecretStoreException.Failed::class.java) { store.load(key) }
            assertFalse(failure.reason.contains(key))
            assertTrue(file.isFile)
            assertArrayEquals(bytes, file.readBytes())

            assertThrows(SecretStoreException.Failed::class.java) { store.save(key, "new") }
            assertTrue(file.isFile)
            assertArrayEquals(bytes, file.readBytes())
        } finally {
            cleanUp(dir, key)
        }
    }

    @Test
    fun deleteThenSaveMakesANewKeyThatWorks() {
        val dir = tempDir("delete-save")
        val key = "e2ee:device-delete-save"
        val store = StrictSecretStore(dir)
        try {
            store.save(key, "one")
            val file = sealedFile(dir, key)
            val keyAlias = alias(key)
            assertTrue(file.isFile)
            assertTrue(keystore().containsAlias(keyAlias))

            store.delete(key)
            assertNull(store.load(key))
            assertFalse(file.exists())
            assertFalse(keystore().containsAlias(keyAlias))

            store.delete(key)
            store.save(key, "two")
            assertEquals("two", store.load(key))
            assertTrue(keystore().containsAlias(keyAlias))
        } finally {
            cleanUp(dir, key)
        }
    }

    @Test
    fun twoEntriesHaveSeparateKeysAndFiles() {
        val dir = tempDir("two")
        val first = "e2ee:device-two-a"
        val second = "e2ee:device-two-b"
        val store = StrictSecretStore(dir)
        try {
            store.save(first, "va")
            store.save(second, "vb")
            val firstAlias = alias(first)
            val secondAlias = alias(second)
            assertNotEquals(firstAlias, secondAlias)
            assertTrue(keystore().containsAlias(firstAlias))
            assertTrue(keystore().containsAlias(secondAlias))

            keystore().deleteEntry(firstAlias)
            assertThrows(SecretStoreException.Failed::class.java) { store.load(first) }
            assertEquals("vb", store.load(second))
            assertTrue(sealedFile(dir, first).isFile)

            store.delete(first)
            assertNull(store.load(first))
            assertEquals("vb", store.load(second))
            store.save(first, "va2")
            assertEquals("va2", store.load(first))
            assertEquals("vb", store.load(second))
            assertEquals("vb", StrictSecretStore(dir).load(second))
        } finally {
            cleanUp(dir, first, second)
        }
    }
}
