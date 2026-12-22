// Semaphore Chat's Android Compose kit. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.kit

import androidx.compose.foundation.background
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsFocusedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.unit.dp
import androidx.compose.ui.zIndex
import app.semaphorechat.android.design.Icons
import app.semaphorechat.android.design.Tokens

/** The three settings, in the order the segments are drawn; [label] is the segment's accessible name. */
enum class TriStateValue(val label: String) {
    Deny("Deny"),
    Inherit("Inherit"),
    Allow("Allow"),
}

private fun TriStateValue.icon(): ImageVector = when (this) {
    TriStateValue.Deny -> Icons.X
    TriStateValue.Inherit -> Icons.Minus
    TriStateValue.Allow -> Icons.Check
}

/**
 * Deny, inherit or allow one permission (the web kit's `TriState`): three joined segments that are a
 * radio group, each a finger tall and wide (48 dp). The chosen one is filled with the danger, neutral
 * or positive role. A [blocked] segment can't be chosen: tapping it shows the [reason], which TalkBack
 * also reads as its state. A disabled control shows its reason all the time. [hint] says what Inherit
 * comes to here. In a narrow space the segments go under the text.
 */
@Composable
fun TriState(
    label: String,
    value: TriStateValue,
    onValueChange: (TriStateValue) -> Unit,
    modifier: Modifier = Modifier,
    labelHidden: Boolean = false,
    description: String? = null,
    hint: String? = null,
    enabled: Boolean = true,
    blocked: Set<TriStateValue> = emptySet(),
    reason: String? = null,
) {
    // Set by a tap on a blocked segment.
    var asked by remember(value, blocked) { mutableStateOf(false) }
    fun isBlocked(segment: TriStateValue) = enabled && segment != TriStateValue.Inherit && segment in blocked

    val text: @Composable (Modifier) -> Unit = { textModifier ->
        Column(textModifier) {
            Text(label)
            if (description != null) Text(description, variant = TextVariant.Meta, tone = TextTone.Secondary)
            if (hint != null) Text(hint, variant = TextVariant.Meta, tone = TextTone.Secondary)
        }
    }
    val segments: @Composable () -> Unit = {
        val palette = Kit.palette
        Row(
            Modifier
                .alpha(if (enabled) 1f else Tokens.State.Disabled)
                // The gaps show this through as the dividers between segments.
                .background(palette.hairline, RoundedCornerShape(50))
                .selectableGroup()
                .semantics { contentDescription = label },
            horizontalArrangement = Arrangement.spacedBy(Tokens.Border.Hairline),
        ) {
            TriStateValue.entries.forEach { segment ->
                Segment(
                    segment = segment,
                    selected = segment == value,
                    enabled = enabled,
                    state = when {
                        isBlocked(segment) -> if (reason == null) "Unavailable" else "Unavailable: $reason"
                        segment == TriStateValue.Inherit -> hint
                        else -> null
                    },
                    blocked = isBlocked(segment),
                ) {
                    if (isBlocked(segment)) {
                        asked = true
                    } else {
                        asked = false
                        if (segment != value) onValueChange(segment)
                    }
                }
            }
        }
    }

    Column(modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
        if (labelHidden) {
            Box(Modifier.fillMaxWidth(), contentAlignment = Alignment.CenterEnd) { segments() }
        } else {
            BoxWithConstraints(Modifier.fillMaxWidth()) {
                val control = Kit.density.controlMd * TriStateValue.entries.size
                if (maxWidth < TEXT_MIN + Tokens.Space.Md + control) {
                    Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
                        text(Modifier.fillMaxWidth())
                        Box(Modifier.fillMaxWidth(), contentAlignment = Alignment.CenterEnd) { segments() }
                    }
                } else {
                    Row(
                        horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Md),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        text(Modifier.weight(1f))
                        segments()
                    }
                }
            }
        }
        if (reason != null && (!enabled || asked)) {
            Box(Modifier.fillMaxWidth(), contentAlignment = Alignment.CenterEnd) {
                Text(
                    reason,
                    Modifier.semantics { liveRegion = LiveRegionMode.Polite },
                    variant = TextVariant.Meta,
                    tone = TextTone.Secondary,
                )
            }
        }
    }
}

/** The least width the text takes beside the segments. */
private val TEXT_MIN = Tokens.Control.Lg * 3

@Composable
private fun Segment(
    segment: TriStateValue,
    selected: Boolean,
    enabled: Boolean,
    state: String?,
    blocked: Boolean,
    onClick: () -> Unit,
) {
    val palette = Kit.palette
    val interaction = remember { MutableInteractionSource() }
    val focused by interaction.collectIsFocusedAsState()
    val round = 50
    val shape = when (segment) {
        TriStateValue.Deny -> RoundedCornerShape(topStartPercent = round, bottomStartPercent = round)
        TriStateValue.Inherit -> RoundedCornerShape(0.dp)
        TriStateValue.Allow -> RoundedCornerShape(topEndPercent = round, bottomEndPercent = round)
    }
    // `ground` reads on the neutral and positive fills: both promise contrast with it.
    val (fill: Color, ink: Color) = when {
        !selected -> palette.standOutFill(Kit.surface) to palette.textSecondary
        segment == TriStateValue.Deny -> palette.danger to palette.onDanger
        segment == TriStateValue.Inherit -> palette.textSecondary to palette.ground
        else -> palette.positive to palette.ground
    }
    val under = pressedColour(interaction, fill, if (selected) Tokens.State.PressedOnFill else Tokens.State.Pressed)
    Box(
        Modifier
            // Above its neighbours, or they cover the focus ring.
            .zIndex(if (focused) 1f else 0f)
            .size(Kit.density.controlMd)
            .selectable(
                selected = selected,
                enabled = enabled,
                role = Role.RadioButton,
                interactionSource = interaction,
                indication = null,
                onClick = onClick,
            )
            .semantics {
                contentDescription = segment.label
                if (state != null) stateDescription = state
            }
            .focusRing(interaction, shape)
            .clip(shape)
            .background(under),
        contentAlignment = Alignment.Center,
    ) {
        Icon(
            segment.icon(),
            Modifier.alpha(if (blocked) Tokens.State.Disabled else 1f),
            size = IconSize.Sm,
            colour = ink,
        )
    }
}
