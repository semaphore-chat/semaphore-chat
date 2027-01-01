// Semaphore Chat's Android Compose kit. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.kit

import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.material3.Icon
import androidx.compose.material3.LocalContentColor
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.Measurable
import androidx.compose.ui.layout.MeasureResult
import androidx.compose.ui.layout.MeasureScope
import androidx.compose.ui.layout.layout
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.semantics.testTag
import androidx.compose.ui.semantics.text
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Constraints
import app.semaphorechat.android.design.Icons
import app.semaphorechat.android.design.Tokens

/**
 * The web kit's list row sizes; the minimum heights are the density's. [Sm] is the compact line: on
 * touch it is as low as a press target may be, the density's hit area.
 */
enum class ListRowSize { Sm, Md, Lg }

/** The test tag on a [ListRow]'s suffix that is spoken as part of its name. */
const val LIST_ROW_SUFFIX_TAG = "ListRowSuffix"

/**
 * One row of a list (the web kit's `ListRow`): [primary] text, an optional [secondary] line, a
 * [leading] avatar or icon and a [trailing] badge, pill or icon button. [selected] paints it
 * in the accent; [unread] and [strong] embolden the primary text; [muted] dims it. With
 * [onClick] it is one button; [chevron] shows that it goes somewhere. [busy] shows a spinner
 * at the end. [onLongClick] is the touch path to a row's actions (Android's long press, the web's
 * right-click), named [longClickLabel] for TalkBack's actions menu; give the screen a visible way
 * to the same actions too. [capTrailing] keeps a long [trailing] tag (a Pill) to two fifths of the width beside
 * [leading], cut with an ellipsis, so the primary text keeps most of the row.
 */
@OptIn(ExperimentalFoundationApi::class)
@Composable
fun ListRow(
    primary: String,
    modifier: Modifier = Modifier,
    secondary: String? = null,
    leading: (@Composable () -> Unit)? = null,
    trailing: (@Composable () -> Unit)? = null,
    trailingLabel: String? = null,
    size: ListRowSize = ListRowSize.Md,
    selected: Boolean = false,
    unread: Boolean = false,
    strong: Boolean = false,
    muted: Boolean = false,
    chevron: Boolean = false,
    busy: Boolean = false,
    enabled: Boolean = true,
    onClick: (() -> Unit)? = null,
    interactionSource: MutableInteractionSource? = null,
    capTrailing: Boolean = false,
    onLongClick: (() -> Unit)? = null,
    longClickLabel: String? = null,
    /** The primary text's own colour (a person's role colour); not on a selected row. */
    primaryColour: Color? = null,
    /** After the primary text, in the row's usual colour; the primary text cuts first. */
    primarySuffix: String? = null,
    /** The suffix is part of the name ("(you)"): TalkBack reads the two as one, "Ann (you)". */
    suffixInName: Boolean = false,
    /** State words TalkBack says and nobody sees ("muted"). */
    spokenState: String? = null,
    /** What a press does, for TalkBack, where the row's words don't say it. */
    clickLabel: String? = null,
    /**
     * More of the row under [secondary], in its column and as close to it as the two are to each
     * other: lines of text, a small button. The leading and trailing slots stay beside the first
     * two lines. For a row that is not pressed itself.
     */
    below: (@Composable ColumnScope.() -> Unit)? = null,
) {
    val palette = Kit.palette
    val on = Kit.surface
    val under = if (selected) palette.accent else palette.tintBase(on)
    val interaction = interactionSource ?: remember { MutableInteractionSource() }
    val pressed = pressedColour(
        interaction,
        under,
        if (selected) Tokens.State.PressedOnFill else Tokens.State.Pressed,
    )
    val background = when {
        selected -> pressed
        pressed == under -> Color.Transparent
        else -> pressed
    }
    // A tall row is no pill: its corners would cut into what is below.
    val shape = if (size == ListRowSize.Lg || below != null) RoundedCornerShape(Tokens.Radius.Card) else CircleShape
    val minHeight = when (size) {
        ListRowSize.Sm -> Kit.density.hitArea
        ListRowSize.Md -> Kit.density.listRowMd
        ListRowSize.Lg -> Kit.density.listRowLg
    }
    val ink = if (selected) palette.onAccent else palette.textSecondary
    val rowColour = when {
        selected -> palette.onAccent
        muted -> palette.textDim
        unread || strong -> palette.text
        else -> palette.textSecondary
    }
    val secondaryColour = if (selected) palette.onAccent else if (muted) palette.textDim else palette.textDim
    val clickable = if (onLongClick != null && onClick != null) {
        // combinedClickable names the long press for TalkBack (its actions menu) by [longClickLabel].
        Modifier.combinedClickable(
                interaction,
                indication = null,
                enabled = enabled,
                onClickLabel = clickLabel,
                role = Role.Button,
                onLongClickLabel = longClickLabel,
                onLongClick = onLongClick,
                onClick = onClick,
            )
    } else if (onClick != null) {
        Modifier.clickable(interaction, indication = null, enabled = enabled, onClickLabel = clickLabel, role = Role.Button, onClick = onClick)
    } else {
        Modifier
    }
    Row(
        modifier = modifier
            .fillMaxWidth()
            .semantics {
                if (selected) this.selected = true
                // Spoken state, as the web's name carries ", unread" and the trailing label.
                val spoken = listOfNotNull(
                    if (busy) KitText.BUSY else null,
                    if (unread && !selected) "unread" else null,
                    trailingLabel,
                    spokenState,
                )
                if (spoken.isNotEmpty()) stateDescription = spoken.joinToString(", ")
            }
            .then(clickable)
            .heightIn(min = minHeight)
            // Inside the row (an outer ring is clipped by a scrolling list); on the accent it is the
            // on-accent ink, a ring's width further in, as the web's.
            .focusRing(
                interaction,
                shape,
                colour = if (selected) palette.onAccent else palette.focus,
                offset = if (selected) -(Tokens.Border.Focus * 2) else -Tokens.Border.Focus,
            )
            .clip(shape)
            .alpha(if (enabled) 1f else Tokens.State.Disabled)
            .background(background)
            .padding(start = Tokens.Space.Xs, end = Tokens.Space.Md),
        horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        CompositionLocalProvider(
            LocalKitSurface provides if (selected) KitSurface.Accent else on,
            LocalContentColor provides ink,
        ) {
            // As the web's: a row without one has no slot, so its text isn't indented.
            if (leading != null) {
                Box(
                    modifier = Modifier.then(if (below == null) Modifier else Modifier.align(Alignment.Top).heightIn(min = minHeight))
                        .widthIn(min = Tokens.Avatar.Sm).padding(start = Tokens.Space.Xs),
                    contentAlignment = Alignment.Center,
                ) { leading() }
            }
            Column(modifier = Modifier.weight(1f).padding(vertical = Tokens.Space.Sm)) {
                val weight: FontWeight = if (unread || strong) Tokens.Text.BodyStrong.weight else Tokens.Text.Body.weight
                Row(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
                    BasicText(
                        text = primary,
                        modifier = Modifier.weight(1f, fill = false).then(
                            if (suffixInName && primarySuffix != null) {
                                Modifier.clearAndSetSemantics { text = AnnotatedString("$primary $primarySuffix") }
                            } else {
                                Modifier
                            },
                        ),
                        style = kitTextStyle(TextVariant.Body).copy(
                            color = primaryColour?.takeUnless { selected } ?: rowColour,
                            fontWeight = weight,
                        ),
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                    if (primarySuffix != null) {
                        BasicText(
                            text = primarySuffix,
                            modifier = if (suffixInName) Modifier.clearAndSetSemantics { testTag = LIST_ROW_SUFFIX_TAG } else Modifier,
                            style = kitTextStyle(TextVariant.Body).copy(color = rowColour, fontWeight = weight),
                            maxLines = 1,
                        )
                    }
                }
                if (secondary != null) {
                    BasicText(
                        text = secondary,
                        style = kitTextStyle(TextVariant.Meta).copy(color = secondaryColour),
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
                below?.invoke(this)
            }
            if (trailingLabel != null) {
                BasicText(text = trailingLabel, style = kitTextStyle(TextVariant.Meta).copy(color = secondaryColour))
            }
            if (busy) Spinner(size = SpinnerSize.Sm, colour = ink)
            // With [capTrailing] the slot takes at most two fifths of the width beside the leading
            // slot (so never more than half the row, design/guide/components.md, ListRow): a long
            // tag (a role written out in full) cuts with an ellipsis and the name keeps most of it.
            if (trailing != null) {
                if (capTrailing) {
                    Row(
                        Modifier.layout { measurable, constraints -> trailingWidth(measurable, constraints) },
                        horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm),
                        verticalAlignment = Alignment.CenterVertically,
                    ) { trailing() }
                } else if (below != null) {
                    Box(Modifier.align(Alignment.Top).heightIn(min = minHeight), contentAlignment = Alignment.Center) { trailing() }
                } else {
                    trailing()
                }
            }
            if (chevron) {
                Icon(Icons.ChevronRight, contentDescription = null, tint = ink, modifier = Modifier.size(Tokens.Icon.Sm))
            }
        }
    }
}

/** Measures a row's trailing slot within its share of the width the row has left for it. */
private fun MeasureScope.trailingWidth(measurable: Measurable, constraints: Constraints): MeasureResult {
    val capped = if (constraints.hasBoundedWidth) {
        constraints.copy(minWidth = 0, maxWidth = constraints.maxWidth * TRAILING_FIFTHS / 5)
    } else {
        constraints
    }
    val placeable = measurable.measure(capped)
    return layout(placeable.width, placeable.height) { placeable.placeRelative(0, 0) }
}

/** The trailing slot's share of the width beside the leading slot, in fifths. */
private const val TRAILING_FIFTHS = 2
