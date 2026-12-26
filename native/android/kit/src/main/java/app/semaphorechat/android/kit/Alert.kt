// Semaphore Chat's Android Compose kit. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.kit

import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Icon
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import app.semaphorechat.android.design.Icons
import androidx.compose.ui.unit.dp
import app.semaphorechat.android.design.Tokens

/** The web kit's `AlertSeverity`. */
enum class AlertSeverity { Info, Success, Warning, Danger }

/**
 * An alert's action: a label and what it does. [positive] draws it as a filled positive button
 * (answering a call) instead of a text button (the web's `action.variant`).
 */
data class AlertAction(val label: String, val positive: Boolean, val onClick: () -> Unit) {
    constructor(label: String, onClick: () -> Unit) : this(label, false, onClick)

    /** What a compact alert draws the action as, its [label] said for it. */
    var icon: ImageVector? = null
        private set

    constructor(label: String, icon: ImageVector, onClick: () -> Unit) : this(label, false, onClick) {
        this.icon = icon
    }

    internal fun variant(plain: ButtonVariant) = if (positive) ButtonVariant.Positive else plain
}

/**
 * A message in the flow of a screen (the web kit's `Alert`): an icon in the severity's colour,
 * an optional [title], the [message], up to two actions, and Dismiss when [onClose] is given.
 * [announce] makes it a polite live region (off for one that is there when the screen opens);
 * [oneLine] runs the title and text on one line, cut with an ellipsis. [compact] is for where
 * height is short: tight padding, with the [action] (its icon) and Dismiss beside the text.
 */
@Composable
fun Alert(
    severity: AlertSeverity,
    message: String,
    modifier: Modifier = Modifier,
    title: String? = null,
    action: AlertAction? = null,
    secondaryAction: AlertAction? = null,
    onClose: (() -> Unit)? = null,
    announce: Boolean = true,
    oneLine: Boolean = false,
    compact: Boolean = false,
) {
    val palette = Kit.palette
    val (icon, tint) = when (severity) {
        AlertSeverity.Info -> Icons.Info to palette.accentText
        AlertSeverity.Success -> Icons.CircleCheck to palette.positive
        AlertSeverity.Warning -> Icons.TriangleAlert to palette.warning
        AlertSeverity.Danger -> Icons.CircleAlert to palette.danger
    }
    val shape = RoundedCornerShape(Tokens.Radius.Card)
    val bodyLine = Tokens.Text.Body.lineHeight
    Row(
        modifier = modifier
            .fillMaxWidth()
            .then(if (announce) Modifier.semantics { liveRegion = LiveRegionMode.Polite } else Modifier)
            .clip(shape)
            .background(palette.standOutFill(Kit.surface))
            .padding(
                if (oneLine || compact) {
                    androidx.compose.foundation.layout.PaddingValues(horizontal = Tokens.Space.Md, vertical = Tokens.Space.Sm)
                } else {
                    androidx.compose.foundation.layout.PaddingValues(Tokens.Space.Lg)
                },
            ),
        horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Md),
        verticalAlignment = if (oneLine) Alignment.CenterVertically else Alignment.Top,
    ) {
        // Keeps the icon on the first line of text whatever the line height.
        Box(
            modifier = Modifier.height(with(androidx.compose.ui.platform.LocalDensity.current) { bodyLine.toDp() }),
            contentAlignment = Alignment.Center,
        ) {
            Icon(icon, contentDescription = null, tint = tint, modifier = Modifier.size(Tokens.Icon.Md))
        }
        CompositionLocalProvider(LocalKitSurface provides KitSurface.Fill) {
            if (compact) {
                // The buttons stay at the top, in view where the text is taller than the room.
                Text(message, modifier = Modifier.weight(1f))
                action?.let { act ->
                    val lifted = Modifier.offset(y = -Tokens.Space.Xs)
                    act.icon?.let { IconButton(it, label = act.label, onClick = act.onClick, modifier = lifted, size = ButtonSize.Sm) }
                        ?: Button(act.label, act.onClick, lifted, variant = act.variant(ButtonVariant.Text), size = ButtonSize.Sm)
                }
            } else if (oneLine) {
                Row(modifier = Modifier.weight(1f), horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
                    if (title != null) Text(title, variant = TextVariant.BodyStrong, truncate = true)
                    Text(message, truncate = true, modifier = Modifier.weight(1f, fill = false))
                }
                action?.let { Button(it.label, it.onClick, variant = it.variant(ButtonVariant.Text), size = ButtonSize.Sm) }
            } else {
                Column(modifier = Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
                    if (title != null) Text(title, variant = TextVariant.BodyStrong)
                    Text(message)
                    if (action != null || secondaryAction != null) {
                        Row(
                            // A first text button lines its label up with the text above; a filled one
                            // lines up by its fill.
                            modifier = Modifier.padding(top = Tokens.Space.Sm)
                                .offset(x = if ((action ?: secondaryAction)?.positive == true) 0.dp else -Tokens.Space.Md),
                            horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm),
                        ) {
                            action?.let { Button(it.label, it.onClick, variant = it.variant(ButtonVariant.Text), size = ButtonSize.Sm) }
                            secondaryAction?.let {
                                Button(it.label, it.onClick, variant = it.variant(ButtonVariant.Ghost), size = ButtonSize.Sm)
                            }
                        }
                    }
                }
            }
            if (onClose != null) {
                IconButton(
                    icon = Icons.X,
                    label = KitText.DISMISS,
                    onClick = onClose,
                    size = ButtonSize.Sm,
                    modifier = Modifier.offset(
                        y = when {
                            oneLine -> Tokens.Space.None
                            compact -> -Tokens.Space.Xs
                            else -> -Tokens.Space.Sm
                        },
                    ),
                )
            }
        }
    }
}
