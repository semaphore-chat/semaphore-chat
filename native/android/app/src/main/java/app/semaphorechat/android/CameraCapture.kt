// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import uniffi.semaphore.SemaphoreCoreInterface
import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.provider.MediaStore
import android.widget.Toast
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import androidx.core.content.FileProvider
import java.io.File
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale
import java.util.UUID

/** Photo or video, from the attach sheet (#1178). */
enum class CaptureKind(val action: String, val extension: String, val mimeType: String, val prefix: String) {
    Photo(MediaStore.ACTION_IMAGE_CAPTURE, "jpg", "image/jpeg", "IMG"),
    Video(MediaStore.ACTION_VIDEO_CAPTURE, "mp4", "video/mp4", "VID"),
}

/** Where the camera app writes: the app's cache, served to it (write) through the FileProvider only. */
fun captureDir(context: Context): File = File(context.cacheDir, "capture")

/** A capture left over a day: an earlier process's, whose result never came back. */
const val CAPTURE_MAX_AGE_MS = 24L * 60 * 60 * 1000

/** The name a capture is sent with: `IMG_20261212_143005.jpg`, as a phone's camera names it. */
fun captureName(kind: CaptureKind, atMs: Long, locale: Locale = Locale.ROOT): String =
    "${kind.prefix}_${SimpleDateFormat("yyyyMMdd_HHmmss", locale).format(Date(atMs))}.${kind.extension}"

/**
 * What happens to a capture's result: the file, written and not empty, goes to the tray as a file
 * the composer deletes once sent or removed; anything else (cancelled, failed, empty) is deleted
 * and nothing is attached. Null: nothing to attach.
 */
fun capturedFile(success: Boolean, file: File, kind: CaptureKind, atMs: Long): SharedFile? {
    if (!success || !file.isFile || file.length() <= 0L) {
        file.delete()
        return null
    }
    return SharedFile(captureName(kind, atMs), kind.mimeType, file)
}

/** The most a recorded video may be now: the server's limit and its cap for videos. */
fun captureLimit(core: SemaphoreCoreInterface): Long = typeLimitNow(core, CaptureKind.Video.mimeType, uploadLimitNow(core))

/** The video contract, with the most the file may be (`EXTRA_SIZE_LIMIT`), so the camera app stops there. */
class CaptureVideoCapped(private val limitBytes: () -> Long) : ActivityResultContracts.CaptureVideo() {
    override fun createIntent(context: Context, input: Uri): Intent =
        super.createIntent(context, input).putExtra(MediaStore.EXTRA_SIZE_LIMIT, limitBytes())
}

/** The attach sheet's camera rows: null each when the phone has no camera app for it. */
class CameraActions(val takePhoto: (() -> Unit)?, val recordVideo: (() -> Unit)?)

/**
 * Take a photo or record a video with the phone's camera app, for [onCaptured]. The app declares
 * `CAMERA` (for calls), so Android refuses the capture intents until it is granted: it is asked
 * for first, as the call's camera button asks, and a permanent refusal opens the app's settings.
 * The capture is tied to [conversation] (a stable key): kept across the activity being recreated
 * (rememberSaveable), its result lands in that conversation and never in another one. After a
 * process death the app's screens start over and the capture is dropped: [ShareStore.get]
 * deletes it.
 */
@Composable
fun rememberCamera(conversation: String, readLimit: () -> Long, onCaptured: (SharedFile) -> Unit): CameraActions {
    val context = LocalContext.current
    // What is being captured, as "<kind>|<path>|<started>|<conversation>": saved, the camera app may outlive us.
    var pending by rememberSaveable { mutableStateOf<String?>(null) }
    val available = remember(context) {
        CaptureKind.entries.associateWith { kind ->
            runCatching { Intent(kind.action).resolveActivity(context.packageManager) != null }.getOrDefault(false)
        }
    }
    fun finish(success: Boolean) {
        val saved = parsePending(pending) ?: return
        pending = null
        landCapture(saved, success, conversation)?.let(onCaptured)
            ?: AppLog.i(TAG, "capture not attached: ${if (saved.conversation != conversation) "another conversation" else if (success) "empty" else "cancelled"}")
    }
    val photo = rememberLauncherForActivityResult(ActivityResultContracts.TakePicture()) { finish(it) }
    val video = rememberLauncherForActivityResult(CaptureVideoCapped(readLimit)) { finish(it) }
    var askingFor by rememberSaveable { mutableStateOf<CaptureKind?>(null) }
    fun launch(kind: CaptureKind) {
        val dir = captureDir(context)
        dir.mkdirs()
        ShareCopier.sweepOlderThan(dir, CAPTURE_MAX_AGE_MS)
        val file = File(dir, "${UUID.randomUUID()}.${kind.extension}")
        val uri = FileProvider.getUriForFile(context, fileAuthority(context), file)
        pending = PendingCapture(kind, file, System.currentTimeMillis(), conversation).saved()
        try {
            when (kind) {
                CaptureKind.Photo -> photo.launch(uri)
                CaptureKind.Video -> video.launch(uri)
            }
        } catch (_: ActivityNotFoundException) {
            pending = null
            file.delete()
            Toast.makeText(context, "No camera app on this phone", Toast.LENGTH_SHORT).show()
        }
    }
    val permission = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        val rationale = context.findActivity()?.shouldShowRequestPermissionRationale(VOICE_CAMERA) == true
        AppLog.d(TAG, "permission $VOICE_CAMERA granted=$granted")
        CameraPermissionPrefs.update(context) { cameraDenialOnAnswer(it, granted, rationale) }
        val kind = askingFor
        askingFor = null
        if (granted && kind != null) {
            launch(kind)
        } else if (!granted) {
            Toast.makeText(context, CAMERA_DENIED, Toast.LENGTH_SHORT).show()
        }
    }
    fun press(kind: CaptureKind) {
        val state = context.cameraPermissionState()
        when {
            state.granted -> launch(kind)
            state.permanentlyDenied -> {
                Toast.makeText(context, CAMERA_DENIED, Toast.LENGTH_SHORT).show()
                openAppSettings(context)
            }
            else -> {
                askingFor = kind
                CameraPermissionPrefs.update(context) { cameraDenialOnRequest(it, context.cameraGranted()) }
                permission.launch(VOICE_CAMERA)
            }
        }
    }
    return CameraActions(
        takePhoto = if (available[CaptureKind.Photo] == true) ({ press(CaptureKind.Photo) }) else null,
        recordVideo = if (available[CaptureKind.Video] == true) ({ press(CaptureKind.Video) }) else null,
    )
}

/** A capture under way: its kind, its file (only ever under the capture folder), when it began and the conversation it is for. */
internal data class PendingCapture(val kind: CaptureKind, val file: File, val startedMs: Long, val conversation: String) {
    fun saved(): String = "${kind.name}|${file.absolutePath}|$startedMs|$conversation"
}

/**
 * A capture's result in [here], the conversation now showing: the file when it was taken for
 * [here] and written; otherwise it is deleted and nothing is attached (never to another conversation).
 */
internal fun landCapture(saved: PendingCapture, success: Boolean, here: String): SharedFile? =
    capturedFile(success && saved.conversation == here, saved.file, saved.kind, saved.startedMs)

/** The saved capture, or null when [saved] is none or malformed. The conversation is last: it may hold a `|`. */
internal fun parsePending(saved: String?): PendingCapture? {
    val parts = saved?.split('|', limit = 4)?.takeIf { it.size == 4 } ?: return null
    val kind = CaptureKind.entries.firstOrNull { it.name == parts[0] } ?: return null
    val started = parts[2].toLongOrNull() ?: return null
    return PendingCapture(kind, File(parts[1]), started, parts[3])
}

private const val TAG = "SemaphoreCamera"
const val CAMERA_DENIED = "Allow the camera in Settings to take photos and videos"
