// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.screens.UpdateInfo

import android.content.Context
import java.io.File
import java.net.HttpURLConnection
import java.net.URL
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.withContext

/**
 * Downloads an APK the signed feed named to the app's cache, streaming so a 30 MB release doesn't
 * sit in memory. Nothing is installed here; the controller checks [UpdateFiles.problem] first.
 *
 * A failed or cancelled download leaves no file behind. The URL is the feed's, already held to
 * https (or loopback http in a test) by semaphore-update.
 */
class UpdateDownloader(private val context: Context) {
    suspend fun download(
        update: UpdateInfo,
        userAgent: String,
        onProgress: (received: Long, total: Long) -> Unit,
    ): File = withContext(Dispatchers.IO) {
        val directory = File(context.cacheDir, "updates").apply { mkdirs() }
        val target = File(directory, "update-${update.sha256.take(16)}.apk")
        val partial = File(directory, "update-${update.sha256.take(16)}.apk.part")
        partial.delete()
        try {
            val connection = (URL(update.url).openConnection() as HttpURLConnection).apply {
                connectTimeout = 30_000
                readTimeout = 30_000
                instanceFollowRedirects = true
                setRequestProperty("User-Agent", userAgent)
            }
            try {
                val status = connection.responseCode
                if (status !in 200..299) error("The update couldn't be downloaded (HTTP $status). Try again later.")
                val total = connection.contentLengthLong.takeIf { it > 0 } ?: update.size
                val expected = update.size
                var received = 0L
                connection.inputStream.use { input ->
                    partial.outputStream().buffered().use { output ->
                        val buffer = ByteArray(if (total > 0) 1 shl 16 else 1 shl 12)
                        while (true) {
                            ensureActive()
                            val read = input.read(buffer)
                            if (read < 0) break
                            received += read
                            // The signed size is the only size that may reach the disk. A server
                            // sending more is refused before it fills the cache.
                            if (received > expected) error("The download was damaged, so it wasn't installed. Try again.")
                            output.write(buffer, 0, read)
                            onProgress(received, expected)
                        }
                    }
                }
                if (partial.length() != expected) {
                    error("The download didn't finish. Try again.")
                }
                target.delete()
                check(partial.renameTo(target)) { "The update download could not be moved into place." }
                target
            } finally {
                connection.disconnect()
            }
        } catch (failure: Throwable) {
            partial.delete()
            target.delete()
            throw failure
        }
    }
}
