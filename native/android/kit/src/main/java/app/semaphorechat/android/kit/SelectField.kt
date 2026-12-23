// Semaphore Chat's Android Compose kit. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.kit

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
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
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.style.TextOverflow
import app.semaphorechat.android.design.Icons
import app.semaphorechat.android.design.Tokens

/** One choice of a [SelectField]. */
data class SelectOption(val value: String, val label: String, val enabled: Boolean = true)

/**
 * A field where the user picks one option from a list that opens on demand (the web kit's
 * `SelectField`): the selected label and a chevron in the field box, the choices in a menu.
 * [label] names the field for assistive technology and is not drawn.
 */
@Composable
fun SelectField(
    value: String,
    onValueChange: (String) -> Unit,
    options: List<SelectOption>,
    label: String,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
) {
    val palette = Kit.palette
    var open by remember { mutableStateOf(false) }
    val selected = options.firstOrNull { it.value == value }
    val interaction = remember { MutableInteractionSource() }
    val shape = RoundedCornerShape(Tokens.Radius.Field)
    Box(modifier) {
        Row(
            modifier = Modifier
                .heightIn(min = Kit.density.controlLg)
                .focusRing(interaction, shape)
                .clip(shape)
                .background(palette.standOutFill(Kit.surface))
                .border(Tokens.Border.Selected, Color.Transparent, shape)
                .clickable(
                    enabled = enabled,
                    role = Role.Button,
                    interactionSource = interaction,
                    indication = null,
                ) { open = true }
                .semantics {
                    contentDescription = label
                    stateDescription = selected?.label.orEmpty()
                }
                .alpha(if (enabled) 1f else Tokens.State.Disabled)
                .padding(horizontal = Tokens.Space.Lg),
            horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            BasicText(
                text = selected?.label.orEmpty(),
                style = kitTextStyle(TextVariant.Body).copy(color = palette.text),
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                // Leaves room for the chevron beside a long value.
                modifier = Modifier.weight(1f, fill = false),
            )
            Icon(Icons.ChevronDown, size = IconSize.Sm, colour = palette.textDim)
        }
        DropdownMenu(expanded = open, onDismissRequest = { open = false }) {
            options.forEach { option ->
                DropdownMenuItem(
                    text = {
                        BasicText(
                            text = option.label,
                            style = kitTextStyle(TextVariant.Body).copy(color = palette.text),
                        )
                    },
                    enabled = option.enabled,
                    onClick = {
                        open = false
                        onValueChange(option.value)
                    },
                )
            }
        }
    }
}
