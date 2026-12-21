// Semaphore Chat's Android kit. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.kit

import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.layout.layout
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.testTag
import androidx.compose.ui.unit.Constraints
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.chat.ImageLoad
import app.semaphorechat.android.kit.chat.LocalAttachmentImages
import kotlin.math.min
import kotlin.math.roundToInt

/** The cover's test tags. */
object ProfileCoverText {
    const val BANNER_TAG = "profile-cover-banner"
}

/** The banner's shape: 3:1. */
private const val BANNER_RATIO = 3f

/**
 * The top of a person's profile (the web kit's `ProfileCover`): their banner, or their [colour]
 * when they have none (the neutral fill without one), with their `xl` avatar standing on its lower
 * edge, ringed in the colour of what the cover sits on. The banner is 3:1, never taller than a 3:1
 * banner a small dialog wide, and the picture ([bannerFileId], through [LocalAttachmentImages])
 * covers it, cropped. The caller shows the name under it: the banner names nothing, and the
 * avatar is decorative unless it carries a [presence], when it is named with it.
 */
@Composable
fun ProfileCover(
    name: String,
    modifier: Modifier = Modifier,
    colour: Color? = null,
    avatarFileId: String? = null,
    bannerFileId: String? = null,
    presence: Presence? = null,
) {
    val palette = Kit.palette
    CoverFrame(
        modifier,
        banner = { shape ->
            Box(
                shape
                    .background(colour ?: palette.fill)
                    // The banner names nothing; its tag is all the tests see.
                    .clearAndSetSemantics { testTag = ProfileCoverText.BANNER_TAG },
            ) {
                bannerPicture(bannerFileId)?.let { picture ->
                    Image(picture, contentDescription = null, modifier = Modifier.fillMaxSize(), contentScale = ContentScale.Crop)
                }
            }
        },
        avatar = {
            Avatar(
                name,
                colour = colour,
                size = AvatarSize.Xl,
                presence = presence,
                decorative = presence == null,
                picture = avatarFileId,
            )
        },
    )
}

/**
 * [ProfileCover] while the profile loads: the same banner and ringed avatar, as skeletons, so
 * nothing moves when it arrives.
 */
@Composable
fun ProfileCoverSkeleton(modifier: Modifier = Modifier) {
    CoverFrame(
        modifier,
        banner = { shape ->
            BoxWithConstraints(shape) { Skeleton(SkeletonShape.Rect(maxHeight)) }
        },
        avatar = { Skeleton(SkeletonShape.Circle(AvatarSize.Xl)) },
    )
}

/**
 * The cover's frame: the 3:1 banner (never taller than one a small dialog wide), given its sized
 * and clipped modifier, and the avatar standing on its lower edge in a ring of the surface. The
 * ring is drawn, not clipped, so the avatar's presence dot stays whole.
 */
@Composable
private fun CoverFrame(
    modifier: Modifier,
    banner: @Composable (Modifier) -> Unit,
    avatar: @Composable () -> Unit,
) {
    val ring = Tokens.Space.Xs
    Box(modifier.fillMaxWidth()) {
        // The avatar hangs below the banner by half of it and its ring: room for it under the banner.
        banner(
            Modifier
                .padding(bottom = Tokens.Avatar.Xl / 2 + ring)
                .fillMaxWidth()
                .bannerHeight()
                .clip(RoundedCornerShape(Tokens.Radius.Card)),
        )
        Box(
            Modifier
                .align(Alignment.BottomStart)
                .padding(start = Tokens.Space.Lg)
                .background(Kit.palette.tintBase(Kit.surface), CircleShape)
                .padding(ring),
        ) {
            avatar()
        }
    }
}

/**
 * As wide as offered and 3:1, up to the height of a banner a small dialog wide. Not `heightIn` with
 * `aspectRatio`: where both can't hold, `aspectRatio` drops the limit and the banner covers what is
 * around it.
 */
private fun Modifier.bannerHeight(): Modifier = layout { measurable, constraints ->
    val width = constraints.maxWidth
    val height = min((width / BANNER_RATIO).roundToInt(), (Tokens.Layout.DialogSm / BANNER_RATIO).roundToPx())
    val placeable = measurable.measure(Constraints.fixed(width, height))
    layout(width, height) { placeable.place(0, 0) }
}

@Composable
private fun bannerPicture(fileId: String?): ImageBitmap? {
    if (fileId == null) return null
    val images = LocalAttachmentImages.current
    val flow = remember(images, fileId) { images.image(fileId, thumbnail = false, sizeBytes = null) }
    return (flow.collectOnMain().value as? ImageLoad.Ready)?.image
}
