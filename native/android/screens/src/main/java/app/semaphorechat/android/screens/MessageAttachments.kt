// Semaphore Chat's Android screens. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.compositionLocalOf
import app.semaphorechat.android.design.Icons
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.chat.AttachmentText
import app.semaphorechat.android.kit.chat.AudioPhase
import app.semaphorechat.android.kit.chat.AudioPlayback
import app.semaphorechat.android.kit.chat.AudioTile
import app.semaphorechat.android.kit.chat.FileTile
import app.semaphorechat.android.kit.chat.MediaTile
import app.semaphorechat.android.kit.chat.UploadTile
import androidx.compose.ui.unit.dp

/** The ids of the files being saved: their tiles say so. */
val LocalSavingFiles = compositionLocalOf { emptySet<String>() }

/** How far each long download is, when no notification can show it: its row does, with Cancel. */
val LocalDownloads = compositionLocalOf { emptyMap<String, Float>() }

/** A message's files: what was sent, then what is still on its way, each with its own actions. */
@Composable
internal fun Attachments(message: ChatMessage, actions: ChatActions, audio: AudioPlayback) {
    val media = message.attachments.filter { it.look != AttachmentLook.File }
    Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
        message.attachments.forEach { file ->
            val viewer = actions.onOpenMedia
            val open = {
                val at = media.indexOf(file)
                if (viewer != null && at >= 0) viewer(media, at) else actions.onOpenAttachment(file)
            }
            val size = fileSizeText(file.sizeBytes)
            val save = actions.onSaveAttachment?.let { save -> { save(file) } }
            val saving = file.fileId in LocalSavingFiles.current
            val progress = LocalDownloads.current[file.fileId]
            val cancel = progress?.let { { actions.onCancelDownload(file.fileId) } }
            when {
                // A sound plays in the row (the app's one player); it is not handed to another app.
                file.look == AttachmentLook.File && file.mimeType.startsWith("audio/") -> AudioTile(
                    name = file.name,
                    size = if (progress == null) size else AttachmentText.sizeAndPercent(size, progress),
                    state = if (audio.fileId == file.fileId) audio else AudioPlayback(fileId = file.fileId, phase = AudioPhase.Idle),
                    onPlayPause = { actions.onAudioPlayPause(file.fileId) },
                    onSeek = { actions.onAudioSeek(file.fileId, it) },
                    onSpeed = actions.onAudioSpeed?.let { speed -> { speed(file.fileId) } },
                    onSave = save,
                    saving = saving,
                    onCancelDownload = cancel,
                )
                file.look == AttachmentLook.File -> FileTile(file.name, size, Icons.Paperclip, open, onSave = save, saving = saving, progress = progress, onCancelDownload = cancel)
                else -> MediaTile(
                    file.fileId,
                    file.name,
                    size,
                    file.boxWidth.dp,
                    file.boxHeight.dp,
                    video = file.look == AttachmentLook.Video,
                    // The row draws the small copy when there is one; opening fetches the file.
                    thumbnail = file.thumbnail,
                    onOpen = open,
                    sizeBytes = file.sizeBytes,
                )
            }
        }
        val nonce = message.clientNonce
        message.uploads.forEach { upload ->
            UploadTile(
                upload.name,
                fileSizeText(upload.sizeBytes),
                progress = if (upload.sizeBytes > 0) upload.sentBytes.toFloat() / upload.sizeBytes else 0f,
                failed = upload.failed,
                onRetry = nonce?.let { { actions.onRetryUpload(it, upload.id) } },
                onRemove = nonce?.let { { actions.onRemoveUpload(it, upload.id) } },
                picture = nonce?.let { actions.uploadPicture(it, upload.name, upload.sizeBytes) },
            )
        }
    }
}
