// Semaphore Chat's Android Compose kit. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.kit.chat

import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import app.semaphorechat.android.design.Icons
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.Icon
import app.semaphorechat.android.kit.IconSize
import app.semaphorechat.android.kit.Kit
import app.semaphorechat.android.kit.collectOnMain
import app.semaphorechat.android.kit.mix
import app.semaphorechat.android.kit.standOutFill
import kotlinx.coroutines.flow.MutableStateFlow

/**
 * A picture or video as a small square in a list (the desktop's pin preview): cropped to fill,
 * with Play over a video. While it loads, or if it can't, the plain square stays.
 */
@Composable
fun AttachmentThumbnail(
    fileId: String,
    name: String,
    video: Boolean,
    thumbnail: Boolean,
    sizeBytes: Long?,
    modifier: Modifier = Modifier,
) {
    val images = LocalAttachmentImages.current
    // A video has only the server's still: without one there is nothing to fetch.
    val flow = remember(images, fileId, thumbnail, video, sizeBytes) {
        if (video && !thumbnail) MutableStateFlow(ImageLoad.Failed) else images.image(fileId, thumbnail, sizeBytes)
    }
    val load by flow.collectOnMain()
    Box(
        modifier
            .size(Tokens.Avatar.Md)
            .clip(RoundedCornerShape(Tokens.Radius.Md))
            .background(Kit.palette.standOutFill(Kit.surface))
            .semantics { contentDescription = displayName(name) },
        contentAlignment = Alignment.Center,
    ) {
        (load as? ImageLoad.Ready)?.let {
            Image(it.image, contentDescription = null, contentScale = ContentScale.Crop, modifier = Modifier.fillMaxSize())
        }
        if (video) {
            // On its own disc, so it reads over any still.
            Box(
                Modifier.size(Tokens.Icon.Md).clip(CircleShape).background(mix(Kit.palette.scrim, Kit.palette.surface, 0.7f)),
                contentAlignment = Alignment.Center,
            ) {
                Icon(Icons.Play, size = IconSize.Xs, colour = Kit.palette.text, label = AttachmentText.PLAY)
            }
        }
    }
}
