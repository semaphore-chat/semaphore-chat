// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import java.io.File
import java.nio.file.Files
import java.security.KeyStoreException
import uniffi.semaphore_mobile.SecretStore
import uniffi.semaphore_mobile.SecretStoreException

/**
 * Secrets whose key can't be replaced, such as encryption keys, each sealed with its own Android
 * Keystore key. A damaged or unreadable file is an error, and nothing is ever reset. The core
 * still calls these one at a time on its own thread; `@Synchronized` makes that explicit.
 */
class StrictSecretStore internal constructor(
    private val dir: File,
    private val sealingKey: SealingKey,
    private val files: SecretFiles = AndroidSecretFiles,
    private val pause: (Long) -> Unit = Thread::sleep,
) : SecretStore {
    constructor(dir: File) : this(dir, AndroidSealingKey)

    @Synchronized
    override fun load(key: String): String? = guard {
        val digest = secretDigest(key)
        val file = File(dir, digest + SEALED_SUFFIX)
        if (missing(file)) return@guard null
        retry {
            val secretKey = sealingKey.get(STRICT_SECRET_ALIAS_PREFIX + digest)
                ?: throw MissingKeyException()
            openSecret(secretKey, key, file.readBytes())
        }
    }

    @Synchronized
    override fun save(key: String, value: String) = guard {
        val digest = secretDigest(key)
        val file = File(dir, digest + SEALED_SUFFIX)
        val alias = STRICT_SECRET_ALIAS_PREFIX + digest
        retry {
            val secretKey = sealingKey.get(alias)
                ?: if (missing(file)) sealingKey.make(alias) else throw MissingKeyException()
            sealSecret(dir, key, secretKey, value, files, syncParentWhenMade = true)
        }
    }

    @Synchronized
    override fun delete(key: String) = guard {
        val digest = secretDigest(key)
        val file = File(dir, digest + SEALED_SUFFIX)
        val temp = File(dir, file.name + ".tmp")
        if (!missing(file)) files.remove(file)
        if (!missing(temp)) files.remove(temp)
        if (dir.exists()) files.syncDir(dir)
        retry { sealingKey.delete(STRICT_SECRET_ALIAS_PREFIX + digest) }
    }

    /** The file is known not to be there; a folder that can't be looked at says no. */
    private fun missing(file: File): Boolean = Files.notExists(file.toPath())

    /** Retries a busy, broken or KeyStoreException call with KeyRecovery's waits, then throws. */
    private fun <T> retry(work: () -> T): T {
        var attempt = 0
        while (true) {
            try {
                return work()
            } catch (error: Exception) {
                val failure = keyFailure(error)
                val retryable = error is KeyStoreException || failure == KeyFailure.Busy || failure == KeyFailure.Broken
                if (retryable && attempt < RETRY_DELAYS_MS.size) {
                    pause(RETRY_DELAYS_MS[attempt++])
                    continue
                }
                throw error
            }
        }
    }

    /** Reports only the error's class, never a value or an entry's key. */
    private fun <T> guard(work: () -> T): T =
        try {
            work()
        } catch (error: Exception) {
            throw SecretStoreException.Failed(error.javaClass.simpleName)
        }

    private class MissingKeyException : Exception()
}
