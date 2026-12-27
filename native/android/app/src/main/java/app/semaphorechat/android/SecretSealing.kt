// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.system.Os
import android.system.OsConstants
import java.io.File
import java.io.FileOutputStream
import java.security.MessageDigest
import javax.crypto.AEADBadTagException
import javax.crypto.Cipher
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

internal const val SEALED_SUFFIX = ".sealed"
internal const val GCM_TRANSFORMATION = "AES/GCM/NoPadding"
internal const val GCM_IV_BYTES = 12
internal const val GCM_TAG_BITS = 128
internal const val KEYSTORE_SECRET_ALIAS = "semaphore-secrets-v1"
internal const val STRICT_SECRET_ALIAS_PREFIX = "semaphore-strict-v1-"

/** The file operations a sealed secret's durability needs. */
internal interface SecretFiles {
    fun rename(from: File, to: File)

    fun remove(file: File)

    fun syncDir(dir: File)
}

internal object AndroidSecretFiles : SecretFiles {
    override fun rename(from: File, to: File) = Os.rename(from.path, to.path)

    override fun remove(file: File) = Os.remove(file.path)

    override fun syncDir(dir: File) {
        val fd = Os.open(dir.path, OsConstants.O_RDONLY, 0)
        try {
            Os.fsync(fd)
        } finally {
            Os.close(fd)
        }
    }
}

internal fun secretDigest(key: String): String =
    MessageDigest.getInstance("SHA-256").digest(key.toByteArray(Charsets.UTF_8))
        .joinToString("") { "%02x".format(it) }

internal fun secretFile(dir: File, key: String): File = File(dir, secretDigest(key) + SEALED_SUFFIX)

/** Seals [value] with [secretKey] and writes it durably over [dir]'s file for [key]. */
internal fun sealSecret(
    dir: File,
    key: String,
    secretKey: SecretKey,
    value: String,
    files: SecretFiles = AndroidSecretFiles,
    syncParentWhenMade: Boolean = false,
) {
    val cipher = Cipher.getInstance(GCM_TRANSFORMATION)
    // The Keystore picks a fresh random IV for every encryption.
    cipher.init(Cipher.ENCRYPT_MODE, secretKey)
    cipher.updateAAD(key.toByteArray(Charsets.UTF_8))
    val sealed = cipher.doFinal(value.toByteArray(Charsets.UTF_8))
    val iv = cipher.iv
    check(iv.size == GCM_IV_BYTES) { "unexpected IV length ${iv.size}" }
    val made = dir.mkdirs()
    if (made && syncParentWhenMade) dir.parentFile?.let { files.syncDir(it) }
    val file = secretFile(dir, key)
    val temp = File(dir, "${file.name}.tmp")
    FileOutputStream(temp).use { out ->
        out.write(iv)
        out.write(sealed)
        out.fd.sync()
    }
    files.rename(temp, file)
    files.syncDir(dir)
}

/** Opens [sealed] with [secretKey]; [key] is the associated data. */
internal fun openSecret(secretKey: SecretKey, key: String, sealed: ByteArray): String {
    if (sealed.size < GCM_IV_BYTES + GCM_TAG_BITS / 8) throw AEADBadTagException()
    val cipher = Cipher.getInstance(GCM_TRANSFORMATION)
    cipher.init(
        Cipher.DECRYPT_MODE,
        secretKey,
        GCMParameterSpec(GCM_TAG_BITS, sealed, 0, GCM_IV_BYTES),
    )
    cipher.updateAAD(key.toByteArray(Charsets.UTF_8))
    return String(cipher.doFinal(sealed, GCM_IV_BYTES, sealed.size - GCM_IV_BYTES), Charsets.UTF_8)
}
