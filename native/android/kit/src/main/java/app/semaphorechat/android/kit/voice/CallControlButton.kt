// Semaphore Chat's Android Compose kit. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.kit.voice

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.waitForUpOrCancellation
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Icon
import androidx.compose.material3.minimumInteractiveComponentSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.disabled
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.unit.dp
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.Kit
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.TextTone
import app.semaphorechat.android.kit.TextVariant
import app.semaphorechat.android.kit.focusRing
import app.semaphorechat.android.kit.pressedColour
import app.semaphorechat.android.kit.standOutFill

/** How a call control looks: at rest, switched on (muted, deafened), or ending the call. */
enum class CallControlStyle { Normal, Active, Danger }

/**
 * A round call control with a caption under it: a toggle (mute, deafen) or an action (output,
 * leave). [label] is the accessible name; [stateDescription] says what a toggle is now ("On",
 * "Muted"); [caption] is what shows under the button (the label by default). The whole column is
 * the touch target, at least 48 dp.
 */
@Composable
fun CallControlButton(
    icon: ImageVector,
    label: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    style: CallControlStyle = CallControlStyle.Normal,
    caption: String = label,
    stateDescription: String? = null,
    enabled: Boolean = true,
    /** Off for a control that is final, not unavailable (a moderator's mute): it keeps its look. */
    dimWhenDisabled: Boolean = true,
    /** Whether the control is held now, for a press-and-hold control (push to talk). */
    held: Boolean = false,
    /**
     * Press-and-hold instead of a click: [onHold] gets true on a press and false on the release,
     * a pointer cancel, or the button leaving the screen. TalkBack's click toggles it.
     */
    onHold: ((Boolean) -> Unit)? = null,
) {
    val palette = Kit.palette
    val interaction = remember { MutableInteractionSource() }
    val (fill, ink) = when (style) {
        CallControlStyle.Normal -> palette.standOutFill(Kit.surface) to palette.text
        CallControlStyle.Active -> palette.text to palette.ground
        CallControlStyle.Danger -> palette.danger to palette.onDanger
    }
    val background = pressedColour(
        interaction,
        fill,
        if (style == CallControlStyle.Normal) Tokens.State.Pressed else Tokens.State.PressedOnFill,
    )
    val latestHold = rememberUpdatedState(onHold)
    if (onHold != null) {
        // The bar leaving the screen is a release too: the mic must not stay open behind it.
        DisposableEffect(Unit) { onDispose { latestHold.value?.invoke(false) } }
    }
    Column(
        modifier = modifier
            .widthIn(min = 64.dp)
            .minimumInteractiveComponentSize()
            .alpha(if (enabled || !dimWhenDisabled) 1f else Tokens.State.Disabled)
            .clearAndSetSemantics {
                contentDescription = label
                role = Role.Button
                if (stateDescription != null) this.stateDescription = stateDescription
                // Cleared semantics would drop the clickable's action and disabled state: say both
                // here, as the dock item does, so TalkBack can press the button.
                onClick {
                    if (!enabled) {
                        false
                    } else if (onHold != null) {
                        // TalkBack cannot hold a button down: its click holds, then releases.
                        onHold(!held)
                        true
                    } else {
                        onClick()
                        true
                    }
                }
                if (!enabled) disabled()
            }
            .then(
                if (onHold == null) {
                    Modifier.clickable(interaction, indication = null, enabled = enabled, role = Role.Button, onClick = onClick)
                } else {
                    Modifier.pointerInput(enabled) {
                        if (!enabled) return@pointerInput
                        awaitEachGesture {
                            awaitFirstDown(requireUnconsumed = false)
                            latestHold.value?.invoke(true)
                            try {
                                waitForUpOrCancellation()
                            } finally {
                                latestHold.value?.invoke(false)
                            }
                        }
                    }
                },
            ),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs),
    ) {
        Box(
            modifier = Modifier
                .size(52.dp)
                .focusRing(interaction, CircleShape)
                .clip(CircleShape)
                .background(background),
            contentAlignment = Alignment.Center,
        ) {
            Icon(icon, contentDescription = null, tint = ink, modifier = Modifier.size(Tokens.Icon.Xl))
        }
        Text(caption, variant = TextVariant.Small, tone = TextTone.Secondary, truncate = true)
    }
}
