// Semaphore Chat's Android screens. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens

import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.ui.Modifier
import app.semaphorechat.android.kit.Sheet
import app.semaphorechat.android.kit.Text

/** What survives process death to name [this]: its server id, or an unsent one's local id. */
internal val ChatMessage.savedId: String? get() = id ?: clientNonce

/** The message a saved [savedId] names. An unsent one gets its id once sent, and keeps its local one. */
internal fun List<ChatMessage>.saved(wanted: String?): ChatMessage? =
    wanted?.let { firstOrNull { message -> message.id == it || message.clientNonce == it } }

/**
 * "Select text" from a message's actions (as Discord's phone app): the message's words in a sheet,
 * to select and copy any part of. Selecting in the list itself would fight its long press.
 * [selected] is a [savedId]; with the list [ready] and no such message in it, the choice is dropped.
 */
@Composable
internal fun SelectTextSheet(selected: String?, messages: List<ChatMessage>, ready: Boolean, onClose: () -> Unit) {
    val text = messages.saved(selected)?.takeUnless { it.removed }?.copyText
    val gone = selected != null && ready && text == null
    LaunchedEffect(gone) { if (gone) onClose() }
    Sheet(open = text != null, onClose = onClose, title = MessageActionText.SELECT) {
        SelectionContainer(Modifier.weight(1f, fill = false).verticalScroll(rememberScrollState())) {
            Text(text.orEmpty())
        }
    }
}
