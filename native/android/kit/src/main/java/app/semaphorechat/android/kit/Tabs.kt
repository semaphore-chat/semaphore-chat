// Semaphore Chat's Android Compose kit. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.kit

import androidx.compose.foundation.background
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.material3.minimumInteractiveComponentSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.disabled
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.selectableGroup
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.text.style.TextOverflow
import app.semaphorechat.android.design.Tokens

/** One tab (the web kit's `TabItem`): [count], when given, is drawn after the label. */
data class TabItem(val id: String, val label: String, val count: Int? = null, val enabled: Boolean = true)

/** The web kit's Tabs variants: a line under the selected tab, or pills in a tray. */
enum class TabsVariant { Underline, Segmented }

/** A tab's accessible name: "Mentions, 3" (a bare count would read as "Mentions3"), as the web's. */
fun tabLabel(tab: TabItem): String = if (tab.count == null) tab.label else "${tab.label}, ${tab.count}"

/**
 * Tabs (the web kit's `Tabs`), controlled by [value]: tapping another tab calls [onChange];
 * tapping the selected one does nothing. [fullWidth] gives the tabs equal shares of the row (a
 * phone's inbox); otherwise they keep their natural widths and the row scrolls sideways. [label]
 * names the group.
 */
@Composable
fun Tabs(
    tabs: List<TabItem>,
    value: String,
    onChange: (String) -> Unit,
    label: String,
    modifier: Modifier = Modifier,
    variant: TabsVariant = TabsVariant.Underline,
    fullWidth: Boolean = false,
) {
    val palette = Kit.palette
    val on = Kit.surface
    val segmented = variant == TabsVariant.Segmented
    val hairline = palette.hairline
    val row = modifier
        .then(if (fullWidth) Modifier.fillMaxWidth() else Modifier)
        .semantics {
            contentDescription = label
            selectableGroup()
        }
        .then(
            if (segmented) {
                // The tab's own press area is 48 dp; with no vertical padding here the tray still
                // draws the 48 dp it did as a 40 dp pill in 4 dp of padding.
                Modifier.clip(CircleShape).background(palette.standOutFill(on)).padding(horizontal = Tokens.Space.Xs)
            } else {
                Modifier.drawBehind {
                    val y = size.height - Tokens.Border.Hairline.toPx() / 2
                    drawLine(hairline, Offset(0f, y), Offset(size.width, y), Tokens.Border.Hairline.toPx())
                }
            },
        )
        .then(if (fullWidth) Modifier else Modifier.horizontalScroll(rememberScrollState()))
    Row(
        modifier = row,
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(if (segmented) Tokens.Space.TwoXs else Tokens.Space.Lg),
    ) {
        tabs.forEach { tab ->
            val selected = tab.id == value
            Tab(
                tab = tab,
                selected = selected,
                segmented = segmented,
                // An equal share of a phone's width is narrow: the pill's side padding shrinks so a
                // label and its count still fit ("Messages 5" in a third of 360 dp).
                compact = fullWidth,
                onClick = { if (!selected) onChange(tab.id) },
                modifier = if (fullWidth) Modifier.weight(1f) else Modifier,
            )
        }
    }
}

@Composable
private fun Tab(tab: TabItem, selected: Boolean, segmented: Boolean, compact: Boolean, onClick: () -> Unit, modifier: Modifier) {
    val palette = Kit.palette
    val on = Kit.surface
    val interaction = remember { MutableInteractionSource() }
    val under = when {
        segmented && selected -> palette.accent
        segmented -> palette.standOutFill(on)
        else -> palette.tintBase(on)
    }
    val pressed = pressedColour(interaction, under, if (segmented && selected) Tokens.State.PressedOnFill else Tokens.State.Pressed)
    val resting = if (segmented && selected) palette.accent else Color.Transparent
    val background = if (resting == Color.Transparent && pressed == under) Color.Transparent else pressed
    val ink = when {
        segmented && selected -> palette.onAccent
        selected -> palette.text
        else -> palette.textSecondary
    }
    val type = kitTextStyle(if (segmented) TextVariant.Meta else TextVariant.BodyStrong)
        .copy(color = ink, fontWeight = Tokens.Text.BodyStrong.weight)
    val name = tabLabel(tab)
    val shape = if (segmented) CircleShape else androidx.compose.ui.graphics.RectangleShape
    Box(
        modifier = modifier
            .minimumInteractiveComponentSize()
            .clearAndSetSemantics {
                contentDescription = name
                role = Role.Tab
                this.selected = selected
                if (tab.enabled) onClick { onClick(); true } else disabled()
            }
            .selectable(
                selected = selected,
                interactionSource = interaction,
                indication = null,
                enabled = tab.enabled,
                role = Role.Tab,
                onClick = onClick,
            ),
        contentAlignment = Alignment.Center,
    ) {
        Box(
            modifier = Modifier
                // A full-width segment fills its share, as the web's flexed tab does; without it
                // the selected pill shrinks around a short label inside the wide tray.
                .then(if (segmented && compact) Modifier.fillMaxWidth() else Modifier)
                .height(if (segmented) Kit.density.controlSm else Kit.density.controlMd)
                .focusRing(interaction, shape)
                .clip(shape)
                .alpha(if (tab.enabled) 1f else Tokens.State.Disabled)
                .background(background)
                .then(
                    if (!segmented && selected) {
                        Modifier.drawBehind {
                            val stroke = Tokens.Border.Selected.toPx()
                            val y = size.height - stroke / 2
                            drawLine(palette.accent, Offset(0f, y), Offset(size.width, y), stroke)
                        }
                    } else {
                        Modifier
                    },
                )
                .padding(horizontal = if (segmented && !compact) Tokens.Space.Lg else if (segmented) Tokens.Space.Sm else Tokens.Space.Xs),
            contentAlignment = Alignment.Center,
        ) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
                // In an equal share the label gives way, never the count.
                // (A weight needs a bounded row: a natural-width tab in a scrolling row has none.)
                BasicText(
                    tab.label,
                    modifier = if (compact) Modifier.weight(1f, fill = false) else Modifier,
                    style = type,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                tab.count?.let { count ->
                    BasicText(count.toString(), style = kitTextStyle(TextVariant.Tag).copy(color = ink), maxLines = 1, softWrap = false)
                }
            }
        }
    }
}
