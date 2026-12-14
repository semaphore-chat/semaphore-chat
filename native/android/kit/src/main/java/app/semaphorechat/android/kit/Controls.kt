// Semaphore Chat's Android Compose kit. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.kit

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.drag
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.disabled
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.setProgress
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import app.semaphorechat.android.design.Tokens
import kotlin.math.roundToInt

/** Label and optional description of a choice (the web's `ChoiceText`). */
@Composable
private fun ChoiceText(label: String, description: String?, modifier: Modifier = Modifier) {
    Column(modifier) {
        Text(label)
        if (description != null) Text(description, variant = TextVariant.Meta, tone = TextTone.Secondary)
    }
}

/**
 * An on/off switch for a setting that takes effect at once (the web kit's `Switch`). The whole
 * row, label and description included, toggles it, and is at least a finger tall (48 dp). The
 * label and description sit at the start, the track at the end. [labelHidden] keeps the text for
 * accessibility only.
 */
@Composable
fun Switch(
    checked: Boolean,
    onCheckedChange: (Boolean) -> Unit,
    label: String,
    modifier: Modifier = Modifier,
    description: String? = null,
    labelHidden: Boolean = false,
    enabled: Boolean = true,
) {
    val palette = Kit.palette
    val interaction = remember { MutableInteractionSource() }
    val rowShape = androidx.compose.foundation.shape.RoundedCornerShape(Tokens.Radius.Md)
    val pressed = pressedColour(interaction, palette.tintBase(Kit.surface), Tokens.State.Pressed)
    Row(
        modifier = modifier
            .fillMaxWidth()
            .toggleable(
                value = checked,
                enabled = enabled,
                role = Role.Switch,
                interactionSource = interaction,
                indication = null,
                onValueChange = onCheckedChange,
            )
            .focusRing(interaction, rowShape)
            .clip(rowShape)
            .background(if (pressed == palette.tintBase(Kit.surface)) Color.Transparent else pressed)
            .heightIn(min = Kit.density.hitArea)
            .alpha(if (enabled) 1f else Tokens.State.Disabled)
            .padding(vertical = Tokens.Space.Xs),
        horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Md),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (labelHidden) {
            Box(Modifier.weight(1f).clearAndSetSemantics { contentDescription = label })
        } else {
            ChoiceText(label, description, Modifier.weight(1f))
        }
        SwitchTrack(checked)
    }
}

private val TRACK_HEIGHT = Tokens.Icon.Xl
private val THUMB = Tokens.Icon.Md
private val TRACK_PAD = (TRACK_HEIGHT - THUMB) / 2

/** Width of the track: the touch control height, as the web's `control.md`. */
private val TRACK_WIDTH = Tokens.Density.Touch.Control.Md

/** Where the thumb sits when the switch is on, from the start. */
internal val SWITCH_TRAVEL: Dp = TRACK_WIDTH - TRACK_PAD * 2 - THUMB

@Composable
private fun SwitchTrack(checked: Boolean) {
    val palette = Kit.palette
    val track = if (checked) palette.accent else palette.textDim
    Box(
        Modifier
            .clearAndSetSemantics { }
            .size(TRACK_WIDTH, TRACK_HEIGHT)
            .clip(CircleShape)
            .background(track)
            .padding(TRACK_PAD),
    ) {
        Box(
            Modifier
                .offset(x = if (checked) SWITCH_TRAVEL else 0.dp)
                .size(THUMB)
                .clip(CircleShape)
                .background(if (checked) palette.onAccent else palette.surface),
        )
    }
}

/** One choice of a [RadioGroup]. */
data class RadioOption(
    val value: String,
    val label: String,
    val description: String? = null,
    val enabled: Boolean = true,
)

/**
 * A set of options of which exactly one is chosen (the web kit's `RadioGroup`). The [label]
 * names the group and shows above the options unless [labelHidden]. Each row, text and circle,
 * is one 48 dp target. [horizontal] lays the options out in a wrapping row.
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun RadioGroup(
    label: String,
    value: String,
    onValueChange: (String) -> Unit,
    options: List<RadioOption>,
    modifier: Modifier = Modifier,
    labelHidden: Boolean = false,
    horizontal: Boolean = false,
    enabled: Boolean = true,
) {
    val palette = Kit.palette
    Column(modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
        if (!labelHidden) {
            BasicText(
                text = label,
                style = kitTextStyle(TextVariant.Meta).copy(color = palette.textSecondary, fontWeight = Tokens.Text.BodyStrong.weight),
            )
        }
        val choices: @Composable (RadioOption) -> Unit = { option ->
            RadioRow(option, option.value == value, enabled && option.enabled, wide = !horizontal) { onValueChange(option.value) }
        }
        val group = Modifier.selectableGroup().semantics { contentDescription = label }
        if (horizontal) {
            FlowRow(group, horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Xl)) { options.forEach { choices(it) } }
        } else {
            Column(group) { options.forEach { choices(it) } }
        }
    }
}

private val RADIO_RING = Tokens.Icon.Lg

@Composable
private fun RadioRow(option: RadioOption, selected: Boolean, enabled: Boolean, wide: Boolean, onSelect: () -> Unit) {
    val palette = Kit.palette
    val interaction = remember { MutableInteractionSource() }
    val shape = androidx.compose.foundation.shape.RoundedCornerShape(Tokens.Radius.Md)
    val pressed = pressedColour(interaction, palette.tintBase(Kit.surface), Tokens.State.Pressed)
    Row(
        modifier = Modifier
            .then(if (wide) Modifier.fillMaxWidth() else Modifier)
            .selectable(
                selected = selected,
                enabled = enabled,
                role = Role.RadioButton,
                interactionSource = interaction,
                indication = null,
                onClick = onSelect,
            )
            .focusRing(interaction, shape)
            .clip(shape)
            .background(if (pressed == palette.tintBase(Kit.surface)) Color.Transparent else pressed)
            .heightIn(min = Kit.density.hitArea)
            .alpha(if (enabled) 1f else Tokens.State.Disabled)
            .padding(vertical = Tokens.Space.Xs),
        horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Md),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(
            Modifier
                .clearAndSetSemantics { }
                .size(RADIO_RING)
                .border(Tokens.Border.Selected, if (selected) palette.accent else palette.textDim, CircleShape),
            contentAlignment = Alignment.Center,
        ) {
            if (selected) Box(Modifier.size(Tokens.Space.Sm).clip(CircleShape).background(palette.accent))
        }
        ChoiceText(option.label, option.description, if (wide) Modifier.weight(1f) else Modifier)
    }
}

/**
 * [value] moved onto the grid of [step]s counted from [min], inside `[min, max]`, rounded to the
 * decimals of [step] so a step of 0.1 gives 0.3 and not 0.30000000000000004 (the web's `Slider`).
 */
fun sliderSnap(value: Float, min: Float, max: Float, step: Float): Float {
    if (step <= 0f) return value.coerceIn(min, max)
    val snapped = min + ((value - min) / step).roundToInt() * step
    val decimals = step.toString().substringAfter('.', "").trimEnd('0').length
    val scale = Math.pow(10.0, decimals.toDouble())
    val rounded = (Math.round(snapped * scale) / scale).toFloat()
    return rounded.coerceIn(min, max)
}

private val RAIL = Tokens.Space.Xs
private val SLIDER_THUMB = Tokens.Icon.Md

/**
 * A number in a range chosen by dragging (the web kit's `Slider`), for a volume where the feel
 * matters more than the exact number. The label shows above with the [formatValue] text at the
 * end (it is also what a screen reader reads); a tap or drag anywhere on the 48 dp track sets the
 * value, snapped to [step]. Accessibility's set-progress works too. [onValueChangeFinished] runs
 * once the finger lifts (and after each accessibility set-progress): the place to save a value
 * that [onValueChange] only previews while dragging.
 *
 * [compact] draws only the track, at the height of its thumb unless its caller gives it a taller
 * line: a slider that sits inside one line of a row without making it taller (a player's seek
 * bar). Its label stays for accessibility. [interactive] false only draws it and offers the
 * accessibility set-progress: a caller that owns its row's gesture handles the pointer itself.
 */
@Composable
fun Slider(
    label: String,
    value: Float,
    onValueChange: (Float) -> Unit,
    modifier: Modifier = Modifier,
    min: Float = 0f,
    max: Float = 100f,
    step: Float = 1f,
    formatValue: ((Float) -> String)? = null,
    labelHidden: Boolean = false,
    compact: Boolean = false,
    enabled: Boolean = true,
    interactive: Boolean = true,
    onValueChangeFinished: (() -> Unit)? = null,
) {
    val palette = Kit.palette
    val shown = formatValue?.invoke(value) ?: value.toString()
    val current by rememberUpdatedState(onValueChange)
    val finished by rememberUpdatedState(onValueChangeFinished)
    var width by remember { mutableIntStateOf(0) }
    val thumbPx = with(LocalDensity.current) { SLIDER_THUMB.toPx() }
    val fraction = if (max > min) ((value - min) / (max - min)).coerceIn(0f, 1f) else 0f
    Column(
        modifier.fillMaxWidth().alpha(if (enabled) 1f else Tokens.State.Disabled),
        verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs),
    ) {
        if (!labelHidden && !compact) {
            Row(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Md), verticalAlignment = Alignment.Top) {
                BasicText(
                    text = label,
                    modifier = Modifier.weight(1f).clearAndSetSemantics { },
                    style = kitTextStyle(TextVariant.Meta).copy(color = palette.textSecondary, fontWeight = Tokens.Text.BodyStrong.weight),
                )
                BasicText(
                    text = shown,
                    modifier = Modifier.clearAndSetSemantics { },
                    style = kitTextStyle(TextVariant.Meta).copy(color = palette.textSecondary),
                )
            }
        }
        Box(
            modifier = Modifier
                .fillMaxWidth()
                .then(
                    if (compact) {
                        // A caller may give the slider a line's height: the thumb-sized minimum
                        // grows to it, so the bar's pointer handling covers the whole line.
                        Modifier.fillMaxHeight().heightIn(min = SLIDER_THUMB)
                    } else {
                        Modifier.heightIn(min = Kit.density.hitArea)
                    },
                )
                .onSizeChanged { width = it.width }
                .semantics(mergeDescendants = true) {
                    contentDescription = label
                    stateDescription = shown
                    progressBarRangeInfo = ProgressBarRangeInfo(value.coerceIn(min, max), min..max)
                    if (!enabled) disabled()
                    setProgress { target ->
                        if (!enabled) return@setProgress false
                        current(sliderSnap(target, min, max, step))
                        finished?.invoke()
                        true
                    }
                }
                .then(
                    if (interactive) {
                        Modifier.pointerInput(enabled, min, max, step, width) {
                            if (!enabled) return@pointerInput
                            awaitEachGesture {
                                val down = awaitFirstDown()
                                // The slider owns this gesture: an enclosing clickable must not fire.
                                down.consume()
                                fun at(x: Float): Float {
                                    val travel = (width - thumbPx).coerceAtLeast(1f)
                                    val along = ((x - thumbPx / 2f) / travel).coerceIn(0f, 1f)
                                    return sliderSnap(min + along * (max - min), min, max, step)
                                }
                                current(at(down.position.x))
                                drag(down.id) { change ->
                                    current(at(change.position.x))
                                    change.consume()
                                }
                                finished?.invoke()
                            }
                        }
                    } else {
                        Modifier
                    },
                ),
            contentAlignment = Alignment.CenterStart,
        ) {
            val density = LocalDensity.current
            val travel = with(density) { (width - thumbPx).coerceAtLeast(0f).toDp() }
            val rail = if (Kit.surface == KitSurface.Fill) palette.standOutFill(Kit.surface) else palette.hairline
            Box(Modifier.fillMaxWidth().height(RAIL).clip(CircleShape).background(rail))
            Box(
                Modifier
                    .width(SLIDER_THUMB / 2 + travel * fraction)
                    .height(RAIL)
                    .clip(CircleShape)
                    .background(palette.accent),
            )
            Box(
                Modifier
                    .offset(x = travel * fraction)
                    .size(SLIDER_THUMB)
                    .clip(CircleShape)
                    .background(palette.accent),
            )
        }
    }
}
