// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.graphics.BitmapFactory
import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.platform.LocalContext
import androidx.lifecycle.Lifecycle
import app.semaphorechat.android.kit.UiDispatcher
import app.semaphorechat.android.kit.chat.LocalAttachmentImages
import app.semaphorechat.android.kit.collectOnMain
import app.semaphorechat.android.screens.CustomEmojiActions
import app.semaphorechat.android.screens.CustomEmojiScreen
import app.semaphorechat.android.screens.EmojiRules
import app.semaphorechat.android.screens.SoundRules
import app.semaphorechat.android.screens.SoundboardActions
import app.semaphorechat.android.screens.SoundboardScreen
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** The side a picked emoji is drawn at in its sheet, at most. */
private const val EMOJI_PREVIEW_SIDE = 128

/** A picked emoji image, decoded small for its sheet (an animated one's first frame); null when it can't be. */
fun decodeEmojiPicture(bytes: ByteArray): ImageBitmap? {
    val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
    BitmapFactory.decodeByteArray(bytes, 0, bytes.size, bounds)
    if (bounds.outWidth <= 0 || bounds.outHeight <= 0) return null
    if (!imageDecodable(bytes.size, bounds.outWidth, bounds.outHeight, bounds.outMimeType)) return null
    val options = BitmapFactory.Options().apply { inSampleSize = sampleSize(bounds.outWidth, bounds.outHeight, EMOJI_PREVIEW_SIDE) }
    return BitmapFactory.decodeByteArray(bytes, 0, bytes.size, options)?.asImageBitmap()
}

/** The picker's types for a sound: what the server takes, and the names Android gives an M4A or an Opus file. */
private val SOUND_PICKER_TYPES = (SoundRules.TYPES + listOf("audio/mp3", "audio/mp4", "audio/x-m4a", "audio/opus", "application/ogg")).toTypedArray()

/**
 * Settings > Custom emoji, over its store (which lives while the page is on the stack): Upload
 * emoji opens the system's photo picker (no storage permission, one content URI).
 */
@Composable
fun CustomEmojiHost(model: AppModel, communityId: String, onRetry: () -> Unit, onBack: () -> Unit) {
    val store = remember(communityId) { model.store.customEmoji(communityId) }
    val page by store.model.collectOnMain()
    val context = LocalContext.current
    val ui = rememberCoroutineScope()
    val pick = rememberLauncherForActivityResult(ActivityResultContracts.PickVisualMedia()) { uri: Uri? ->
        if (uri != null) {
            ui.launch(UiDispatcher) {
                // Read under the server's limit: a file bigger than its size said reads as too large.
                val file = withContext(Dispatchers.IO) { runCatching { pickedFile(context.contentResolver, uri, EmojiRules.MAX_BYTES) }.getOrNull() }
                if (file != null) store.pick(file) else store.pickFailed()
            }
        }
    }
    val actions = remember(store) {
        CustomEmojiActions(
            onUpload = { pick.launch(PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageOnly)) },
            onName = store::setName,
            onSubmit = store::submit,
            onCancelAdd = store::cancelAdd,
            onAskDelete = store::askDelete,
            onConfirmDelete = store::confirmDelete,
            onCancelDelete = store::cancelDelete,
            // Core retries what failed; the refresh after it reads the list again.
            onRetry = onRetry,
        )
    }
    // The emoji's pictures through the session's image cache, as the chat draws them.
    val images = remember { SemaphoreHost.current()?.images }
    if (images != null) {
        CompositionLocalProvider(LocalAttachmentImages provides images) { CustomEmojiScreen(page, actions, onBack) }
    } else {
        CustomEmojiScreen(page, actions, onBack)
    }
}

/**
 * Settings > Soundboard, over its store: Add sound opens the system's file picker for audio. A
 * preview plays only on a tap, and stops when the app goes to the background or the page closes.
 */
@Composable
fun SoundboardHost(model: AppModel, communityId: String, onRetry: () -> Unit, onBack: () -> Unit) {
    val store = remember(communityId) { model.store.soundboardAdmin(communityId) }
    val page by store.model.collectOnMain()
    val context = LocalContext.current
    val ui = rememberCoroutineScope()
    val lifecycle = androidx.lifecycle.compose.LocalLifecycleOwner.current.lifecycle
    val started = lifecycle.currentStateFlow.collectOnMain().value.isAtLeast(Lifecycle.State.STARTED)
    LaunchedEffect(started) { if (!started) store.stopPreview() }
    val pick = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri: Uri? ->
        if (uri != null) {
            ui.launch(UiDispatcher) {
                val file = withContext(Dispatchers.IO) { runCatching { pickedFile(context.contentResolver, uri, SoundRules.MAX_BYTES) }.getOrNull() }
                if (file != null) store.pick(file) else store.pickFailed()
            }
        }
    }
    val actions = remember(store) {
        SoundboardActions(
            onAdd = {
                store.stopPreview()
                pick.launch(SOUND_PICKER_TYPES)
            },
            onName = store::setName,
            onEmoji = store::setEmoji,
            onSubmit = store::submit,
            onCancelAdd = store::cancelAdd,
            onPreview = store::preview,
            onAskDelete = store::askDelete,
            onConfirmDelete = store::confirmDelete,
            onCancelDelete = store::cancelDelete,
            onRetry = onRetry,
        )
    }
    SoundboardScreen(page, actions, onBack)
}
