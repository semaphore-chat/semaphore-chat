// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.os.Build
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyPermanentlyInvalidatedException
import android.security.keystore.KeyProperties
import android.system.Os
import android.system.OsConstants
import java.io.File
import java.io.FileOutputStream
import java.security.KeyStore
import java.security.MessageDigest
import java.security.UnrecoverableKeyException
import javax.crypto.AEADBadTagException
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec
import uniffi.semaphore_mobile.SecretStore
import uniffi.semaphore_mobile.SecretStoreException

/**
 * The core's secrets (refresh tokens, the device id), sealed with a key that never leaves the
 * Android Keystore.
 *
 * - One AES-256-GCM key, generated in the Keystore and not exportable.
 * - One file per secret in [dir], named by the SHA-256 of the secret's key: a 12-byte IV, then
 *   the ciphertext and its tag. The secret's key is the GCM associated data, so a file copied
 *   under another name doesn't decrypt.
 * - [dir] belongs under `noBackupFilesDir`, so no secret goes into a backup (the key couldn't
 *   follow it anyway).
 * - [save] and [delete] are durable when they return: a temp file, fsync, rename over the old one,
 *   fsync the directory. The refresh token rotates on every refresh, and a token lost to a crash
 *   after its rotation ends the session (the server takes the old one, presented again, as theft).
 *
 * - A temporary Android Keystore error is tried again ([KeyRecovery]).
 *
 * The core calls these one at a time on a thread of its own; `@Synchronized` only makes that
 * explicit. Needs a device: the JVM test uses an in-memory store instead.
 */
class KeystoreSecretStore internal constructor(private val dir: File, private val sealingKey: SealingKey) : SecretStore {
    constructor(dir: File) : this(dir, AndroidSealingKey)

    private val recovery = KeyRecovery(File(dir, "key-failing"), ::resetKey)

    @Synchronized
    override fun load(key: String): String? = guard {
        val file = fileFor(key)
        // Nothing stored: no key needed.
        if (!file.exists()) return@guard null
        recovery.run {
            if (!file.exists()) return@run null
            val secretKey = key()
            val sealed = file.readBytes()
            if (sealed.size < IV_BYTES + TAG_BITS / 8) return@run unreadable(file)
            val cipher = Cipher.getInstance(TRANSFORMATION)
            cipher.init(
                Cipher.DECRYPT_MODE,
                secretKey,
                GCMParameterSpec(TAG_BITS, sealed, 0, IV_BYTES),
            )
            cipher.updateAAD(key.toByteArray(Charsets.UTF_8))
            try {
                String(cipher.doFinal(sealed, IV_BYTES, sealed.size - IV_BYTES), Charsets.UTF_8)
            } catch (_: AEADBadTagException) {
                unreadable(file)
            }
        }
    }

    /** Reads as nothing stored; the next save writes over [file]. */
    private fun unreadable(file: File): String? {
        AppLog.w("semaphore", "${file.name} is not a sealed secret")
        return null
    }

    @Synchronized
    override fun save(key: String, value: String) = guard { recovery.run { seal(key(), key, value) } }

    private fun seal(secretKey: SecretKey, key: String, value: String) {
        val cipher = Cipher.getInstance(TRANSFORMATION)
        // The Keystore picks a fresh random IV for every encryption.
        cipher.init(Cipher.ENCRYPT_MODE, secretKey)
        cipher.updateAAD(key.toByteArray(Charsets.UTF_8))
        val sealed = cipher.doFinal(value.toByteArray(Charsets.UTF_8))
        val iv = cipher.iv
        check(iv.size == IV_BYTES) { "unexpected IV length ${iv.size}" }
        dir.mkdirs()
        val file = fileFor(key)
        val temp = File(dir, "${file.name}.tmp")
        FileOutputStream(temp).use { out ->
            out.write(iv)
            out.write(sealed)
            out.fd.sync()
        }
        Os.rename(temp.path, file.path)
        syncDir()
    }

    /** Deletes the key and every file it sealed, so the next [key] makes a new one. */
    private fun resetKey() {
        sealingKey.delete()
        dir.listFiles()
            ?.filter { it.name.endsWith(SEALED) || it.name.endsWith(".tmp") }
            ?.forEach { it.delete() }
        if (dir.exists()) syncDir()
    }

    @Synchronized
    override fun delete(key: String) = guard {
        val file = fileFor(key)
        if (file.exists()) {
            Os.remove(file.path)
            syncDir()
        }
    }

    private fun fileFor(key: String): File {
        val digest = MessageDigest.getInstance("SHA-256").digest(key.toByteArray(Charsets.UTF_8))
        return File(dir, digest.joinToString("") { "%02x".format(it) } + SEALED)
    }

    /** Makes the rename itself durable. */
    private fun syncDir() {
        val fd = Os.open(dir.path, OsConstants.O_RDONLY, 0)
        try {
            Os.fsync(fd)
        } finally {
            Os.close(fd)
        }
    }

    /** The key, made on first use. */
    private fun key(): SecretKey {
        sealingKey.get()?.let { return it }
        if (dir.listFiles().orEmpty().any { it.name.endsWith(SEALED) }) {
            // What each means is [keyFailure]'s.
            throw if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                KeyPermanentlyInvalidatedException("no key")
            } else {
                UnrecoverableKeyException("no key found")
            }
        }
        return sealingKey.make()
    }

    /** Any failure reaches the core as a store error, which costs persistence, not the session. */
    private inline fun <T> guard(work: () -> T): T =
        try {
            work()
        } catch (error: Exception) {
            throw SecretStoreException.Failed("${error.javaClass.simpleName}: ${error.message}")
        }

    private companion object {
        const val SEALED = ".sealed"
        const val TRANSFORMATION = "AES/GCM/NoPadding"
        const val IV_BYTES = 12
        const val TAG_BITS = 128
    }
}

/** The key [KeystoreSecretStore] seals with: [AndroidSealingKey], or a test's. */
internal interface SealingKey {
    /** The key, or null when there is none. */
    fun get(): SecretKey?

    fun make(): SecretKey

    fun delete()
}

/** One AES-256-GCM key in the Android Keystore. */
internal object AndroidSealingKey : SealingKey {
    private const val KEYSTORE = "AndroidKeyStore"
    private const val KEY_ALIAS = "semaphore-secrets-v1"

    private fun store(): KeyStore = KeyStore.getInstance(KEYSTORE).apply { load(null) }

    override fun get(): SecretKey? {
        val store = store()
        (store.getKey(KEY_ALIAS, null) as? SecretKey)?.let { return it }
        if (store.containsAlias(KEY_ALIAS)) throw UnrecoverableKeyException("not readable")
        return null
    }

    override fun make(): SecretKey {
        val generator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, KEYSTORE)
        generator.init(
            KeyGenParameterSpec.Builder(
                KEY_ALIAS,
                KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT,
            )
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .setKeySize(256)
                .build(),
        )
        return generator.generateKey()
    }

    override fun delete() = store().deleteEntry(KEY_ALIAS)
}
