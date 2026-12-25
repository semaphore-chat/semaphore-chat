// Semaphore Chat's Android screens. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.ui.Alignment
import app.semaphorechat.android.kit.chat.AttachmentThumbnail
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.lazy.items
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import app.semaphorechat.android.design.Icons
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.Alert
import app.semaphorechat.android.kit.AlertAction
import app.semaphorechat.android.kit.AlertSeverity
import app.semaphorechat.android.kit.Avatar
import app.semaphorechat.android.kit.IconButton
import app.semaphorechat.android.kit.ListRow
import app.semaphorechat.android.kit.ListRowSize
import app.semaphorechat.android.kit.Skeleton
import app.semaphorechat.android.kit.SkeletonShape
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.TextTone
import app.semaphorechat.android.kit.personColour

private const val SKELETON_ROWS = 3

/** One pinned message as its row shows it. */
data class PinItem(
    val messageId: String,
    /** The thread's parent when the pin is a reply in one: a jump opens the thread. */
    val parentMessageId: String?,
    val authorId: String,
    val author: String,
    val authorAvatarFileId: String? = null,
    val sentAtMs: Long,
    /** The words on one line ([previewLine]); empty for a message of files only. */
    val text: String,
    val files: Int = 0,
    /** Its first picture or video, drawn small before the words. */
    val preview: AttachmentModel? = null,
)

/**
 * A channel's pins (the web Lounge's `PinnedSheet`, desktop's pins panel), newest pin first, as
 * Discord lists them. [canUnpin]: the reader may unpin here.
 */
data class PinsModel(
    val pins: Load<List<PinItem>>,
    val canUnpin: Boolean = false,
    /** The last Unpin was refused. */
    val unpinFailed: Boolean = false,
)

class PinsActions(
    /** A row was tapped: its message, in the chat or its thread. */
    val onJump: (PinItem) -> Unit = {},
    val onUnpin: (PinItem) -> Unit = {},
    val onRetry: () -> Unit = {},
    val onDismissError: () -> Unit = {},
)

object PinsText {
    const val TITLE = "Pinned messages"
    const val EMPTY = "No pinned messages yet. Pin a message from its actions to keep it here."
    const val FAILED = "Couldn't load pinned messages"
    const val TRY_AGAIN = "Try again"
    const val UNPIN_FAILED = "Couldn't unpin the message. Try again."
    const val NO_TEXT = "No text"
    const val LIST_TAG = "pins-list"
    const val SHEET_TAG = "pins-sheet"
    fun files(count: Int) = if (count == 1) "1 file" else "$count files"
    fun unpin(author: String) = "Unpin the message from $author"

    /** A pin's second line: its words and its files, or "No text" (desktop's `pin_secondary`). */
    fun secondary(pin: PinItem): String {
        val parts = listOfNotNull(pin.text.takeIf { it.isNotEmpty() }, pin.files.takeIf { it > 0 }?.let(::files))
        return if (parts.isEmpty()) NO_TEXT else parts.joinToString(" · ")
    }
}

/** Unicode's bidi controls: kept out of a preview, so nothing in a message reorders how it reads. */
private fun isBidiControl(c: Char): Boolean =
    c in '‪'..'‮' || c in '⁦'..'⁩' || c == '‎' || c == '‏' || c == '؜'

/**
 * A message's words on one line, as a list previews them (desktop's `preview_text`): whitespace
 * runs fold into one space, bidi controls go, the ends are trimmed.
 */
fun previewLine(display: String): String {
    val out = StringBuilder(display.length)
    var gap = false
    for (c in display) {
        if (isBidiControl(c)) continue
        if (c.isWhitespace()) {
            gap = out.isNotEmpty()
            continue
        }
        if (gap) out.append(' ')
        gap = false
        out.append(c)
    }
    return out.toString()
}

/** The pinned messages sheet, over the channel: who wrote each pin and when, its words or files, and Unpin for those who may. */
@Composable
fun PinsSheet(
    open: Boolean,
    model: PinsModel,
    format: ChatFormat,
    actions: PinsActions,
    onClose: () -> Unit,
    /** In the Wide window's side panel, not a sheet. */
    inPanel: Boolean = false,
    listState: LazyListState = rememberLazyListState(),
) {
    SheetOrPanel(inPanel, open = open, title = PinsText.TITLE, onClose = onClose, modifier = Modifier.testTag(PinsText.SHEET_TAG)) {
        if (model.unpinFailed) {
            Alert(AlertSeverity.Danger, PinsText.UNPIN_FAILED, onClose = actions.onDismissError)
        }
        when (val pins = model.pins) {
            Load.Loading -> Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Md)) {
                repeat(SKELETON_ROWS) { Skeleton(SkeletonShape.TextLines(), Modifier.padding(Tokens.Space.Xs)) }
            }
            is Load.Failed -> Alert(
                AlertSeverity.Danger,
                title = PinsText.FAILED,
                message = pins.message,
                action = AlertAction(PinsText.TRY_AGAIN, actions.onRetry),
            )
            is Load.Ready -> if (pins.value.isEmpty()) {
                Text(PinsText.EMPTY, tone = TextTone.Secondary, modifier = Modifier.padding(Tokens.Space.Sm))
            } else {
                LazyColumn(
                    Modifier.fillMaxWidth().testTag(PinsText.LIST_TAG),
                    state = listState,
                    verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs),
                ) {
                    items(pins.value, key = { it.messageId }) { pin -> PinRow(pin, model.canUnpin, format, actions, inPanel) }
                }
            }
        }
    }
}

@Composable
private fun PinRow(pin: PinItem, canUnpin: Boolean, format: ChatFormat, actions: PinsActions, inPanel: Boolean) {
    val time = format.listTime(pin.sentAtMs)
    ListRow(
        pin.author,
        // The panel is too narrow for both on one line: a long date would leave two letters of the name.
        primarySuffix = if (inPanel) null else "· $time",
        primaryColour = authorColour(pin.authorId),
        secondary = if (inPanel) "$time · ${PinsText.secondary(pin)}" else PinsText.secondary(pin),
        size = ListRowSize.Lg,
        leading = {
            Row(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Xs), verticalAlignment = Alignment.CenterVertically) {
                Avatar(pin.author, colour = personColour(pin.authorId), decorative = true, picture = pin.authorAvatarFileId)
                pin.preview?.let {
                    AttachmentThumbnail(it.fileId, it.name, it.look == AttachmentLook.Video, it.thumbnail, it.sizeBytes)
                }
            }
        },
        trailing = if (canUnpin) {
            { IconButton(Icons.PinOff, label = PinsText.unpin(pin.author), onClick = { actions.onUnpin(pin) }) }
        } else {
            null
        },
        onClick = { actions.onJump(pin) },
    )
}
