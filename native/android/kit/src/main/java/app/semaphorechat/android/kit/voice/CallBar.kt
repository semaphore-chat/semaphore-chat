// Semaphore Chat's Android Compose kit. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.kit.voice

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.text.style.TextOverflow
import app.semaphorechat.android.kit.kitTextStyle
import app.semaphorechat.android.kit.layout.LocalWidthRange
import app.semaphorechat.android.kit.layout.WidthRange
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.material3.LocalContentColor
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import app.semaphorechat.android.design.Icons
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.Icon
import app.semaphorechat.android.kit.IconButton
import app.semaphorechat.android.kit.IconButtonVariant
import app.semaphorechat.android.kit.IconSize
import app.semaphorechat.android.kit.Kit
import app.semaphorechat.android.kit.KitSurface
import app.semaphorechat.android.kit.Spinner
import app.semaphorechat.android.kit.SpinnerSize
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.TextTone
import app.semaphorechat.android.kit.TextVariant
import app.semaphorechat.android.kit.LocalKitSurface
import app.semaphorechat.android.kit.focusRing
import app.semaphorechat.android.kit.pressedColour
import app.semaphorechat.android.kit.standOutFill

/**
 * The call bar's control names, shared with the tests.
 */
object CallBarText {
    const val MUTE = "Mute"
    const val UNMUTE = "Unmute"
    const val DEAFEN = "Deafen"
    const val UNDEAFEN = "Undeafen"
    const val LEAVE = "Leave call"
    const val ON_HOLD = "On hold"
    const val RESUME = "Resume"
}

/**
 * The strip shown while you are in a call and looking at something else: the room's name, the
 * call's [status] ("Connecting…", "Reconnecting voice (3)…", or what the caller says when it is
 * fine), and mute, deafen and leave. [busy] puts a spinner where the call's icon is (connecting
 * or reconnecting). [onOpen] makes the left side open the call. A poor or lost [quality] shows
 * its bars in the call icon's place. [onHold] (a DM call the phone put on hold) makes the status
 * "On hold" and puts Resume ([onResume]) where the mic button is; deafen and Leave stay.
 */
@Composable
fun CallBar(
    roomName: String,
    status: String,
    muted: Boolean,
    deafened: Boolean,
    onMute: () -> Unit,
    onDeafen: () -> Unit,
    onLeave: () -> Unit,
    modifier: Modifier = Modifier,
    busy: Boolean = false,
    onOpen: (() -> Unit)? = null,
    /** Your connection: the strip shows the bars only when it is in trouble. */
    quality: CallQuality = CallQuality.Unknown,
    /**
     * The mic button is the talk button, which opens the mic only while held. Null where a tap is
     * what it does: on voice activity, and under push to talk while the mic can't be held.
     */
    onPushToTalk: ((Boolean) -> Unit)? = null,
    pushToTalkHeld: Boolean = false,
    /** The mic button's name, as the caller has it; by [muted] or "Hold to talk" without one. */
    micLabel: String? = null,
    micEnabled: Boolean = true,
    /** What a tap on the mic says, shown where the status is until this changes. */
    micSays: String? = null,
    /** Your camera is published: the strip offers the flip. */
    cameraOn: Boolean = false,
    onFlipCamera: (() -> Unit)? = null,
    onHold: Boolean = false,
    onResume: () -> Unit,
) {
    var said by remember(micSays) { mutableStateOf<String?>(null) }
    val palette = Kit.palette
    val shape = RoundedCornerShape(Tokens.Radius.Card)
    val fill = palette.standOutFill(Kit.surface)
    Row(
        modifier = modifier
            .fillMaxWidth()
            .clip(shape)
            .background(fill)
            .padding(horizontal = Tokens.Space.Sm),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Xs),
    ) {
        val open = if (onOpen != null) {
            val interaction = remember { MutableInteractionSource() }
            // As a list row: the pressed fill, then the focus ring inside the bar's clip.
            val pressed = pressedColour(interaction, fill, Tokens.State.Pressed)
            Modifier
                .clickable(interaction, indication = null, role = Role.Button, onClick = onOpen)
                .focusRing(interaction, shape, offset = -Tokens.Border.Focus)
                .clip(shape)
                .background(pressed)
        } else {
            Modifier
        }
        Row(
            modifier = Modifier
                .weight(1f)
                .heightIn(min = Kit.density.hitArea)
                .then(open)
                .padding(start = Tokens.Space.Xs),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Md),
        ) {
            if (busy) {
                Spinner(size = SpinnerSize.Sm)
            } else if (quality.isTrouble()) {
                // A poor or lost connection takes the call icon's place: the status keeps its room.
                Box(Modifier.size(IconSize.Lg.side), contentAlignment = Alignment.Center) { QualityBars(quality) }
            } else {
                Icon(Icons.Volume2, size = IconSize.Lg, colour = palette.positive)
            }
            Column(Modifier.weight(1f)) {
                Text(roomName, variant = TextVariant.BodyStrong, truncate = true)
                Box(Modifier.semantics { liveRegion = LiveRegionMode.Polite }) {
                    val line = if (onHold) CallBarText.ON_HOLD else said ?: status
                    if (LocalWidthRange.current == WidthRange.Phone) {
                        // A long name is cut short; how the call is doing still wraps in full.
                        Text(line, variant = TextVariant.Meta, tone = TextTone.Secondary, truncate = line.startsWith(LIVE_PREFIX))
                    } else {
                        CallStatusLine(line)
                    }
                }
            }
        }
        CompositionLocalProvider(
            LocalKitSurface provides if (Kit.surface == KitSurface.Fill) KitSurface.Surface else KitSurface.Fill,
            LocalContentColor provides palette.text) {
            if (onHold) {
                IconButton(icon = Icons.Play, label = CallBarText.RESUME, onClick = onResume)
            } else if (onPushToTalk != null) {
                IconButton(
                    icon = Icons.Mic,
                    label = micLabel ?: PUSH_TO_TALK_BUTTON,
                    onClick = {},
                    onHold = onPushToTalk,
                    held = pushToTalkHeld,
                    selected = pushToTalkHeld,
                )
            } else {
                IconButton(
                    icon = if (muted || !micEnabled) Icons.MicOff else Icons.Mic,
                    label = micLabel ?: if (muted) CallBarText.UNMUTE else CallBarText.MUTE,
                    onClick = {
                        said = micSays
                        onMute()
                    },
                    selected = muted,
                    enabled = micEnabled,
                )
            }
            if (cameraOn && onFlipCamera != null) {
                IconButton(Icons.SwitchCamera, label = SWITCH_CAMERA, onClick = onFlipCamera)
            }
            IconButton(
                icon = if (deafened) Icons.HeadphoneOff else Icons.Headphones,
                label = if (deafened) CallBarText.UNDEAFEN else CallBarText.DEAFEN,
                onClick = onDeafen,
                selected = deafened,
            )
            IconButton(Icons.PhoneOff, label = CallBarText.LEAVE, onClick = onLeave, variant = IconButtonVariant.Danger)
        }
    }
}

/**
 * The status in the call slot under the list (Compact and Wide), where the bar is narrow: one
 * line, ending in an ellipsis if it must. A status of "Connected · 5 here" leaves out the part
 * after the dot when the whole does not fit.
 */
@Composable
private fun CallStatusLine(status: String) {
    var overflowed by remember(status) { mutableStateOf(false) }
    val shown = if (overflowed) status.substringBefore(STATUS_SEPARATOR) else status
    BasicText(
        shown,
        style = kitTextStyle(TextVariant.Meta).copy(color = Kit.palette.textSecondary),
        maxLines = 1,
        overflow = TextOverflow.Ellipsis,
        onTextLayout = { layout -> if (layout.hasVisualOverflow && STATUS_SEPARATOR in status) overflowed = true },
    )
}

private const val STATUS_SEPARATOR = " · "
