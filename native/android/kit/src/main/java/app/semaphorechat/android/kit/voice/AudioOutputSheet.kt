// Semaphore Chat's Android Compose kit. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.kit.voice

import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import app.semaphorechat.android.design.Icons
import app.semaphorechat.android.kit.Icon
import app.semaphorechat.android.kit.IconSize
import app.semaphorechat.android.kit.ListRow
import app.semaphorechat.android.kit.ListRowSize
import app.semaphorechat.android.kit.Sheet

/** The sheet's texts, shared with the tests. */
object AudioOutputText {
    const val TITLE = "Audio output"
}

/**
 * The icon for an output. The set has no phone or Bluetooth glyph, so the earpiece shares the
 * speaker's and Bluetooth the headphones'; the row's name says which.
 */
fun AudioOutputKind.icon(): ImageVector = when (this) {
    AudioOutputKind.Speaker, AudioOutputKind.Earpiece -> Icons.Volume2
    AudioOutputKind.Wired, AudioOutputKind.Bluetooth -> Icons.Headphones
}

/**
 * The sheet that picks where call audio plays: one row per output the phone offers right now
 * ([options]), the [selectedId] one ticked. Choosing one calls [onSelect] and closes the sheet.
 */
@Composable
fun AudioOutputSheet(
    open: Boolean,
    options: List<AudioOutputOption>,
    selectedId: String?,
    onSelect: (AudioOutputOption) -> Unit,
    onClose: () -> Unit,
    modifier: Modifier = Modifier,
) {
    Sheet(open = open, onClose = onClose, title = AudioOutputText.TITLE, modifier = modifier) {
        options.forEach { option ->
            val selected = option.id == selectedId
            ListRow(
                primary = option.label(),
                size = ListRowSize.Md,
                selected = selected,
                strong = selected,
                leading = { Icon(option.kind.icon(), size = IconSize.Md) },
                // The row's `selected` already says it; a second announcement would repeat it.
                trailing = if (selected) {
                    { Icon(Icons.Check, size = IconSize.Md) }
                } else {
                    null
                },
                onClick = { onSelect(option); onClose() },
            )
        }
    }
}
