// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens.stories

import androidx.compose.runtime.Composable
import app.semaphorechat.android.kit.layout.LocalWidthRange
import app.semaphorechat.android.kit.layout.PhonePane
import app.semaphorechat.android.kit.layout.WidthRange

/**
 * [content] beside [chat] in the Wide window's side panel, and below Wide as the sheet over the
 * chat that it is there (`inPanel` false).
 */
@Composable
internal fun WithSidePanel(
    label: String,
    selectedChannelId: String? = WIDE_CHANNEL,
    chat: @Composable () -> Unit = { WideChat(listShown = null) },
    wideChat: @Composable () -> Unit = chat,
    content: @Composable (inPanel: Boolean) -> Unit,
) {
    val wide = LocalWidthRange.current == WidthRange.Wide
    WideLounge(
        selectedChannelId = selectedChannelId,
        phonePane = PhonePane.Centre,
        right = if (wide) ({ content(true) }) else null,
        rightLabel = label,
        centre = if (wide) wideChat else chat,
    )
    if (!wide) content(false)
}
