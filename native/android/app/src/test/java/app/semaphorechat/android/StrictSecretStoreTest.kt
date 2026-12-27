// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.content.Context
import android.security.keystore.KeyPermanentlyInvalidatedException
import androidx.test.core.app.ApplicationProvider
import java.io.File
import java.io.IOException
import java.nio.file.Files
import java.nio.file.StandardCopyOption
import java.security.InvalidKeyException
import java.security.KeyStoreException
import java.security.MessageDigest
import java.security.ProviderException
import java.security.UnrecoverableKeyException
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNotSame
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import uniffi.semaphore_mobile.SecretStore
import uniffi.semaphore_mobile.SecretStoreException

/** [StrictSecretStore], [RoutedSecretStore], and the Keystore store's boundaries. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = android.app.Application::class)
class StrictSecretStoreTest {
    private class JvmFiles : SecretFiles {
        val synced = mutableListOf<File>()
        val events = mutableListOf<String>()
        var failSync = false

        override fun rename(from: File, to: File) {
            events += "rename:${from.name}->${to.name}"
            Files.move(from.toPath(), to.toPath(), StandardCopyOption.REPLACE_EXISTING)
        }

        override fun remove(file: File) {
            events += "remove:${file.name}"
            Files.delete(file.toPath())
        }

        override fun syncDir(dir: File) {
            if (failSync) throw IOException("EIO")
            events += "sync:${dir.path}"
            synced += dir
        }
    }

    private val files = JvmFiles()

    private class FakeSealingKey : SealingKey {
        val keys = mutableMapOf<String, SecretKey>()
        val gets = mutableListOf<String>()
        val makes = mutableListOf<String>()
        val deletes = mutableListOf<String>()
        val getErrors = mutableMapOf<String, () -> Exception>()
        val makeErrors = mutableMapOf<String, () -> Exception>()
        val deleteErrors = mutableMapOf<String, () -> Exception>()
        var onDelete: (String) -> Unit = {}

        override fun get(alias: String): SecretKey? {
            gets += alias
            getErrors[alias]?.let { throw it() }
            return keys[alias]
        }

        override fun make(alias: String): SecretKey {
            makes += alias
            makeErrors[alias]?.let { throw it() }
            return KeyGenerator.getInstance("AES").apply { init(256) }.generateKey().also { keys[alias] = it }
        }

        override fun delete(alias: String) {
            deletes += alias
            deleteErrors[alias]?.let { throw it() }
            onDelete(alias)
            keys.remove(alias)
            getErrors.remove(alias)
            makeErrors.remove(alias)
        }

        fun alias(entryKey: String) =
            "semaphore-strict-v1-" + MessageDigest.getInstance("SHA-256")
                .digest(entryKey.toByteArray(Charsets.UTF_8))
                .joinToString("") { "%02x".format(it) }
    }

    private fun tempDir(name: String): File =
        File(Files.createTempDirectory("strict-$name").toFile(), "e2ee-secrets")

    private fun sha256(text: String): String =
        MessageDigest.getInstance("SHA-256").digest(text.toByteArray(Charsets.UTF_8))
            .joinToString("") { "%02x".format(it) }

    private fun sealedFile(dir: File, key: String) = File(dir, sha256(key) + ".sealed")

    private fun failed(reason: String? = null, block: () -> Unit): SecretStoreException.Failed {
        val error = assertThrows(SecretStoreException.Failed::class.java) { block() }
        if (reason != null) assertEquals(reason, error.reason)
        return error
    }

    private fun StrictSecretStore.saveAndRead(key: String, value: String) {
        save(key, value)
        assertEquals(value, load(key))
    }

    @Test
    fun eachEntryHasItsOwnAliasAndKey() {
        val dir = tempDir("alias")
        val keys = FakeSealingKey()
        val store = StrictSecretStore(dir, keys, files) { }
        store.saveAndRead("e2ee:alice", "one")
        store.saveAndRead("e2ee:bob", "two")

        val alice = keys.alias("e2ee:alice")
        val bob = keys.alias("e2ee:bob")
        assertEquals("semaphore-strict-v1-${sha256("e2ee:alice")}", alice)
        assertNotEquals(alice, bob)
        assertTrue(keys.keys.containsKey(alice))
        assertTrue(keys.keys.containsKey(bob))
        assertTrue(sealedFile(dir, "e2ee:alice").isFile)
        assertTrue(sealedFile(dir, "e2ee:bob").isFile)
        assertTrue(dir in files.synced)

        val made = keys.makes.size
        store.saveAndRead("e2ee:alice", "three")
        assertEquals(made, keys.makes.size)
    }

    @Test
    fun loadingAnAbsentEntryDoesNotTouchTheKeystore() {
        val keys = FakeSealingKey()
        val store = StrictSecretStore(tempDir("absent"), keys, files) { }
        assertNull(store.load("e2ee:missing"))
        assertTrue(keys.gets.isEmpty())
        assertTrue(keys.makes.isEmpty())
        assertTrue(keys.deletes.isEmpty())
    }

    /** `File.exists` is false here too, but the file isn't known to be missing. */
    @Test
    fun aFileThatCanNotBeLookedAtIsNotAnAbsentOne() {
        val dir = tempDir("no-look")
        val keys = FakeSealingKey()
        val store = StrictSecretStore(dir, keys, files) { }
        val key = "e2ee:entry"
        store.save(key, "value")
        val file = sealedFile(dir, key)
        val made = keys.makes.size
        file.delete()
        Files.createSymbolicLink(file.toPath(), file.toPath())
        assertFalse(file.exists())

        failed { store.load(key) }
        keys.keys.clear()
        failed("MissingKeyException") { store.save(key, "new") }
        assertEquals(made, keys.makes.size)
        assertTrue(Files.isSymbolicLink(file.toPath()))
    }

    @Test
    fun anUnreadableFileThrowsAndKeepsTheFileAndKey() {
        val dir = tempDir("unreadable")
        val keys = FakeSealingKey()
        val pauses = mutableListOf<Long>()
        val store = StrictSecretStore(dir, keys, files) { pauses += it }
        val key = "e2ee:entry"
        val alias = keys.alias(key)
        store.save(key, "value")
        val file = sealedFile(dir, key)
        val bytes = file.readBytes()

        fun expect(reason: String, keyPresent: Boolean = true) {
            val before = file.readBytes()
            val failure = failed(reason) { store.load(key) }
            assertFalse(failure.reason.contains(key))
            assertFalse(failure.reason.contains("value"))
            assertArrayEquals(before, file.readBytes())
            assertEquals(keyPresent, keys.keys.containsKey(alias))
            assertTrue(keys.deletes.isEmpty())
        }

        for (length in listOf(0, 11, 12, 27)) {
            file.writeBytes(bytes.copyOf(length))
            expect("AEADBadTagException")
        }
        val corrupt = bytes.copyOf()
        corrupt[corrupt.size - 1] = (corrupt.last().toInt() xor 1).toByte()
        file.writeBytes(corrupt)
        expect("AEADBadTagException")
        file.writeBytes(bytes)

        val saved = keys.keys.remove(alias)!!
        expect("MissingKeyException", keyPresent = false)
        keys.keys[alias] = saved

        keys.getErrors[alias] = { KeyPermanentlyInvalidatedException() }
        expect("KeyPermanentlyInvalidatedException")
        assertTrue(pauses.isEmpty())
        keys.getErrors.remove(alias)

        keys.getErrors[alias] = { ProviderException("busy with $key value") }
        expect("ProviderException")
        assertEquals(listOf(100L, 400L), pauses)
        keys.getErrors.remove(alias)
        assertEquals("value", store.load(key))
    }

    @Test
    fun aFileCopiedUnderAnotherEntryDoesNotOpen() {
        val dir = tempDir("copied")
        val keys = FakeSealingKey()
        val store = StrictSecretStore(dir, keys, files) { }
        store.save("e2ee:a", "one")
        store.save("e2ee:b", "two")
        val a = sealedFile(dir, "e2ee:a")
        val b = sealedFile(dir, "e2ee:b")
        a.copyTo(b, overwrite = true)
        val bytes = b.readBytes()
        failed("AEADBadTagException") { store.load("e2ee:b") }
        assertArrayEquals(bytes, b.readBytes())
        assertTrue(keys.keys.containsKey(keys.alias("e2ee:b")))
        assertEquals("one", store.load("e2ee:a"))
    }

    @Test
    fun savingWithoutAFileUsesItsExistingKeyOrMakesOne() {
        val dir = tempDir("save-key")
        val keys = FakeSealingKey()
        val store = StrictSecretStore(dir, keys, files) { }
        val key = "e2ee:entry"
        val alias = keys.alias(key)
        keys.keys[alias] = KeyGenerator.getInstance("AES").apply { init(256) }.generateKey()
        store.saveAndRead(key, "one")
        assertTrue(keys.makes.isEmpty())

        val other = "e2ee:other"
        store.saveAndRead(other, "two")
        assertEquals(listOf(keys.alias(other)), keys.makes)
        assertTrue(keys.keys.containsKey(keys.alias(other)))
    }

    @Test
    fun savingOverAFileWhoseKeyIsGoneThrowsAndChangesNothing() {
        val dir = tempDir("key-gone")
        val keys = FakeSealingKey()
        val pauses = mutableListOf<Long>()
        val store = StrictSecretStore(dir, keys, files) { pauses += it }
        val key = "e2ee:entry"
        store.save(key, "old")
        val file = sealedFile(dir, key)
        val bytes = file.readBytes()
        val alias = keys.alias(key)
        keys.keys.remove(alias)
        val made = keys.makes.size

        val failure = failed("MissingKeyException") { store.save(key, "new") }
        assertFalse(failure.reason.contains(key))
        assertFalse(failure.reason.contains("new"))
        assertArrayEquals(bytes, file.readBytes())
        assertFalse(keys.keys.containsKey(alias))
        assertEquals(made, keys.makes.size)
        assertTrue(keys.deletes.isEmpty())
        assertTrue(pauses.isEmpty())

        failed("MissingKeyException") { store.load(key) }
        assertArrayEquals(bytes, file.readBytes())
    }

    @Test
    fun aFailedSaveLeavesTheOldFileWhole() {
        val dir = tempDir("failed-save")
        val keys = FakeSealingKey()
        val store = StrictSecretStore(dir, keys, files) { }
        val key = "e2ee:entry"
        store.save(key, "old")
        val file = sealedFile(dir, key)
        val alias = keys.alias(key)
        val bytes = file.readBytes()

        keys.getErrors[alias] = { ProviderException("busy") }
        failed("ProviderException") { store.save(key, "new") }
        assertArrayEquals(bytes, file.readBytes())
        keys.getErrors.remove(alias)
        assertEquals("old", store.load(key))

        keys.getErrors[alias] = { KeyPermanentlyInvalidatedException() }
        failed("KeyPermanentlyInvalidatedException") { store.save(key, "new") }
        assertArrayEquals(bytes, file.readBytes())
        assertTrue(keys.keys.containsKey(alias))
        assertTrue(keys.deletes.isEmpty())
        keys.getErrors.remove(alias)

        val temp = File(dir, file.name + ".tmp")
        temp.mkdirs()
        failed("FileNotFoundException") { store.save(key, "new") }
        assertArrayEquals(bytes, file.readBytes())
        assertEquals("old", store.load(key))
        temp.delete()

        store.saveAndRead(key, "new")
    }

    @Test
    fun deleteRemovesTheFileThenTheKeyAndSavingMakesANewKey() {
        val dir = tempDir("delete")
        val keys = FakeSealingKey()
        val store = StrictSecretStore(dir, keys, files) { }
        val key = "e2ee:entry"
        val alias = keys.alias(key)
        store.save(key, "one")
        val file = sealedFile(dir, key)
        val firstKey = keys.keys[alias]!!
        var fileExistedOnDelete: Boolean? = null
        keys.onDelete = { if (it == alias) fileExistedOnDelete = file.exists() }

        store.delete(key)
        assertFalse(file.exists())
        assertEquals(false, fileExistedOnDelete)
        assertTrue(dir in files.synced)
        assertEquals(listOf(alias), keys.deletes)
        assertFalse(keys.keys.containsKey(alias))
        assertNull(store.load(key))

        store.delete(key)
        assertEquals(listOf(alias, alias), keys.deletes)

        val made = keys.makes.size
        store.saveAndRead(key, "two")
        assertEquals(made + 1, keys.makes.size)
        val secondKey = keys.keys[alias]!!
        assertNotSame(firstKey, secondKey)
    }

    @Test
    fun busyAndBrokenCallsRetryWithTheKeyRecoveryWaitsThenThrowWithoutResetting() {
        val broken = listOf<Pair<() -> Exception, String>>(
            { ProviderException("busy") } to "ProviderException",
            { InvalidKeyException("broken") } to "InvalidKeyException",
            { UnrecoverableKeyException("broken") } to "UnrecoverableKeyException",
        )
        for ((error, reason) in broken) {
            val dir = tempDir("retry-$reason")
            val keys = FakeSealingKey()
            val pauses = mutableListOf<Long>()
            val store = StrictSecretStore(dir, keys, files) { pauses += it }
            val key = "e2ee:entry"
            val alias = keys.alias(key)
            store.save(key, "value")
            val file = sealedFile(dir, key)
            val bytes = file.readBytes()

            keys.getErrors[alias] = error
            val failure = failed(reason) { store.load(key) }
            assertFalse(failure.reason.contains(key))
            assertEquals(listOf(100L, 400L), pauses)
            assertArrayEquals(bytes, file.readBytes())
            assertTrue(keys.keys.containsKey(alias))
            assertTrue(keys.deletes.isEmpty())
            keys.getErrors.remove(alias)
        }
    }

    @Test
    fun brokenCallsAreNeverCountedAndNeverReset() {
        val dir = tempDir("no-reset")
        val keys = FakeSealingKey()
        val pauses = mutableListOf<Long>()
        val store = StrictSecretStore(dir, keys, files) { pauses += it }
        val key = "e2ee:entry"
        val alias = keys.alias(key)
        store.save(key, "value")
        val file = sealedFile(dir, key)
        val bytes = file.readBytes()
        keys.getErrors[alias] = { InvalidKeyException("broken") }
        repeat(10) {
            failed("InvalidKeyException") { store.load(key) }
        }
        assertTrue(keys.deletes.isEmpty())
        assertFalse(File(dir, "key-failing").exists())
        assertArrayEquals(bytes, file.readBytes())
        assertTrue(keys.keys.containsKey(alias))
        assertEquals(20, pauses.size)
        assertTrue(pauses.all { it == 100L || it == 400L })
    }

    @Test
    fun deleteRetriesABusyKeystoreThenThrows() {
        val dir = tempDir("delete-busy")
        val keys = FakeSealingKey()
        val pauses = mutableListOf<Long>()
        val store = StrictSecretStore(dir, keys, files) { pauses += it }
        val key = "e2ee:entry"
        val alias = keys.alias(key)
        store.save(key, "value")
        val file = sealedFile(dir, key)
        keys.deleteErrors[alias] = { ProviderException("busy") }
        failed("ProviderException") { store.delete(key) }
        assertEquals(listOf(100L, 400L), pauses)
        assertFalse(file.exists())
        assertTrue(keys.keys.containsKey(alias))
        keys.deleteErrors.remove(alias)
        store.delete(key)
        assertFalse(keys.keys.containsKey(alias))
    }

    @Test
    fun saveRenamesTheTempFileThenSyncsTheFolder() {
        val dir = tempDir("save-order")
        dir.mkdirs()
        val keys = FakeSealingKey()
        val store = StrictSecretStore(dir, keys, files) { }
        store.save("e2ee:entry", "value")
        val digest = sha256("e2ee:entry")
        assertEquals(
            listOf("rename:$digest.sealed.tmp->$digest.sealed", "sync:${dir.path}"),
            files.events,
        )
    }

    @Test
    fun savingIntoANewFolderSyncsItsParentButTheKeystoreStoreDoesNot() {
        val base = Files.createTempDirectory("parent-sync").toFile()

        val strictParent = File(base, "strict")
        val strictDir = File(strictParent, "e2ee-secrets")
        val strictFiles = JvmFiles()
        val keys = FakeSealingKey()
        StrictSecretStore(strictDir, keys, strictFiles) { }.save("e2ee:entry", "value")
        val digest = sha256("e2ee:entry")
        assertEquals(
            listOf(
                "sync:${strictParent.path}",
                "rename:$digest.sealed.tmp->$digest.sealed",
                "sync:${strictDir.path}",
            ),
            strictFiles.events,
        )

        val keystoreDir = File(File(base, "keystore"), "secrets")
        val keystoreFiles = JvmFiles()
        KeystoreSecretStore(keystoreDir, keys, keystoreFiles).save("session:entry", "value")
        val otherDigest = sha256("session:entry")
        assertEquals(
            listOf(
                "rename:$otherDigest.sealed.tmp->$otherDigest.sealed",
                "sync:${keystoreDir.path}",
            ),
            keystoreFiles.events,
        )
    }

    @Test
    fun deleteRemovesTheFileAndTempThenSyncsTheFolderThenDeletesTheKey() {
        val dir = tempDir("delete-order")
        val keys = FakeSealingKey()
        val store = StrictSecretStore(dir, keys, files) { }
        val key = "e2ee:entry"
        val alias = keys.alias(key)
        store.save(key, "value")
        val digest = sha256(key)
        val temp = File(dir, "$digest.sealed.tmp")
        temp.writeText("leftover")
        files.events.clear()
        keys.onDelete = { files.events += "key:$it" }

        store.delete(key)

        assertEquals(
            listOf(
                "remove:$digest.sealed",
                "remove:$digest.sealed.tmp",
                "sync:${dir.path}",
                "key:$alias",
            ),
            files.events,
        )
        assertFalse(temp.exists())
    }

    @Test
    fun deleteSyncsTheFolderAgainEvenWhenTheFileIsAlreadyGone() {
        val dir = tempDir("repeated-delete")
        val keys = FakeSealingKey()
        val store = StrictSecretStore(dir, keys, files) { }
        val key = "e2ee:entry"
        val alias = keys.alias(key)
        store.save(key, "one")
        files.failSync = true
        failed("IOException") { store.delete(key) }
        assertTrue(keys.keys.containsKey(alias))
        files.events.clear()
        files.failSync = false
        keys.onDelete = { files.events += "key:$it" }

        store.delete(key)

        assertEquals(listOf("sync:${dir.path}", "key:$alias"), files.events)
        assertFalse(keys.keys.containsKey(alias))
    }

    @Test
    fun deleteRetriesAKeyStoreExceptionWithTheSameWaitsThenThrows() {
        val dir = tempDir("delete-keystore-error")
        val keys = FakeSealingKey()
        val pauses = mutableListOf<Long>()
        val store = StrictSecretStore(dir, keys, files) { pauses += it }
        val key = "e2ee:entry"
        val alias = keys.alias(key)
        store.save(key, "value")
        keys.deleteErrors[alias] = { KeyStoreException("failed") }
        failed("KeyStoreException") { store.delete(key) }
        assertEquals(listOf(100L, 400L), pauses)
        assertTrue(keys.keys.containsKey(alias))
        keys.deleteErrors.remove(alias)
        store.delete(key)
        assertFalse(keys.keys.containsKey(alias))
    }

    @Test
    fun appSecretsSendsE2eeEntriesToTheStrictFolderAndOthersToTheKeystoreFolder() {
        val context = ApplicationProvider.getApplicationContext<Context>()
        val base = context.noBackupFilesDir
        val secretsDir = File(base, "secrets")
        val strictDir = File(base, "e2ee-secrets")
        secretsDir.deleteRecursively()
        strictDir.deleteRecursively()
        val keys = FakeSealingKey()
        val store = appSecrets(context, keys, files)

        store.save("session:x", "one")
        store.save("e2ee:x", "two")

        val sessionFile = File(secretsDir, sha256("session:x") + ".sealed")
        val e2eeFile = File(strictDir, sha256("e2ee:x") + ".sealed")
        assertTrue(sessionFile.isFile)
        assertTrue(e2eeFile.isFile)
        assertFalse(File(strictDir, sessionFile.name).exists())
        assertFalse(File(secretsDir, e2eeFile.name).exists())
        assertEquals("one", store.load("session:x"))
        assertEquals("two", store.load("e2ee:x"))
    }

    @Test
    fun twoEntriesKeepSeparateKeysAndFiles() {
        val dir = tempDir("two")
        val keys = FakeSealingKey()
        val store = StrictSecretStore(dir, keys, files) { }
        store.saveAndRead("e2ee:a", "va")
        store.saveAndRead("e2ee:b", "vb")
        val aliasA = keys.alias("e2ee:a")
        val aliasB = keys.alias("e2ee:b")
        keys.keys.remove(aliasA)

        failed("MissingKeyException") { store.load("e2ee:a") }
        assertEquals("vb", store.load("e2ee:b"))
        failed("MissingKeyException") { store.save("e2ee:a", "va2") }
        store.saveAndRead("e2ee:b", "vb2")
        assertEquals(aliasB, keys.alias("e2ee:b"))
        assertTrue(keys.keys.containsKey(aliasB))

        store.delete("e2ee:a")
        assertNull(store.load("e2ee:a"))
        assertEquals("vb2", store.load("e2ee:b"))
        store.saveAndRead("e2ee:a", "newa")
        assertEquals("newa", store.load("e2ee:a"))
        assertEquals("vb2", store.load("e2ee:b"))
    }

    @Test
    fun errorsNameOnlyTheErrorsClass() {
        val dir = tempDir("messages")
        val keys = FakeSealingKey()
        val store = StrictSecretStore(dir, keys, files) { }
        val key = "e2ee:secret-key-name"
        val value = "secret-value-xyz"
        store.save(key, value)
        val alias = keys.alias(key)
        keys.getErrors[alias] = { ProviderException("$key $value") }
        val failure = failed("ProviderException") { store.load(key) }
        assertEquals("ProviderException", failure.reason)
        assertFalse(failure.reason.contains(key))
        assertFalse(failure.reason.contains(value))
        assertFalse(failure.reason.contains("ProviderException:"))
    }

    @Test
    fun routedStoreSendsE2eeEntriesToStrictAndOthersToOther() {
        class Recorder : SecretStore {
            val values = mutableMapOf<String, String>()
            val calls = mutableListOf<String>()
            override fun load(key: String): String? {
                calls += "load:$key"
                return values[key]
            }

            override fun save(key: String, value: String) {
                calls += "save:$key"
                values[key] = value
            }

            override fun delete(key: String) {
                calls += "delete:$key"
                values.remove(key)
            }
        }

        val strict = Recorder()
        val other = Recorder()
        val routed = RoutedSecretStore(strict, other)
        routed.save("e2ee:a", "1")
        routed.save("refresh-token", "2")
        routed.save("xe2ee:b", "3")
        routed.save("E2EE:c", "4")
        assertEquals("1", routed.load("e2ee:a"))
        assertEquals("2", routed.load("refresh-token"))
        routed.delete("e2ee:a")
        routed.delete("refresh-token")

        assertEquals(
            listOf("save:e2ee:a", "load:e2ee:a", "delete:e2ee:a"),
            strict.calls,
        )
        assertEquals(
            listOf("save:refresh-token", "save:xe2ee:b", "save:E2EE:c", "load:refresh-token", "delete:refresh-token"),
            other.calls,
        )
        assertNull(routed.load("e2ee:a"))
    }

    @Test
    fun keystoreResetLeavesStrictFilesAndKeysAlone() {
        val base = Files.createTempDirectory("keystore-reset").toFile()
        val secretsDir = File(base, "secrets")
        val strictDir = File(base, "e2ee-secrets")
        val keys = FakeSealingKey()
        val other = KeystoreSecretStore(secretsDir, keys, files)
        val strict = StrictSecretStore(strictDir, keys, files) { }

        other.save("refresh-token:x", "rt")
        strict.save("e2ee:a", "ea")
        val strictAlias = "semaphore-strict-v1-${sha256("e2ee:a")}"
        val strictFile = sealedFile(strictDir, "e2ee:a")
        val strictKey = keys.keys[strictAlias]!!

        keys.getErrors[KEYSTORE_SECRET_ALIAS] = { KeyPermanentlyInvalidatedException() }
        assertNull(other.load("refresh-token:x"))
        assertEquals(listOf(KEYSTORE_SECRET_ALIAS), keys.deletes)
        assertTrue(strictFile.isFile)
        assertEquals(strictKey, keys.keys[strictAlias])
        assertEquals("ea", strict.load("e2ee:a"))

        other.saveAndRead("refresh-token:x", "rt2")
    }

    private fun KeystoreSecretStore.saveAndRead(key: String, value: String) {
        save(key, value)
        assertEquals(value, load(key))
    }
}
