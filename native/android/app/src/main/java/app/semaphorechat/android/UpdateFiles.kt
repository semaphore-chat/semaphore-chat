// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.screens.UpdateInfo

import java.io.File
import java.io.FileInputStream
import java.security.MessageDigest

/** The download checks: the exact size and SHA-256 the signed feed names. Pure, so the JVM tests it. */
object UpdateFiles {
    /** `file`'s SHA-256, 64 lowercase hex digits. */
    fun sha256(file: File): String {
        val digest = MessageDigest.getInstance("SHA-256")
        FileInputStream(file).use { input ->
            val buffer = ByteArray(1 shl 16)
            while (true) {
                val read = input.read(buffer)
                if (read < 0) break
                digest.update(buffer, 0, read)
            }
        }
        return digest.digest().joinToString("") { "%02x".format(it.toInt() and 0xff) }
    }

    /**
     * Why the downloaded `file` must not be installed, or null when it is exactly what the feed
     * signed. Size first: it needs no hashing, and a truncated download is the common failure.
     */
    fun problem(file: File, expected: UpdateInfo): String? {
        if (!file.isFile) return "The update download is missing."
        if (file.length() != expected.size) {
            return "The download didn't finish. Try again."
        }
        val actual = sha256(file)
        if (!actual.equals(expected.sha256, ignoreCase = true)) {
            return "The download was damaged, so it wasn't installed. Try again."
        }
        return null
    }
}
