// Semaphore Chat's Android Compose kit. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.kit.voice

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Icon
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.unit.dp
import app.semaphorechat.android.design.Icons
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.Avatar
import app.semaphorechat.android.kit.AvatarSize
import app.semaphorechat.android.kit.Kit
import app.semaphorechat.android.kit.Presence
import app.semaphorechat.android.kit.personColour
import app.semaphorechat.android.kit.tintBase

/**
 * A person in a voice room: their [Avatar] with the speaking ring while [speaking] (turn it off
 * with [ring] when a tile draws its own), and a badge for each of muted, deafened and
 * server-muted ([voiceBadges]). Says all of it to accessibility as one thing; [colourId] is the
 * id the avatar's colour comes from (the user's id).
 */
@Composable
fun SpeakingAvatar(
    name: String,
    modifier: Modifier = Modifier,
    colourId: String? = null,
    size: AvatarSize = AvatarSize.Md,
    speaking: Boolean = false,
    muted: Boolean = false,
    deafened: Boolean = false,
    serverMuted: Boolean = false,
    ring: Boolean = true,
    /** Their avatar file id ([Avatar]'s `picture`). */
    picture: String? = null,
    mutedForYou: Boolean = false,
) {
    val badges = voiceBadges(serverMuted, deafened, muted, mutedForYou)
    Box(
        modifier = modifier.clearAndSetSemantics { contentDescription = voiceDescription(name, speaking, badges) },
    ) {
        Avatar(
            name = name,
            colour = colourId?.let(::personColour),
            size = size,
            presence = if (speaking && ring) Presence.Speaking else null,
            decorative = true,
            picture = picture,
        )
        if (badges.isNotEmpty()) {
            val small = size.side < Tokens.Avatar.Lg
            val chip = if (small) 16.dp else 20.dp
            Row(
                modifier = Modifier
                    .align(Alignment.BottomEnd)
                    .offset(x = 4.dp, y = 4.dp),
                horizontalArrangement = Arrangement.spacedBy((-4).dp),
            ) {
                badges.forEach { VoiceBadgeChip(it, chip) }
            }
        }
    }
}

/**
 * One mark: an opaque chip with a cut-out in the layer under it, so it reads on any avatar. A
 * moderator's mute is danger-coloured; the others are the text colour inverted (high contrast in
 * every theme).
 */
@Composable
internal fun VoiceBadgeChip(badge: VoiceBadge, side: androidx.compose.ui.unit.Dp) {
    val palette = Kit.palette
    val (icon, fill, ink) = when (badge) {
        VoiceBadge.ServerMuted -> Triple(Icons.MicOff, palette.danger, palette.onDanger)
        VoiceBadge.Deafened -> Triple(Icons.HeadphoneOff, palette.text, palette.ground)
        VoiceBadge.Muted -> Triple(Icons.MicOff, palette.text, palette.ground)
        VoiceBadge.MutedForYou -> Triple(Icons.VolumeX, palette.textSecondary, palette.ground)
    }
    Box(
        modifier = Modifier
            .size(side)
            .clip(CircleShape)
            .background(fill)
            .border(Tokens.Border.Selected, palette.tintBase(Kit.surface), CircleShape),
        contentAlignment = Alignment.Center,
    ) {
        Icon(icon, contentDescription = null, tint = ink, modifier = Modifier.size(side - 7.dp))
    }
}
