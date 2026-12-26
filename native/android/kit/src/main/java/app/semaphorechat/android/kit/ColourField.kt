// Semaphore Chat's Android Compose kit. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.kit

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import app.semaphorechat.android.design.Icons
import app.semaphorechat.android.design.Tokens

/** One ready-made colour: [value] is `#rrggbb`, [label] names it for TalkBack. */
data class ColourSwatch(val value: String, val label: String)

/** Six digits: what is taken while typing ("#abc" may be on its way to "#abcdef"). */
private val FULL_HEX = Regex("#?[0-9a-fA-F]{6}")

private val FULL_OR_SHORT_HEX = Regex("#?([0-9a-fA-F]{6}|[0-9a-fA-F]{3})")

/** [text] as a lower-case `#rrggbb` (`#rgb` and a missing `#` allowed), or null. */
fun parseHex(text: String): String? {
    val digits = FULL_OR_SHORT_HEX.matchEntire(text.trim())?.groupValues?.get(1)?.lowercase() ?: return null
    return "#" + if (digits.length == 3) digits.map { "$it$it" }.joinToString("") else digits
}

/** A `#rrggbb` as a colour; only for the swatches, which are the choices themselves. */
private fun swatchColour(hex: String): Color = rgbaColour((hex.removePrefix("#").toLong(16) shl 8) or 0xFF)

/** The text under the hex field while it holds something that is not a colour. */
const val COLOUR_INVALID = "Enter a color like #8e75ff."

/**
 * A colour (the web kit's `ColourField`): a row of ready-made swatches, "no colour" when
 * [noneLabel] names it, then a hex field for any other. [value] is `#rrggbb` or null. The field
 * keeps what is typed until it is a colour: six digits are sent at once, the three-digit shorthand
 * on Done or when focus leaves, and a value this field sent coming back leaves the text alone.
 * [onInvalidChange] says while the text isn't a colour, so a form can hold its save.
 *
 * [formDraft]: the value is a form's draft, saved by a button that takes no focus from the field,
 * so the shorthand and an emptied field are sent as typed.
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun ColourField(
    label: String,
    value: String?,
    onChange: (String?) -> Unit,
    swatches: List<ColourSwatch>,
    modifier: Modifier = Modifier,
    noneLabel: String? = null,
    helper: String? = null,
    enabled: Boolean = true,
    formDraft: Boolean = false,
    onInvalidChange: (Boolean) -> Unit = {},
) {
    val current = value?.let { parseHex(it) ?: it.lowercase() }
    var text by rememberSaveable { mutableStateOf(current.orEmpty()) }
    // What this field sent that the value hasn't caught up with: it may come back after more typing.
    val sent = remember { mutableListOf<String?>() }
    // A value from outside (another device, a reset) replaces the text; the field's own doesn't.
    // Saved with the text, so a rebuilt page doesn't take the unchanged value for a new one.
    var seen by rememberSaveable { mutableStateOf(current) }
    LaunchedEffect(current) {
        if (current != seen) {
            seen = current
            val own = sent.indexOf(current)
            if (own >= 0) {
                // Values skipped on the way never come back.
                sent.subList(0, own + 1).clear()
            } else {
                sent.clear()
                if (parseHex(text) != current) text = current.orEmpty()
            }
        }
    }
    val invalid = text.isNotBlank() && parseHex(text) == null
    val report by rememberUpdatedState(onInvalidChange)
    LaunchedEffect(invalid) { report(invalid) }
    DisposableEffect(Unit) { onDispose { report(false) } }
    val send = { colour: String? ->
        if (colour != (if (sent.isEmpty()) current else sent.last())) {
            sent += colour
            onChange(colour)
        }
    }
    val choose = { colour: String? ->
        text = colour.orEmpty()
        send(colour)
    }
    // Done, or focus leaving the field.
    val commit = {
        val colour = parseHex(text)
        when {
            colour != null -> send(colour)
            text.isNotBlank() -> Unit
            noneLabel != null -> send(null)
            else -> text = current.orEmpty()
        }
    }
    val focus = LocalFocusManager.current
    var focused by remember { mutableStateOf(false) }
    Column(modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
        Text(label, variant = TextVariant.Section, tone = TextTone.Secondary)
        FlowRow(Modifier.selectableGroup().semantics { contentDescription = label }) {
            swatches.forEach { swatch ->
                val colour = parseHex(swatch.value) ?: return@forEach
                Swatch(swatch.label, swatchColour(colour), colour == current, enabled) { choose(colour) }
            }
            if (noneLabel != null) Swatch(noneLabel, null, current == null, enabled) { choose(null) }
        }
        TextField(
            text,
            { typed ->
                text = typed
                val colour = parseHex(typed)
                when {
                    colour != null && (formDraft || FULL_HEX.matches(typed.trim())) -> send(colour)
                    formDraft && typed.isBlank() && noneLabel != null -> send(null)
                }
            },
            modifier = Modifier.onFocusChanged {
                if (focused && !it.hasFocus) commit()
                focused = it.hasFocus
            },
            imeAction = ImeAction.Done,
            onImeAction = {
                commit()
                focus.clearFocus()
            },
            label = "$label (hex)",
            placeholder = "#8e75ff",
            helper = helper,
            error = COLOUR_INVALID.takeIf { invalid },
            enabled = enabled,
        )
    }
}

/** A round choice in a touch target; [colour] null is "no colour", drawn as an empty ring with a cross. */
@Composable
private fun Swatch(label: String, colour: Color?, selected: Boolean, enabled: Boolean, onSelect: () -> Unit) {
    val palette = Kit.palette
    Box(
        Modifier
            .size(Kit.density.hitArea)
            .selectable(selected = selected, enabled = enabled, role = Role.RadioButton, onClick = onSelect)
            .semantics { contentDescription = label }
            .alpha(if (enabled) 1f else Tokens.State.Disabled),
        contentAlignment = Alignment.Center,
    ) {
        Box(
            Modifier
                .size(Tokens.Control.Md)
                .then(if (selected) Modifier.border(Tokens.Border.Selected, palette.text, CircleShape) else Modifier)
                .padding(Tokens.Space.Xs)
                .clip(CircleShape)
                .then(
                    if (colour != null) {
                        Modifier.background(colour)
                    } else {
                        Modifier.border(Tokens.Border.Selected, palette.textDim, CircleShape)
                    },
                ),
            contentAlignment = Alignment.Center,
        ) {
            val mark = when {
                selected -> Icons.Check
                colour == null -> Icons.X
                else -> null
            }
            val ink = when {
                colour == null -> palette.text
                colour.luminance() > 0.18f -> Color.Black
                else -> Color.White
            }
            if (mark != null) Icon(mark, size = IconSize.Sm, colour = ink)
        }
    }
}
