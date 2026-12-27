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
import java.io.File
import java.security.KeyStore
import java.security.UnrecoverableKeyException
import javax.crypto.AEADBadTagException
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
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
class KeystoreSecretStore internal constructor(
    private val dir: File,
    private val sealingKey: SealingKey,
    private val files: SecretFiles = AndroidSecretFiles,
) : SecretStore {
    constructor(dir: File) : this(dir, AndroidSealingKey)

    private val recovery = KeyRecovery(File(dir, "key-failing"), ::resetKey)

    @Synchronized
    override fun load(key: String): String? = guard {
        val file = secretFile(dir, key)
        // Nothing stored: no key needed.
        if (!file.exists()) return@guard null
        recovery.run {
            if (!file.exists()) return@run null
            val secretKey = key()
            try {
                openSecret(secretKey, key, file.readBytes())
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
    override fun save(key: String, value: String) = guard {
        recovery.run { sealSecret(dir, key, key(), value, files) }
    }

    /** Deletes the key and every file it sealed, so the next [key] makes a new one. */
    private fun resetKey() {
        sealingKey.delete(KEYSTORE_SECRET_ALIAS)
        dir.listFiles()
            ?.filter { it.name.endsWith(SEALED_SUFFIX) || it.name.endsWith(".tmp") }
            ?.forEach { it.delete() }
        if (dir.exists()) files.syncDir(dir)
    }

    @Synchronized
    override fun delete(key: String) = guard {
        val file = secretFile(dir, key)
        if (file.exists()) {
            files.remove(file)
            files.syncDir(dir)
        }
    }

    /** The key, made on first use. */
    private fun key(): SecretKey {
        sealingKey.get(KEYSTORE_SECRET_ALIAS)?.let { return it }
        if (dir.listFiles().orEmpty().any { it.name.endsWith(SEALED_SUFFIX) }) {
            // What each means is [keyFailure]'s.
            throw if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                KeyPermanentlyInvalidatedException("no key")
            } else {
                UnrecoverableKeyException("no key found")
            }
        }
        return sealingKey.make(KEYSTORE_SECRET_ALIAS)
    }

    /** Any failure reaches the core as a store error, which costs persistence, not the session. */
    private inline fun <T> guard(work: () -> T): T =
        try {
            work()
        } catch (error: Exception) {
            throw SecretStoreException.Failed("${error.javaClass.simpleName}: ${error.message}")
        }
}

/** The key the stores seal with: [AndroidSealingKey], or a test's. */
internal interface SealingKey {
    /** The key for [alias], or null when there is none. */
    fun get(alias: String): SecretKey?

    fun make(alias: String): SecretKey

    fun delete(alias: String)
}

/** One AES-256-GCM key in the Android Keystore per [alias]. */
internal object AndroidSealingKey : SealingKey {
    private const val KEYSTORE = "AndroidKeyStore"

    private fun store(): KeyStore = KeyStore.getInstance(KEYSTORE).apply { load(null) }

    override fun get(alias: String): SecretKey? {
        val store = store()
        (store.getKey(alias, null) as? SecretKey)?.let { return it }
        if (store.containsAlias(alias)) throw UnrecoverableKeyException("not readable")
        return null
    }

    override fun make(alias: String): SecretKey {
        val generator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, KEYSTORE)
        generator.init(
            KeyGenParameterSpec.Builder(
                alias,
                KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT,
            )
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .setKeySize(256)
                .build(),
        )
        return generator.generateKey()
    }

    override fun delete(alias: String) {
        val store = store()
        if (store.containsAlias(alias)) store.deleteEntry(alias)
    }
}
