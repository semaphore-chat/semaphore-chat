// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import java.io.File
import java.io.FileOutputStream
import java.io.InputStream
import java.io.OutputStream
import java.nio.file.Files
import java.nio.file.StandardCopyOption
import java.security.Key
import java.security.KeyStoreSpi
import java.security.MessageDigest
import java.security.Provider
import java.security.SecureRandom
import java.security.Security
import java.security.UnrecoverableKeyException
import java.security.cert.Certificate
import java.security.spec.AlgorithmParameterSpec
import java.time.Duration
import java.util.Collections
import java.util.Date
import java.util.Enumeration
import javax.crypto.Cipher
import javax.crypto.KeyGeneratorSpi
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec
import javax.crypto.spec.SecretKeySpec
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowSystemClock

private object FakeKs {
    val keys = mutableMapOf<String, SecretKey>()

    /** getKeyEntry fails with something other than KEY_NOT_FOUND. */
    val broken = mutableSetOf<String>()
}

/** As Android 14's keystore2 AndroidKeyStoreSpi: containsAlias is false on any getKeyEntry error. */
private class FakeKsSpi : KeyStoreSpi() {
    override fun engineGetKey(alias: String, password: CharArray?): Key? {
        if (alias in FakeKs.broken) throw UnrecoverableKeyException("Failed to obtain information about key")
        return FakeKs.keys[alias]
    }

    override fun engineContainsAlias(alias: String) = alias !in FakeKs.broken && alias in FakeKs.keys

    override fun engineDeleteEntry(alias: String) {
        FakeKs.keys.remove(alias)
        FakeKs.broken.remove(alias)
    }

    override fun engineLoad(stream: InputStream?, password: CharArray?) = Unit

    override fun engineGetCertificateChain(alias: String?): Array<Certificate>? = null

    override fun engineGetCertificate(alias: String?): Certificate? = null

    override fun engineGetCreationDate(alias: String?): Date? = null

    override fun engineSetKeyEntry(a: String?, k: Key?, p: CharArray?, c: Array<out Certificate>?) = Unit

    override fun engineSetKeyEntry(a: String?, k: ByteArray?, c: Array<out Certificate>?) = Unit

    override fun engineSetCertificateEntry(a: String?, c: Certificate?) = Unit

    override fun engineAliases(): Enumeration<String> = Collections.enumeration(FakeKs.keys.keys)

    override fun engineSize() = FakeKs.keys.size

    override fun engineIsKeyEntry(alias: String?) = true

    override fun engineIsCertificateEntry(alias: String?) = false

    override fun engineGetCertificateAlias(cert: Certificate?): String? = null

    override fun engineStore(stream: OutputStream?, password: CharArray?) = Unit
}

private class FakeGen : KeyGeneratorSpi() {
    private var alias = ""

    override fun engineInit(random: SecureRandom?) = Unit

    override fun engineInit(size: Int, random: SecureRandom?) = Unit

    override fun engineInit(params: AlgorithmParameterSpec, random: SecureRandom?) {
        alias = (params as android.security.keystore.KeyGenParameterSpec).keystoreAlias
    }

    override fun engineGenerateKey(): SecretKey =
        SecretKeySpec(ByteArray(32).also { SecureRandom().nextBytes(it) }, "AES").also { FakeKs.keys[alias] = it }
}

@Suppress("DEPRECATION")
private class FakeProvider : Provider("AndroidKeyStore", 1.0, "test") {
    override fun getService(type: String, algorithm: String): Service? = when {
        type == "KeyStore" && algorithm == "AndroidKeyStore" ->
            object : Service(this, type, algorithm, FakeKsSpi::class.java.name, null, null) {
                override fun newInstance(p: Any?): Any = FakeKsSpi()
            }
        type == "KeyGenerator" && algorithm.equals("AES", true) ->
            object : Service(this, type, algorithm, FakeGen::class.java.name, null, null) {
                override fun newInstance(p: Any?): Any = FakeGen()
            }
        else -> null
    }
}

/** [KeystoreSecretStore] over a JVM Keystore whose containsAlias answers false on errors. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = android.app.Application::class)
class KeystoreSecretStoreTest {
    private class JvmFiles : SecretFiles {
        val events = mutableListOf<String>()

        override fun rename(from: File, to: File) {
            events += "rename:${from.name}->${to.name}"
            Files.move(from.toPath(), to.toPath(), StandardCopyOption.REPLACE_EXISTING)
        }

        override fun remove(file: File) {
            events += "remove:${file.name}"
            Files.delete(file.toPath())
        }

        override fun syncDir(dir: File) {
            events += "sync:${dir.path}"
        }
    }

    private class HoldingKey(private val key: SecretKey) : SealingKey {
        val gets = mutableListOf<String>()

        override fun get(alias: String): SecretKey? {
            gets += alias
            return key
        }

        override fun make(alias: String): SecretKey = error("unexpected make $alias")

        override fun delete(alias: String): Unit = error("unexpected delete $alias")
    }

    private fun sha256(text: String): String =
        MessageDigest.getInstance("SHA-256").digest(text.toByteArray(Charsets.UTF_8))
            .joinToString("") { "%02x".format(it) }

    @Before
    fun provider() {
        FakeKs.keys.clear()
        FakeKs.broken.clear()
        Security.removeProvider("AndroidKeyStore")
        Security.addProvider(FakeProvider())
    }

    @After
    fun noProvider() = Security.removeProvider("AndroidKeyStore")

    @Test
    fun aKeyThatFailsFiveCountedCallsIsResetAndTheEntryCanBeSavedAgain() {
        val dir = File(Files.createTempDirectory("keystore").toFile(), "secrets")
        val store = KeystoreSecretStore(dir, AndroidSealingKey, JvmFiles())
        store.save("a", "one")
        assertEquals("one", store.load("a"))
        FakeKs.broken += FakeKs.keys.keys.single()
        repeat(4) {
            assertThrows(Exception::class.java) { store.load("a") }
            ShadowSystemClock.advanceBy(Duration.ofHours(2))
        }
        assertNull(store.load("a"))
        store.save("a", "two")
        assertEquals("two", store.load("a"))
    }

    @Test
    fun deletingAStrictEntryRemovesItsKeyWhenTheKeyCannotBeRead() {
        val dir = File(Files.createTempDirectory("strict-delete").toFile(), "e2ee-secrets")
        val store = StrictSecretStore(dir, AndroidSealingKey, JvmFiles()) { }
        store.save("e2ee:a", "one")
        FakeKs.broken += FakeKs.keys.keys.single()
        store.delete("e2ee:a")
        assertTrue("key still there: ${FakeKs.keys.keys}", FakeKs.keys.isEmpty())
    }

    @Test
    fun aSealedFileWithTheReleasedLayoutOpensAndAsksForTheKeystoreAlias() {
        val key = "refresh-token:sample"
        val value = "sealed-value"
        val aesKey = SecretKeySpec(ByteArray(32) { (it + 1).toByte() }, "AES")
        val iv = ByteArray(12) { (it * 7 + 3).toByte() }
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.ENCRYPT_MODE, aesKey, GCMParameterSpec(128, iv))
        cipher.updateAAD(key.toByteArray(Charsets.UTF_8))
        val sealed = cipher.doFinal(value.toByteArray(Charsets.UTF_8))
        assertEquals(iv.toList(), cipher.iv.toList())

        val dir = File(Files.createTempDirectory("sample").toFile(), "secrets").apply { mkdirs() }
        val file = File(dir, sha256(key) + ".sealed")
        FileOutputStream(file).use { out ->
            out.write(iv)
            out.write(sealed)
        }
        assertEquals(12 + sealed.size, file.length().toInt())

        val holder = HoldingKey(aesKey)
        val store = KeystoreSecretStore(dir, holder, JvmFiles())
        assertEquals(value, store.load(key))
        assertEquals(listOf("semaphore-secrets-v1"), holder.gets)
    }

    @Test
    fun saveRenamesTheTempFileThenSyncsTheFolderWithoutSyncingTheParent() {
        val dir = File(Files.createTempDirectory("save-order").toFile(), "secrets")
        val files = JvmFiles()
        val store = KeystoreSecretStore(dir, AndroidSealingKey, files)
        store.save("refresh-token:x", "value")
        val digest = sha256("refresh-token:x")
        assertEquals(
            listOf("rename:$digest.sealed.tmp->$digest.sealed", "sync:${dir.path}"),
            files.events,
        )
    }

    @Test
    fun deleteRemovesTheFileThenSyncsTheFolder() {
        val dir = File(Files.createTempDirectory("delete-order").toFile(), "secrets").apply { mkdirs() }
        val files = JvmFiles()
        val store = KeystoreSecretStore(dir, AndroidSealingKey, files)
        store.save("refresh-token:x", "value")
        files.events.clear()
        store.delete("refresh-token:x")
        val digest = sha256("refresh-token:x")
        assertEquals(listOf("remove:$digest.sealed", "sync:${dir.path}"), files.events)
        assertFalse(File(dir, "$digest.sealed").exists())
    }
}
