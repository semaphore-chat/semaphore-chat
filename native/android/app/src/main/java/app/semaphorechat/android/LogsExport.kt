// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.content.ClipData
import android.content.Context
import android.content.Intent
import androidx.core.content.FileProvider
import java.io.File

/** The cache folder log exports are written to; only it is served to other apps, read-only. */
const val LOGS_EXPORT_DIR = "logs-export"

/**
 * Where the next export goes: `<cacheDir>/logs-export/<fileName>`, with every earlier entry in
 * that folder deleted first. The folder and the provider path are ours alone.
 */
fun prepareExportFile(cacheDir: File, fileName: String): File {
    val dir = File(cacheDir, LOGS_EXPORT_DIR)
    if (dir.exists()) dir.listFiles()?.forEach { it.deleteRecursively() }
    dir.mkdirs()
    return File(dir, fileName)
}

/** The `about.txt` inside an exported zip: the build, the device and the logging state. */
fun logsAboutText(
    versionName: String,
    release: String,
    sdkInt: Int,
    deviceModel: String,
    level: String,
    debugLogging: Boolean,
): String = buildString {
    appendLine("Semaphore Chat $versionName")
    appendLine("Android $release (SDK $sdkInt)")
    appendLine("Device: $deviceModel")
    appendLine("Log level: $level")
    appendLine("Debug logging: ${if (debugLogging) "on" else "off"}")
}

/**
 * Hands [file] to the Android share sheet as an `application/zip`, read-only through the app's
 * FileProvider. False when no share target can start.
 */
fun shareLogs(context: Context, file: File): Boolean = try {
    val uri = FileProvider.getUriForFile(context, fileAuthority(context), file)
    val send = Intent(Intent.ACTION_SEND)
        .setType("application/zip")
        .putExtra(Intent.EXTRA_STREAM, uri)
        .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
    send.clipData = ClipData.newUri(context.contentResolver, "logs", uri)
    context.startActivity(Intent.createChooser(send, null).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
    true
} catch (_: RuntimeException) {
    false
}
