// Semaphore Chat's Android Compose kit. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.kit.voice

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.disabled
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.unit.dp
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.Kit
import app.semaphorechat.android.kit.Spinner
import app.semaphorechat.android.kit.SpinnerSize
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.TextTone
import app.semaphorechat.android.kit.TextVariant
import app.semaphorechat.android.kit.focusRing
import app.semaphorechat.android.kit.pressedColour

/** Where a soundboard sound is: at rest, starting (the press is on its way), or playing. */
enum class SoundTileState { Idle, Starting, Playing }

/** What a sound with no emoji shows, as on the web and desktop. */
const val DEFAULT_SOUND_EMOJI = "🔊"

/**
 * One soundboard sound in a grid (desktop's `sound_tile`, the web's soundboard button): its emoji
 * over its name, 64 dp tall, a hairline border that turns accent while it plays. A press plays it,
 * or stops it while it plays. The whole tile is the touch target.
 */
@Composable
fun SoundTile(
    name: String,
    emoji: String?,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    state: SoundTileState = SoundTileState.Idle,
    enabled: Boolean = true,
) {
    val palette = Kit.palette
    val interaction = remember { MutableInteractionSource() }
    val shape = RoundedCornerShape(Tokens.Radius.Sm)
    val active = state != SoundTileState.Idle
    val fill = pressedColour(interaction, palette.ground, Tokens.State.Pressed)
    val label = if (state == SoundTileState.Playing) "Stop $name" else "Play $name"
    Box(
        modifier = modifier
            .fillMaxWidth()
            .height(64.dp)
            .alpha(if (enabled) 1f else Tokens.State.Disabled)
            .focusRing(interaction, shape)
            .clip(shape)
            .background(fill)
            .border(if (active) Tokens.Border.Selected else Tokens.Border.Hairline, if (active) palette.accent else palette.hairline, shape)
            // A node of its own inside a sheet or a grid that merges its children: one button each.
            .semantics(mergeDescendants = true) {}
            .clearAndSetSemantics {
                contentDescription = label
                role = Role.Button
                stateDescription = when (state) {
                    SoundTileState.Idle -> "Not playing"
                    SoundTileState.Starting -> "Starting"
                    SoundTileState.Playing -> "Playing"
                }
                onClick {
                    if (enabled) {
                        onClick()
                        true
                    } else {
                        false
                    }
                }
                if (!enabled) disabled()
            }
            .clickable(interaction, indication = null, enabled = enabled, role = Role.Button, onClick = onClick)
            .padding(horizontal = Tokens.Space.Xs),
        contentAlignment = Alignment.Center,
    ) {
        Column(
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(Tokens.Space.TwoXs),
        ) {
            if (state == SoundTileState.Starting) {
                Spinner(size = SpinnerSize.Sm)
            } else {
                Text(emoji?.takeIf { it.isNotBlank() } ?: DEFAULT_SOUND_EMOJI, variant = TextVariant.Title)
            }
            Text(name, variant = TextVariant.Small, tone = if (active) TextTone.Default else TextTone.Secondary, truncate = true)
        }
    }
}
