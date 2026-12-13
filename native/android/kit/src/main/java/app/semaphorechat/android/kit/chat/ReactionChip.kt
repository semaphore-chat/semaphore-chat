// Semaphore Chat's Android Compose kit. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.kit.chat

import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.material3.minimumInteractiveComponentSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.onLongClick
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.semantics.toggleableState
import androidx.compose.ui.state.ToggleableState
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.sp
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.Kit
import app.semaphorechat.android.kit.KitText
import app.semaphorechat.android.kit.TextVariant
import app.semaphorechat.android.kit.focusRing
import app.semaphorechat.android.kit.kitTextStyle
import app.semaphorechat.android.kit.mix
import app.semaphorechat.android.kit.pressedColour
import app.semaphorechat.android.kit.standOutFill
import app.semaphorechat.android.kit.tintBase

/** The texts a reaction chip says, shared with the tests (the web kit's `ReactionChip`). */
object ReactionText {
    /** "Laugh reaction, 4": the chip's accessible name, with the exact count. */
    fun name(label: String, count: Int) = "$label reaction, ${count.coerceAtLeast(0)}"
    /** Spoken for a chip that is the reader's. */
    const val MINE = "You reacted"
    /** A long press's spoken name: who reacted. */
    const val SHOW_PEOPLE = "Show who reacted"
    /** The label of a community emoji this build can't draw yet. */
    const val CUSTOM_LABEL = "Custom emoji"
    /** What it is drawn as meanwhile (the web's unknown custom emoji). */
    const val CUSTOM_EMOJI = "❓"

    /** Up to this many the count is drawn in full; above it in a compact form ("1.2K"). */
    const val FULL_COUNT_MAX = 999

    /** The count as drawn (`drawnReactionCount`): whole, never negative, compact above 999. */
    fun drawn(count: Int): String {
        val whole = count.coerceAtLeast(0)
        if (whole <= FULL_COUNT_MAX) return whole.toString()
        fun scaled(value: Double, suffix: String): String {
            val rounded = if (value < 10) Math.round(value * 10) / 10.0 else Math.round(value).toDouble()
            val text = if (rounded == rounded.toLong().toDouble()) rounded.toLong().toString() else rounded.toString()
            return text + suffix
        }
        val thousands = whole / 1_000.0
        // 999,999 rounds up to the next unit, as Intl's compact form does.
        return if (Math.round(thousands) < 1_000) scaled(thousands, "K") else scaled(whole / 1_000_000.0, "M")
    }
}

/**
 * One reaction under a message (the web kit's `ReactionChip`): the emoji and how many reacted with
 * it, a toggle that is on when it is the reader's, drawn in the accent with a ring so it does not
 * rest on colour alone. A tap calls [onToggle]; a long press calls [onShowPeople] (who reacted).
 * [busy] ignores taps while a toggle is on its way. [unavailable] means the reader may not react
 * here: a tap calls [onUnavailable] instead. Named "Laugh reaction, 4" ([ReactionText.name]);
 * [label] is what the reaction is in words, never only the emoji. The control takes the 48 dp hit
 * area while the drawn chip stays the 32 dp control.
 */
@OptIn(ExperimentalFoundationApi::class)
@Composable
fun ReactionChip(
    emoji: String,
    label: String,
    count: Int,
    onToggle: () -> Unit,
    modifier: Modifier = Modifier,
    mine: Boolean = false,
    busy: Boolean = false,
    unavailable: Boolean = false,
    onShowPeople: (() -> Unit)? = null,
    onUnavailable: (() -> Unit)? = null,
    /** A community emoji's image (its file id): drawn in place of [emoji], which stands in if it won't load. */
    customFileId: String? = null,
) {
    val palette = Kit.palette
    val on = Kit.surface
    val interaction = remember { MutableInteractionSource() }
    val resting = if (mine) mix(palette.accent, palette.tintBase(on), Tokens.State.HoverOnFill) else palette.standOutFill(on)
    val background = pressedColour(interaction, resting, Tokens.State.Pressed)
    val ink = if (mine) palette.accentText else palette.textSecondary
    val type = kitTextStyle(TextVariant.Meta).copy(fontWeight = Tokens.Text.BodyStrong.weight, color = ink)
    Box(
        modifier = modifier
            .minimumInteractiveComponentSize()
            .semantics(mergeDescendants = true) {
                contentDescription = ReactionText.name(label, count)
                role = Role.Switch
                toggleableState = ToggleableState(mine)
                stateDescription = listOfNotNull(
                    if (mine) ReactionText.MINE else null,
                    if (busy) KitText.BUSY else null,
                ).joinToString(", ")
                if (onShowPeople != null) onLongClick(label = ReactionText.SHOW_PEOPLE) { onShowPeople(); true }
            }
            .combinedClickable(
                interactionSource = interaction,
                indication = null,
                enabled = !busy || onShowPeople != null || unavailable,
                onClick = { if (unavailable) onUnavailable?.invoke() else if (!busy) onToggle() },
                onLongClick = onShowPeople,
            ),
        contentAlignment = Alignment.Center,
    ) {
        Row(
            modifier = Modifier
                .height(Tokens.Control.Sm)
                .focusRing(interaction, CircleShape)
                .clip(CircleShape)
                .alpha(if (busy) Tokens.State.Disabled else 1f)
                .background(background)
                // Mine is a ring as well as a tint.
                .border(Tokens.Border.Selected, if (mine) palette.accent else Color.Transparent, CircleShape)
                .padding(start = Tokens.Space.Sm, end = Tokens.Space.Md),
            horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Xs),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            if (customFileId != null) {
                EmojiImage(customFileId, Tokens.Icon.Md, fallback = emoji)
            } else {
                BasicText(emoji, style = type.copy(fontSize = Tokens.Icon.Md.value.sp, fontWeight = FontWeight.Normal))
            }
            BasicText(ReactionText.drawn(count), style = type)
        }
    }
}

/** A message's reactions, wrapping onto as many lines as they need (the web's reaction row). */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun ReactionRow(modifier: Modifier = Modifier, content: @Composable () -> Unit) {
    FlowRow(
        modifier = modifier.padding(top = Tokens.Space.Xs),
        horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Xs),
        verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs),
    ) { content() }
}
