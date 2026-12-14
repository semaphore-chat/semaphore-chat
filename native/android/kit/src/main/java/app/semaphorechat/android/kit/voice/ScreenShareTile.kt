// Semaphore Chat's Android Compose kit. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.kit.voice

import androidx.compose.foundation.background
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Icon
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.key
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.onLongClick
import androidx.compose.ui.semantics.role
import androidx.compose.ui.viewinterop.AndroidView
import app.semaphorechat.android.design.Icons
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.Button
import app.semaphorechat.android.kit.ButtonSize
import app.semaphorechat.android.kit.ButtonVariant
import app.semaphorechat.android.kit.IconButton
import app.semaphorechat.android.kit.IconButtonVariant
import app.semaphorechat.android.kit.Kit
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.TextTone
import app.semaphorechat.android.kit.TextVariant
import app.semaphorechat.android.kit.focusRing
import app.semaphorechat.android.kit.standOutFill
import io.livekit.android.renderer.TextureViewRenderer
import livekit.org.webrtc.RendererCommon

/** What accessibility hears for a share tile, and the hint a press of it gives. */
fun VoiceParticipant.screenDescription(): String = if (self) "You're sharing your screen" else screenName()

/** Said for the press of a share tile: it opens the share large, or goes back to every tile. */
fun shareTileAction(focused: Boolean): String = if (focused) "Back to all tiles" else "View large"

/**
 * One screen share as a tile (the web's screen-share `MediaTile`): the whole screen, letterboxed
 * rather than cropped, with "Sam's screen" on a strip along the bottom. Before the first frame,
 * and for your own share (a preview of your screen would only mirror itself), a placeholder says
 * whose screen it is, and someone else's share not watched yet ([VoiceParticipant.screenWatched])
 * says Watch stream, a press of which is [onClick]. [onClick] opens it large, or back; null for a tile that does not, and
 * [clickLabel] is what TalkBack says a press does. A long press calls [onLongClick] (the sharer's
 * options, [TILE_OPTIONS_ACTION]), as Discord has it. [showName] off hides the strip along the
 * bottom (a fullscreen view says the name in its own overlay); [showActionIcon] off hides the
 * corner icon when a real button sits there instead.
 */
@OptIn(ExperimentalFoundationApi::class)
@Composable
fun ScreenShareTile(
    person: VoiceParticipant,
    modifier: Modifier = Modifier,
    focused: Boolean = false,
    compact: Boolean = false,
    showName: Boolean = true,
    showActionIcon: Boolean = true,
    clickLabel: String = shareTileAction(focused),
    onClick: (() -> Unit)? = null,
    onLongClick: (() -> Unit)? = null,
) {
    val palette = Kit.palette
    val shape = RoundedCornerShape(Tokens.Radius.Card)
    val context = LocalContext.current
    val interaction = remember { MutableInteractionSource() }
    // The store hands in frames only for a share we watch: before that the tile offers Watch stream.
    val video = person.screenVideo.takeIf { !person.self }
    // The large and fullscreen views watch what they show: only the grid offers Watch stream.
    val offersWatch = person.offersScreenWatch() && onClick != null && !focused
    val description = person.screenDescription()
    Box(
        modifier = modifier
            .clip(shape)
            .background(palette.standOutFill(Kit.surface))
            .then(
                if (onClick != null || onLongClick != null) {
                    Modifier
                        .focusRing(interaction, shape)
                        .combinedClickable(
                            interaction,
                            indication = null,
                            role = Role.Button,
                            onLongClick = onLongClick,
                            onClick = onClick ?: {},
                        )
                } else {
                    Modifier
                },
            )
            .clearAndSetSemantics {
                contentDescription = description
                if (onClick != null) {
                    role = Role.Button
                    onClick(label = clickLabel) { onClick(); true }
                }
                if (onLongClick != null) onLongClick(label = TILE_OPTIONS_ACTION) { onLongClick(); true }
            },
    ) {
        // Visible until the first frame arrives (and in a story with no track), and for your own
        // share, full strength there: its strip says you are sharing.
        Column(
            modifier = Modifier.align(Alignment.Center).padding(Tokens.Space.Sm),
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs),
        ) {
            // A small tile has room for the eye alone.
            if (!(offersWatch && compact)) {
                Icon(
                    Icons.ScreenShare,
                    contentDescription = null,
                    tint = palette.text,
                    modifier = Modifier.size(Tokens.Icon.Xl).alpha(if (person.self) 1f else Tokens.State.Disabled),
                )
            }
            if (offersWatch && onClick != null) {
                // The tile's press does the same; TalkBack hears it as the tile's action.
                if (compact) {
                    IconButton(
                        icon = Icons.Eye,
                        label = WatchText.watchScreen(person.name),
                        onClick = onClick,
                        variant = IconButtonVariant.Primary,
                        size = ButtonSize.Sm,
                    )
                } else {
                    Button(
                        WatchText.WATCH_STREAM,
                        onClick = onClick,
                        variant = ButtonVariant.Primary,
                        size = ButtonSize.Sm,
                        startIcon = Icons.Eye,
                    )
                }
            }
        }
        if (video != null) {
            // Keyed by the track, as VideoTile is: a new track gets a new renderer.
            key(video) {
                val renderer = remember { TextureViewRenderer(context) }
                DisposableEffect(renderer) {
                    video.attach(renderer)
                    onDispose { video.detach(renderer) }
                }
                AndroidView(
                    factory = { renderer },
                    modifier = Modifier.fillMaxSize(),
                    // A screen is letterboxed, never cropped.
                    update = { it.setScalingType(RendererCommon.ScalingType.SCALE_ASPECT_FIT) },
                )
            }
        }
        if (onClick != null && !compact && showActionIcon && !offersWatch) {
            Box(
                modifier = Modifier
                    .align(Alignment.TopEnd)
                    .padding(Tokens.Space.Xs)
                    .clip(CircleShape)
                    .background(palette.standOutFill(Kit.surface))
                    .padding(Tokens.Space.Xs),
            ) {
                Icon(
                    if (focused) Icons.LayoutGrid else Icons.Maximize,
                    contentDescription = null,
                    tint = palette.text,
                    modifier = Modifier.size(Tokens.Icon.Sm),
                )
            }
        }
        if (showName) {
            Box(
                modifier = Modifier
                    .align(Alignment.BottomStart)
                    .fillMaxWidth()
                    .background(palette.standOutFill(Kit.surface))
                    .padding(horizontal = Tokens.Space.Sm, vertical = Tokens.Space.Xs),
            ) {
                Text(
                    person.screenName(),
                    variant = if (compact) TextVariant.Small else TextVariant.Meta,
                    tone = TextTone.Default,
                    truncate = true,
                )
            }
        }
    }
}
